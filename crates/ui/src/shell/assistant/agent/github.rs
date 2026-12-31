//! An edit can consume only the latest shared view from this run. The
//! original text stays in memory and is never reconstructed from a preview.
use super::*;
use forge_app_core::github::{IssueContent, Operation, RepositoryRequest, RepositoryRow};

pub(super) struct ViewedIssue {
    repo: String,
    number: String,
    original: IssueContent,
    complete: bool,
}

impl ViewedIssue {
    fn capture(repo: &str, target: &str, row: &RepositoryRow, bytes: usize) -> Option<Self> {
        let original = row.content.as_ref()?;
        if row.key != target || original.title.trim().is_empty() || original.title.len() > 256 {
            return None;
        }
        Some(Self {
            repo: repo.into(),
            number: target.into(),
            original: original.clone(),
            // A truncated body can still be left completely untouched by a
            // title-only PATCH. Never let it become the basis for a rewrite.
            complete: bytes <= MAX_RESULT && row.detail.ends_with(&original.body),
        })
    }
}

impl ForgeShell {
    pub(in crate::shell) fn agent_issue_view(
        &mut self,
        id: Uuid,
        repo: &str,
        target: &str,
        row: &RepositoryRow,
        bytes: usize,
    ) {
        if self.active_agent(id) {
            self.ui.models.agent.as_mut().unwrap().issue =
                ViewedIssue::capture(repo, target, row, bytes);
        }
    }
}

pub(super) fn edit(
    issue: Option<ViewedIssue>,
    action: &Action,
) -> Result<RepositoryRequest, String> {
    let Action::GitHubWrite {
        repo,
        target,
        title,
        body,
        action: verb,
        ..
    } = action
    else {
        return Err("Expected an issue edit.".into());
    };
    if !matches!(verb.as_str(), "edit" | "clear_body") || action.validate().is_err() {
        return Err("Invalid issue edit.".into());
    }
    let issue = issue
        .filter(|v| v.repo.eq_ignore_ascii_case(repo) && &v.number == target)
        .ok_or("Use inspect_github view and share this issue or pull request first.")?;
    let replace_body = !body.is_empty() || verb == "clear_body";
    if replace_body && !issue.complete {
        return Err("The description was truncated. Edit it in the GitHub panel.".into());
    }
    let request = RepositoryRequest {
        operation: Operation::Edit,
        repo: issue.repo,
        target: issue.number,
        title: if title.is_empty() {
            issue.original.title.clone()
        } else {
            title.clone()
        },
        body: if replace_body {
            body.clone()
        } else {
            issue.original.body.clone()
        },
        original: Some(issue.original),
        ..Default::default()
    };
    request.validate().map_err(|e| e.to_string())?;
    Ok(request)
}

pub(super) fn preview(request: &RepositoryRequest) -> String {
    use std::fmt::Write;
    let original = request.original.as_ref().expect("validated issue edit");
    let mut output = format!("{} #{}\n", request.repo, request.target);
    for (label, before, after) in [
        ("Title", &original.title, &request.title),
        ("Description", &original.body, &request.body),
    ] {
        if before == after {
            let _ = writeln!(output, "\n{label} · unchanged");
        } else {
            let _ = writeln!(output, "\n{label}\nBefore  {before:?}\nAfter   {after:?}");
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    fn view(body: &str, size: usize) -> Option<ViewedIssue> {
        let row = RepositoryRow {
            key: "19".into(),
            detail: format!("Issue\n{body}"),
            content: Some(IssueContent {
                title: "Before".into(),
                body: body.into(),
            }),
            ..Default::default()
        };
        ViewedIssue::capture("team/repo", "19", &row, size)
    }
    fn change(verb: &str, title: &str, body: &str) -> Action {
        Action::GitHubWrite {
            action: verb.into(),
            repo: "team/repo".into(),
            target: "19".into(),
            title: title.into(),
            body: body.into(),
            head: String::new(),
            base: String::new(),
        }
    }
    #[test]
    fn issue_edit_requires_matching_view_and_shows_only_the_changed_fields() {
        let title = change("edit", "Updated", "");
        assert!(edit(None, &title).is_err());
        let shared = || view("Long description", 80);
        for other in ["team/other", "20"] {
            let mut mismatch = shared().unwrap();
            if other.contains('/') {
                mismatch.repo = other.into();
            } else {
                mismatch.number = other.into();
            }
            assert!(edit(Some(mismatch), &title).is_err());
        }
        let request = edit(shared(), &title).unwrap();
        assert_eq!(request.operation, Operation::Edit);
        assert_eq!(request.body, request.original.as_ref().unwrap().body);
        let text = preview(&request);
        for word in [
            "team/repo #19",
            "Before",
            "Updated",
            "Description · unchanged",
        ] {
            assert!(text.contains(word));
        }
        assert!(!text.contains("Long description"));
        assert!(edit(shared(), &change("edit", "Before", "")).is_err());
    }
    #[test]
    fn clearing_is_explicit_and_an_incomplete_description_cannot_be_replaced() {
        let clear = change("clear_body", "", "");
        let request = edit(view("Old text", 80), &clear).unwrap();
        assert_eq!(request.title, "Before");
        assert!(request.body.is_empty());
        assert!(preview(&request).contains("Old text"));
        assert!(edit(view("Old", 80), &change("edit", "", "")).is_err());
        let large = "x".repeat(MAX_RESULT + 1);
        let clipped = || view(&large, large.len());
        assert!(edit(clipped(), &clear).is_err());
        assert!(edit(clipped(), &change("edit", "", "short")).is_err());
        assert_eq!(
            edit(clipped(), &change("edit", "Rename", "")).unwrap().body,
            large
        );
    }
}
