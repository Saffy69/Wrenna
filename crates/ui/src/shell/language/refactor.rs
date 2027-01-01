//! Going to definitions, finding references, and changes that the server
//! makes to the code. A change to other files is shown before it's applied.
use super::*;
use crate::shell::files as disk;
use assistant::agent::files::{Patch, apply, read_original};
use forge_lsp::FileEdit;
use gpui_component::input::{Position, Rope};
use lsp_types::{CompletionItem, CompletionTextEdit, TextEdit, Uri};
use std::{ops::Range, sync::atomic::AtomicBool};

/// The name to change, as of this revision of the text.
pub(super) struct Target {
    tab: Uuid,
    revision: u64,
    at: Position,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    File,
    Line,
    Removed,
    Added,
}

pub(super) type Line = (Mark, String);
/// The tab, its revision and its text when the server was asked.
type OpenText = (Uuid, u64, Rope);

/// One file of a change, with the text that the edits are for.
struct Planned {
    edits: FileEdit,
    source: Source,
}

enum Source {
    Open { tab: Uuid, revision: u64 },
    Closed(Patch),
}

pub(super) struct Review {
    pub title: String,
    pub lines: Vec<Line>,
    pub scroll: gpui::UniformListScrollHandle,
    pub error: Option<String>,
    files: Vec<Planned>,
    applying: bool,
}

impl Review {
    pub fn summary(&self) -> String {
        let edits: usize = self.files.iter().map(|file| file.edits.edits.len()).sum();
        let count = |n: usize, word: &str| match n {
            1 => format!("1 {word}"),
            n => format!("{n} {word}s"),
        };
        format!(
            "{} in {}",
            count(edits, "change"),
            count(self.files.len(), "file")
        )
    }
}

fn offsets(text: &Rope, edit: &TextEdit) -> Range<usize> {
    text.position_to_offset(&edit.range.start)..text.position_to_offset(&edit.range.end)
}

/// This part of the text after the edits, which have to be inside of it.
fn splice(text: &Rope, part: Range<usize>, edits: &[TextEdit]) -> String {
    let mut out = String::new();
    let mut end = part.start;
    for edit in edits {
        let range = offsets(text, edit);
        out.extend(text.slice(end..range.start).chunks());
        out.push_str(&edit.new_text);
        end = range.end;
    }
    out.extend(text.slice(end..part.end).chunks());
    out
}

/// Whole lines, because a changed name says nothing on its own.
fn preview(path: &Path, text: &Rope, edits: &[TextEdit], lines: &mut Vec<Line>) {
    lines.push((Mark::File, path.display().to_string()));
    let mut rest = edits;
    while let Some(first) = rest.first() {
        let mut last = first.range.end.line;
        let joined = rest.iter().take_while(|edit| {
            let joins = edit.range.start.line <= last;
            last = last.max(if joins { edit.range.end.line } else { last });
            joins
        });
        let (group, others) = rest.split_at(joined.count());
        rest = others;
        let first = first.range.start.line as usize;
        let part = text.line_start_offset(first)..text.line_end_offset(last as usize);
        let before = text.slice(part.clone()).to_string();
        let after = splice(text, part, group);
        lines.push((Mark::Line, format!("Line {}", first + 1)));
        // A new line above an old one leaves that one as it is.
        let (old, new): (Vec<_>, Vec<_>) =
            (before.split('\n').collect(), after.split('\n').collect());
        let same = |(a, b): &(&&str, &&str)| a == b;
        let front = old.iter().zip(&new).take_while(same).count();
        let most = old.len().min(new.len()) - front;
        let back = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(most)
            .take_while(same)
            .count();
        let mut add = |mark, part: &[&str]| {
            lines.extend(
                part.iter()
                    .map(|line| (mark, line.trim_end_matches('\r').to_owned())),
            );
        };
        add(Mark::Removed, &old[front..old.len() - back]);
        add(Mark::Added, &new[front..new.len() - back]);
    }
}

/// Where a position in the old text ends up.
fn moved(text: &Rope, edits: &[TextEdit], offset: usize) -> usize {
    let mut result = offset;
    for edit in edits {
        let range = offsets(text, edit);
        if range.end <= offset && (range.start < offset || range.is_empty()) {
            result = result - range.len() + edit.new_text.len();
        } else if range.start < offset {
            let inside = (offset - range.start).min(edit.new_text.len());
            return result - (offset - range.start) + edit.new_text.floor_char_boundary(inside);
        }
    }
    result
}

/// Apply all edits as one step for Undo, and keep the cursor where it was.
pub(super) fn apply_edits(
    v: &mut EditorState,
    edits: &[TextEdit],
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let Some((last, others)) = edits.split_last() else {
        return;
    };
    let text = v.text().clone();
    let selection = v.selected_range();
    // Accepting a suggestion is the component's way to make several edits at
    // once. It wants the one that comes last separately.
    let item = CompletionItem {
        text_edit: Some(CompletionTextEdit::Edit(last.clone())),
        additional_text_edits: Some(others.to_vec()),
        ..Default::default()
    };
    v.insert_completion(&item, 0..0, window, cx);
    let start = moved(&text, edits, selection.start);
    v.set_selected_range(start..moved(&text, edits, selection.end).max(start), cx);
}

/// Load everything that the review shows. Files that aren't open are read
/// from disk, and checked again before they're written.
fn plan(
    root: &Path,
    edits: Vec<(FileEdit, Option<OpenText>)>,
) -> Result<(Vec<Planned>, Vec<Line>), String> {
    let mut lines = vec![];
    let mut files = vec![];
    for (mut edits, open) in edits {
        let source = match open {
            Some((tab, revision, text)) => {
                preview(&edits.path, &text, &edits.edits, &mut lines);
                Source::Open { tab, revision }
            }
            None => {
                let original = read_original(root, &edits.path)?
                    .ok_or_else(|| format!("{} was not found.", edits.path.display()))?;
                let endings = editor::Endings::detect(&original);
                if endings == editor::Endings::Crlf {
                    for edit in &mut edits.edits {
                        edit.new_text = endings.load(&edit.new_text);
                    }
                }
                let text = Rope::from(endings.load(&original));
                preview(&edits.path, &text, &edits.edits, &mut lines);
                let changed = splice(&text, 0..text.len(), &edits.edits);
                Source::Closed(Patch::new(
                    edits.path.clone(),
                    original,
                    endings.encode(changed),
                ))
            }
        };
        files.push(Planned { edits, source });
    }
    Ok((files, lines))
}

impl ForgeShell {
    /// Wait for an answer and go on with the window, which editing text needs.
    fn then<T: 'static>(
        &self,
        answer: impl Future<Output = T> + 'static,
        next: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Task<()> {
        // Wrenna has one workbench window.
        let window = cx.windows().first().copied();
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            if let Some(window) = window {
                let _ = window.update(cx, |_, window, cx| {
                    this.update(cx, |s, cx| {
                        next(s, answer, window, cx);
                        cx.notify();
                    })
                });
            }
        })
    }

    /// Whether a command about the code can work here. Explains it if not.
    fn supported(&mut self, offered: impl Fn(&Features) -> bool) -> bool {
        let Some(tab) = self.workspace.current() else {
            return false;
        };
        let running = self.language.running(tab);
        match running {
            Some(host) if offered(&host.features) => return true,
            Some(host) => {
                let name = host.kind.name();
                self.file_error(format!("The {name} language server doesn't support this."));
            }
            None => self.open(Some(Sheet::LanguageSupport)),
        }
        false
    }

    pub(in crate::shell) fn language_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // gpui-component registers these actions but does not re-export them.
        let action = match id {
            "editor.definition" if self.supported(|f| f.definition) => "input::GoToDefinition",
            "editor.fix" if self.supported(|f| f.actions) => {
                let editor = self.workspace.current().and_then(|tab| tab.state.as_ref());
                if let Some(state) = editor {
                    // Both lists would open at the cursor.
                    state.update(cx, |v, cx| v.dismiss_completion_overlay(cx));
                }
                "input::ToggleCodeActions"
            }
            "editor.hover" if self.supported(|f| f.hover) => "input::ShowHover",
            "editor.references" if self.supported(|f| f.references) => {
                return self.find_references(cx);
            }
            "editor.rename" if self.supported(|f| f.rename) => return self.start_rename(cx),
            "editor.hints" => return self.toggle_hints(cx),
            _ => return,
        };
        match cx.build_action(action, None) {
            Ok(action) => window.dispatch_action(action, cx),
            Err(error) => self.file_error(error),
        }
    }

    pub(in crate::shell) fn toggle_hints(&mut self, cx: &mut Context<Self>) {
        let result = {
            let mut core = self.core.lock();
            let shown = core.config().inlay_hints;
            core.set_inlay_hints(!shown)
        };
        match result {
            Ok(()) => self.refresh_editors(None, cx),
            Err(error) => self.file_error(format!("Could not save preferences: {error}")),
        }
    }

    /// Open a place in the project, or a read-only copy of a file outside it.
    pub(in crate::shell) fn show_place(
        &mut self,
        path: &Path,
        position: Option<Position>,
        cx: &mut Context<Self>,
    ) {
        let here = self
            .current_position(cx)
            .map(|(.., at)| (at.line, at.character));
        self.workspace.show(path, here);
        self.run_command("env.editor", cx);
        self.ui.jump = position.map(|p| (p.line, p.character));
    }

    /// The server's answer to where something is defined.
    pub(super) fn show_location(
        &mut self,
        uri: &Uri,
        position: Option<Position>,
        cx: &mut Context<Self>,
    ) {
        let root = self.workspace.root.as_deref();
        match root.and_then(|root| forge_lsp::locate(uri, root)) {
            Some(path) => self.show_place(&path, position, cx),
            None => self.file_error(format!("Cannot open {}", uri.as_str())),
        }
    }

    fn current_position(&self, cx: &App) -> Option<(Uuid, u64, Position)> {
        let tab = self.workspace.current()?;
        let at = tab.state.as_ref()?.read(cx).cursor_position();
        Some((tab.id, tab.revision, at))
    }

    fn find_references(&mut self, cx: &mut Context<Self>) {
        let Some((tab, _, at)) = self.current_position(cx) else {
            return;
        };
        let Some(answer) = self.ask(tab, |server, path| server.references(path, at), cx) else {
            return;
        };
        self.open(Some(Sheet::References));
        self.ui.search.busy = true;
        let request = self.then(
            answer,
            move |s, found, _, _| {
                if s.ui.sheet != Some(Sheet::References) {
                    return;
                }
                let found = match found {
                    Ok(found) => found,
                    Err(error) => return s.file_error(error),
                };
                s.ui.search.busy = false;
                s.ui.search.results = found.iter().map(disk::SearchHit::reference).collect();
                // Start with the one that the search was made from.
                let current = s.workspace.current().map(|tab| tab.path.as_path());
                let here = found.iter().position(|hit| {
                    Some(hit.path.as_path()) == current
                        && (hit.range.start..=hit.range.end).contains(&at)
                });
                s.ui.selected = here.unwrap_or(0);
                s.ui.picker_scroll
                    .scroll_to_item(s.ui.selected, gpui::ScrollStrategy::Center);
            },
            cx,
        );
        self.language.request = Some(request);
    }

    fn start_rename(&mut self, cx: &mut Context<Self>) {
        let Some((tab, revision, at)) = self.current_position(cx) else {
            return;
        };
        let word = self.workspace.current().and_then(|tab| {
            let v = tab.state.as_ref()?.read(cx);
            let range = v.text().word_range(v.cursor())?;
            Some(v.text().slice(range).to_string())
        });
        let Some(answer) = self.ask(tab, |server, path| server.rename_target(path, at), cx) else {
            return;
        };
        let request = self.then(
            answer,
            move |s, found, _, cx| {
                let moved = s.current_position(cx) != Some((tab, revision, at));
                if moved || s.ui.sheet.is_some() {
                    return;
                }
                match found.map(|name| name.or(word)) {
                    Ok(Some(name)) => {
                        s.open(Some(Sheet::Rename));
                        s.ui.draft = name;
                        s.language.rename = Some(Target { tab, revision, at });
                    }
                    Ok(None) => s.file_error("There is nothing to rename here"),
                    Err(error) => s.file_error(error),
                }
            },
            cx,
        );
        self.language.request = Some(request);
    }

    pub(in crate::shell) fn submit_rename(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(target) = self.language.rename.take() else {
            return;
        };
        self.open(None);
        let tab = self.workspace.tabs.iter().find(|tab| tab.id == target.tab);
        if tab.is_none_or(|tab| tab.revision != target.revision) {
            self.file_error("The text has changed. Start again.");
            return;
        }
        let (title, at) = (format!("Rename to {name}"), target.at);
        let question = move |server: &Server, path| server.rename(path, at, name);
        self.request_edits(target.tab, title, question, cx);
    }

    /// Returns whether the server for the current file can format it.
    pub(in crate::shell) fn format_with_server(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.workspace.current() else {
            return false;
        };
        let host = self.language.running(tab);
        let Some(state) = tab.state.clone().filter(|_| !tab.outside) else {
            return false;
        };
        if !host.is_some_and(|host| host.features.format) {
            return false;
        }
        let (id, revision) = (tab.id, tab.revision);
        let indent = state.read(cx).indent_tab_size();
        let options = lsp_types::FormattingOptions {
            tab_size: indent.tab_size as u32,
            insert_spaces: !indent.hard_tabs,
            ..Default::default()
        };
        let Some(answer) = self.ask(id, |server, path| server.format(path, options), cx) else {
            return false;
        };
        let request = self.then(
            answer,
            move |s, edits, window, cx| {
                let mut tabs = s.workspace.tabs.iter();
                if !tabs.any(|tab| tab.id == id && tab.revision == revision) {
                    return;
                }
                match edits {
                    Ok(edits) => state.update(cx, |v, cx| apply_edits(v, &edits, window, cx)),
                    Err(error) => s.file_error(error),
                }
            },
            cx,
        );
        self.language.request = Some(request);
        true
    }

    /// Ask for a change and carry it out. Every open file of this language
    /// has to be up to date, because the change can be about any of them.
    pub(super) fn request_edits(
        &mut self,
        tab: Uuid,
        title: String,
        question: impl FnOnce(&Server, PathBuf) -> Answer<Vec<FileEdit>>,
        cx: &mut Context<Self>,
    ) {
        for index in 0..self.workspace.tabs.len() {
            self.send_text(index, cx);
        }
        let tabs = self.workspace.tabs.iter();
        let revisions: Vec<_> = tabs.map(|tab| (tab.id, tab.revision)).collect();
        let Some(answer) = self.ask(tab, question, cx) else {
            return;
        };
        let request = self.then(
            answer,
            move |s, edits, window, cx| {
                let edits = match edits {
                    Ok(edits) if edits.is_empty() => {
                        return s.file_error(format!("{title}: nothing has to change."));
                    }
                    Ok(edits) => edits,
                    Err(error) => return s.file_error(error),
                };
                let mut open =
                    s.workspace.tabs.iter().filter(|tab| {
                        !tab.scratch && edits.iter().any(|file| file.path == tab.path)
                    });
                if open.any(|tab| !revisions.contains(&(tab.id, tab.revision))) {
                    return s.file_error("The text has changed. Try again.");
                }
                s.change_files(title, edits, window, cx);
            },
            cx,
        );
        self.language.request = Some(request);
    }

    /// A change to the file in front of the user needs no review, because
    /// it's visible and can be undone.
    fn change_files(
        &mut self,
        title: String,
        edits: Vec<FileEdit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        if let [only] = edits.as_slice()
            && let Some(tab) = self.workspace.current()
            && !tab.scratch
            && tab.path == only.path
            && let Some(state) = &tab.state
        {
            state.update(cx, |v, cx| apply_edits(v, &only.edits, window, cx));
            return;
        }
        let edits = edits.into_iter().map(|edits| {
            let mut tabs = self.workspace.tabs.iter();
            let tab = tabs.find(|tab| !tab.scratch && tab.path == edits.path);
            let open = tab.and_then(|tab| {
                let text = tab.state.as_ref()?.read(cx).text().clone();
                Some((tab.id, tab.revision, text))
            });
            (edits, open)
        });
        let edits: Vec<_> = edits.collect();
        let work = cx
            .background_executor()
            .spawn(async move { plan(&root, edits) });
        let request = self.then(
            work,
            |s, plan, _, _| match plan {
                Ok((files, lines)) => {
                    s.open(Some(Sheet::ReviewEdits));
                    s.language.review = Some(Review {
                        title,
                        lines,
                        files,
                        scroll: Default::default(),
                        error: None,
                        applying: false,
                    });
                }
                Err(error) => s.file_error(error),
            },
            cx,
        );
        self.language.request = Some(request);
    }

    pub(super) fn apply_review(&mut self, cx: &mut Context<Self>) {
        let (Some(root), Some(review)) = (self.workspace.root.clone(), &mut self.language.review)
        else {
            return;
        };
        if review.applying {
            return;
        }
        review.applying = true;
        review.error = None;
        let mut patches = vec![];
        let mut buffers = vec![];
        for file in &review.files {
            match &file.source {
                Source::Closed(patch) => patches.push(patch.clone()),
                Source::Open { tab, revision } => {
                    buffers.push((*tab, *revision, file.edits.clone()));
                }
            }
        }
        if let Err(error) = self.unedited(&buffers) {
            return self.review_failed(error);
        }
        // Files that aren't open go first. They can fail, and then the
        // editors still show the text from before.
        let work = cx.background_executor().spawn(async move {
            if patches.is_empty() {
                return Ok(String::new());
            }
            apply(&root, &patches, &AtomicBool::new(false))
        });
        // Closing the sheet doesn't stop halfway.
        self.then(
            work,
            |s, written, window, cx| {
                let result = written.and_then(|_| s.change_buffers(buffers, window, cx));
                // Also reloads tabs of files that were written.
                s.workspace.refresh_after_git();
                s.refresh_git(cx);
                match result {
                    Ok(()) if s.ui.sheet == Some(Sheet::ReviewEdits) => s.open(None),
                    Ok(()) => {}
                    Err(error) => s.review_failed(error),
                }
            },
            cx,
        )
        .detach();
    }

    fn review_failed(&mut self, error: String) {
        match &mut self.language.review {
            Some(review) => {
                review.applying = false;
                review.error = Some(error);
            }
            None => self.file_error(error),
        }
    }

    fn unedited(&self, buffers: &[(Uuid, u64, FileEdit)]) -> Result<(), String> {
        for (id, revision, edit) in buffers {
            let mut tabs = self.workspace.tabs.iter();
            if !tabs.any(|tab| tab.id == *id && tab.revision == *revision) {
                let path = edit.path.display();
                return Err(format!("{path} has changed. Close this and start again."));
            }
        }
        Ok(())
    }

    /// Edit the open files, and save those that had no other changes. The
    /// project wouldn't build if only the closed ones were saved.
    fn change_buffers(
        &mut self,
        buffers: Vec<(Uuid, u64, FileEdit)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.unedited(&buffers)?;
        for (id, _, edit) in buffers {
            let tabs = &self.workspace.tabs;
            let Some(index) = tabs.iter().position(|tab| tab.id == id) else {
                continue;
            };
            let clean = !tabs[index].dirty;
            let Some(state) = tabs[index].state.clone() else {
                continue;
            };
            state.update(cx, |v, cx| apply_edits(v, &edit.edits, window, cx));
            // The editor reports the edit later, but the file has it now.
            if clean {
                let path = edit.path.display();
                self.save_tab(index, cx)
                    .map_err(|error| format!("Could not save {path}: {error}"))?;
            }
        }
        // Editing moves the focus to the file that was edited last.
        self.ui.last_editor = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(line: u32, columns: Range<u32>, text: &str) -> TextEdit {
        let at = |column| Position::new(line, column);
        TextEdit::new(
            lsp_types::Range::new(at(columns.start), at(columns.end)),
            text.into(),
        )
    }

    const TEXT: &str = "use a;\nlet 🦀 = b(🦀);\n\nlast\n";

    #[test]
    fn edits_replace_ranges_and_keep_everything_else() {
        let text = Rope::from(TEXT);
        let edits = [
            edit(0, 0..0, "use x;\n"),
            edit(1, 4..5, "crab"),
            edit(1, 10..11, "crab"),
            edit(3, 0..4, ""),
        ];
        let after = splice(&text, 0..text.len(), &edits);
        assert_eq!(after, "use x;\nuse a;\nlet crab = b(crab);\n\n\n");
        // The cursor stays at the same place in the text.
        for (before, expected) in [("use a", "use a"), ("= b", "= b"), ("\nlast", "\n\n")] {
            let at = TEXT.find(before).unwrap();
            let now = moved(&text, &edits, at);
            assert!(after[now..].starts_with(expected), "{before}");
        }
        let inside = TEXT.find("🦀").unwrap() + "🦀".len();
        assert!(after[..moved(&text, &edits, inside)].ends_with("crab"));
    }

    #[test]
    fn a_review_shows_whole_lines_that_change() {
        let text = Rope::from(TEXT);
        let edits = [
            edit(0, 0..0, "use x;\n"),
            edit(1, 4..5, "crab"),
            edit(1, 10..11, "crab"),
        ];
        let mut lines = vec![];
        preview(Path::new("a.rs"), &text, &edits, &mut lines);
        let lines: Vec<_> = lines
            .iter()
            .map(|(mark, line)| (*mark, line.as_str()))
            .collect();
        assert!(
            lines
                == [
                    (Mark::File, "a.rs"),
                    (Mark::Line, "Line 1"),
                    (Mark::Added, "use x;"),
                    (Mark::Line, "Line 2"),
                    (Mark::Removed, "let 🦀 = b(🦀);"),
                    (Mark::Added, "let crab = b(crab);"),
                ]
        );
    }

    #[test]
    fn closed_files_keep_their_line_endings() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("a.rs"), "one\r\ntwo\r\n").unwrap();
        let change = |path: &str| FileEdit {
            path: path.into(),
            edits: vec![edit(1, 0..3, "2\r\n3")],
        };
        let (files, lines) = plan(&root, vec![(change("a.rs"), None)]).unwrap();
        assert_eq!(lines.len(), 5);
        let Source::Closed(patch) = &files[0].source else {
            panic!("The file isn't open");
        };
        apply(&root, std::slice::from_ref(patch), &AtomicBool::new(false)).unwrap();
        let saved = std::fs::read_to_string(root.join("a.rs")).unwrap();
        assert_eq!(saved, "one\r\n2\r\n3\r\n");
        assert!(plan(&root, vec![(change("missing.rs"), None)]).is_err());
    }
}
