//! HTTPS-only Git transport. Credentials are supplied from the opaque session
//! to libgit2's callback, never embedded in a URL, environment or saved config.
use super::{
    CancellationToken, ChangedFile, Operation, RepositoryRequest, RepositoryRow, Session,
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

pub fn local_branch_tip(root: &Path) -> Result<(String, String)> {
    let repo = Repository::open(root).map_err(|_| "Open the repository root.")?;
    let (name, tip) = branch_tip(&repo)?;
    Ok((name, tip.to_string()))
}

fn branch_tip(repo: &Repository) -> Result<(String, git2::Oid)> {
    let head = repo.head().map_err(|_| "Make a local commit first.")?;
    if !head.is_branch() {
        return Err("Check out a local branch first.".into());
    }
    let name = head
        .shorthand()
        .filter(|s| reference(s))
        .ok_or("Invalid local branch.")?;
    let tip = head.target().ok_or("No local commit found.")?;
    Ok((name.to_string(), tip))
}

fn reviewed_branch(repo: &Repository, request: &RepositoryRequest) -> Result<(String, git2::Oid)> {
    let (name, tip) = branch_tip(repo)?;
    if (!request.head.is_empty() && name != request.head)
        || request
            .expected_tip
            .as_ref()
            .is_some_and(|id| *id != tip.to_string())
    {
        return Err("The local branch or commit changed. Review the operation again.".into());
    }
    Ok((name, tip))
}

// A wildcard fetch can leave a tracking ref for a branch that no longer
// exists on GitHub. Only use the commit advertised in this fetch.
fn fetched_tip(remote: &git2::Remote<'_>, name: &str) -> Result<git2::Oid> {
    let branch = format!("refs/heads/{name}");
    remote
        .list()
        .map_err(|_| "Could not verify the fetched branches.")?
        .iter()
        .find(|head| head.name() == branch)
        .map(|head| head.oid())
        .ok_or_else(|| "Branch not found on origin.".into())
}

fn fast_forward(repo: &Repository, name: &str, old: git2::Oid, next: git2::Oid) -> Result<String> {
    if repo.state() != RepositoryState::Clean || branch_tip(repo)? != (name.to_owned(), old) {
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
    let mut tx = repo
        .transaction()
        .map_err(|_| "Could not start Git update.")?;
    tx.lock_ref(&local).map_err(|_| "Git is busy.")?;
    if repo.refname_to_id(&local).ok() != Some(old) {
        return Err("The local branch moved during pull. Review the operation again.".into());
    }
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
        let (name, tip) = reviewed_branch(&repo, request)?;
        let spec = format!("refs/heads/{name}:refs/heads/{name}");
        let mut push = PushOptions::new();
        let mut cb = callbacks(session, &url, cancel);
        cb.push_negotiation(move |updates| {
            if cancel.is_cancelled() || updates.iter().any(|update| update.dst() != tip) {
                return Err(git2::Error::from_str(
                    "Push cancelled or local commit changed.",
                ));
            }
            Ok(())
        });
        push.remote_callbacks(cb)
            .follow_redirects(RemoteRedirect::None);
        remote
            .push(&[spec], Some(&mut push))
            .map_err(|_| "Push rejected. Fetch first and check repository permissions.")?;
        return Ok(format!("Pushed {name} to {}", request.repo));
    }
    let branch = if request.operation == Operation::FastForward {
        Some(reviewed_branch(&repo, request)?)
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
    if let Some((name, old)) = branch {
        let next = fetched_tip(&remote, &name)?;
        return fast_forward(&repo, &name, old, next);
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
            ..Default::default()
        });
    }
    Ok(result)
}

/// An empty base means "show this commit", relative to its first parent.
/// For the initial commit libgit2 uses an empty tree. A missing parent object
/// in a shallow checkout must never look like a commit adding every file.
pub fn local_compare(root: &Path, base: &str, head: &str) -> Result<Vec<RepositoryRow>> {
    if (!base.is_empty() && !reference(base)) || !reference(head) {
        return Err("Enter two branches or commit IDs.".into());
    }
    let repo = Repository::open(root).map_err(|_| "Open the repository root.")?;
    let commit = |name: &str| {
        repo.revparse_single(name)
            .and_then(|v| v.peel_to_commit())
            .map_err(|_| "No such local branch or commit.")
    };
    let tip = commit(head)?;
    let from = if !base.is_empty() {
        Some(commit(base)?)
    } else if tip.parent_count() > 0 {
        Some(
            tip.parent(0)
                .map_err(|_| "The parent commit is missing. Fetch more history.")?,
        )
    } else if repo.is_shallow() {
        // libgit2 can report a shallow boundary as a root commit.
        if tip
            .raw_header_bytes()
            .split(|&b| b == b'\n')
            .any(|line| line.starts_with(b"parent "))
        {
            return Err("The parent commit is missing. Fetch more history.".into());
        }
        None
    } else {
        None
    };
    let old_tree = from
        .as_ref()
        .map(|v| v.tree())
        .transpose()
        .map_err(|_| "Could not load base tree.")?;
    let new_tree = tip.tree().map_err(|_| "Could not load commit tree.")?;
    let mut diff = repo
        .diff_tree_to_tree(old_tree.as_ref(), Some(&new_tree), None)
        .map_err(|_| "Could not compare commits.")?;
    // Limit rename matching on very large comparisons. Ordinary file changes
    // remain visible if libgit2 cannot perform similarity matching.
    if diff.deltas().len() <= 150 {
        let _ = diff.find_similar(Some(git2::DiffFindOptions::new().renames(true)));
    }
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
        let mut file = ChangedFile {
            path: title.clone(),
            previous_path: delta
                .old_file()
                .path()
                .map(|p| p.display().to_string())
                .filter(|old| *old != title),
            status: match delta.status() {
                git2::Delta::Added => "added",
                git2::Delta::Deleted => "removed",
                git2::Delta::Renamed => "renamed",
                git2::Delta::Copied => "copied",
                git2::Delta::Typechange => "type changed",
                _ => "modified",
            }
            .into(),
            additions: 0,
            deletions: 0,
        };
        let mut detail = match git2::Patch::from_diff(&diff, index) {
            Ok(Some(mut patch)) => {
                if let Ok((_, additions, deletions)) = patch.line_stats() {
                    file.additions = additions as u64;
                    file.deletions = deletions as u64;
                }
                patch
                    .to_buf()
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| "No inline patch available.".into())
            }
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
            file: Some(file),
            ..Default::default()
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
        assert!(fast_forward(&repo, "main", one, two).is_err());
        repo.reset(
            &repo.find_object(one, None).unwrap(),
            git2::ResetType::Hard,
            None,
        )
        .unwrap();
        let (branch, tip) = local_branch_tip(root).unwrap();
        assert_eq!(branch, "main");
        let request = RepositoryRequest {
            operation: Operation::Push,
            head: branch,
            expected_tip: Some(tip),
            ..Default::default()
        };
        assert_eq!(reviewed_branch(&repo, &request).unwrap().1, one);
        assert!(fast_forward(&repo, "main", two, two).is_err());
        fast_forward(&repo, "main", one, two).unwrap();
        assert!(reviewed_branch(&repo, &request).is_err());
        assert_eq!(repo.head().unwrap().target(), Some(two));
        assert_eq!(local_history(root, 1).unwrap().len(), 2);
        let rows = local_compare(root, &one.to_string(), "HEAD").unwrap();
        assert_eq!(local_compare(root, "", "HEAD").unwrap(), rows);
        let initial = local_compare(root, "", &one.to_string()).unwrap();
        assert!(initial[0].detail.contains("+one"));
        assert_eq!(initial[0].file.as_ref().unwrap().status, "added");
        assert!(local_compare(root, "", "missing").is_err());
        assert!(local_compare(root, "HEAD", "HEAD").unwrap().is_empty());
        assert!(rows[0].detail.contains("+two"));
        let file = rows[0].file.as_ref().unwrap();
        assert_eq!(file.path, "file.txt");
        assert_eq!(file.status, "modified");
        assert_eq!((file.additions, file.deletions), (1, 1));
        assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
        assert_eq!(
            repo.find_blob(repo.revparse_single("HEAD:file.txt").unwrap().id())
                .unwrap()
                .content(),
            b"two\n"
        );
        assert!(repo.statuses(None).unwrap().is_empty());

        // Mirror a real wildcard fetch, then remove a non-default branch on
        // the source. The receiver deliberately keeps its stale tracking ref.
        let receiver_dir = tempfile::tempdir().unwrap();
        let receiver = Repository::init(receiver_dir.path()).unwrap();
        let fetch_topic = || {
            let mut remote = receiver.remote_anonymous(root.to_str().unwrap()).unwrap();
            remote
                .fetch(&["+refs/heads/*:refs/remotes/origin/*"], None, None)
                .unwrap();
            fetched_tip(&remote, "topic")
        };
        let mut topic = repo
            .branch("topic", &repo.find_commit(two).unwrap(), false)
            .unwrap();
        assert_eq!(fetch_topic().unwrap(), two);
        topic.delete().unwrap();
        assert!(fetch_topic().is_err());
        assert_eq!(
            receiver.refname_to_id("refs/remotes/origin/topic").unwrap(),
            two
        );
    }
}
