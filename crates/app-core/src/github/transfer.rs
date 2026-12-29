//! HTTPS-only Git transport. Credentials are supplied from the opaque session
//! to libgit2's callback, never embedded in a URL, environment or saved config.
use super::{
    CancellationToken, Operation, RepositoryRequest, RepositoryRow, Session,
    repositories::{reference, valid_repo},
};
use git2::{
    Cred, CredentialType, FetchOptions, PushOptions, RemoteCallbacks, RemoteRedirect, Repository,
    RepositoryState, StatusOptions,
};
use std::path::Path;

type Result<T> = std::result::Result<T, String>;

fn remote_name(url: &str) -> Option<String> {
    let path = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?
        .trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    valid_repo(path).then(|| path.to_owned())
}

pub fn origin(root: &Path) -> Option<String> {
    let repo = Repository::open(root).ok()?;
    let remote = repo.find_remote("origin").ok()?;
    remote_name(remote.url()?)
}

fn callbacks<'a>(
    session: &'a Session,
    expected: &'a str,
    cancel: &'a CancellationToken,
) -> RemoteCallbacks<'a> {
    let mut cb = RemoteCallbacks::new();
    let mut used = false;
    cb.credentials(move |url, _, types| {
        if used
            || cancel.is_cancelled()
            || url.trim_end_matches('/') != expected
            || !types.contains(CredentialType::USER_PASS_PLAINTEXT)
        {
            return Err(git2::Error::from_str("GitHub authorization declined."));
        }
        used = true;
        Cred::userpass_plaintext("x-access-token", session.0.expose())
    });
    cb.transfer_progress(move |_| !cancel.is_cancelled())
        .sideband_progress(move |_| !cancel.is_cancelled())
        .push_update_reference(|_, failure| {
            if failure.is_some() {
                Err(git2::Error::from_str("GitHub rejected the update."))
            } else {
                Ok(())
            }
        });
    cb
}

fn current_branch(repo: &Repository) -> Result<String> {
    let head = repo.head().map_err(|_| "Make a local commit first.")?;
    if !head.is_branch() {
        return Err("Check out a local branch first.".into());
    }
    head.shorthand()
        .filter(|s| reference(s))
        .map(str::to_string)
        .ok_or("Invalid local branch.".into())
}

fn fast_forward(repo: &Repository, name: &str) -> Result<String> {
    if repo.state() != RepositoryState::Clean || current_branch(repo)? != name {
        return Err("Finish the current Git operation and check your branch.".into());
    }
    let mut options = StatusOptions::new();
    options.include_untracked(true).recurse_untracked_dirs(true);
    if !repo
        .statuses(Some(&mut options))
        .map_err(|_| "Could not check worktree.")?
        .is_empty()
    {
        return Err("Commit or move local changes before pulling.".into());
    }
    let local = format!("refs/heads/{name}");
    let remote = format!("refs/remotes/origin/{name}");
    let mut tx = repo
        .transaction()
        .map_err(|_| "Could not start Git update.")?;
    tx.lock_ref(&local).map_err(|_| "Git is busy.")?;
    let old = repo
        .refname_to_id(&local)
        .map_err(|_| "Local branch not found.")?;
    let next = repo
        .refname_to_id(&remote)
        .map_err(|_| "Branch not found on origin.")?;
    if old == next || repo.graph_descendant_of(old, next).unwrap_or(false) {
        return Ok(format!("{name} is up to date."));
    }
    if !repo.graph_descendant_of(next, old).unwrap_or(false) {
        return Err("Branches have diverged. Merge or rebase manually.".into());
    }
    let target = repo
        .find_commit(next)
        .map_err(|_| "Missing remote commit.")?;
    tx.set_target(&local, next, None, "Wrenna fast-forward")
        .map_err(|_| "Unable to update branch.")?;
    repo.checkout_tree(
        target.as_object(),
        Some(git2::build::CheckoutBuilder::new().safe()),
    )
    .map_err(|_| "Could not safely update the working tree.")?;
    tx.commit()
        .map_err(|_| "Branch moved during pull. Inspect the working tree.")?;
    Ok(format!("Fast-forwarded {name} to {next}"))
}

pub fn transfer(
    root: Option<&Path>,
    request: &RepositoryRequest,
    session: &Session,
    cancel: &CancellationToken,
) -> Result<String> {
    request.validate().map_err(|e| e.to_string())?;
    if !request.operation.transfer() || cancel.is_cancelled() {
        return Err("Cancelled".into());
    }
    let url = format!("https://github.com/{}.git", request.repo);
    let mut fetch = FetchOptions::new();
    fetch
        .remote_callbacks(callbacks(session, &url, cancel))
        .follow_redirects(RemoteRedirect::None);
    if request.operation == Operation::Clone {
        let dest = Path::new(&request.target);
        if !dest.is_absolute()
            || dest.file_name().is_none()
            || dest.symlink_metadata().is_ok()
            || !dest.parent().is_some_and(Path::is_dir)
        {
            return Err("Choose a new absolute folder in an existing directory.".into());
        }
        git2::build::RepoBuilder::new()
            .fetch_options(fetch)
            .clone(&url, dest)
            .map_err(
                |_| "Clone failed. Check repository access, connectivity and the destination.",
            )?;
        return Ok(format!("Cloned {} into {}", request.repo, dest.display()));
    }
    let root = root.ok_or("Open a repository first.")?;
    if !origin(root).is_some_and(|repo| repo.eq_ignore_ascii_case(&request.repo)) {
        return Err("The selected GitHub repository does not match this project's origin.".into());
    }
    let repo = Repository::open(root).map_err(|_| "Open the repository root.")?;
    let mut remote = repo
        .remote_anonymous(&url)
        .map_err(|_| "Could not open GitHub origin.")?;
    if remote.url() != Some(url.as_str()) || remote.pushurl().is_some_and(|s| s != url) {
        return Err("Git URL rewrites are unsupported.".into());
    }
    if request.operation == Operation::Push {
        let name = current_branch(&repo)?;
        if !request.head.is_empty() && name != request.head {
            return Err("Branch changed. Review the push again.".into());
        }
        let spec = format!("refs/heads/{name}:refs/heads/{name}");
        let mut push = PushOptions::new();
        push.remote_callbacks(callbacks(session, &url, cancel))
            .follow_redirects(RemoteRedirect::None);
        remote
            .push(&[spec], Some(&mut push))
            .map_err(|_| "Push rejected. Fetch first and check repository permissions.")?;
        return Ok(format!("Pushed {name} to {}", request.repo));
    }
    let branch = if request.operation == Operation::FastForward {
        Some(current_branch(&repo)?)
    } else {
        None
    };
    remote
        .fetch(
            &["+refs/heads/*:refs/remotes/origin/*"],
            Some(&mut fetch),
            None,
        )
        .map_err(|_| "Fetch failed. Check the repository, permissions and network connection.")?;
    if cancel.is_cancelled() {
        return Err("Cancelled".into());
    }
    if let Some(name) = branch {
        if !request.head.is_empty() && request.head != name {
            return Err("Review the current branch again.".into());
        }
        return fast_forward(&repo, &name);
    }
    Ok(format!("Fetched {}", request.repo))
}

pub fn local_history(root: &Path, page: u32) -> Result<Vec<RepositoryRow>> {
    let repo = Repository::open(root).map_err(|_| "Open the repository root.")?;
    let mut walk = repo.revwalk().map_err(|_| "Could not read commits.")?;
    walk.push_head().map_err(|_| "No commits on this branch.")?;
    let mut result = vec![];
    for id in walk
        .skip(page.max(1).saturating_sub(1) as usize * 30)
        .take(30)
        .flatten()
    {
        let commit = repo.find_commit(id).map_err(|_| "Could not load commit.")?;
        result.push(RepositoryRow {
            key: id.to_string(),
            title: commit
                .summary()
                .unwrap_or("Commit")
                .chars()
                .take(300)
                .collect(),
            detail: format!(
                "{}  ·  {}  ·  {}",
                &id.to_string()[..10],
                commit.author().name().unwrap_or(""),
                chrono::DateTime::from_timestamp(commit.time().seconds(), 0)
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default()
            ),
            pull: false,
        });
    }
    Ok(result)
}

pub fn local_compare(root: &Path, base: &str, head: &str) -> Result<Vec<RepositoryRow>> {
    if !reference(base) || !reference(head) {
        return Err("Enter two branches or commit IDs.".into());
    }
    let repo = Repository::open(root).map_err(|_| "Open the repository root.")?;
    let tree = |name: &str| {
        repo.revparse_single(name)
            .and_then(|v| v.peel_to_tree())
            .map_err(|_| "No such local branch or commit.")
    };
    let diff = repo
        .diff_tree_to_tree(Some(&tree(base)?), Some(&tree(head)?), None)
        .map_err(|_| "Could not compare commits.")?;
    let mut budget = 1024 * 1024;
    let mut result = vec![];
    for (index, delta) in diff.deltas().take(150).enumerate() {
        let title = delta
            .new_file()
            .path()
            .or_else(|| delta.old_file().path())
            .unwrap_or(Path::new(""))
            .display()
            .to_string();
        let mut detail = match git2::Patch::from_diff(&diff, index) {
            Ok(Some(mut patch)) => patch
                .to_buf()
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default(),
            _ => "Binary or unavailable patch".into(),
        };
        if detail.len() > 32768 {
            detail.truncate(detail.floor_char_boundary(32768));
            detail.push_str("\n… [truncated]");
        }
        if detail.len() > budget {
            break;
        }
        budget -= detail.len();
        result.push(RepositoryRow {
            title,
            key: String::new(),
            detail,
            pull: false,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn origin_must_be_an_unambiguous_github_repository() {
        for good in [
            "https://github.com/org/repo.git",
            "git@github.com:org/repo",
            "ssh://git@github.com/org/repo.git",
        ] {
            assert_eq!(remote_name(good).as_deref(), Some("org/repo"));
        }
        for bad in [
            "https://github.com.example.org/o/r",
            "https://user@github.com/a/b",
            "git@other:org/repo",
            "https://github.com/a/b/c",
            "https://github.com/a/r?x",
        ] {
            assert!(remote_name(bad).is_none());
        }
    }
    #[test]
    fn local_history_compare_and_safe_fast_forward_work_on_real_git_objects() {
        for (autocrlf, expected) in [(false, "two\n"), (true, "two\r\n")] {
            check_fast_forward(autocrlf, expected);
        }
    }

    fn check_fast_forward(autocrlf: bool, expected: &str) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let repo = Repository::init(root).unwrap();
        // Exercise both worktree policies independently of the runner's Git
        // configuration. The stored blob and the checkout need not match.
        let mut config = repo.config().unwrap();
        config.set_bool("core.autocrlf", autocrlf).unwrap();
        config.set_str("core.eol", "lf").unwrap();
        config.set_bool("core.safecrlf", false).unwrap();
        repo.set_head("refs/heads/main").unwrap();
        let sig = git2::Signature::now("Tester", "user@example.invalid").unwrap();
        let path = root.join("file.txt");
        let snapshot = |data: &str| {
            std::fs::write(&path, data).unwrap();
            let mut index = repo.index().unwrap();
            index.add_path(Path::new("file.txt")).unwrap();
            index.write().unwrap();
            repo.find_tree(index.write_tree().unwrap()).unwrap()
        };
        let one = repo
            .commit(Some("HEAD"), &sig, &sig, "Initial", &snapshot("one\n"), &[])
            .unwrap();
        let two = repo
            .commit(
                Some("refs/remotes/origin/main"),
                &sig,
                &sig,
                "Second",
                &snapshot("two\n"),
                &[&repo.find_commit(one).unwrap()],
            )
            .unwrap();
        assert!(fast_forward(&repo, "main").is_err());
        repo.reset(
            &repo.find_object(one, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        fast_forward(&repo, "main").unwrap();
        assert_eq!(repo.head().unwrap().target(), Some(two));
        assert_eq!(local_history(root, 1).unwrap().len(), 2);
        assert!(
            local_compare(root, &one.to_string(), "HEAD").unwrap()[0]
                .detail
                .contains("+two")
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
        assert_eq!(
            repo.find_blob(repo.revparse_single("HEAD:file.txt").unwrap().id())
                .unwrap()
                .content(),
            b"two\n"
        );
        assert!(repo.statuses(None).unwrap().is_empty());
    }
}
