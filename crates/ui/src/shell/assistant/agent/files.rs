//! Snapshot the exact files shown in a review. Validate the entire batch
//! before writing anything and use the editor's conflict-aware atomic saves.
use super::*;
use crate::shell::files as disk;
use forge_assistant::agent::Change;
use gpui_component::input::{Rope, RopeExt};
use std::{cell::Cell, path::Path};

const MAX_SCAN_ENTRIES: usize = 20_000;
const MAX_SCAN_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone)]
pub(in crate::shell) struct Patch {
    pub path: PathBuf,
    pub review: String,
    original: Option<String>,
    replacement: String,
}

impl Patch {
    /// For a file that has its own review.
    pub(in crate::shell) fn new(path: PathBuf, original: String, replacement: String) -> Self {
        Self {
            path,
            review: String::new(),
            original: Some(original),
            replacement,
        }
    }
}

pub(in crate::shell) fn read_original(root: &Path, path: &Path) -> Result<Option<String>, String> {
    // A missing destination still needs every existing parent checked.
    // Otherwise a broken link late in a batch can fail after another file
    // has already been changed. Never create a directory while reviewing.
    if root.canonicalize().map_err(|e| e.to_string())? != root {
        return Err("The project folder changed. Reopen it before editing.".into());
    }
    let mut dir = root.to_owned();
    for part in path.parent().ok_or("Missing parent folder.")? {
        dir.push(part);
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() && dir.canonicalize().is_ok_and(|p| p == dir) => {}
            Ok(_) => return Err(format!("{} needs a folder without links.", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
    }
    match root.join(path).symlink_metadata() {
        Ok(meta) if meta.is_file() && !meta.permissions().readonly() => editor::preview(root, path)
            .map(Some)
            .map_err(|e| e.to_string()),
        Ok(_) => Err(format!(
            "{} must be a writable regular file.",
            path.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn review_lines(review: &mut String, prefix: &str, text: &str) {
    // Keep an empty final row visible when a replacement ends in a newline.
    for line in text.split('\n') {
        review.push_str(prefix);
        review.push_str(line);
        review.push('\n');
    }
}

fn replace(source: &str, changes: &[&Change], review: &mut String) -> Result<String, String> {
    let endings = editor::Endings::detect(source);
    let mut ranges = Vec::new();
    for change in changes {
        let before = endings.encode(change.before.clone());
        let after = endings.encode(change.after.clone());
        let start = source.find(&before);
        let Some(start) = start.filter(|&pos| {
            !before.is_empty() && before != after && source.rfind(&before) == Some(pos)
        }) else {
            return Err(format!(
                "{} needs exactly one nonempty before match.",
                change.path
            ));
        };
        ranges.push((start..start + before.len(), after));
    }
    ranges.sort_by_key(|(range, _)| range.start);
    let mut replacement = String::new();
    let mut cursor = 0;
    for (range, after) in ranges {
        if range.start < cursor {
            return Err(format!(
                "{} contains overlapping replacements.",
                changes[0].path
            ));
        }
        let prefix = &source[..range.start];
        let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        let col = prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        review.push_str(&format!("@@ Line {line}, column {col} @@\n"));
        review_lines(review, "- ", &source[range.clone()]);
        if !after.is_empty() {
            review_lines(review, "+ ", &after);
        }
        replacement.push_str(&source[cursor..range.start]);
        replacement.push_str(&after);
        cursor = range.end;
    }
    replacement.push_str(&source[cursor..]);
    if replacement == source {
        return Err(format!("{} has no effective changes.", changes[0].path));
    }
    Ok(replacement)
}

pub(super) fn prepare(
    root: &Path,
    changes: &[Change],
    cancel: &AtomicBool,
) -> Result<Vec<Patch>, String> {
    Action::Edit {
        changes: changes.to_owned(),
    }
    .validate()
    .map_err(|e| e.to_string())?;
    let mut budget = 2 * 1024 * 1024usize;
    let mut patches = Vec::new();
    for (i, change) in changes.iter().enumerate() {
        check_cancelled(cancel)?;
        if changes[..i].iter().any(|other| other.path == change.path) {
            continue;
        }
        let path = PathBuf::from(&change.path);
        let original = read_original(root, &path)?;
        let mut review = String::new();
        let replacement = match &original {
            Some(source) => {
                budget = budget
                    .checked_sub(source.len())
                    .ok_or("Edit at most 2 MiB per batch.")?;
                review.push_str(&format!("Edit  {}\n", change.path));
                let group = changes[i..]
                    .iter()
                    .filter(|c| c.path == change.path)
                    .collect::<Vec<_>>();
                replace(source, &group, &mut review)?
            }
            None if change.before.is_empty() => {
                review.push_str(&format!("Create  {}\n", change.path));
                review_lines(&mut review, "+ ", &change.after);
                change.after.clone()
            }
            None => return Err(format!("{} was not found.", change.path)),
        };
        patches.push(Patch {
            path,
            review,
            original,
            replacement,
        });
    }
    Ok(patches)
}

fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled.".into())
    } else {
        Ok(())
    }
}

pub(in crate::shell) fn apply(
    root: &Path,
    patches: &[Patch],
    cancel: &AtomicBool,
) -> Result<String, String> {
    for patch in patches {
        check_cancelled(cancel)?;
        if read_original(root, &patch.path)? != patch.original {
            return Err(format!(
                "{} changed after review. No changes written.",
                patch.path.display()
            ));
        }
    }
    let mut written = vec![];
    for patch in patches {
        if cancel.load(Ordering::Relaxed) {
            return Err(if written.is_empty() {
                "Cancelled. No changes written.".into()
            } else {
                format!("Cancelled. Already saved: {}", written.join(", "))
            });
        }
        if let Err(e) = disk::write_file(
            root,
            &patch.path,
            patch.original.as_deref(),
            &patch.replacement,
        ) {
            return Err(format!(
                "Stopped at {}. {}. Already saved: {:?}",
                patch.path.display(),
                e,
                written
            ));
        }
        written.push(patch.path.display().to_string());
    }
    Ok(format!("Saved {}", written.join(", ")))
}

pub(super) fn visible(path: &str) -> bool {
    Action::Read {
        path: path.into(),
        start: String::new(),
    }
    .validate()
    .is_ok()
}

/// Use a cheap rope snapshot from the open tab when available. Disk reads,
/// string conversion and tree-sitter work all run off the UI thread.
pub(super) fn inspect(
    root: &Path,
    path: &str,
    live: Option<Rope>,
    start: Option<&str>,
    cancel: &AtomicBool,
) -> Result<String, String> {
    check_cancelled(cancel)?;
    if !visible(path) {
        return Err("This file cannot be shared.".into());
    }
    let path = Path::new(path);
    let source = if live.is_some() {
        "Open buffer"
    } else {
        "Saved file"
    };
    let text = match live {
        Some(text) => text,
        None => {
            let saved = editor::preview(root, path).map_err(|e| e.to_string())?;
            Rope::from(saved.as_str())
        }
    };
    check_cancelled(cancel)?;
    if let Some(start) = start {
        return Ok(format!("{source}\n{}", excerpt(&text.to_string(), start)));
    }
    let language = editor::language_for_path(path);
    let (items, errors) = navigation::symbols(language, &text, cancel)?;
    let header = format!("{source} • {language} • {} syntax issue(s)", errors.len());
    let lines = items.iter().filter_map(|item| {
        let navigation::Destination::Code(position) = item.target else {
            return None;
        };
        let end = text.offset_to_position(item.source_range.end).line + 1;
        Some(format!(
            "{}–{end}  {}  {}",
            position.line + 1,
            item.category,
            item.label
        ))
    });
    Ok(append_lines(
        std::iter::once(header).chain(lines),
        "[Outline truncated. Read a smaller section.]",
    ))
}

fn excerpt(text: &str, start: &str) -> String {
    let start = start.parse::<usize>().unwrap_or(1).max(1);
    let mut output = String::new();
    let mut lines = text.lines().enumerate().skip(start - 1);
    const LIMIT: usize = MAX_RESULT - 96;
    for (i, line) in lines.by_ref().take(500) {
        let prefix = format!("{}  ", i + 1);
        if output.len() + prefix.len() + line.len() + 1 > LIMIT {
            if output.is_empty() {
                output.push_str(&prefix);
                output.push_str(&line[..line.floor_char_boundary(LIMIT - prefix.len())]);
                output.push_str("\n[Line truncated to fit the result limit.]");
            } else {
                output.push_str(&format!("[More text. Read again at line {}.]", i + 1));
            }
            return output;
        }
        output.push_str(&prefix);
        output.push_str(line);
        output.push('\n');
    }
    if let Some((i, _)) = lines.next() {
        output.push_str(&format!("[More text. Read again at line {}.]", i + 1));
    }
    if output.is_empty() {
        "No text at the requested line.".into()
    } else {
        output
    }
}

fn entries<'a>(
    root: &Path,
    cancel: &'a AtomicBool,
    limited: &'a Cell<bool>,
) -> impl Iterator<Item = ignore::DirEntry> + use<'a> {
    disk::walk(root)
        .enumerate()
        .take_while(move |(index, _)| {
            if cancel.load(Ordering::Relaxed) || limited.get() {
                return false;
            }
            if *index == MAX_SCAN_ENTRIES {
                limited.set(true);
                return false;
            }
            true
        })
        .filter_map(|(_, item)| item.ok())
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
}

fn push_hint(output: &mut String, hint: &str) {
    if !output.is_empty() {
        output.push('\n');
    }
    output.push_str(hint);
}

fn append_lines(lines: impl Iterator<Item = String>, truncated: &str) -> String {
    let mut output = String::new();
    for line in lines {
        if output.len() + line.len() + 1 > MAX_RESULT - 192 {
            push_hint(&mut output, truncated);
            break;
        }
        push_hint(&mut output, &line);
    }
    output
}

pub(super) fn explore(root: &Path, action: &Action, cancel: &AtomicBool) -> Result<String, String> {
    check_cancelled(cancel)?;
    let limited = Cell::new(false);
    match action {
        Action::List { filter } => {
            let filter = filter.to_lowercase();
            let paths = entries(root, cancel, &limited)
                .filter_map(|e| {
                    Some(
                        e.path()
                            .strip_prefix(root)
                            .ok()?
                            .to_str()?
                            .replace(std::path::MAIN_SEPARATOR, "/"),
                    )
                })
                .filter(|name| visible(name) && name.to_lowercase().contains(&filter))
                .take(301)
                .collect::<Vec<_>>();
            check_cancelled(cancel)?;
            let more = paths.len() > 300 || limited.get();
            let mut output = append_lines(
                paths.into_iter().take(300),
                "[Result limit reached. Narrow the file filter.]",
            );
            if more {
                push_hint(&mut output, "[List limit reached. More paths may match.]");
            }
            Ok(output)
        }
        Action::Search { query, filter } => {
            let filter = filter.to_lowercase();
            let mut remaining = MAX_SCAN_BYTES;
            let mut skipped = false;
            let files = entries(root, cancel, &limited).filter_map(|e| {
                let path = e.path().strip_prefix(root).ok()?;
                let label = path.to_str()?.replace(std::path::MAIN_SEPARATOR, "/");
                if !visible(&label)
                    || (!filter.is_empty() && !label.to_lowercase().contains(&filter))
                    || symbols::file_kind(path) == "image"
                {
                    return None;
                }
                // A large file that cannot fit does not rule out smaller
                // source files later in the walk. Keep the I/O budget, even
                // for a file that turns out to be binary or invalid UTF-8.
                let Some(next) = remaining.checked_sub(e.metadata().ok()?.len()) else {
                    skipped = true;
                    return None;
                };
                remaining = next;
                Some((path.to_owned(), editor::preview(root, path).ok()?))
            });
            let hits = disk::search(files, query, cancel);
            check_cancelled(cancel)?;
            let more = hits.len() == disk::SEARCH_LIMIT || limited.get() || skipped;
            let mut output = append_lines(
                hits.into_iter().map(|hit| {
                    format!(
                        "{}:{}  {}",
                        hit.path.display(),
                        hit.position.line + 1,
                        hit.excerpt
                    )
                }),
                "[Result limit reached. Use a more specific search.]",
            );
            if more {
                push_hint(
                    &mut output,
                    "[Search limit reached. Narrow the path filter or query.]",
                );
            }
            Ok(output)
        }
        _ => Err("Expected a file tool".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn change(path: &str, before: &str, after: &str) -> Change {
        Change {
            path: path.into(),
            before: before.into(),
            after: after.into(),
        }
    }
    #[test]
    fn batches_preflight_all_paths_preserve_crlf_and_refuse_stale_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cancel = AtomicBool::new(false);
        std::fs::write(root.join("old.rs"), "a\r\nb\r\n").unwrap();
        let batch = prepare(
            &root,
            &[
                change("new/file.rs", "", "abc"),
                change("old.rs", "a\nb", "a\nc"),
            ],
            &cancel,
        )
        .unwrap();
        std::fs::write(root.join("old.rs"), "updated").unwrap();
        assert!(apply(&root, &batch, &cancel).is_err());
        assert!(!root.join("new/file.rs").exists());
        std::fs::write(root.join("old.rs"), "a\r\nb\r\n").unwrap();
        apply(&root, &batch, &cancel).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("old.rs")).unwrap(),
            "a\r\nc\r\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("new/file.rs")).unwrap(),
            "abc"
        );
        assert!(prepare(&root, &[change("old.rs", "", "overwrite")], &cancel).is_err());
        assert!(prepare(&root, &[change("old.rs", "\r\n", "x")], &cancel).is_err());
    }
    #[test]
    fn edit_ranges_use_one_original_per_file_and_review_in_source_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cancel = AtomicBool::new(false);
        let original = "🌲 first\r\nsecond\r\nlast\r\n";
        std::fs::write(root.join("a.txt"), original).unwrap();
        let batch = prepare(
            &root,
            &[
                change("a.txt", "last", "first"),
                change("b.txt", "", "Created"),
                change("a.txt", "first", "last"),
                change("a.txt", "second", "changed\nagain"),
            ],
            &cancel,
        )
        .unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].original.as_deref(), Some(original));
        assert_eq!(
            batch[0].replacement,
            "🌲 last\r\nchanged\r\nagain\r\nfirst\r\n"
        );
        assert!(
            batch[0]
                .review
                .contains("@@ Line 1, column 3 @@\n- first\n+ last")
        );
        assert!(
            batch[0]
                .review
                .contains("@@ Line 3, column 1 @@\n- last\n+ first")
        );
        assert_eq!(batch[1].review, "Create  b.txt\n+ Created\n");
        apply(&root, &batch, &cancel).unwrap();
        for patch in batch {
            assert_eq!(
                std::fs::read_to_string(root.join(patch.path)).unwrap(),
                patch.replacement
            );
        }
    }

    #[test]
    fn overlapping_ambiguous_or_interdependent_edits_fail_before_writes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cancel = AtomicBool::new(false);
        let original = "12345";
        std::fs::write(root.join("a.txt"), original).unwrap();
        for changes in [
            [change("a.txt", "123", "x"), change("a.txt", "345", "y")],
            [change("a.txt", "12", "x"), change("a.txt", "x", "y")],
            [change("a.txt", "1", "x"), change("A.TXT", "2", "y")],
            [change("b", "", "x"), change("b/file.txt", "", "y")],
            [change("b", "", "x"), change("b", "", "y")],
        ] {
            assert!(prepare(&root, &changes, &cancel).is_err());
        }
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            original
        );
        assert!(!root.join("b").exists());
    }

    #[cfg(unix)]
    #[test]
    fn changed_parent_of_new_file_invalidates_entire_review() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cancel = AtomicBool::new(false);
        let changes = [
            change("first.txt", "", "project"),
            change("new/second.txt", "", "content"),
        ];
        let batch = prepare(&root, &changes, &cancel).unwrap();
        std::fs::create_dir(root.join("other")).unwrap();
        std::os::unix::fs::symlink(root.join("other"), root.join("new")).unwrap();
        assert!(apply(&root, &batch, &cancel).is_err());
        assert!(prepare(&root, &changes, &cancel).is_err());
        assert!(!root.join("first.txt").exists());
        assert!(!root.join("other/second.txt").exists());
    }

    #[test]
    fn outline_and_read_share_live_snapshots_and_exclude_sensitive_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cancel = AtomicBool::new(false);
        std::fs::write(root.join("lib.rs"), "fn saved() {}").unwrap();
        let live = Rope::from("fn active() {\n let x = ;\n}");
        let read = inspect(&root, "lib.rs", Some(live.clone()), Some("2"), &cancel).unwrap();
        assert!(read.starts_with("Open buffer\n2   let x = ;"));
        let outline = inspect(&root, "lib.rs", Some(live.clone()), None, &cancel).unwrap();
        assert!(outline.contains("1–3  Function  active"));
        assert!(outline.contains("Syntax"));
        assert!(!outline.contains("saved"));
        let saved = inspect(&root, "lib.rs", None, None, &cancel).unwrap();
        assert!(saved.contains("1–1  Function  saved"));
        assert!(inspect(&root, ".env", Some(live), None, &cancel).is_err());
    }
    #[test]
    fn cancelled_batches_and_scans_leave_the_project_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let cancel = AtomicBool::new(false);
        let changes = [change("new/file.rs", "", "abc")];
        let batch = prepare(&root, &changes, &cancel).unwrap();
        cancel.store(true, Ordering::Relaxed);
        assert!(prepare(&root, &changes, &cancel).is_err());
        assert!(apply(&root, &batch, &cancel).is_err());
        assert!(
            explore(
                &root,
                &Action::List {
                    filter: String::new()
                },
                &cancel
            )
            .is_err()
        );
        assert!(!root.join("new").exists());
    }
    #[test]
    fn excerpts_keep_line_numbers_and_utf8_when_bounded() {
        let long = "🌲".repeat(MAX_RESULT);
        let input = format!("first\n{long}\nlast");
        let first = excerpt(&input, "1");
        assert_eq!(first, "1  first\n[More text. Read again at line 2.]");
        let second = excerpt(&input, "2");
        assert!(second.starts_with("2  🌲"));
        assert!(second.contains("Line truncated"));
        assert!(second.len() <= MAX_RESULT);
        assert_eq!(excerpt(&input, "3"), "3  last\n");
        assert_eq!(excerpt(&input, "4"), "No text at the requested line.");
        let lines = "short\n".repeat(501);
        assert!(excerpt(&lines, "").ends_with("[More text. Read again at line 501.]"));
    }
    #[test]
    fn exploration_skips_secret_files_and_ignored_directories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("target")).unwrap();
        for file in ["src.rs", "password.key", ".env", "target/build.rs"] {
            std::fs::write(root.join(file), "unique").unwrap();
        }
        let output = explore(
            &root,
            &Action::Search {
                query: "unique".into(),
                filter: String::new(),
            },
            &Default::default(),
        )
        .unwrap();
        assert_eq!(output, "src.rs:1  unique");
    }

    #[test]
    fn scoped_search_filters_paths_before_reading_and_keeps_ignored_files_private() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        for file in [
            "src/right.rs",
            "src/ignore.png",
            "src/private.key",
            "other.rs",
        ] {
            std::fs::write(root.join(file), "Useful").unwrap();
        }
        let output = explore(
            &root,
            &Action::Search {
                query: "useful".into(),
                filter: "SRC/".into(),
            },
            &Default::default(),
        )
        .unwrap();
        assert_eq!(output.replace('\\', "/"), "src/right.rs:1  Useful");
    }
}
