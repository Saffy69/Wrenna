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
            "review" => Review,
            "activity" => Activity,
            "commits" => Commits,
            "branches" => Branches,
            "compare" => Compare,
            "create_repo" => CreateRepo,
            "issue" => Issue,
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryRow {
    pub key: String,
    pub title: String,
    pub detail: String,
    pub pull: bool,
}

fn name(value: &str) -> bool {
    (1..=100).contains(&value.len())
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(super) fn valid_repo(value: &str) -> bool {
    value.split_once('/').is_some_and(|(owner, repo)| {
        name(owner) && name(repo) && !owner.contains(['.', '_']) && owner.len() <= 39
    })
}
pub(super) fn reference(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 240
        && !value.starts_with('-')
        && !value.contains('\0')
        && git2::Reference::is_valid_name(&format!("refs/heads/{value}"))
}
fn require(value: bool) -> Result<()> {
    value.then_some(()).ok_or(GitHubError::InvalidOperation)
}

impl RepositoryRequest {
    pub fn validate(&self) -> Result<()> {
        let op = self.operation;
        require(
            self.body.len() <= 60_000
                && self.title.len() <= 256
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
        match op {
            CreateRepo => require(name(&self.repo)),
            Issue | Edit => require(!self.title.trim().is_empty()),
            Pull => require(
                !self.title.trim().is_empty() && reference(&self.head) && reference(&self.base),
            ),
            Comment | RequestChanges => require(!self.body.trim().is_empty()),
            Compare | LocalCompare => require(reference(&self.base) && reference(&self.head)),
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
            Edit => (
                Method::PATCH,
                format!("issues/{number}"),
                Some(json!({"title":self.title,"body":self.body})),
            ),
            Merge => (
                Method::PUT,
                format!("pulls/{number}/merge"),
                Some(json!({"merge_method":"merge"})),
            ),
            Approve | RequestChanges => (
                Method::POST,
                format!("pulls/{number}/reviews"),
                Some(json!({
                    "event":if self.operation==Approve{"APPROVE"}else{"REQUEST_CHANGES"},"body":self.body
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
            url.path_segments_mut()
                .map_err(|_| GitHubError::InvalidOperation)?
                .push(&format!("{}...{}", self.base, self.head));
        }
        if self.operation.paged() {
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
        let mut request = github
            .client
            .request(method, url)
            .bearer_auth(session.0.expose())
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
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
fn decode(op: Operation, body: Value) -> Result<Vec<RepositoryRow>> {
    let mut items = vec![];
    if op == Compare {
        items.push(RepositoryRow {
            key: String::new(),
            title: format!(
                "{}  ·  {} ahead  ·  {} behind",
                text(&body, "/status"),
                number(&body, "/ahead_by"),
                number(&body, "/behind_by")
            ),
            detail: format!("{} commits", number(&body, "/total_commits")),
            pull: false,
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
            Commits => (
                text(v, "/sha").into(),
                text(v, "/commit/message")
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .into(),
                format!(
                    "{}  ·  {}  ·  {}",
                    text(v, "/sha").chars().take(10).collect::<String>(),
                    text(v, "/commit/author/name"),
                    text(v, "/commit/author/date")
                ),
                false,
            ),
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
                let pull = matches!(op, Pulls | Pull) || v.get("pull_request").is_some();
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
        });
    }
    Ok(items)
}

impl GitHub {
    pub async fn repositories(
        &self,
        session: &Session,
        request: &RepositoryRequest,
    ) -> Result<Vec<RepositoryRow>> {
        let builder = request.build(self, session)?;
        let response = self
            .cancellable(self.json(builder, 4 * 1024 * 1024, false))
            .await?;
        decode(request.operation, response)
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
