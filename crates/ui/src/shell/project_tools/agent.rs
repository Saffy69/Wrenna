//! Git reads return through the normal result review. For writes, capture
//! what the user will approve before showing the one-use decision.
use super::*;
use forge_assistant::agent::Action;

pub(in crate::shell) fn git_tool(root: &Path, action: &Action) -> io::Result<String> {
    match action {
        Action::GitRead { action, path } => match action.as_str() {
            "status" => git(root, &["status", "--short", "--branch", "--", "."]),
            "branches" => git(root, &["branch", "--list"]),
            "log" => git(root, &["log", "-30", "--format=%h %ad %s", "--date=short"]),
            "diff" if !path.is_empty() => diff(root, path),
            "diff" => {
                let mut output = String::new();
                for (label, staged) in [("Working tree", false), ("Staged changes", true)] {
                    let mut args = vec![
                        "diff",
                        "--relative",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--stat",
                    ];
                    if staged {
                        args.push("--cached");
                    }
                    let stat = git(root, &args)?;
                    if !stat.is_empty() {
                        output.push_str(&format!("{label}\n{stat}"));
                    }
                }
                Ok(output)
            }
            _ => Err(io::Error::other("Invalid Git read operation")),
        },
        _ => Err(io::Error::other("Expected a Git read operation")),
    }
}

pub(in crate::shell) struct GitReview {
    value: String,
    snapshot: Snapshot,
}

enum Snapshot {
    Commit(repository::CommitPlan),
    Branch {
        list: repository::Branches,
        create: bool,
        tips: String,
    },
    Stage {
        stage: bool,
        file: StageFile,
    },
}

#[derive(PartialEq, Eq)]
struct StageFile {
    branch: String,
    tip: String,
    code: String,
    index: String,
    working: Option<(Vec<u8>, std::fs::Permissions)>,
}

fn tips(root: &Path, branches: &[&str]) -> io::Result<String> {
    let refs = branches
        .iter()
        .map(|name| format!("refs/heads/{name}"))
        .collect::<Vec<_>>();
    let mut args = vec![
        "for-each-ref",
        "--format=%(objectname) %(refname:short)",
        "--sort=refname",
    ];
    args.extend(refs.iter().map(String::as_str));
    git(root, &args)
}

impl StageFile {
    fn read(root: &Path, path: &str, stage: bool) -> io::Result<Self> {
        let (branch, rows) = changes(root)?;
        let (code, _) = rows
            .into_iter()
            .find(|(_, p)| p == path)
            .ok_or_else(|| io::Error::other("No matching change"))?;
        if branch.is_empty()
            || !(if stage {
                repository::unstaged(&code)
            } else {
                repository::staged(&code)
            })
        {
            return Err(io::Error::other(
                "Review the path and local branch in Changes first.",
            ));
        }
        let index = git(root, &["ls-files", "--stage", "-z", "--", path])?;
        let tip = tips(root, &[&branch])?;
        // A file can keep the same status while its content changes.
        // Use the editor's normal size and symlink checks for a staged file.
        let working = if stage && !code.ends_with('D') {
            let path = Path::new(path);
            let bytes = editor::read_bytes(root, path)?;
            let permissions = editor::checked_file(root, path)?.metadata()?.permissions();
            Some((bytes, permissions))
        } else {
            None
        };
        Ok(Self {
            branch,
            tip,
            code,
            index,
            working,
        })
    }
}

impl GitReview {
    pub(in crate::shell) fn prepare(root: &Path, tool: &Action) -> io::Result<Self> {
        let Action::GitWrite { action, value } = tool else {
            return Err(io::Error::other("Expected a Git change"));
        };
        let snapshot = match action.as_str() {
            "stage" | "unstage" => {
                let stage = action == "stage";
                Snapshot::Stage {
                    stage,
                    file: StageFile::read(root, value, stage)?,
                }
            }
            "commit" => {
                let plan = repository::CommitPlan::read(root)?;
                if plan.paths.iter().map(|p| p.len() + 1).sum::<usize>() > 64 * 1024 {
                    return Err(io::Error::other(
                        "The list of staged files exceeds 64 KiB. Review it in Changes.",
                    ));
                }
                Snapshot::Commit(plan)
            }
            "branch" | "switch" => {
                let list = repository::Branches::read(root)?;
                let create = action == "branch";
                if list.current.is_empty() || list.names.contains(value) == create {
                    return Err(io::Error::other(
                        "Check the current and target branches in Changes first.",
                    ));
                }
                git(root, &["check-ref-format", &format!("refs/heads/{value}")])?;
                let tips = tips(root, &[&list.current, value])?;
                Snapshot::Branch { list, create, tips }
            }
            _ => return Err(io::Error::other("Invalid Git change")),
        };
        Ok(Self {
            value: value.clone(),
            snapshot,
        })
    }

    pub(in crate::shell) fn preview(&self) -> String {
        let value = &self.value;
        match &self.snapshot {
            Snapshot::Commit(plan) => format!(
                "Commit to {}\nMessage  {value:?}\n\nStaged paths ({})\n{}",
                plan.branch,
                plan.paths.len(),
                plan.paths.join("\n")
            ),
            Snapshot::Branch { list, create, tips } => {
                let verb = if *create {
                    "Create and switch to"
                } else {
                    "Switch to"
                };
                format!("{verb} {value:?}\nCurrent branch  {}\n{tips}", list.current)
            }
            Snapshot::Stage { file, stage } => {
                let verb = if *stage { "Stage" } else { "Unstage" };
                format!(
                    "{verb} {value:?}\nBranch  {}\nStatus  {:?}",
                    file.branch, file.code
                )
            }
        }
    }

    pub(in crate::shell) fn apply(self, root: &Path) -> io::Result<String> {
        let value = &self.value;
        match self.snapshot {
            Snapshot::Commit(plan) => plan.commit(root, value),
            Snapshot::Branch {
                list,
                create,
                tips: reviewed,
            } => {
                if tips(root, &[&list.current, value])? != reviewed {
                    return Err(io::Error::other(
                        "A branch moved after review. Review again.",
                    ));
                }
                list.switch(root, value, create)
            }
            Snapshot::Stage { file, stage } => {
                if StageFile::read(root, value, stage)? != file {
                    return Err(io::Error::other(
                        "The file, index or branch changed after review. Review again.",
                    ));
                }
                repository::set_stage(root, value, &file.code, stage)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        git(&root, &["init", "-q", "--initial-branch=main"]).unwrap();
        for (key, value) in [
            ("user.name", "Wrenna Test"),
            ("user.email", "fixture@example.invalid"),
            ("core.hooksPath", "unused-hooks"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            git(&root, &["config", "--local", key, value]).unwrap();
        }
        (dir, root)
    }

    fn change(action: &str, value: &str) -> Action {
        Action::GitWrite {
            action: action.into(),
            value: value.into(),
        }
    }

    #[test]
    fn agent_write_reservation_expires_with_the_worker() {
        let mut project = ProjectTools::default();
        assert!(!project.writing_git());
        let worker = project.begin_agent_write();
        assert!(project.writing_git());
        drop(worker);
        assert!(!project.writing_git());
    }

    fn review(root: &Path, action: &str, value: &str) -> GitReview {
        GitReview::prepare(root, &change(action, value)).unwrap()
    }

    #[test]
    fn stage_and_unstage_are_bound_to_the_reviewed_contents_and_branch() {
        let (_dir, root) = repo();
        fs::write(root.join("lib.rs"), "first").unwrap();
        assert!(git_tool(&root, &change("stage", "lib.rs")).is_err());
        let stage = review(&root, "stage", "lib.rs");
        assert!(stage.preview().contains("Branch  main"));
        fs::write(root.join("lib.rs"), "other").unwrap();
        assert!(stage.apply(&root).is_err());
        assert!(git(&root, &["ls-files"]).unwrap().is_empty());
        review(&root, "stage", "lib.rs").apply(&root).unwrap();
        let unstage = review(&root, "unstage", "lib.rs");
        fs::write(root.join("lib.rs"), "third").unwrap();
        git(&root, &["add", "--", "lib.rs"]).unwrap();
        assert!(unstage.apply(&root).is_err());
        assert_eq!(git(&root, &["show", ":lib.rs"]).unwrap(), "third");
        review(&root, "unstage", "lib.rs").apply(&root).unwrap();
        assert!(git(&root, &["ls-files"]).unwrap().is_empty());
    }

    #[test]
    fn approved_commit_uses_the_exact_index_and_refuses_replaced_contents() {
        let (_dir, root) = repo();
        fs::write(root.join("note.txt"), "initial").unwrap();
        fs::write(root.join("untracked.txt"), "other").unwrap();
        git(&root, &["add", "--", "note.txt"]).unwrap();
        let plan = review(&root, "commit", "Add a note");
        let preview = plan.preview();
        assert!(preview.contains("Commit to main"));
        assert!(preview.contains("Add a note"));
        assert!(preview.contains("Staged paths (1)\nnote.txt"));
        assert!(!preview.contains("untracked.txt"));
        fs::write(root.join("note.txt"), "updated").unwrap();
        git(&root, &["add", "--", "note.txt"]).unwrap();
        assert!(plan.apply(&root).is_err());
        let stat = git_tool(
            &root,
            &Action::GitRead {
                action: "diff".into(),
                path: String::new(),
            },
        )
        .unwrap();
        assert!(stat.contains("Staged changes\n") && stat.contains("note.txt"));
        review(&root, "commit", "Updated note")
            .apply(&root)
            .unwrap();
        assert_eq!(git(&root, &["show", "HEAD:note.txt"]).unwrap(), "updated");
    }

    #[test]
    fn branch_switch_requires_the_reviewed_tip() {
        let (_dir, root) = repo();
        fs::write(root.join("lib.rs"), "first").unwrap();
        git(&root, &["add", "--", "lib.rs"]).unwrap();
        review(&root, "commit", "Initial").apply(&root).unwrap();
        review(&root, "branch", "topic").apply(&root).unwrap();
        let switch = review(&root, "switch", "main");
        assert!(switch.preview().contains("Current branch  topic"));
        fs::write(root.join("lib.rs"), "second").unwrap();
        git(&root, &["add", "--", "lib.rs"]).unwrap();
        review(&root, "commit", "Second").apply(&root).unwrap();
        assert!(switch.apply(&root).is_err());
        assert_eq!(changes(&root).unwrap().0, "topic");
        review(&root, "switch", "main").apply(&root).unwrap();
        assert_eq!(changes(&root).unwrap().0, "main");
    }
}
