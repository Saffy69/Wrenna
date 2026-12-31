//! GitHub.com profiles and OAuth device authorization. Run on AsyncRuntimeBridge.
//! Anonymous lookups never read the keychain. Only SessionStore::save writes to it.
mod auth;
mod profile;
mod repositories;
mod transfer;
pub use repositories::{
    ChangedFile, IssueContent, Operation, PullRequest, RepositoryRequest, RepositoryRow,
};
pub use transfer::{local_branch_tip, local_compare, local_history, origin, transfer};

pub use auth::{DevicePrompt, Session, SessionStore, VERIFICATION_URL, configured_client_id};
pub use profile::{Activity, ActivityKind, Profile, Repository, RepositoryAccess, Source};
pub use tokio_util::sync::CancellationToken;

use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

type Result<T> = std::result::Result<T, GitHubError>;

// Never include raw server messages, transport errors, URLs or keychain diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GitHubError {
    #[error("Enter a GitHub username, for example octocat.")]
    InvalidUsername,
    #[error("Check the repository, branch, issue number and required fields.")]
    InvalidOperation,
    #[error("Change the title or description before reviewing the edit.")]
    UnchangedIssue,
    #[error(
        "Someone changed a field you edited. Copy your draft, then reopen Edit title and body to load the latest version."
    )]
    IssueChanged,
    #[error("GitHub could not apply this change. Refresh and check the details.")]
    Conflict,
    #[error("The pull request changed during review. Reload the changed files before continuing.")]
    PullChanged,
    #[error("Enter the full base and head commit SHAs from the pull request review.")]
    MissingReviewCommit,
    #[error("Enter the public client ID of a GitHub app with device flow enabled.")]
    InvalidClient,
    #[error("Enable device flow in the GitHub app settings.")]
    DeviceFlowDisabled,
    #[error("GitHub sign-in was declined.")]
    Denied,
    #[error("The code expired. Start GitHub sign-in again.")]
    Expired,
    #[error("This GitHub session is no longer valid. Sign in again.")]
    InvalidSession,
    #[error("GitHub could not find this resource or you do not have access.")]
    NotFound,
    #[error("GitHub is limiting requests. Try again later.")]
    RateLimited,
    #[error("GitHub refused this request. Check the app’s access.")]
    Forbidden,
    #[error("GitHub returned an unexpected response. Try again later.")]
    Response,
    #[error("Could not reach GitHub. Check your connection and try again.")]
    Network,
    #[error("GitHub took too long to respond. Try again.")]
    Timeout,
    #[error("Cancelled")]
    Cancelled,
    #[error("Could not access the system keychain. Unlock it and try again.")]
    Keychain,
}

// Tests substitute a response at the transport boundary, exercising the real
// request builders, limits, protocol state machine and decoding without a socket.
type SendRequest = dyn Fn(RequestBuilder) -> Pin<Box<dyn Future<Output = reqwest::Result<Response>> + Send>>
    + Send
    + Sync;

pub struct GitHub {
    client: Client,
    send: Box<SendRequest>,
    cancel: CancellationToken,
}

impl GitHub {
    /// Construct inside a background task. Loading the system trust store may block.
    /// A cancellation token can cover the whole flow including the initial request.
    pub fn new(cancel: CancellationToken) -> Result<Self> {
        let client = Client::builder()
            .user_agent(concat!("Wrenna/", env!("CARGO_PKG_VERSION")))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| GitHubError::Network)?;
        Ok(Self {
            client,
            send: Box::new(|request| Box::pin(request.send())),
            cancel,
        })
    }

    async fn cancellable<T>(&self, task: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(GitHubError::Cancelled),
            result = task => result,
        }
    }

    async fn body(&self, request: RequestBuilder, limit: usize, oauth: bool) -> Result<Vec<u8>> {
        self.body_with_headers(request, limit, oauth)
            .await
            .map(|(body, _)| body)
    }

    async fn body_with_headers(
        &self,
        request: RequestBuilder,
        limit: usize,
        oauth: bool,
    ) -> Result<(Vec<u8>, reqwest::header::HeaderMap)> {
        let mut response = (self.send)(request).await.map_err(transport_error)?;
        match response.status() {
            StatusCode::OK => (),
            StatusCode::CREATED | StatusCode::ACCEPTED | StatusCode::NO_CONTENT if !oauth => (),
            StatusCode::CONFLICT
            | StatusCode::UNPROCESSABLE_ENTITY
            | StatusCode::METHOD_NOT_ALLOWED
                if !oauth =>
            {
                return Err(GitHubError::Conflict);
            }
            // OAuth can return the same structured error with HTTP 400 or 200.
            StatusCode::BAD_REQUEST if oauth => (),
            StatusCode::UNAUTHORIZED if oauth => return Err(GitHubError::InvalidClient),
            StatusCode::UNAUTHORIZED => return Err(GitHubError::InvalidSession),
            StatusCode::TOO_MANY_REQUESTS => return Err(GitHubError::RateLimited),
            StatusCode::FORBIDDEN => {
                let headers = response.headers();
                return Err(
                    if headers.contains_key("retry-after")
                        || headers
                            .get("x-ratelimit-remaining")
                            .is_some_and(|v| v == "0")
                    {
                        GitHubError::RateLimited
                    } else {
                        GitHubError::Forbidden
                    },
                );
            }
            StatusCode::NOT_FOUND if !oauth => return Err(GitHubError::NotFound),
            _ => return Err(GitHubError::Response),
        }

        if response
            .content_length()
            .is_some_and(|len| len > limit as u64)
        {
            return Err(GitHubError::Response);
        }
        let headers = response.headers().clone();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if chunk.len() > limit - body.len() {
                return Err(GitHubError::Response);
            }
            body.extend_from_slice(&chunk);
        }
        Ok((body, headers))
    }

    async fn json<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        limit: usize,
        oauth: bool,
    ) -> Result<T> {
        let bytes = self.body(request, limit, oauth).await?;
        serde_json::from_slice(&bytes).map_err(|_| GitHubError::Response)
    }
}

fn transport_error(error: reqwest::Error) -> GitHubError {
    if error.is_timeout() {
        GitHubError::Timeout
    } else {
        GitHubError::Network
    }
}

#[cfg(test)]
mod tests;
