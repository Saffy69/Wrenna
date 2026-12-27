//! Local Git operations. Arguments are passed directly to Git, separate from
//! the shell runner. Whole-repository actions require the root checkout.
use super::{changes, git};
use crate::shell::editor;
use std::{
    fs, io,
    io::Write,
    path::{Component, Path},
};

fn error(detail: impl Into<String>) -> io::Error {
    io::Error::other(detail.into())
}

/// Status uses porcelain v1 with -z and --no-renames. Neither display names
/// nor a reconstructed path from the diff are used as pathspecs.
fn validate_path(path: &str) -> io::Result<()> {
    if path.is_empty()
        || path.ends_with('/')
        || path.chars().any(char::is_control)
        || Path::new(path).components().any(|part| {
            !matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(std::ffi::OsStr::new(".git")))
        })
    {
        return Err(error("Manage this special path with Git directly."));
    }
    Ok(())
}

pub fn conflicted(code: &str) -> bool {
    code.contains('U') || matches!(code, "AA" | "DD")
}

pub fn staged(code: &str) -> bool {
    code.as_bytes()
        .first()
        .is_some_and(|c| !matches!(c, b' ' | b'?'))
        && !conflicted(code)
}

pub fn unstaged(code: &str) -> bool {
    code.as_bytes().get(1).is_some_and(|c| *c != b' ') && !conflicted(code)
}

fn root_only(root: &Path) -> io::Result<()> {
    if !git(root, &["rev-parse", "--show-prefix"])?
        .trim_end_matches(['\n', '\r'])
        .is_empty()
    {
        return Err(error(
            "Open the repository root to work with the whole checkout.",
        ));
    }
    Ok(())
}

fn same_status(root: &Path, path: &str, expected: &str) -> io::Result<()> {
    validate_path(path)?;
    if changes(root)?
        .1
        .iter()
        .any(|(code, name)| name == path && code == expected)
    {
        Ok(())
    } else {
        Err(error(
            "The file status changed. Refresh source control and review it again.",
        ))
    }
}

pub fn set_stage(root: &Path, path: &str, code: &str, stage: bool) -> io::Result<String> {
    same_status(root, path, code)?;
    if stage && unstaged(code) {
        // Do not let a file that became a directory turn into a recursive add.
        if root.join(path).is_dir() {
            return Err(error("Stage individual files instead of a directory."));
        }
        git(root, &["add", "--", path])?;
        Ok(format!("Staged {path}"))
    } else if !stage && staged(code) {
        // Mixed, path-limited reset also works before the first commit.
        git(root, &["reset", "-q", "--", path])?;
        Ok(format!("Unstaged {path}"))
    } else {
        Err(error("Use Git directly to resolve this file."))
    }
}

fn branch(root: &Path) -> io::Result<String> {
    let current = git(root, &["branch", "--show-current"])?;
    let name = current.trim_end_matches(['\n', '\r']);
    if name.is_empty() {
        return Err(error("Check out a local branch before committing."));
    }
    Ok(name.into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitPlan {
    pub branch: String,
    pub paths: Vec<String>,
    head: String,
    index: String,
}

impl CommitPlan {
    pub fn read(root: &Path) -> io::Result<Self> {
        root_only(root)?;
        let branch = branch(root)?;
        let (_, rows) = changes(root)?;
        if rows.iter().any(|(s, _)| conflicted(s)) {
            return Err(error("Resolve merge conflicts before committing."));
        }
        let paths = rows
            .into_iter()
            .filter(|(code, _)| staged(code))
            .map(|(_, path)| path)
            .collect::<Vec<_>>();
        if paths.is_empty() {
            return Err(error("Stage at least one change to commit."));
        }
        for path in &paths {
            validate_path(path)?;
        }
        // Include object IDs, modes and the current branch tip in the review.
        // This catches another process re-staging different bytes under a name
        // that still has the same status marker.
        let head = git(
            root,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                &format!("refs/heads/{branch}"),
            ],
        )?;
        let index = git(
            root,
            &[
                "diff",
                "--cached",
                "--raw",
                "-z",
                "--no-abbrev",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=none",
            ],
        )?;
        let listed = git(
            root,
            &[
                "diff",
                "--cached",
                "--name-only",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=none",
            ],
        )?;
        let mut actual: Vec<_> = listed.split_terminator('\0').collect();
        actual.sort_unstable();
        let mut shown: Vec<_> = paths.iter().map(String::as_str).collect();
        shown.sort_unstable();
        if shown != actual {
            return Err(error(
                "The index includes changes outside this list. Review it with Git directly.",
            ));
        }
        Ok(Self {
            branch,
            paths,
            head,
            index,
        })
    }

    pub fn commit(&self, root: &Path, message: &str) -> io::Result<String> {
        let message = message.trim();
        if message.is_empty() || message.contains('\0') || message.len() > 4096 {
            return Err(error("Enter a commit message up to 4,096 bytes."));
        }
        if &Self::read(root)? != self {
            return Err(error(
                "Staged changes or the current branch changed. Review the commit again.",
            ));
        }
        let summary = git(root, &["commit", "-m", message])?;
        Ok(summary
            .lines()
            .next()
            .unwrap_or("Committed staged changes")
            .into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branches {
    pub current: String,
    pub names: Vec<String>,
}

impl Branches {
    pub fn read(root: &Path) -> io::Result<Self> {
        root_only(root)?;
        let current = git(root, &["branch", "--show-current"])?
            .trim_end()
            .to_string();
        let list = git(
            root,
            &[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname:strip=2)",
                "refs/heads/",
            ],
        )?;
        Ok(Self {
            current,
            names: list.lines().map(String::from).collect(),
        })
    }

    pub fn switch(&self, root: &Path, target: &str, create: bool) -> io::Result<String> {
        if target.is_empty()
            || target.starts_with('-')
            || target.contains('@') && target.contains('{')
            || target.chars().any(char::is_control)
            || target.len() > 1024
            || target == "HEAD"
        {
            return Err(error("Choose a valid local branch name."));
        }
        git(root, &["check-ref-format", &format!("refs/heads/{target}")])?;
        let next = Self::read(root)?;
        if next.current != self.current
            || (!create && !self.names.iter().any(|name| name == target))
        {
            return Err(error(
                "The current branch changed. Review the branch list again.",
            ));
        }
        if !git(
            root,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ],
        )?
        .is_empty()
        {
            return Err(error(
                "Commit or move local changes before switching branches.",
            ));
        }
        if create {
            git(
                root,
                &[
                    "switch",
                    "--no-guess",
                    "--no-overwrite-ignore",
                    "-c",
                    target,
                ],
            )?;
        } else {
            git(
                root,
                &["switch", "--no-guess", "--no-overwrite-ignore", target],
            )?;
        }
        Ok(format!("Switched to {target}"))
    }
}

/// Only restore a tracked, regular, locally modified file. Keep a recoverable
/// copy in the profile and check the exact bytes again after confirmation.
#[derive(Clone)]
pub struct Restore {
    pub path: String,
    code: String,
    bytes: Vec<u8>,
    staged: String,
}

impl Restore {
    pub fn read(root: &Path, path: &str, code: &str) -> io::Result<Self> {
        if !matches!(code, " M" | "MM" | "AM") {
            return Err(error("Only tracked, modified files can be restored here."));
        }
        same_status(root, path, code)?;
        let bytes = editor::read_bytes(root, Path::new(path))?;
        let staged = git(root, &["ls-files", "--stage", "-z", "--", path])?;
        if !staged.starts_with("100") || staged.split_terminator('\0').count() != 1 {
            return Err(error("Manage this file with Git directly."));
        }
        Ok(Self {
            path: path.into(),
            code: code.into(),
            bytes,
            staged,
        })
    }

    pub fn restore(&self, root: &Path, data_dir: &Path) -> io::Result<String> {
        let confirm = || {
            let live = Self::read(root, &self.path, &self.code)?;
            if self.bytes != live.bytes || self.staged != live.staged {
                return Err(error(
                    "The file or the index changed. Review the file again.",
                ));
            }
            Ok(())
        };
        confirm()?;
        let backup = data_dir.join("recovery");
        fs::create_dir_all(&backup)?;
        let mut saved = tempfile::Builder::new()
            .prefix("git-")
            .suffix(".bak")
            .tempfile_in(&backup)?;
        saved.write_all(&self.bytes)?;
        saved.as_file().sync_all()?;
        confirm()?;
        let (_, backup) = saved.keep().map_err(|e| e.error)?;
        git(root, &["restore", "--worktree", "--", &self.path])?;
        Ok(format!(
            "Restored {}. Previous contents saved at {}",
            self.path,
            backup.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fixture {
        _home: tempfile::TempDir,
        root: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let path = home.path().join("Working folder");
            fs::create_dir(&path).unwrap();
            let root = path.canonicalize().unwrap();
            git(&root, &["init", "-q", "--initial-branch=trunk"]).unwrap();
            for (key, value) in [
                ("user.name", "FORGE Tests"),
                ("user.email", "fixture@example.invalid"),
                ("commit.gpgsign", "false"),
                ("core.hooksPath", "unused-hooks"),
                ("core.autocrlf", "false"),
            ] {
                git(&root, &["config", "--local", key, value]).unwrap();
            }
            Self { _home: home, root }
        }

        fn commit(&self) {
            fs::write(self.root.join("note.txt"), "initial\n").unwrap();
            set_stage(&self.root, "note.txt", "??", true).unwrap();
            CommitPlan::read(&self.root)
                .unwrap()
                .commit(&self.root, "Initial")
                .unwrap();
        }
    }

    #[test]
    fn stage_and_unstage_literal_files_before_and_after_first_commit() {
        let fixture = Fixture::new();
        let root = &fixture.root;
        for name in ["-draft [4].txt", "-draft 4.txt"] {
            fs::write(root.join(name), "draft").unwrap();
        }
        let file = "-draft [4].txt";
        set_stage(root, file, "??", true).unwrap();
        assert_eq!(CommitPlan::read(root).unwrap().paths, [file]);
        assert!(set_stage(root, file, "??", true).is_err());
        set_stage(root, file, "A ", false).unwrap();
        assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "draft");
        assert!(CommitPlan::read(root).is_err());
        fixture.commit();
        fs::write(root.join("note.txt"), "unstaged\n").unwrap();
        set_stage(root, "note.txt", " M", true).unwrap();
        set_stage(root, "note.txt", "M ", false).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("note.txt")).unwrap(),
            "unstaged\n"
        );
    }

    #[test]
    fn commit_refuses_to_use_a_changed_index_and_includes_only_reviewed_files() {
        let fixture = Fixture::new();
        fixture.commit();
        let root = &fixture.root;
        fs::write(root.join("note.txt"), "first\n").unwrap();
        set_stage(root, "note.txt", " M", true).unwrap();
        let plan = CommitPlan::read(root).unwrap();
        fs::write(root.join("note.txt"), "second\n").unwrap();
        set_stage(root, "note.txt", "MM", true).unwrap();
        assert!(plan.commit(root, "Stale").is_err());
        fs::write(root.join("note.txt"), "third\n").unwrap();
        let plan = CommitPlan::read(root).unwrap();
        assert_eq!(plan.branch, "trunk");
        assert!(plan.commit(root, "  ").is_err());
        plan.commit(root, "Quoted & spaced message").unwrap();
        assert_eq!(git(root, &["show", "HEAD:note.txt"]).unwrap(), "second\n");
        assert_eq!(changes(root).unwrap().1, [(" M".into(), "note.txt".into())]);
    }

    #[test]
    fn branches_require_a_clean_root_and_do_not_guess_remote_names() {
        let fixture = Fixture::new();
        fixture.commit();
        let root = &fixture.root;
        let dir = root.join("nested");
        fs::create_dir(&dir).unwrap();
        assert!(Branches::read(&dir).is_err());
        assert!(CommitPlan::read(&dir).is_err());
        let list = Branches::read(root).unwrap();
        for name in ["--force", "not valid", "@{-1}", "bad..name", "HEAD"] {
            assert!(list.switch(root, name, true).is_err());
        }
        assert!(list.switch(root, "no-such-branch", false).is_err());
        list.switch(root, "work/today", true).unwrap();
        assert_eq!(branch(root).unwrap(), "work/today");
        assert!(list.switch(root, "trunk", false).is_err());
        let list = Branches::read(root).unwrap();
        fs::write(root.join("note.txt"), "local edit\n").unwrap();
        assert!(list.switch(root, "trunk", false).is_err());
        assert_eq!(
            fs::read_to_string(root.join("note.txt")).unwrap(),
            "local edit\n"
        );
        fs::write(root.join("note.txt"), "initial\n").unwrap();
        list.switch(root, "trunk", false).unwrap();
        assert_eq!(branch(root).unwrap(), "trunk");
    }

    #[test]
    fn restore_copies_reviewed_bytes_and_preserves_staged_changes() {
        let fixture = Fixture::new();
        fixture.commit();
        let root = &fixture.root;
        let profile = tempfile::tempdir().unwrap();
        let note = root.join("note.txt");
        fs::write(&note, "staged\n").unwrap();
        set_stage(root, "note.txt", " M", true).unwrap();
        fs::write(&note, "different\n").unwrap();
        let original = Restore::read(root, "note.txt", "MM").unwrap();
        fs::write(&note, "latest\n").unwrap();
        assert!(original.restore(root, profile.path()).is_err());
        assert_eq!(fs::read_to_string(&note).unwrap(), "latest\n");
        Restore::read(root, "note.txt", "MM")
            .unwrap()
            .restore(root, profile.path())
            .unwrap();
        assert_eq!(fs::read_to_string(&note).unwrap(), "staged\n");
        assert_eq!(git(root, &["show", ":note.txt"]).unwrap(), "staged\n");
        let saved = fs::read_dir(profile.path().join("recovery"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(fs::read_to_string(saved.path()).unwrap(), "latest\n");
        assert!(Restore::read(root, "note.txt", "M ").is_err());
    }

    #[test]
    fn special_paths_and_unmerged_entries_have_no_destructive_shortcuts() {
        for path in ["", "/etc", "../x", ".git/index", "directory/", "bad\nname"] {
            assert!(validate_path(path).is_err());
        }
        for code in ["UU", "AU", "UD", "UA", "DU", "AA", "DD"] {
            assert!(conflicted(code));
            assert!(!staged(code) && !unstaged(code));
        }
        assert!(unstaged("??"));
        assert!(!staged("??"));
        assert!(staged("MM") && unstaged("MM"));
    }
}
