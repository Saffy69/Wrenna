//! The offline proposal is made against the bundled Sierra source. Display,
//! clipboard and editor all use that same pair of immutable snapshots.
use super::*;
use gpui::{ClipboardItem, EntityId, StyledText};
use gpui_component::{Rope, RopeExt, Theme, highlighter::SyntaxHighlighter};
use similar::{ChangeTag, TextDiff};
use std::{cell::OnceCell, path::Path};

const FILE: &str = "src/main.rs";
const BASE: &str = include_str!("../../../../../examples/Sierra/src/main.rs");
const OLD: &str = r#"        "{} km · {} m ascent · {}h {}m",
        trail.distance.0, trail.elevation.0, minutes / 60, minutes % 60"#;
const NEW: &str = r#"        "{} km · {} m ascent · {}",
        trail.distance.0,
        trail.elevation.0,
        match (minutes / 60, minutes % 60) {
            (0, m) => format!("{m}m"),
            (h, 0) => format!("{h}h"),
            (h, m) => format!("{h}h {m}m"),
        }"#;
pub(super) const SUMMARY: &str = "Alpine Loop will show 3h 10m. A 45-minute walk will show 45m.";

struct Line {
    tag: ChangeTag,
    index: usize,
    text: String,
}

pub(super) struct Proposal {
    root: PathBuf,
    after: String,
    pub patch: String,
    lines: Vec<Line>,
    syntax: OnceCell<[SyntaxHighlighter; 2]>,
    discarded: bool,
    applied_to: Option<EntityId>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Status {
    Pending,
    Discarded,
    Applied,
    Saved,
    Changed,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Apply,
    Undo,
    Discard,
    Restore,
    Open,
    Copy,
}

const PERMISSION: &str = "Enable Read files and Edit files in Tools to change the editor.";
const STALE: &str = "main.rs has changed. Review it in the editor before applying this example.";
const DISK: &str = "The original main.rs is missing, read-only or changed on disk.";
const PROJECT: &str = "This edit only works in the installed Sierra example.";

impl Proposal {
    pub(super) fn new(root: &Path) -> Self {
        let after = BASE.replacen(OLD, NEW, 1);
        let diff = TextDiff::from_lines(BASE, &after);
        let mut unified = diff.unified_diff();
        unified
            .header("a/src/main.rs", "b/src/main.rs")
            .context_radius(1);
        let mut lines = Vec::new();
        for hunk in unified.iter_hunks() {
            for change in hunk.iter_changes() {
                lines.push(Line {
                    tag: change.tag(),
                    index: change.new_index().or_else(|| change.old_index()).unwrap(),
                    text: change.value().trim_end_matches('\n').into(),
                });
            }
        }
        Self {
            root: root.to_owned(),
            patch: unified.to_string(),
            lines,
            after,
            syntax: OnceCell::new(),
            discarded: false,
            applied_to: None,
        }
    }

    fn first_change(&self) -> u32 {
        self.lines
            .iter()
            .find(|l| l.tag != ChangeTag::Equal)
            .map_or(0, |l| l.index as u32)
    }

    fn target(&self, ws: &Workspace) -> Option<usize> {
        ws.tabs
            .iter()
            .position(|t| !t.scratch && t.path == Path::new(FILE))
    }

    fn status(&self, ws: &Workspace, cx: &App) -> Status {
        if self.discarded {
            return Status::Discarded;
        }
        let Some(tab) = self.target(ws).map(|i| &ws.tabs[i]) else {
            return Status::Pending;
        };
        if !matches!(tab.surface, editor::Surface::Text) {
            return Status::Changed;
        }
        let live = tab.state.as_ref().map(|state| state.read(cx).text());
        if !tab.dirty && live == tab.saved.as_ref() {
            if tab.body == BASE && live.is_none_or(|text| text == BASE) {
                return Status::Pending;
            }
            if tab.body == self.after {
                return Status::Saved;
            }
        }
        if tab.body == BASE
            && tab.dirty
            && tab.state.as_ref().is_some_and(|state| {
                Some(state.entity_id()) == self.applied_to
                    && state.read(cx).text() == self.after.as_str()
            })
        {
            return Status::Applied;
        }
        Status::Changed
    }

    fn check_disk(&self, ws: &Workspace, permissions: &[bool; 4]) -> Result<(), &'static str> {
        if ws.root.as_ref() != Some(&self.root) || !ws.is_sierra() {
            return Err(PROJECT);
        }
        if !(permissions[0] && permissions[2]) {
            return Err(PERMISSION);
        }
        let path = Path::new(FILE);
        let meta = editor::checked_file(&self.root, path)
            .and_then(std::fs::metadata)
            .map_err(|_| DISK)?;
        if meta.permissions().readonly()
            || meta.len() != BASE.len() as u64
            || editor::preview(&self.root, path).map_err(|_| DISK)? != BASE
        {
            return Err(DISK);
        }
        Ok(())
    }

    fn edit(
        &mut self,
        action: Action,
        ws: &mut Workspace,
        permissions: &[bool; 4],
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<ForgeShell>,
    ) -> Result<(), &'static str> {
        self.check_disk(ws, permissions)?;
        let next = match (action, self.status(ws, cx)) {
            (Action::Apply, Status::Pending) if self.after != BASE => self.after.as_str(),
            (Action::Undo, Status::Applied) => BASE,
            (Action::Apply, Status::Applied | Status::Saved) => {
                return Err("This edit is already in main.rs.");
            }
            (Action::Apply, Status::Discarded) => {
                return Err("Restore this suggestion before applying it.");
            }
            (Action::Undo, Status::Pending) => return Err("There is no applied edit to undo."),
            _ => return Err(STALE),
        };
        // Leave the selected file and any unrelated unsaved tabs alone. Use
        // the normal editor state and undo stack even for an unopened file.
        let index = self.target(ws).unwrap_or_else(|| {
            ws.tabs.push(editor::Tab::file(FILE.into(), BASE.into()));
            ws.tabs.len() - 1
        });
        let tab = &mut ws.tabs[index];
        if tab.state.is_none() {
            tab.init_text(wrap, window, cx);
        }
        let state = tab.state.as_ref().unwrap();
        state.update(cx, |v, cx| {
            v.replace_all(next.to_owned(), window, cx);
            v.set_cursor_position(lsp_types::Position::new(self.first_change(), 8), window, cx);
        });
        tab.dirty = tab.saved.as_ref() != Some(state.read(cx).text());
        self.applied_to = Some(state.entity_id());
        Ok(())
    }
}

impl ForgeShell {
    fn review_action(
        &mut self,
        i: usize,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sierra_example() {
            return;
        }
        let Some((_, answer)) = self.ui.chats.active_mut().turns.get_mut(i) else {
            return;
        };
        let Some(p) = &mut answer.proposal else {
            return;
        };
        if self.workspace.root.as_ref() != Some(&p.root) {
            return;
        }
        if matches!(action, Action::Apply | Action::Undo)
            && !(self.ui.permissions[0] && self.ui.permissions[2])
        {
            self.ui.review_tools();
            return;
        }
        let previous_focus = window.focused(cx);
        self.ui.chats.notice = match action {
            Action::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(p.patch.clone()));
                Some("Copied unified diff".into())
            }
            Action::Open => {
                let position = (p.first_change(), 8);
                if self
                    .ui
                    .select_source(&mut self.workspace, Path::new(FILE), position)
                {
                    self.run_command("env.editor", cx);
                }
                cx.notify();
                return;
            }
            Action::Discard | Action::Restore => {
                if !matches!(
                    p.status(&self.workspace, cx),
                    Status::Applied | Status::Saved
                ) {
                    p.discarded = action == Action::Discard;
                }
                None
            }
            Action::Apply | Action::Undo => p
                .edit(
                    action,
                    &mut self.workspace,
                    &self.ui.permissions,
                    self.ui.wrap,
                    window,
                    cx,
                )
                .err()
                .map(str::to_string),
        };
        if (self.ui.chats.notice.is_some() || matches!(action, Action::Apply | Action::Undo))
            && self.ui.chats.active().turns.len() == i + 1
        {
            self.ui.chats.active().scroll.scroll_to_bottom();
        }
        // Programmatic editor edits can focus a tab that is currently hidden.
        // Keep keyboard navigation in the visible assistant, including on undo.
        if matches!(action, Action::Apply | Action::Undo) {
            previous_focus
                .unwrap_or_else(|| self.focus_handle.clone())
                .focus(window, cx);
        }
        cx.notify();
    }
}

impl Action {
    fn control(self, u: &Ui, i: usize, cx: &mut Context<ForgeShell>) -> gpui::Stateful<Div> {
        let (name, tip) = match self {
            Self::Open => ("Open in editor", "Open src/main.rs  ·  Ctrl Alt O"),
            Self::Copy => ("Copy unified diff", "Copy unified diff  ·  Ctrl Alt C"),
            Self::Apply => (
                "Apply edit",
                "Apply to the editor without saving  ·  Ctrl Alt A",
            ),
            Self::Undo => ("Undo edit", "Undo this unsaved edit  ·  Ctrl Alt Z"),
            Self::Discard => ("Discard", "Dismiss this suggestion  ·  Ctrl Alt D"),
            Self::Restore => ("Restore", "Restore this suggestion  ·  Ctrl Alt R"),
        };
        let button = row()
            .id(SharedString::from(format!("review-{name}-{i}")))
            .aria_label(name)
            .tooltip(u.hint(tip))
            .h(u.p(29.))
            .rounded(u.p(7.))
            .flex_none()
            .justify_center()
            .cursor_pointer()
            .hover(|d| {
                d.bg(match self {
                    Self::Copy | Self::Open => u.hover(),
                    Self::Apply => u.color(0x248afb, 0x0579f7),
                    _ => u.bg_elevated.blend(u.hover()),
                })
            })
            .active(|d| d.opacity(0.72))
            .on_click(cx.listener(move |s, _, window, cx| {
                cx.stop_propagation();
                s.review_action(i, self, window, cx);
            }));
        let primary = self == Self::Apply;
        match self {
            Self::Copy => button.w(u.p(29.)).child(u.icon("copy", 16.)),
            Self::Open => button.px(u.p(5.)).child(u.label(name, 13., u.active())),
            _ => button
                .w(u.p((if primary { 109. } else { 99. }) * u.type_scale))
                .shadow_sm()
                .border_1()
                .border_color(u.hairline())
                .bg(u.bg_elevated)
                .when(primary, |d| {
                    d.border_color(u.color(0x248afb, 0x076bdd))
                        .bg(u.color(0x147ceb, 0x086ddd))
                })
                .child(
                    u.label(
                        name,
                        13.5,
                        if primary {
                            gpui::white()
                        } else {
                            u.text_primary
                        },
                    )
                    .font_weight(FontWeight::MEDIUM),
                ),
        }
    }
}

impl Proposal {
    fn code(&self, u: &Ui, compact: bool, cx: &App) -> Div {
        // Cache the two small parse trees, but resolve styles against the live
        // theme so switching appearances also recolors an existing review.
        let parsers = self.syntax.get_or_init(|| {
            [BASE, &self.after].map(|text| {
                let mut parser = SyntaxHighlighter::new("rust");
                parser.update(None, &Rope::from(text), None);
                parser
            })
        });
        let theme = Theme::global(cx).highlight_theme.as_ref();
        let styles = parsers
            .each_ref()
            .map(|p| p.styles(&(0..p.text().len()), theme));
        let size = if compact { 12. } else { 13. } * u.type_scale;
        let height = u.p(19. * u.type_scale);
        let gutter = if compact { 46. } else { 72. };
        let mut body = col().flex_none().w_full().py(u.p(5.));
        for line in &self.lines {
            let version = usize::from(line.tag != ChangeTag::Delete);
            let text = line.text.strip_prefix("    ").unwrap_or(&line.text);
            let start = parsers[version].text().line_start_offset(line.index) + line.text.len()
                - text.len();
            let end = start + text.len();
            let highlights = styles[version].iter().filter_map(|(range, style)| {
                let left = range.start.max(start);
                let right = range.end.min(end);
                (left < right).then(|| (left - start..right - start, *style))
            });
            let (sign, fg, bg) = match line.tag {
                ChangeTag::Equal => ("", u.text_muted, u.bg_surface),
                ChangeTag::Delete => (
                    "−",
                    u.color(0xff968e, 0xc83123),
                    u.color(0x472c30, 0xfcece9),
                ),
                ChangeTag::Insert => (
                    "+",
                    u.color(0x68d9a4, 0x067b41),
                    u.color(0x203b32, 0xe6f5ed),
                ),
            };
            body = body.child(
                row()
                    .flex_none()
                    .items_start()
                    .min_h(height)
                    .w_full()
                    .pr(u.p(7.))
                    .bg(bg)
                    .child(
                        u.label((line.index + 1).to_string(), 12., u.text_muted)
                            .w(u.p(gutter - if compact { 20. } else { 33. }))
                            .text_right(),
                    )
                    .child(
                        u.label(sign, 13., fg)
                            .w(u.p(if compact { 20. } else { 33. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_center(),
                    )
                    .child(
                        div()
                            .font_family("JetBrains Mono")
                            .text_size(u.p(size))
                            .line_height(height)
                            .flex_1()
                            .min_w_0()
                            .child(StyledText::new(text.to_owned()).with_highlights(highlights)),
                    ),
            );
        }
        body
    }

    pub(super) fn card(
        &self,
        u: &Ui,
        i: usize,
        width: f32,
        shell: &ForgeShell,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        let compact = width < 520. * u.type_scale;
        let inset = u.p(if compact { 8. } else { 15. });
        let status = self.status(&shell.workspace, cx);
        let count = |tag| self.lines.iter().filter(|l| l.tag == tag).count();
        let label = match status {
            Status::Pending if compact => "Suggested",
            Status::Pending => "Suggested change",
            Status::Discarded => "Discarded",
            Status::Applied => "Unsaved edit",
            Status::Changed => "File changed",
            Status::Saved => "Saved",
        };
        let header = row()
            .px(inset)
            .gap(u.p(if compact { 6. } else { 11. }))
            .h(u.p(39.))
            .child(u.document(Path::new(FILE), 18.))
            .child(
                u.label("main.rs", 14., u.text_primary)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .when(!compact, |d| {
                d.child(u.label("src", 13., u.text_muted).ml(u.p(7.)))
            })
            .child(space())
            .child(u.label(
                format!("+{}", count(ChangeTag::Insert)),
                13.,
                u.color(0x68d9a4, 0x067b41),
            ))
            .child(u.label(
                format!("−{}", count(ChangeTag::Delete)),
                13.,
                u.color(0xff968e, 0xc83123),
            ))
            .child(Action::Copy.control(u, i, cx));
        let footer = row()
            .px(inset)
            .gap(u.p(4.))
            .h(u.p(34.))
            .child(u.label(label, 12.5, u.text_muted))
            .child(space())
            .child(Action::Open.control(u, i, cx));
        col()
            .flex_none()
            .w_full()
            .overflow_hidden()
            .rounded(u.p(14.))
            .border_1()
            .border_color(u.hairline())
            .bg(u.bg_surface)
            .child(header)
            .child(u.line())
            .when(status != Status::Discarded, |d| {
                d.child(self.code(u, compact, cx))
            })
            .child(footer)
    }

    pub(super) fn status_line(
        &self,
        u: &Ui,
        shell: &ForgeShell,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        let (icon, label, color) = match self.status(&shell.workspace, cx) {
            Status::Discarded => ("reply", "Suggestion discarded", u.text_muted),
            Status::Applied => ("checked", "Applied in editor · Unsaved", u.status_success),
            Status::Saved => ("checked", "Already in main.rs", u.status_success),
            Status::Changed => ("warning", "Review changes in main.rs", u.status_warning),
            Status::Pending if !shell.ui.permissions[0] || !shell.ui.permissions[2] => {
                let permission = if !shell.ui.permissions[0] {
                    "Read files"
                } else {
                    "Edit files"
                };
                return row()
                    .gap(u.p(7.))
                    .child(u.icon("lock", 15.).text_color(u.text_muted))
                    .child(u.sub(format!("{permission} is off")))
                    .child(
                        u.hit("review-tools", cx, |s, _| s.ui.review_tools())
                            .aria_label("Review edit permissions")
                            .tooltip(u.hint("Review edit permissions in Tools"))
                            .h(u.p(21.))
                            .px(u.p(5.))
                            .child(u.label("Tools", 13., u.active()))
                            .child(u.icon("right", 12.).text_color(u.active())),
                    );
            }
            Status::Pending => ("editor", "Applies to editor only", u.text_muted),
        };
        row()
            .gap(u.p(8.))
            .child(u.mark(icon, 16., color))
            .child(u.text(label).text_color(u.text_secondary))
    }

    pub(super) fn actions(
        &self,
        u: &Ui,
        i: usize,
        shell: &ForgeShell,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        let actions: &[_] = match self.status(&shell.workspace, cx) {
            Status::Discarded => &[Action::Restore],
            Status::Applied => &[Action::Undo],
            Status::Saved => &[],
            Status::Changed => &[Action::Discard],
            Status::Pending => &[Action::Discard, Action::Apply],
        };
        row()
            .justify_end()
            .flex_wrap()
            .gap(u.p(10.))
            .children(actions.iter().map(|a| a.control(u, i, cx)))
    }
}

impl ForgeShell {
    pub(super) fn review_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !(key.modifiers.control || key.modifiers.platform)
            || !key.modifiers.alt
            || key.modifiers.shift
            || self.ui.assistant != 0
            || self.ui.chats.history
            || self.ui.chats.menu
            || self.ui.chats.routes
        {
            return false;
        }
        let Some(i) = self
            .ui
            .chats
            .active()
            .turns
            .iter()
            .rposition(|(_, a)| a.proposal.is_some())
        else {
            return false;
        };
        let action = match key.key.as_str() {
            "a" => Action::Apply,
            "z" => Action::Undo,
            "d" => Action::Discard,
            "r" => Action::Restore,
            "o" => Action::Open,
            "c" => Action::Copy,
            _ => return false,
        };
        self.review_action(i, action, window, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn unified_diff_matches_both_snapshots_and_line_numbers() {
        let p = Proposal::new(Path::new("Examples/Sierra"));
        assert_eq!(BASE.matches(OLD).count(), 1);
        assert_eq!(p.after.matches(NEW).count(), 1);
        assert_eq!(p.after.replace(NEW, OLD), BASE);
        assert_eq!(p.first_change(), 29);
        assert!(
            p.patch
                .starts_with("--- a/src/main.rs\n+++ b/src/main.rs\n@@ -29,4 +29,10 @@\n")
        );
        let mut text = String::new();
        for line in &p.lines {
            let file = if line.tag == ChangeTag::Delete {
                BASE
            } else {
                &p.after
            };
            assert_eq!(file.lines().nth(line.index), Some(line.text.as_str()));
            text.push_str(&format!("{}{}\n", line.tag, line.text));
        }
        assert!(p.patch.ends_with(&text));
    }

    #[test]
    fn only_an_unchanged_writable_file_in_the_original_workspace_can_be_reviewed() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::sample::install(&temp.path().canonicalize().unwrap()).unwrap();
        let file = root.join(FILE);
        let ws = Workspace::new(Some(root.clone()), None);
        let proposal = Proposal::new(&root);
        let enabled = [true, false, true, false];
        assert_eq!(proposal.check_disk(&ws, &enabled), Ok(()));
        for disabled in [[false, false, true, false], [true, false, false, false]] {
            assert_eq!(proposal.check_disk(&ws, &disabled), Err(PERMISSION));
        }
        let other = Proposal::new(Path::new("another/Examples/Sierra"));
        assert_eq!(other.check_disk(&ws, &enabled), Err(PROJECT));
        let perms = fs::metadata(&file).unwrap().permissions();
        let mut locked = perms.clone();
        locked.set_readonly(true);
        fs::set_permissions(&file, locked).unwrap();
        assert_eq!(proposal.check_disk(&ws, &enabled), Err(DISK));
        fs::set_permissions(&file, perms).unwrap();
        fs::write(&file, BASE.replace("main()", "test()")).unwrap();
        assert_eq!(proposal.check_disk(&ws, &enabled), Err(DISK));
        fs::remove_file(&file).unwrap();
        assert_eq!(proposal.check_disk(&ws, &enabled), Err(DISK));
        #[cfg(unix)]
        {
            let copy = root.join("copy.rs");
            fs::write(&copy, BASE).unwrap();
            std::os::unix::fs::symlink(&copy, &file).unwrap();
            assert_eq!(proposal.check_disk(&ws, &enabled), Err(DISK));
        }
    }
}
