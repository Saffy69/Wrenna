use super::{GitHub, GitHubError, Result};
use forge_storage::{KeychainStore, OsKeychainStore, SecretValue};
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, sleep, timeout_at};

pub const VERIFICATION_URL: &str = "https://github.com/login/device";
const ACCOUNT: &str = "github.com/forge-profile";
const CODE_URL: &str = "https://github.com/login/device/code";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";

/// The desktop app can ship a public ID. Runtime configuration overrides it.
/// An explicit ID can also be passed directly to GitHub::begin_sign_in.
pub fn configured_client_id() -> Option<String> {
    std::env::var("FORGE_GITHUB_CLIENT_ID")
        .ok()
        .filter(|id| !id.trim().is_empty())
        .or_else(|| option_env!("FORGE_GITHUB_CLIENT_ID").map(str::to_owned))
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .or_else(|| Some("Ov23liN5gPtWRlLp8NZ8".to_owned()))
}

/// Opaque, process-local authorization. Drop all handles to sign out locally.
/// Saving and removing a keychain entry are separate, explicit operations.
#[derive(Debug, Clone)]
pub struct Session(pub(super) Arc<SecretValue>);

impl Session {
    fn new(token: SecretValue) -> Result<Self> {
        let value = token.expose();
        if value.is_empty() || value.len() > 512 || !value.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(GitHubError::InvalidSession);
        }
        Ok(Self(Arc::new(token)))
    }
}

/// One FORGE profile entry in the system keychain. Clone this store for background
/// jobs so that a pending save cannot finish after a subsequent sign-out.
#[derive(Clone)]
pub struct SessionStore(pub(super) Arc<tokio::sync::Mutex<Box<dyn KeychainStore>>>);

impl Default for SessionStore {
    fn default() -> Self {
        Self(Arc::new(tokio::sync::Mutex::new(Box::new(
            OsKeychainStore::forge_default(),
        ))))
    }
}

impl SessionStore {
    pub async fn save(&self, session: &Session) -> Result<()> {
        let token = session.0.clone();
        self.keychain(move |store| store.set_secret(ACCOUNT, &token))
            .await
    }

    /// Call GitHub::me to verify the saved authorization before showing an identity.
    pub async fn restore(&self) -> Result<Option<Session>> {
        self.keychain(|store| store.get_secret(ACCOUNT))
            .await?
            .map(Session::new)
            .transpose()
    }

    /// Deletes only FORGE's profile entry. Does not revoke the app on GitHub.
    pub async fn forget(&self) -> Result<()> {
        self.keychain(|store| store.delete_secret(ACCOUNT)).await
    }

    pub(super) async fn keychain<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&dyn KeychainStore) -> forge_common::ForgeResult<T> + Send + 'static,
    ) -> Result<T> {
        let store = self.0.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || operation(store.as_ref()))
            .await
            .map_err(|_| GitHubError::Keychain)?
            .map_err(|_| GitHubError::Keychain)
    }
}

#[derive(Debug)]
pub struct DevicePrompt {
    client_id: String,
    device_code: SecretValue,
    user_code: SecretValue,
    expires: Instant,
    interval: Duration,
}

impl DevicePrompt {
    /// Show this code only to the user and direct them to VERIFICATION_URL.
    pub fn user_code(&self) -> &str {
        self.user_code.expose()
    }

    pub fn remaining(&self) -> Duration {
        self.expires.saturating_duration_since(Instant::now())
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OAuthReply {
    error: Option<String>,
    device_code: Option<String>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
    access_token: Option<String>,
    token_type: Option<String>,
}

impl GitHub {
    async fn oauth(&self, url: &str, params: &[(&str, &str)]) -> Result<OAuthReply> {
        let request = self
            .client
            .post(url)
            .header("Accept", "application/json")
            .form(params);
        let reply: OAuthReply = self.json(request, 16 * 1024, true).await?;
        match reply.error.as_deref() {
            None | Some("authorization_pending" | "slow_down") => Ok(reply),
            Some("access_denied") => Err(GitHubError::Denied),
            Some("expired_token" | "incorrect_device_code") => Err(GitHubError::Expired),
            Some("incorrect_client_credentials" | "invalid_client") => {
                Err(GitHubError::InvalidClient)
            }
            Some("device_flow_disabled") => Err(GitHubError::DeviceFlowDisabled),
            _ => Err(GitHubError::Response),
        }
    }

    /// Initiate only on user action. No OAuth scopes are requested (public data).
    pub async fn begin_sign_in(&self, client_id: &str) -> Result<DevicePrompt> {
        self.begin_flow(client_id, false).await
    }

    /// Repository access is requested only from the dedicated consent action.
    pub async fn begin_repository_sign_in(&self, client_id: &str) -> Result<DevicePrompt> {
        self.begin_flow(client_id, true).await
    }

    async fn begin_flow(&self, client_id: &str, repository: bool) -> Result<DevicePrompt> {
        let id = client_id.trim();
        if !(6..=32).contains(&id.len())
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
        {
            return Err(GitHubError::InvalidClient);
        }
        let start = Instant::now();
        let mut form = vec![("client_id", id)];
        if repository {
            form.push(("scope", "repo"));
        }
        let reply = self.cancellable(self.oauth(CODE_URL, &form)).await?;
        let user_code = reply.user_code.ok_or(GitHubError::Response)?;
        let device_code = reply.device_code.ok_or(GitHubError::Response)?;
        if reply.error.is_some()
            || reply.verification_uri.as_deref() != Some(VERIFICATION_URL)
            || !(1..=3600).contains(&reply.expires_in)
            || !(1..=32).contains(&user_code.len())
            || !user_code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || !(1..=512).contains(&device_code.len())
        {
            return Err(GitHubError::Response);
        }
        Ok(DevicePrompt {
            client_id: id.to_owned(),
            device_code: SecretValue::new(device_code),
            user_code: SecretValue::new(user_code),
            expires: start + Duration::from_secs(reply.expires_in),
            interval: Duration::from_secs(reply.interval.unwrap_or(5).max(1)),
        })
    }

    /// Wait for approval. Cancellation interrupts both timers and in-flight requests.
    /// A successful result is in memory only and has no saved-keychain side effects.
    pub async fn authorize(&self, prompt: DevicePrompt) -> Result<Session> {
        self.cancellable(async {
            timeout_at(prompt.expires, self.poll(prompt))
                .await
                .map_err(|_| GitHubError::Expired)?
        })
        .await
    }

    async fn poll(&self, prompt: DevicePrompt) -> Result<Session> {
        let params = [
            ("client_id", prompt.client_id.as_str()),
            ("device_code", prompt.device_code.expose()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ];
        let mut delay = prompt.interval;
        loop {
            if delay >= prompt.remaining() {
                sleep(prompt.remaining()).await;
                return Err(GitHubError::Expired);
            }
            sleep(delay).await;
            if prompt.remaining().is_zero() {
                return Err(GitHubError::Expired);
            }
            let reply = match self.oauth(TOKEN_URL, &params).await {
                Err(GitHubError::Timeout) => {
                    delay *= 2;
                    continue;
                }
                outcome => outcome?,
            };
            match reply.error.as_deref() {
                Some("authorization_pending") => (),
                Some("slow_down") => {
                    delay += Duration::from_secs(5);
                    delay = delay.max(Duration::from_secs(reply.interval.unwrap_or(0)));
                }
                None if reply
                    .token_type
                    .is_none_or(|kind| kind.eq_ignore_ascii_case("bearer")) =>
                {
                    let token = reply.access_token.ok_or(GitHubError::Response)?;
                    return Session::new(SecretValue::new(token));
                }
                _ => return Err(GitHubError::Response),
            }
        }
    }
}
