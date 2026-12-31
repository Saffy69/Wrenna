//! Fixed-origin, authenticated GitHub.com operations. Paths are assembled from
//! validated identifiers, never from URLs returned by another API or a model.
use super::*;
use reqwest::{Method, Url};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Operation {
    #[default]
    Repos,
    CreateRepo,
    Issues,
    Pulls,
    Issue,
    Pull,
    View,
    Comments,
    Comment,
    Close,
    Reopen,
    Edit,
    Merge,
    Review,
    Approve,
    RequestChanges,
    Activity,
    Commits,
    Branches,
    Compare,
    Clone,
    Fetch,
    FastForward,
    Push,
    LocalHistory,
    LocalCompare,
}
use Operation::*;
impl Operation {
    pub fn from_tool(value: &str) -> Option<Self> {
        Some(match value {
            "repos" => Repos,
            "issues" => Issues,
            "pulls" => Pulls,
            "comments" => Comments,
            "view" => View,
            "review" => Review,
            "activity" => Activity,
            "commits" => Commits,
            "branches" => Branches,
            "compare" | "commit" => Compare,
            "create_repo" => CreateRepo,
            "issue" => Issue,
            "edit" | "clear_body" => Edit,
            "pull" => Pull,
            "comment" => Comment,
            "close" => Close,
            "reopen" => Reopen,
            "merge" => Merge,
            "approve" => Approve,
            "request_changes" => RequestChanges,
            "clone" => Clone,
            "fetch" => Fetch,
            "pull_ff" => FastForward,
            "push" => Push,
            _ => return None,
        })
    }
    pub fn writes(self) -> bool {
        matches!(
            self,
            CreateRepo
                | Issue
                | Pull
                | Comment
                | Close
                | Reopen
                | Edit
                | Merge
                | Approve
                | RequestChanges
                | Clone
                | Fetch
                | FastForward
                | Push
        )
    }
    pub fn transfer(self) -> bool {
        matches!(self, Clone | Fetch | FastForward | Push)
    }
    pub fn local(self) -> bool {
        matches!(self, LocalHistory | LocalCompare)
    }
    pub fn paged(self) -> bool {
        matches!(
            self,
            Repos | Issues | Pulls | Review | Comments | Activity | Commits | Branches
        )
    }
    pub fn needs_review_commit(self) -> bool {
        matches!(self, Merge | Approve | RequestChanges)
    }
    pub fn numbered(self) -> bool {
        matches!(
            self,
            View | Comments
                | Comment
                | Close
                | Reopen
                | Edit
                | Merge
                | Review
                | Approve
                | RequestChanges
        )
    }
}

#[derive(Clone, Default, Debug)]
pub struct RepositoryRequest {
    pub operation: Operation,
    pub repo: String,
    pub target: String,
    pub title: String,
    pub body: String,
    pub base: String,
    pub head: String,
    pub page: u32,
    pub public: bool,
    /// The local revision shown in a push or pull confirmation, if supplied.
    pub expected_tip: Option<String>,
    /// Full original values for field-level edits. Display summaries are
    /// shortened, so they must never be used as replacement issue content.
    pub original: Option<IssueContent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueContent {
    pub title: String,
    pub body: String,
}

impl IssueContent {
    fn read(value: &Value) -> Self {
        Self {
            title: text(value, "/title").to_owned(),
            body: text(value, "/body").to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub base: String,
    pub base_sha: String,
    pub head: String,
    pub head_sha: String,
    pub changed_files: u64,
    pub additions: u64,
    pub deletions: u64,
    pub draft: bool,
    pub merged: bool,
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryRow {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub pull: bool,
    pub pull_request: Option<PullRequest>,
    pub file: Option<ChangedFile>,
    pub content: Option<IssueContent>,
}

fn name(value: &str) -> bool {
    (1..=100).contains(&value.len())
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn valid_owner(owner: &str) -> bool {
    name(owner) && !owner.contains(['.', '_']) && owner.len() <= 39
}
pub(super) fn valid_repo(value: &str) -> bool {
    value
        .split_once('/')
        .is_some_and(|(owner, repo)| valid_owner(owner) && name(repo))
}
pub(super) fn reference(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 240
        && !value.starts_with('-')
        && !value.contains('\0')
        && git2::Reference::is_valid_name(&format!("refs/heads/{value}"))
}
fn commit_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

// GitHub accepts a fork owner's login before the source branch. The colon is
// specific to GitHub's syntax, never part of a local Git reference.
fn source_branch(value: &str) -> bool {
    match value.split_once(':') {
        Some((owner, branch)) => valid_owner(owner) && reference(branch),
        None => reference(value),
    }
}

fn require(value: bool) -> Result<()> {
    value.then_some(()).ok_or(GitHubError::InvalidOperation)
}

impl RepositoryRequest {
    pub fn single_commit(&self) -> bool {
        self.operation == Compare && self.base.is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        let op = self.operation;
        require(
            (self.body.len() <= 60_000
                || (op == Edit && self.original.as_ref().is_some_and(|v| v.body == self.body)))
                && (self.title.len() <= 256
                    || (op == Edit
                        && self
                            .original
                            .as_ref()
                            .is_some_and(|v| v.title == self.title)))
                && self.target.len() <= 4096
                && self.page <= 10000,
        )?;
        if !matches!(op, Repos | CreateRepo | LocalHistory | LocalCompare) {
            require(valid_repo(&self.repo))?;
        }
        if op.numbered() {
            require(
                self.target.parse::<u64>().is_ok_and(|n| n > 0)
                    && self.target.bytes().all(|b| b.is_ascii_digit()),
            )?;
        }
        if op.needs_review_commit() && (!commit_sha(&self.head) || !commit_sha(&self.base)) {
            return Err(GitHubError::MissingReviewCommit);
        }
        match op {
            CreateRepo => require(name(&self.repo)),
            Issue => require(!self.title.trim().is_empty()),
            Edit => {
                require(!self.title.trim().is_empty())?;
                let original = self
                    .original
                    .as_ref()
                    .ok_or(GitHubError::InvalidOperation)?;
                if self.title == original.title && self.body == original.body {
                    return Err(GitHubError::UnchangedIssue);
                }
                Ok(())
            }
            Pull => require(
                !self.title.trim().is_empty() && source_branch(&self.head) && reference(&self.base),
            ),
            Comment | RequestChanges => require(!self.body.trim().is_empty()),
            Compare if self.single_commit() => require(reference(&self.head)),
            Compare => require(reference(&self.base) && source_branch(&self.head)),
            LocalCompare => {
                require((self.base.is_empty() || reference(&self.base)) && reference(&self.head))
            }
            Clone => require(!self.target.trim().is_empty() && !self.target.contains('\0')),
            _ => Ok(()),
        }
    }

    fn build(&self, github: &GitHub, session: &Session) -> Result<RequestBuilder> {
        self.validate()?;
        let number = &self.target;
        let (method, suffix, data) = match self.operation {
            Repos => (Method::GET, "user/repos".into(), None),
            CreateRepo => (
                Method::POST,
                "user/repos".into(),
                Some(json!({"name":self.repo,"description":self.body,"private":!self.public})),
            ),
            Issues => (Method::GET, "issues".into(), None),
            Pulls => (Method::GET, "pulls".into(), None),
            Activity => (Method::GET, "events".into(), None),
            Commits => (Method::GET, "commits".into(), None),
            Branches => (Method::GET, "branches".into(), None),
            Review => (Method::GET, format!("pulls/{number}/files"), None),
            View => (Method::GET, format!("issues/{number}"), None),
            Comments => (Method::GET, format!("issues/{number}/comments"), None),
            Compare if self.single_commit() => (Method::GET, "commits".into(), None),
            Compare => (Method::GET, "compare".into(), None),
            Issue => (
                Method::POST,
                "issues".into(),
                Some(json!({"title":self.title,"body":self.body})),
            ),
            Pull => (
                Method::POST,
                "pulls".into(),
                Some(
                    json!({"title":self.title,"body":self.body,"head":self.head,"base":self.base}),
                ),
            ),
            Comment => (
                Method::POST,
                format!("issues/{number}/comments"),
                Some(json!({"body":self.body})),
            ),
            Close | Reopen => (
                Method::PATCH,
                format!("issues/{number}"),
                Some(json!({"state":if self.operation==Close{"closed"}else{"open"}})),
            ),
            Edit => {
                let original = self
                    .original
                    .as_ref()
                    .ok_or(GitHubError::InvalidOperation)?;
                let mut changes = json!({});
                if self.title != original.title {
                    changes["title"] = json!(self.title);
                }
                if self.body != original.body {
                    changes["body"] = json!(self.body);
                }
                (Method::PATCH, format!("issues/{number}"), Some(changes))
            }
            Merge => (
                Method::PUT,
                format!("pulls/{number}/merge"),
                Some(json!({"merge_method":"merge","sha":self.head.to_ascii_lowercase()})),
            ),
            Approve | RequestChanges => (
                Method::POST,
                format!("pulls/{number}/reviews"),
                Some(json!({
                    "event":if self.operation==Approve{"APPROVE"}else{"REQUEST_CHANGES"},
                    "body":self.body,"commit_id":self.head.to_ascii_lowercase()
                })),
            ),
            _ => return Err(GitHubError::InvalidOperation),
        };
        let path = if matches!(self.operation, Repos | CreateRepo) {
            suffix
        } else {
            format!("repos/{}/{suffix}", self.repo)
        };
        let mut url = Url::parse(&format!("https://api.github.com/{path}"))
            .map_err(|_| GitHubError::InvalidOperation)?;
        if self.operation == Compare {
            let revision = if self.single_commit() {
                self.head.clone()
            } else {
                format!("{}...{}", self.base, self.head)
            };
            url.path_segments_mut()
                .map_err(|_| GitHubError::InvalidOperation)?
                .push(&revision);
        }
        if self.operation.paged() || self.single_commit() {
            url.query_pairs_mut()
                .append_pair("per_page", "30")
                .append_pair("page", &self.page.max(1).to_string());
        }
        if matches!(self.operation, Issues | Pulls) {
            url.query_pairs_mut().append_pair("state", "all");
        }
        if self.operation == Repos {
            url.query_pairs_mut().append_pair("sort", "updated");
        }
        let mut request = github.repository_api(method, url, session);
        if let Some(data) = data {
            request = request
                .header("Content-Type", "application/json")
                .body(data.to_string());
        }
        Ok(request)
    }
}

fn text<'a>(v: &'a Value, pointer: &str) -> &'a str {
    v.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}
fn number(v: &Value, pointer: &str) -> u64 {
    v.pointer(pointer).and_then(Value::as_u64).unwrap_or(0)
}
fn limit(value: &str, max: usize) -> String {
    if value.len() > max {
        format!(
            "{}\n… [truncated]",
            &value[..value.floor_char_boundary(max)]
        )
    } else {
        value.to_owned()
    }
}
fn commit_row(v: &Value) -> Result<RepositoryRow> {
    let sha = text(v, "/sha");
    if !commit_sha(sha) {
        return Err(GitHubError::Response);
    }
    Ok(RepositoryRow {
        key: sha.into(),
        title: limit(
            text(v, "/commit/message")
                .lines()
                .next()
                .unwrap_or("Commit"),
            512,
        ),
        detail: format!(
            "{}  ·  {}  ·  {}",
            &sha[..10],
            limit(text(v, "/commit/author/name"), 256),
            text(v, "/commit/author/date"),
        ),
        ..Default::default()
    })
}

fn decode(op: Operation, body: Value) -> Result<Vec<RepositoryRow>> {
    let mut items = vec![];
    if op == Compare && body.get("sha").is_some() {
        items.push(commit_row(&body)?);
    } else if op == Compare {
        items.push(RepositoryRow {
            key: String::new(),
            title: format!(
                "{}  ·  {} ahead  ·  {} behind",
                text(&body, "/status"),
                number(&body, "/ahead_by"),
                number(&body, "/behind_by")
            ),
            detail: format!("{} commits", number(&body, "/total_commits")),
            ..Default::default()
        });
    }
    let values: &[Value] = if op == Compare {
        body["files"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
    } else if op.paged() {
        body.as_array().ok_or(GitHubError::Response)?
    } else {
        std::slice::from_ref(&body)
    };
    for v in values.iter().take(300) {
        let (key, title, detail, pull) = match op {
            Repos | CreateRepo => {
                let repo = text(v, "/full_name");
                if !valid_repo(repo) {
                    return Err(GitHubError::Response);
                }
                (
                    repo.into(),
                    repo.into(),
                    format!(
                        "{}  ·  {}  ·  {}",
                        if v["private"] == true {
                            "Private"
                        } else {
                            "Public"
                        },
                        text(v, "/default_branch"),
                        text(v, "/description")
                    ),
                    false,
                )
            }
            Branches => (
                text(v, "/name").into(),
                text(v, "/name").into(),
                limit(text(v, "/commit/sha"), 12),
                false,
            ),
            Commits => {
                items.push(commit_row(v)?);
                continue;
            }
            Activity => (
                String::new(),
                format!("{}  ·  {}", text(v, "/actor/login"), text(v, "/type")),
                text(v, "/created_at").into(),
                false,
            ),
            Review | Compare => (
                String::new(),
                format!(
                    "{}   +{} −{}",
                    text(v, "/filename"),
                    number(v, "/additions"),
                    number(v, "/deletions")
                ),
                if v["patch"].is_string() {
                    text(v, "/patch").into()
                } else {
                    "No inline patch available.".into()
                },
                false,
            ),
            Comment | Comments | Approve | RequestChanges => (
                String::new(),
                format!(
                    "{}   {}  {}",
                    text(v, "/user/login"),
                    text(v, "/state"),
                    text(v, "/created_at")
                ),
                text(v, "/body").into(),
                false,
            ),
            Merge => {
                if v["merged"] != true {
                    return Err(GitHubError::Conflict);
                }
                (
                    String::new(),
                    "Pull request merged".into(),
                    text(v, "/sha").into(),
                    false,
                )
            }
            _ => {
                let pull = matches!(op, Pulls | Pull | Review) || v.get("pull_request").is_some();
                let id = number(v, "/number");
                if id == 0 {
                    return Err(GitHubError::Response);
                }
                (
                    id.to_string(),
                    format!("#{id}   {}", text(v, "/title")),
                    format!(
                        "{}   ·   {}   ·   @{}\n{}",
                        if pull { "Pull request" } else { "Issue" },
                        text(v, "/state"),
                        text(v, "/user/login"),
                        text(v, "/body")
                    ),
                    pull,
                )
            }
        };
        items.push(RepositoryRow {
            key,
            title: limit(&title, 512),
            detail: limit(
                &detail,
                if matches!(op, Issues | Pulls) {
                    350
                } else {
                    32768
                },
            ),
            pull,
            pull_request: None,
            content: matches!(op, View | Edit).then(|| IssueContent::read(v)),
            file: matches!(op, Review | Compare).then(|| ChangedFile {
                path: limit(text(v, "/filename"), 512),
                previous_path: v["previous_filename"].as_str().map(|v| limit(v, 512)),
                status: limit(text(v, "/status"), 32),
                additions: number(v, "/additions"),
                deletions: number(v, "/deletions"),
            }),
        });
    }
    Ok(items)
}

fn pull_details(body: &Value, target: &str) -> Result<RepositoryRow> {
    let base_sha = text(body, "/base/sha");
    let head_sha = text(body, "/head/sha");
    let id = number(body, "/number");
    if target.parse::<u64>().ok() != Some(id) || !commit_sha(base_sha) || !commit_sha(head_sha) {
        return Err(GitHubError::Response);
    }
    let branch = |which: &str| {
        let label = text(body, &format!("/{which}/label"));
        let branch = text(body, &format!("/{which}/ref"));
        limit(if label.is_empty() { branch } else { label }, 240)
    };
    Ok(RepositoryRow {
        key: id.to_string(),
        title: format!("#{id}   {}", limit(text(body, "/title"), 256)),
        detail: limit(text(body, "/body"), 32768),
        content: Some(IssueContent::read(body)),
        pull: true,
        pull_request: Some(PullRequest {
            base: branch("base"),
            base_sha: base_sha.to_ascii_lowercase(),
            head: branch("head"),
            head_sha: head_sha.to_ascii_lowercase(),
            changed_files: number(body, "/changed_files"),
            additions: number(body, "/additions"),
            deletions: number(body, "/deletions"),
            draft: body["draft"] == true,
            merged: body["merged"] == true,
            open: body["state"] == "open",
        }),
        file: None,
    })
}

impl GitHub {
    fn repository_api(&self, method: Method, url: Url, session: &Session) -> RequestBuilder {
        self.client
            .request(method, url)
            .bearer_auth(session.0.expose())
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
    }

    async fn pull(&self, session: &Session, request: &RepositoryRequest) -> Result<RepositoryRow> {
        let url = Url::parse(&format!(
            "https://api.github.com/repos/{}/pulls/{}",
            request.repo, request.target
        ))
        .map_err(|_| GitHubError::InvalidOperation)?;
        let value = self
            .json(
                self.repository_api(Method::GET, url, session),
                512 * 1024,
                false,
            )
            .await?;
        pull_details(&value, &request.target)
    }

    pub async fn repositories(
        &self,
        session: &Session,
        request: &RepositoryRequest,
    ) -> Result<Vec<RepositoryRow>> {
        let builder = request.build(self, session)?;
        let op = request.operation;
        self.cancellable(async {
            if op == Edit {
                // Recheck just the fields the user is changing. GitHub's
                // issue endpoint also handles pull request titles and bodies.
                let load = RepositoryRequest {
                    operation: View,
                    repo: request.repo.clone(),
                    target: request.target.clone(),
                    ..Default::default()
                };
                let current: Value = self
                    .json(load.build(self, session)?, 512 * 1024, false)
                    .await?;
                if Some(number(&current, "/number")) != request.target.parse().ok()
                    || !current["title"].is_string()
                    || !current
                        .get("body")
                        .is_some_and(|v| v.is_null() || v.is_string())
                {
                    return Err(GitHubError::Response);
                }
                let original = request
                    .original
                    .as_ref()
                    .ok_or(GitHubError::InvalidOperation)?;
                let current = IssueContent::read(&current);
                if (request.title != original.title && current.title != original.title)
                    || (request.body != original.body && current.body != original.body)
                {
                    return Err(GitHubError::IssueChanged);
                }
            }
            if op.needs_review_commit() {
                let current = self.pull(session, request).await?;
                let current = current.pull_request.ok_or(GitHubError::Response)?;
                if !current.head_sha.eq_ignore_ascii_case(&request.head)
                    || !current.base_sha.eq_ignore_ascii_case(&request.base)
                    || !current.open
                    || current.merged
                    || (op == Merge && current.draft)
                {
                    return Err(GitHubError::PullChanged);
                }
            }
            // The files endpoint follows the current PR. Check both revisions
            // across the fetch before presenting its patches as reviewed.
            let before = if op == Review {
                Some(self.pull(session, request).await?)
            } else {
                None
            };
            let response: Value = self.json(builder, 4 * 1024 * 1024, false).await?;
            if request.single_commit() {
                let sha = text(&response, "/sha");
                if !commit_sha(sha)
                    || (commit_sha(&request.head) && !request.head.eq_ignore_ascii_case(sha))
                {
                    return Err(GitHubError::Response);
                }
            }
            let mut rows = decode(op, response)?;
            if op == View && rows.first().is_some_and(|row| row.pull) {
                return Ok(vec![self.pull(session, request).await?]);
            }
            if let Some(before) = before {
                let after = self.pull(session, request).await?;
                let before = before.pull_request.ok_or(GitHubError::Response)?;
                let current = after.pull_request.as_ref().ok_or(GitHubError::Response)?;
                if current.base_sha != before.base_sha || current.head_sha != before.head_sha {
                    return Err(GitHubError::PullChanged);
                }
                rows.insert(0, after);
            }
            Ok(rows)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_origin_changes_bad_refs_and_non_numeric_issue_ids() {
        let mut req = RepositoryRequest {
            operation: View,
            repo: "owner/repo".into(),
            target: "12".into(),
            ..Default::default()
        };
        assert!(req.validate().is_ok());
        for target in ["1/../../me", "-1", "0", "1?x=1"] {
            req.target = target.into();
            assert!(req.validate().is_err());
        }
        for repo in [
            "owner/..",
            "https://example.org",
            "org/repo/other",
            "org/repo?q",
            "org/a%2Fb",
            "org/repo#x",
        ] {
            assert!(!valid_repo(repo));
        }
        for name in ["-x", "../x", "bad..ref", "a b", "x\0y"] {
            assert!(!reference(name));
        }
        assert!(reference("feature/new"));
    }
    #[test]
    fn issue_lists_distinguish_pull_requests_and_preserve_review_patches() {
        let rows = decode(
            Issues,
            json!([{"number":1,"title":"One"},{"number":2,"title":"Two","pull_request":{}}]),
        )
        .unwrap();
        assert!(!rows[0].pull && rows[1].pull);
        let diff = decode(
            Review,
            json!([{"filename":"file","additions":1,"patch":"+hello"}]),
        )
        .unwrap();
        assert_eq!(diff[0].detail, "+hello");
    }
}
