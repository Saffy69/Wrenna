//! Snapshot the exact files shown in a review. Validate the entire batch
//! before writing anything and use the editor's conflict-aware atomic saves.
use super::*;
use crate::shell::files as disk;
use forge_assistant::agent::Change;
use std::path::Path;

pub(super) struct Patch {
    pub path: PathBuf,
    original: Option<String>,
    replacement: String,
}

fn read_original(root: &Path, path: &Path) -> Result<Option<String>, String> {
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

pub(super) fn prepare(root: &Path, changes: &[Change]) -> Result<Vec<Patch>, String> {
    Action::Edit {
        changes: changes.to_owned(),
    }
    .validate()
    .map_err(|e| e.to_string())?;
    let mut budget = 2 * 1024 * 1024usize;
    let mut patches = Vec::new();
    for change in changes {
        let path = PathBuf::from(&change.path);
        let original = read_original(root, &path)?;
        let replacement = match &original {
            Some(source) => {
                budget = budget
                    .checked_sub(source.len())
                    .ok_or("Edit at most 2 MiB per batch.")?;
                let crlf = editor::Endings::detect(source);
                let before = crlf.encode(change.before.clone());
                let after = crlf.encode(change.after.clone());
                if before.is_empty()
                    || before == after
                    || !source.contains(&before)
                    || source.find(&before) != source.rfind(&before)
                {
                    return Err(format!(
                        "{} needs exactly one nonempty before match.",
                        change.path
                    ));
                }
                source.replacen(&before, &after, 1)
            }
            None if change.before.is_empty() => change.after.clone(),
            None => return Err(format!("{} was not found.", change.path)),
        };
        patches.push(Patch {
            path,
            original,
            replacement,
        });
    }
    Ok(patches)
}

pub(super) fn apply(root: &Path, patches: &[Patch]) -> Result<String, String> {
    for patch in patches {
        if read_original(root, &patch.path)? != patch.original {
            return Err(format!(
                "{} changed after review. No changes written.",
                patch.path.display()
            ));
        }
    }
    let mut written = vec![];
    for patch in patches {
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

pub(super) fn excerpt(text: &str, start: &str) -> String {
    let start = start.parse::<usize>().unwrap_or(1).max(1);
    let mut output = String::new();
    for (i, line) in text.lines().enumerate().skip(start - 1).take(500) {
        output.push_str(&format!("{}  {}\n", i + 1, line));
        if output.len() >= MAX_RESULT {
            break;
        }
    }
    if output.is_empty() {
        "No text at the requested line.".into()
    } else {
        output
    }
}

pub(super) fn explore(
    root: &Path,
    action: &Action,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<String, String> {
    match action {
        Action::List { filter } => {
            let filter = filter.to_lowercase();
            let paths = disk::walk(root)
                .flatten()
                .take_while(|_| !cancel.load(std::sync::atomic::Ordering::Relaxed))
                .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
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
                .take(300)
                .collect::<Vec<_>>();
            Ok(paths.join("\n"))
        }
        Action::Search { query } => {
            let files = disk::walk(root)
                .flatten()
                .take_while(|_| !cancel.load(std::sync::atomic::Ordering::Relaxed))
                .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
                .filter_map(|e| {
                    let path = e.path().strip_prefix(root).ok()?;
                    let label = path.to_str()?.replace(std::path::MAIN_SEPARATOR, "/");
                    if !visible(&label) {
                        return None;
                    }
                    Some((path.to_owned(), editor::preview(root, path).ok()?))
                });
            Ok(disk::search(files, query, cancel)
                .into_iter()
                .map(|hit| {
                    format!(
                        "{}:{}  {}",
                        hit.path.display(),
                        hit.position.line + 1,
                        hit.excerpt
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        Action::Read { path, start } => {
            if !visible(path) {
                return Err("This file cannot be shared.".into());
            }
            let text = editor::preview(root, Path::new(path)).map_err(|e| e.to_string())?;
            Ok(excerpt(&text, start))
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
        std::fs::write(root.join("old.rs"), "a\r\nb\r\n").unwrap();
        let batch = prepare(
            &root,
            &[
                change("new/file.rs", "", "abc"),
                change("old.rs", "a\nb", "a\nc"),
            ],
        )
        .unwrap();
        std::fs::write(root.join("old.rs"), "updated").unwrap();
        assert!(apply(&root, &batch).is_err());
        assert!(!root.join("new/file.rs").exists());
        std::fs::write(root.join("old.rs"), "a\r\nb\r\n").unwrap();
        apply(&root, &batch).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("old.rs")).unwrap(),
            "a\r\nc\r\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("new/file.rs")).unwrap(),
            "abc"
        );
        assert!(prepare(&root, &[change("old.rs", "", "overwrite")]).is_err());
        assert!(prepare(&root, &[change("old.rs", "\r\n", "x")]).is_err());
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
            },
            &Default::default(),
        )
        .unwrap();
        assert_eq!(output, "src.rs:1  unique");
    }
}
