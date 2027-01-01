use super::*;
use gpui_component::input::Rope;
use std::{
    fs,
    io::{self, Write},
    path::{Component, Path},
};
pub(super) const MAX_BYTES: u64 = 8 * 1024 * 1024;

fn validate_text(text: &str) -> io::Result<()> {
    if text.len() as u64 > MAX_BYTES || text.contains('\0') {
        return Err(io::Error::other("Expected UTF-8 text up to 8 MiB."));
    }
    Ok(())
}

fn visible_name(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    !name.starts_with('.') && !(cfg!(windows) && (name.contains(':') || name.ends_with([' ', '.'])))
}

fn has_file_name(path: &Path) -> bool {
    // Path::file_name() alone strips a trailing separator or "/.".
    path.file_name().is_some()
        && !matches!(
            path.to_string_lossy()
                .rsplit(std::path::is_separator)
                .next(),
            Some("" | ".")
        )
}

/// Only explicit project Save As may create folders. Check each parent before
/// creating the next, so a link cannot redirect the new directory tree.
fn prepare_folder(root: &Path, relative: &Path) -> io::Result<()> {
    if root.canonicalize()? != root {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut dir = root.to_owned();
    for part in relative {
        dir.push(part);
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(io::Error::other("Choose a folder without symbolic links.")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::create_dir(&dir)?,
            Err(e) => return Err(e),
        }
        if dir.canonicalize()? != dir {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

/// A sample tab never acquires a disk path. A copy needs a fresh, explicit
/// absolute destination on each save, even after a real project was open.
fn export_copy(path: &Path, text: &str) -> io::Result<()> {
    if !path.is_absolute() || !has_file_name(path) {
        return Err(io::Error::other("Enter the full path to a new file."));
    }
    if !path.components().all(|part| match part {
        Component::Normal(name) => visible_name(name),
        Component::RootDir => true,
        #[cfg(windows)]
        Component::Prefix(p) => matches!(
            p.kind(),
            std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
        ),
        _ => false,
    }) {
        return Err(io::Error::other(
            "Choose a local path without hidden folders or '..'.",
        ));
    }
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let canonical = parent.canonicalize().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            io::Error::other("Choose an existing folder for the copy.")
        } else {
            e
        }
    })?;
    #[cfg(windows)]
    let same = dunce::simplified(&canonical) == dunce::simplified(parent);
    #[cfg(not(windows))]
    let same = canonical == parent;
    if !same {
        return Err(io::Error::other("Choose a folder without symbolic links."));
    }
    write_file(&canonical, Path::new(path.file_name().unwrap()), None, text)
}

pub(super) fn write_file(
    root: &Path,
    relative: &Path,
    base: Option<&str>,
    text: &str,
) -> io::Result<()> {
    if !has_file_name(relative)
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(n) if visible_name(n)))
    {
        return Err(io::Error::other(
            "Use a relative path inside this project, without hidden folders.",
        ));
    }
    validate_text(text)?;
    let dest = root.join(relative);
    let dir = dest.parent().ok_or(io::ErrorKind::InvalidInput)?;
    if base.is_none() && !dir.exists() {
        prepare_folder(root, relative.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    }
    if dir.canonicalize()? != dir {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    if let Some(base) = base {
        let meta = fs::symlink_metadata(&dest)?;
        if !meta.is_file() || meta.permissions().readonly() {
            return Err(io::Error::other(
                "The file is read-only or no longer a regular file.",
            ));
        }
        // Atomic replacement checks directory permissions, not the user's
        // write access to the original. Check both without truncating it.
        fs::OpenOptions::new().write(true).open(&dest)?;
        file.as_file().set_permissions(meta.permissions())?;
        if editor::preview(root, relative)? != base {
            return Err(io::Error::other(
                "File changed on disk. Save As a new path to keep both versions.",
            ));
        }
        file.persist(&dest)?;
    } else {
        file.persist_noclobber(&dest).map_err(|e| {
            if e.error.kind() == io::ErrorKind::AlreadyExists {
                io::Error::other("That path already exists. Choose a new file name.")
            } else {
                e.error
            }
        })?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Search {
    pub results: Vec<SearchHit>,
    pub completed: bool,
    pub busy: bool,
    cancel: Arc<std::sync::atomic::AtomicBool>,
}
pub(super) const SEARCH_LIMIT: usize = 150;

#[derive(Debug)]
pub(super) struct SearchHit {
    pub path: PathBuf,
    pub position: lsp_types::Position,
    pub excerpt: String,
    pub highlight: std::ops::Range<usize>,
}

impl SearchHit {
    pub fn reference(found: &forge_lsp::Reference) -> Self {
        let text = found.line.trim_start();
        let cut = found.line.len() - text.len();
        let range = found.range;
        let byte = |column: u32| {
            let mut chars = found.line.char_indices();
            let at = chars
                .nth(column as usize)
                .map_or(found.line.len(), |(i, _)| i);
            at.saturating_sub(cut)
        };
        let end = if range.end.line == range.start.line {
            byte(range.end.character)
        } else {
            text.len()
        };
        let start = byte(range.start.character);
        // A minified file can have everything on one line.
        let from = text.floor_char_boundary(start.saturating_sub(60));
        let from = if start > 90 { from } else { 0 };
        let to = text.ceil_char_boundary((end + 200).min(text.len()));
        Self {
            path: found.path.clone(),
            position: range.start,
            excerpt: text[from..to].to_owned(),
            highlight: start - from..end.max(start) - from,
        }
    }
}

/// Search lowercased text, then return *original* byte boundaries. Unicode
/// lowercasing can change both the byte length and the character count.
fn match_range(line: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let at = line.to_lowercase().find(query)?;
    let end = at + query.len();
    if line.is_ascii() {
        return Some(at..end);
    }
    let mut lower_byte = 0;
    let mut start = 0;
    for (i, c) in line.char_indices() {
        if lower_byte <= at {
            start = i;
        }
        lower_byte += c.to_lowercase().map(char::len_utf8).sum::<usize>();
        if lower_byte >= end {
            return Some(start..i + c.len_utf8());
        }
    }
    None
}

fn search_hit(path: &Path, row: usize, line: &str, query: &str) -> Option<SearchHit> {
    let found = match_range(line, query)?;
    let prefix = &line[..found.start];
    let column = prefix.chars().count();
    let start = prefix.char_indices().rev().nth(23).map_or(0, |(i, _)| i);
    let before = prefix[start..].trim_start();
    let mut excerpt = String::new();
    if start > 0 && !prefix[..start].trim().is_empty() {
        excerpt.push('…');
    }
    excerpt.push_str(before);
    let offset = excerpt.len();
    excerpt.extend(line[found.start..].chars().take(120));
    let highlight = offset..(offset + found.len()).min(excerpt.len());
    Some(SearchHit {
        path: path.to_owned(),
        position: lsp_types::Position::new(row as u32, column as u32),
        excerpt,
        highlight,
    })
}
impl Drop for Search {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
pub(super) fn walk(root: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root)
        .max_filesize(Some(MAX_BYTES))
        .filter_entry(|e| {
            !matches!(
                e.file_name().to_str(),
                Some("target" | "node_modules" | ".git")
            )
        })
        .build()
}
pub(super) fn search(
    files: impl Iterator<Item = (PathBuf, String)>,
    query: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Vec<SearchHit> {
    let mut hits = vec![];
    let query = query.to_lowercase();
    for (path, text) in files {
        for (i, line) in text.lines().enumerate() {
            if i.is_multiple_of(256) && cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return hits;
            }
            if let Some(hit) = search_hit(&path, i, line, &query) {
                hits.push(hit);
                if hits.len() == SEARCH_LIMIT {
                    return hits;
                }
            }
        }
    }
    hits
}

fn search_disk(root: &Path, query: &str, cancel: &std::sync::atomic::AtomicBool) -> Vec<SearchHit> {
    let files = walk(root)
        .take_while(|_| !cancel.load(std::sync::atomic::Ordering::Relaxed))
        .flatten()
        .filter(|entry| entry.file_type().is_some_and(|k| k.is_file()))
        .filter_map(|entry| {
            let path = entry.path().strip_prefix(root).ok()?;
            Some((path.to_owned(), editor::preview(root, path).ok()?))
        });
    search(files, query, cancel)
}

impl ForgeShell {
    pub(super) fn search_project(&mut self, cx: &mut Context<Self>) {
        let root = self.workspace.root.clone();
        // Compass has no disk backing. Include collapsed files and current
        // edits without consulting a previously opened project's directory.
        let sample = self.workspace.compass.then(|| {
            editor::sample_files()
                .map(|(path, original)| {
                    let snapshot = self
                        .workspace
                        .tabs
                        .iter()
                        .find(|tab| !tab.scratch && tab.path == path)
                        .and_then(|tab| tab.state.as_ref())
                        .map_or_else(
                            || Rope::from(original),
                            |state| state.read(cx).text().clone(),
                        );
                    (path.to_owned(), snapshot)
                })
                .collect::<Vec<_>>()
        });
        let q = self.ui.draft.trim().to_string();
        let state = &mut self.ui.search;
        *state = Search::default();
        let token = state.cancel.clone();
        let cancel = token.clone();
        state.busy = true;
        cx.spawn(async move |this, cx| {
            let hits = cx
                .background_executor()
                .spawn(async move {
                    if let Some(root) = root {
                        search_disk(&root, &q, &cancel)
                    } else {
                        let files = sample
                            .into_iter()
                            .flatten()
                            .map(|(path, text)| (path, text.to_string()));
                        search(files, &q, &cancel)
                    }
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if Arc::ptr_eq(&s.ui.search.cancel, &token) {
                    s.ui.search.results = hits;
                    s.ui.search.busy = false;
                    s.ui.search.completed = true;
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn file_error(&mut self, message: impl ToString) {
        self.core.lock().push_notification(
            NotificationLevel::Error,
            "Editor",
            Some(message.to_string()),
        );
        self.open(Some(Sheet::Notifications));
    }
    pub(super) fn block_switch(&mut self) -> bool {
        if self.project.writing_git() {
            self.file_error(
                "Wait for the current project change to finish before switching projects.",
            );
            return true;
        }
        if self.workspace.tabs.iter().any(|t| t.dirty) {
            self.file_error("Save or close modified tabs before switching projects.");
            return true;
        }
        false
    }
    pub fn allow_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.project.writing_git() {
            self.file_error("Wait for the current project change to finish before quitting.");
            cx.notify();
            return false;
        }
        if self.workspace.tabs.iter().any(|t| t.dirty) {
            self.open(Some(Sheet::Unsaved(None)));
            cx.notify();
            return false;
        }
        true
    }
    pub(super) fn close_tab(&mut self, i: usize) {
        if self.workspace.tabs.get(i).is_some_and(|t| t.dirty) {
            self.open(Some(Sheet::Unsaved(Some(i))))
        } else {
            self.workspace.close(i)
        }
    }
    pub(super) fn reload_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.as_ref() else {
            return;
        };
        let index = self.workspace.current_index();
        let Some(tab) = self.workspace.tabs.get_mut(index) else {
            return;
        };
        if tab.scratch {
            self.file_error("Save this scratch tab before reloading.");
            return;
        }
        if tab.dirty {
            self.file_error(
                "This tab has unsaved changes. Save As to keep a copy before reloading.",
            );
            return;
        }
        if symbols::file_kind(&tab.path) == "image" {
            if let editor::Surface::Image(image) = &mut tab.surface {
                image.release(window);
            }
            tab.surface = editor::Surface::Image(Default::default());
            self.workspace.refresh();
            self.workspace.reveal_current();
            cx.notify();
            return;
        }
        let disk = match editor::preview(root, &tab.path) {
            Ok(text) => text,
            Err(e) => {
                self.file_error(e);
                return;
            }
        };
        if disk != tab.body || !matches!(tab.surface, editor::Surface::Text) {
            tab.gutter.invalidate();
            tab.endings = editor::Endings::detect(&disk);
            if self.workspace.guide.is_some() && tab.path == Path::new("sierra.json") {
                self.workspace.guide = Some(disk.clone());
            }
            tab.body = disk;
            tab.surface = editor::Surface::Text;
            if let Some(state) = &tab.state {
                let text = tab.endings.load(&tab.body);
                let was_large = state.read(cx).text().len() > 1024 * 1024;
                if was_large != (tab.body.len() > 1024 * 1024) {
                    tab.state = None;
                    tab.saved = None;
                } else {
                    tab.saved = Some(state.update(cx, |v, cx| {
                        let pos = v.cursor_position();
                        v.replace_all(text, window, cx);
                        v.set_cursor_position(pos, window, cx);
                        v.text().clone()
                    }));
                }
            }
        }
        self.workspace.refresh();
        cx.notify();
    }
    pub(super) fn save_and_close(&mut self, new: Option<PathBuf>, cx: &mut Context<Self>) {
        let index = self.workspace.current_index();
        self.save_file(new, cx);
        if self.ui.sheet == Some(Sheet::SaveAs) {
            // Keep the suggested scratch path while asking for a destination.
            self.ui.sheet = Some(Sheet::SaveAsAndClose);
        } else if self.ui.sheet.is_none()
            && self.workspace.tabs.get(index).is_some_and(|t| !t.dirty)
        {
            self.workspace.close(index);
        }
    }

    pub(super) fn prompt_save_as(&mut self) {
        self.open(Some(Sheet::SaveAs));
        if self.workspace.root.is_some()
            && let Some(tab) = self.workspace.current().filter(|t| t.scratch)
        {
            self.ui.draft = tab.path.to_string_lossy().into_owned();
        }
    }

    /// Write a file of the project that is open, but not necessarily visible.
    pub(super) fn save_tab(&mut self, index: usize, cx: &App) -> io::Result<()> {
        let tab = &mut self.workspace.tabs[index];
        if let (Some(root), Some(state)) = (&self.workspace.root, &tab.state) {
            let snapshot = state.read(cx).text().clone();
            let text = tab.endings.encode(snapshot.to_string());
            write_file(root, &tab.path, Some(&tab.body), &text)?;
            tab.saved_as(snapshot, text);
            self.workspace.written.push(tab.path.clone());
            self.workspace.symbols.invalidate();
        }
        Ok(())
    }

    pub(super) fn save_file(&mut self, new: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.project.writing_git() {
            let message = "Wait for the current project change to finish before saving this file.";
            if new.is_some() {
                self.ui.project_path_error = Some(message.into());
            } else {
                self.file_error(message);
            }
            return;
        }
        let i = self.workspace.current_index();
        let Some(tab) = self.workspace.current() else {
            return;
        };
        let root = self.workspace.root.as_deref();
        if !matches!(tab.surface, editor::Surface::Text) {
            self.file_error("This file cannot be edited.");
            return;
        }
        if (root.is_none() || tab.scratch) && new.is_none() {
            self.prompt_save_as();
            return;
        }
        if !tab.dirty && new.is_none() {
            return;
        }
        let snapshot = tab.state.as_ref().map_or_else(
            || Rope::from(tab.endings.load(&tab.body).as_str()),
            |state| state.read(cx).text().clone(),
        );
        let text = tab.endings.encode(snapshot.to_string());
        let base = new.is_none().then_some(tab.body.as_str());
        let path = new.unwrap_or_else(|| tab.path.clone());
        if symbols::file_kind(&path) == "image" {
            self.ui.project_path_error =
                Some("Choose a text file extension for this document.".into());
            return;
        }
        let result = if let Some(root) = root {
            if base.is_none()
                && self
                    .workspace
                    .tabs
                    .iter()
                    .any(|t| !t.scratch && t.path == path)
            {
                Err(io::Error::other(
                    "That path is already open. Choose a new file name.",
                ))
            } else {
                write_file(root, &path, base, &text)
            }
        } else {
            export_copy(&path, &text)
        };
        if let Err(error) = result {
            // A failed Save As keeps the input and its close intent. A failed
            // overwrite offers a fresh destination without retrying in place.
            if base.is_some() {
                self.prompt_save_as();
            }
            self.ui.project_path_error = Some(error.to_string());
            return;
        }
        let tab = &mut self.workspace.tabs[i];
        tab.saved_as(snapshot, text);
        self.workspace.symbols.invalidate();
        if root.is_some() {
            tab.scratch = false;
            tab.outside = false;
            self.workspace.written.push(path.clone());
            let old_language = tab.language();
            tab.path = path;
            if old_language != tab.language() {
                tab.update_language(cx);
                self.language.marks_dropped(tab.id);
                self.ui.outline.dirty = true;
            }
            if self.workspace.guide.is_some() && tab.path == Path::new("sierra.json") {
                self.workspace.guide = Some(tab.body.clone());
            }
            self.workspace.refresh();
            self.workspace.reveal_current();
            self.refresh_git(cx);
        } else {
            self.core.lock().push_notification(
                NotificationLevel::Success,
                format!("Saved a copy of {}", tab.name()),
                Some(path.display().to_string()),
            );
        }
        self.open(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_search_finds_collapsed_files_and_stops_when_cancelled() {
        let files =
            || editor::sample_files().map(|(path, text)| (path.to_owned(), text.to_owned()));
        let hits = search(files(), "accounts_for_distance", &Default::default());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, Path::new("src/core/pace.rs"));
        assert!(search(files(), "estimate", &true.into()).is_empty());
    }

    #[test]
    fn sample_exports_require_a_new_absolute_file_in_an_existing_visible_folder() {
        let tmp = tempfile::Builder::new()
            .prefix("forge-copy-")
            .tempdir()
            .unwrap();
        let root = tmp.path().canonicalize().unwrap();
        // Simulate ordinary typed paths. Joining onto a verbatim Windows
        // prefix can normalize the invalid components before validation.
        #[cfg(windows)]
        let root = dunce::simplified(&root);
        let path = root.join("雪 notes.txt");
        let text = "one\r\n🦀 two\nthree\r\n";
        export_copy(&path, text).unwrap();
        assert!(export_copy(&path, "changed").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        for invalid in [
            PathBuf::from("relative.rs"),
            root.join(".env"),
            root.join(".hidden/secret.txt"),
            root.join("missing/notes.txt"),
            root.join("invalid/"),
            root.join("invalid/."),
            root.join("folder/../outside"),
        ] {
            assert!(export_copy(&invalid, "test").is_err(), "{invalid:?}");
        }
        assert_eq!(root.read_dir().unwrap().count(), 1);
    }

    #[test]
    fn save_as_creates_only_valid_project_folders_and_preserves_existing_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        for invalid in [
            "wrong/.env",
            "wrong/../escape",
            "wrong/.hidden/file.rs",
            "wrong/folder/",
            "wrong/folder/.",
        ] {
            assert!(write_file(&root, Path::new(invalid), None, "test").is_err());
        }
        let path = Path::new("nested/雪/file.rs");
        assert!(write_file(&root, path, None, "a\0b").is_err());
        assert!(write_file(&root, path, Some("missing"), "test").is_err());
        assert_eq!(root.read_dir().unwrap().count(), 0);
        let text = "hello\r\n";
        write_file(&root, path, None, text).unwrap();
        assert!(write_file(&root, path, Some("hello\n"), "edit").is_err());
        assert!(write_file(&root, path, None, "edit").is_err());
        let file = root.join(path);
        let original = file.metadata().unwrap().permissions();
        let mut locked = original.clone();
        locked.set_readonly(true);
        fs::set_permissions(&file, locked).unwrap();
        assert!(write_file(&root, path, Some(text), "edited").is_err());
        fs::set_permissions(&file, original).unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), text);
    }

    #[cfg(unix)]
    #[test]
    fn saves_never_follow_linked_folders_or_replace_linked_files() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::Builder::new()
            .prefix("forge-link-")
            .tempdir()
            .unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let external = outside.path().join("original");
        fs::write(&external, "keep").unwrap();
        symlink(&external, root.join("file")).unwrap();
        symlink(outside.path(), root.join("dir")).unwrap();
        for path in ["file", "dir/another", "dir/new/folder/file"] {
            assert!(write_file(&root, Path::new(path), None, "new").is_err());
            assert!(write_file(&root, Path::new(path), Some("keep"), "new").is_err());
            assert!(export_copy(&root.join(path), "new").is_err());
        }
        assert!(root.join("file").is_symlink());
        assert_eq!(outside.path().read_dir().unwrap().count(), 1);
        assert_eq!(fs::read_to_string(external).unwrap(), "keep");
    }

    #[test]
    fn safe_writes_and_search() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let p = Path::new("src/lib.rs");
        fs::create_dir(root.join("src")).unwrap();
        let old = "🦀\n".repeat(45000);
        write_file(&root, p, None, &old).unwrap();
        assert_eq!(editor::preview(&root, p).unwrap(), old);
        assert!(write_file(&root, p, None, "").is_err());
        assert!(write_file(&root, p, Some("stale"), "").is_err());
        write_file(&root, p, Some(&old), "one\nFind me").unwrap();
        let hits = search_disk(&root, "find", &Default::default());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, p);
        assert_eq!(hits[0].position, lsp_types::Position::new(1, 0));
        assert_eq!(hits[0].excerpt, "Find me");
        assert_eq!(hits[0].highlight, 0..4);
        for bad in [".git/config", "../outside", "/etc/example"] {
            assert!(write_file(&root, Path::new(bad), None, "").is_err())
        }
    }
    #[test]
    fn excerpts_include_the_match_and_jump_to_the_original_character_column() {
        let path = Path::new("main.rs");
        let line = format!("{}🦀 İZ  HüTTE", "x".repeat(200));
        let hit = search_hit(path, 3, &line, "hütte").unwrap();
        assert!(hit.excerpt.starts_with('…'));
        assert_eq!(&hit.excerpt[hit.highlight], "HüTTE");
        assert_eq!(hit.position, lsp_types::Position::new(3, 206));
        let hit = search_hit(path, 1, "  İSTANBUL", "i").unwrap();
        assert_eq!(&hit.excerpt[hit.highlight], "İ");
        assert_eq!(hit.position.character, 2);
        let long = "🌲".repeat(300);
        let hit = search_hit(path, 0, &long, &long).unwrap();
        assert_eq!(hit.excerpt[hit.highlight].chars().count(), 120);
    }
    #[test]
    fn binary_invalid_and_oversize_files_are_never_truncated() {
        let tmp = tempfile::tempdir().unwrap();
        let p = Path::new("binary");
        for bytes in [vec![0], vec![255], vec![b'a'; MAX_BYTES as usize + 1]] {
            fs::write(tmp.path().join(p), &bytes).unwrap();
            assert!(editor::preview(tmp.path(), p).is_err());
            assert!(write_file(tmp.path(), p, Some(""), "test").is_err());
            assert_eq!(fs::read(tmp.path().join(p)).unwrap(), bytes);
        }
    }
}
