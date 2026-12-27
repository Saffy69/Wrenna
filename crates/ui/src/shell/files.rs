use super::*;
use std::{
    fs,
    io::{self, Write},
    path::{Component, Path},
};
pub(super) const MAX_BYTES: u64 = 8 * 1024 * 1024;

fn write_file(root: &Path, relative: &Path, base: Option<&str>, text: &str) -> io::Result<()> {
    if relative.as_os_str().is_empty()
        || !relative.components().all(
            |part| matches!(part,Component::Normal(n) if !n.to_string_lossy().starts_with('.')),
        )
    {
        return Err(io::Error::other(
            "Use a relative path inside this project, without hidden folders.",
        ));
    }
    if text.len() as u64 > MAX_BYTES || text.contains('\0') {
        return Err(io::Error::other("Expected UTF-8 text up to 8 MiB."));
    }
    let dest = root.join(relative);
    let dir = dest.parent().ok_or(io::ErrorKind::InvalidInput)?;
    if dir.canonicalize()? != dir {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    if let Some(base) = base {
        let meta = fs::symlink_metadata(&dest)?;
        if !meta.is_file() || meta.permissions().readonly() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.as_file().set_permissions(meta.permissions())?;
        if editor::preview(root, relative)? != base {
            return Err(io::Error::other(
                "File changed on disk. Save As a new path to keep both versions.",
            ));
        }
        file.persist(&dest)?;
    } else {
        file.persist_noclobber(&dest)?;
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
fn search(root: &Path, query: &str, cancel: &std::sync::atomic::AtomicBool) -> Vec<SearchHit> {
    let mut hits = vec![];
    let query = query.to_lowercase();
    for entry in walk(root).flatten() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        if !entry.file_type().is_some_and(|k| k.is_file()) {
            continue;
        }
        let Ok(path) = entry.path().strip_prefix(root) else {
            continue;
        };
        let Ok(text) = editor::preview(root, path) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            if i.is_multiple_of(256) && cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return hits;
            }
            if let Some(hit) = search_hit(path, i, line, &query) {
                hits.push(hit);
                if hits.len() == SEARCH_LIMIT {
                    return hits;
                }
            }
        }
    }
    hits
}
impl ForgeShell {
    pub(super) fn search_project(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.clone() else {
            self.open(Some(Sheet::Projects));
            return;
        };
        let q = self.ui.draft.trim().to_string();
        let state = &mut self.ui.search;
        *state = Search::default();
        let token = state.cancel.clone();
        let cancel = token.clone();
        state.busy = true;
        cx.spawn(async move |this, cx| {
            let hits = cx
                .background_executor()
                .spawn(async move { search(&root, &q, &cancel) })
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
            self.file_error("Wait for the Git operation to finish before switching projects.");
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
            self.file_error("Wait for the Git operation to finish before quitting.");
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

    pub(super) fn save_file(&mut self, new: Option<PathBuf>, cx: &mut Context<Self>) {
        let i = self.workspace.current_index();
        let Some(tab) = self.workspace.current() else {
            return;
        };
        let Some(root) = self.workspace.root.as_ref() else {
            self.file_error("Open a project to save files. Sample files are in memory.");
            return;
        };
        if !matches!(tab.surface, editor::Surface::Text) {
            self.file_error("This file cannot be edited.");
            return;
        }
        if tab.scratch && new.is_none() {
            let path = tab.path.to_string_lossy().to_string();
            self.open(Some(Sheet::SaveAs));
            self.ui.draft = path;
            return;
        }
        let Some(state) = &tab.state else { return };
        if !tab.dirty && new.is_none() {
            return;
        }
        let snapshot = state.read(cx).text().clone();
        let text = tab.endings.encode(snapshot.to_string());
        let base = new.is_none().then_some(tab.body.as_str());
        let path = new.unwrap_or_else(|| tab.path.clone());
        if symbols::file_kind(&path) == "image" {
            self.file_error("Choose a text file extension for this document.");
            return;
        }
        match write_file(root, &path, base, &text) {
            Ok(()) => {
                let tab = &mut self.workspace.tabs[i];
                tab.gutter.invalidate();
                tab.dirty = false;
                tab.scratch = false;
                if path.extension() != tab.path.extension() {
                    tab.state = None;
                }
                tab.path = path;
                tab.saved = Some(snapshot);
                tab.endings = editor::Endings::detect(&text);
                if self.workspace.guide.is_some() && tab.path == Path::new("sierra.json") {
                    self.workspace.guide = Some(text.clone());
                }
                tab.body = text;
                self.workspace.refresh();
                self.workspace.reveal_current();
                self.refresh_git(cx);
                self.open(None)
            }
            Err(e) => self.file_error(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let hits = search(&root, "find", &Default::default());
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
