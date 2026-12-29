use super::*;
use forge_assistant::agent::Action;

pub(in crate::shell) fn git_tool(root: &Path, action: &Action) -> io::Result<String> {
    match action {
        Action::GitRead { action, path } => match action.as_str() {
            "status" => git(root, &["status", "--short", "--branch"]),
            "branches" => git(root, &["branch", "--list"]),
            "log" => git(root, &["log", "-30", "--format=%h %ad %s", "--date=short"]),
            "diff" if !path.is_empty() => diff(root, path),
            "diff" => git(root, &["diff", "--no-ext-diff", "--no-textconv", "--stat"]),
            _ => Err(io::Error::other("Invalid Git read operation")),
        },
        Action::GitWrite { action, value } => match action.as_str() {
            "stage" | "unstage" => {
                let (_, entries) = changes(root)?;
                let (code, path) = entries
                    .iter()
                    .find(|(_, path)| path == value)
                    .ok_or_else(|| io::Error::other("No matching change"))?;
                repository::set_stage(root, path, code, action == "stage")
            }
            "commit" => repository::CommitPlan::read(root)?.commit(root, value),
            "branch" | "switch" => {
                repository::Branches::read(root)?.switch(root, value, action == "branch")
            }
            _ => Err(io::Error::other("Invalid Git change")),
        },
        _ => Err(io::Error::other("Expected a Git operation")),
    }
}
