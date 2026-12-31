use super::{GitHub, GitHubError, Result, Session};
use chrono::{DateTime, Utc};
use reqwest::RequestBuilder;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    SignedIn,
    Public,
}

/// OAuth scope returned by GitHub for the verified account.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RepositoryAccess {
    #[default]
    Profile,
    Public,
    Private,
}

impl RepositoryAccess {
    fn resolve(headers: &reqwest::header::HeaderMap) -> Self {
        let mut access = Self::Profile;
        for scope in headers
            .get_all("x-oauth-scopes")
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .map(str::trim)
        {
            match scope {
                "repo" => return Self::Private,
                "public_repo" => access = Self::Public,
                _ => (),
            }
        }
        access
    }
}

/// A snapshot of public data. A successful empty list differs from an unavailable list.
#[derive(Clone, Debug)]
pub struct Profile {
    pub source: Source,
    pub repository_access: RepositoryAccess,
    pub login: String,
    pub name: Option<String>,
    pub bio: Option<String>,
    pub location: Option<String>,
    pub joined: Option<DateTime<Utc>>,
    pub public_repos: Option<u64>,
    pub public_gists: Option<u64>,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub avatar: Option<Vec<u8>>,
    /// Up to 100 recent public GitHub events, newest first. Not a contribution count.
    pub events: Result<Vec<Activity>>,
    /// Up to six public repositories owned by this account, sorted by push date.
    pub repositories: Result<Vec<Repository>>,
    pub fetched_at: DateTime<Utc>,
}

impl Profile {
    pub fn url(&self) -> String {
        format!("https://github.com/{}", self.login)
    }
}

#[derive(Clone, Debug)]
pub struct Repository {
    pub name: String,
    pub url: String,
    pub language: Option<String>,
    pub stars: Option<u64>,
    pub forks: Option<u64>,
    pub pushed_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    Push,
    PullRequest,
    Review,
    Issue,
    Comment,
    Star,
    Fork,
    Release,
    Create,
    Delete,
    Other,
}

#[derive(Clone, Debug)]
pub struct Activity {
    pub kind: ActivityKind,
    pub at: DateTime<Utc>,
    pub repository: String,
    pub title: String,
    pub url: String,
}

#[derive(Deserialize)]
struct User {
    id: Option<u64>,
    login: String,
    name: Option<String>,
    bio: Option<String>,
    location: Option<String>,
    created_at: Option<String>,
    public_repos: Option<u64>,
    public_gists: Option<u64>,
    followers: Option<u64>,
    following: Option<u64>,
}

impl GitHub {
    pub async fn me(&self, session: &Session) -> Result<Profile> {
        self.cancellable(self.fetch("user", Some(session))).await
    }

    pub async fn lookup(&self, username: &str) -> Result<Profile> {
        let username = username.trim();
        let username = username.strip_prefix('@').unwrap_or(username);
        if !valid_login(username) || username.contains("--") {
            return Err(GitHubError::InvalidUsername);
        }
        self.cancellable(self.fetch(&format!("users/{username}"), None))
            .await
    }

    fn api(&self, path: &str, session: Option<&Session>) -> RequestBuilder {
        let request = self
            .client
            .get(format!("https://api.github.com/{path}"))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        match session {
            Some(session) => request.bearer_auth(session.0.expose()),
            None => request,
        }
    }

    async fn fetch(&self, path: &str, session: Option<&Session>) -> Result<Profile> {
        let (body, headers) = self
            .body_with_headers(self.api(path, session), 64 * 1024, false)
            .await?;
        let user: User = serde_json::from_slice(&body).map_err(|_| GitHubError::Response)?;
        let repository_access = if session.is_some() {
            RepositoryAccess::resolve(&headers)
        } else {
            RepositoryAccess::Profile
        };
        if !valid_login(&user.login) {
            return Err(GitHubError::Response);
        }
        let login = &user.login;
        let events = self.api(
            &format!("users/{login}/events/public?per_page=100"),
            session,
        );
        let repos = self.api(
            &format!("users/{login}/repos?type=owner&sort=pushed&direction=desc&per_page=6"),
            session,
        );
        let (events, repositories, avatar) = tokio::join!(
            self.json::<Vec<Value>>(events, 4 * 1024 * 1024, false),
            self.json::<Vec<Value>>(repos, 512 * 1024, false),
            self.avatar(user.id),
        );
        if session.is_some()
            && (matches!(events, Err(GitHubError::InvalidSession))
                || matches!(repositories, Err(GitHubError::InvalidSession)))
        {
            return Err(GitHubError::InvalidSession);
        }

        Ok(Profile {
            source: if session.is_some() {
                Source::SignedIn
            } else {
                Source::Public
            },
            repository_access,
            name: user.name.as_deref().and_then(|v| text(v, 80)),
            bio: user.bio.as_deref().and_then(|v| text(v, 180)),
            location: user.location.as_deref().and_then(|v| text(v, 80)),
            joined: user.created_at.and_then(|v| v.parse().ok()),
            public_repos: user.public_repos,
            public_gists: user.public_gists,
            followers: user.followers,
            following: user.following,
            events: events.map(|entries| {
                let mut history: Vec<_> = entries.iter().take(100).filter_map(activity).collect();
                history.sort_by_key(|event| std::cmp::Reverse(event.at));
                history
            }),
            repositories: repositories.map(|entries| {
                entries
                    .iter()
                    .take(6)
                    .filter_map(|entry| repository(entry, login))
                    .collect()
            }),
            avatar,
            login: user.login,
            fetched_at: Utc::now(),
        })
    }

    async fn avatar(&self, id: Option<u64>) -> Option<Vec<u8>> {
        // Fixed CDN origin, numeric ID only. Never forward an Authorization header.
        let request = self.client.get(format!(
            "https://avatars.githubusercontent.com/u/{}?s=160",
            id?
        ));
        let bytes = self.body(request, 512 * 1024, false).await.ok()?;
        (bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(b"\xff\xd8\xff"))
            .then_some(bytes)
    }
}

fn valid_login(value: &str) -> bool {
    (1..=39).contains(&value.len())
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_name(value: &str) -> bool {
    (1..=100).contains(&value.len())
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn text(value: &str, limit: usize) -> Option<String> {
    let clean: String = value
        .trim()
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(limit)
        .collect();
    (!clean.is_empty()).then_some(clean)
}

fn repository(entry: &Value, login: &str) -> Option<Repository> {
    let name = entry["name"].as_str()?;
    if !valid_name(name) || entry["private"] != false {
        return None;
    }
    Some(Repository {
        name: name.to_owned(),
        url: format!("https://github.com/{login}/{name}"),
        language: entry["language"].as_str().and_then(|v| text(v, 40)),
        stars: entry["stargazers_count"].as_u64(),
        forks: entry["forks_count"].as_u64(),
        pushed_at: entry["pushed_at"].as_str().and_then(|v| v.parse().ok()),
    })
}

fn activity(entry: &Value) -> Option<Activity> {
    use ActivityKind::*;

    let at = entry["created_at"].as_str()?.parse().ok()?;
    let repository = entry["repo"]["name"].as_str()?;
    let (owner, name) = repository.split_once('/')?;
    if !valid_login(owner) || !valid_name(name) || entry["public"] == false {
        return None;
    }
    let mut url = format!("https://github.com/{repository}");
    let p = &entry["payload"];
    let action = p["action"].as_str().unwrap_or_default();
    let mut subject = |category: &str, verb: &str, noun: &str| {
        let item = &p[category];
        let mut title = format!("{verb} {noun}");
        if let Some(number) = item["number"].as_u64().or_else(|| p["number"].as_u64()) {
            let path = if category == "issue" {
                "issues"
            } else {
                "pull"
            };
            url.push_str(&format!("/{path}/{number}"));
            title.push_str(&format!(" #{number}"));
        }
        if let Some(detail) = item["title"].as_str().and_then(|v| text(v, 96)) {
            title.push_str(&format!(" · {detail}"));
        }
        title
    };
    let (kind, title) = match entry["type"].as_str()? {
        "PushEvent" => {
            if let Some(sha) = p["head"]
                .as_str()
                .filter(|v| v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                url.push_str(&format!("/commit/{sha}"));
            }
            let branch = p["ref"]
                .as_str()
                .and_then(|v| v.strip_prefix("refs/heads/"))
                .and_then(|v| text(v, 80));
            (
                Push,
                branch.map_or_else(|| "Pushed changes".into(), |v| format!("Pushed to {v}")),
            )
        }
        "PullRequestEvent" => {
            let verb = if p["pull_request"]["merged"] == true {
                "Merged"
            } else {
                action_label(action)
            };
            (PullRequest, subject("pull_request", verb, "pull request"))
        }
        "PullRequestReviewEvent" => (Review, subject("pull_request", "Reviewed", "pull request")),
        "PullRequestReviewCommentEvent" => (
            Comment,
            subject("pull_request", "Commented on", "pull request"),
        ),
        "IssuesEvent" => (Issue, subject("issue", action_label(action), "issue")),
        "IssueCommentEvent" => {
            let kind = if p["issue"]["pull_request"].is_object() {
                "pull request"
            } else {
                "issue"
            };
            (Comment, subject("issue", "Commented on", kind))
        }
        "WatchEvent" => (Star, "Starred repository".into()),
        "ForkEvent" => (Fork, "Forked repository".into()),
        "ReleaseEvent" => (Release, "Published release".into()),
        "CreateEvent" | "DeleteEvent" => {
            let (kind, verb) = if entry["type"] == "CreateEvent" {
                (Create, "Created")
            } else {
                (Delete, "Deleted")
            };
            let target = match p["ref_type"].as_str() {
                Some("branch") => "branch",
                Some("tag") => "tag",
                Some("repository") => "repository",
                _ => "reference",
            };
            let reference = p["ref"]
                .as_str()
                .and_then(|v| text(v, 80))
                .unwrap_or_default();
            (
                kind,
                format!("{verb} {target} {reference}").trim_end().to_owned(),
            )
        }
        _ => (Other, "Public activity".into()),
    };
    Some(Activity {
        kind,
        at,
        repository: repository.to_owned(),
        title,
        url,
    })
}

fn action_label(action: &str) -> &'static str {
    match action {
        "closed" => "Closed",
        "opened" => "Opened",
        "reopened" => "Reopened",
        _ => "Updated",
    }
}
