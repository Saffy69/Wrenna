use super::*;
use forge_common::{ForgeError, ForgeResult};
use forge_storage::{KeychainStore, SecretValue};
use parking_lot::Mutex;
use reqwest::Request;
use serde_json::json;
use std::sync::Arc;
use tokio::time::Instant;

fn fixture(handler: impl Fn(Request) -> Response + Send + Sync + 'static) -> GitHub {
    let mut api = GitHub::new(CancellationToken::new()).unwrap();
    api.send = Box::new(move |request| {
        let response = handler(request.build().unwrap());
        Box::pin(async move { Ok(response) })
    });
    api
}

fn reply(status: u16, body: impl ToString) -> Response {
    http::Response::builder()
        .status(status)
        .body(body.to_string())
        .unwrap()
        .into()
}

fn prompt() -> Response {
    reply(
        200,
        json!({
            "verification_uri": VERIFICATION_URL, "user_code": "ABCD-WXYZ",
            "device_code": "synthetic-device", "expires_in": 900, "interval": 5
        }),
    )
}

#[tokio::test(start_paused = true)]
async fn device_flow_obeys_intervals_and_keeps_secrets_out_of_debug_and_the_url() {
    let start = Instant::now();
    let api = fixture(move |request| {
        assert_eq!(request.method(), "POST");
        assert_eq!(request.url().host_str(), Some("github.com"));
        assert!(request.url().query().is_none());
        assert!(request.headers().get("authorization").is_none());
        let form = std::str::from_utf8(request.body().unwrap().as_bytes().unwrap()).unwrap();
        if request.url().path() == "/login/device/code" {
            assert_eq!(form, "client_id=Iv1.example");
            return prompt();
        }
        assert_eq!(request.url().path(), "/login/oauth/access_token");
        assert!(form.contains("device_code=synthetic-device"));
        assert!(form.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"));
        match start.elapsed().as_secs() {
            5 => reply(200, json!({"error":"authorization_pending"})),
            10 => reply(200, json!({"error":"slow_down"})),
            20 => reply(400, json!({"error":"slow_down", "interval":18})),
            38 => reply(
                200,
                json!({"access_token":"synthetic-access", "token_type":"bearer"}),
            ),
            other => panic!("unexpected poll after {other}s"),
        }
    });
    let prompt = api.begin_sign_in(" Iv1.example ").await.unwrap();
    assert_eq!(prompt.user_code(), "ABCD-WXYZ");
    assert!(!format!("{prompt:?}").contains("ABCD-WXYZ"));
    assert!(!format!("{prompt:?}").contains("synthetic-device"));
    let session = api.authorize(prompt).await.unwrap();
    assert_eq!(start.elapsed().as_secs(), 38);
    assert!(!format!("{session:?}").contains("synthetic-access"));
}

#[tokio::test(start_paused = true)]
async fn cancellation_and_expiry_stop_in_flight_polls() {
    for cancel in [true, false] {
        let mut api = fixture(|_| prompt());
        let prompt = api.begin_sign_in("example").await.unwrap();
        let token = api.cancel.clone();
        api.send = Box::new(move |_| {
            if cancel {
                token.cancel();
            }
            Box::pin(std::future::pending())
        });
        let start = Instant::now();
        let error = api.authorize(prompt).await.unwrap_err();
        if cancel {
            assert_eq!(error, GitHubError::Cancelled);
            assert_eq!(start.elapsed().as_secs(), 5);
        } else {
            assert_eq!(error, GitHubError::Expired);
            assert_eq!(start.elapsed().as_secs(), 900);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn cancellation_before_requests_and_before_the_next_poll() {
    let api = fixture(|request| {
        assert_eq!(request.url().path(), "/login/device/code");
        prompt()
    });
    let prompt = api.begin_sign_in("example").await.unwrap();
    let (result, ()) = tokio::join!(api.authorize(prompt), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        api.cancel.cancel();
    });
    assert_eq!(result.unwrap_err(), GitHubError::Cancelled);
    assert_eq!(
        api.lookup("example").await.unwrap_err(),
        GitHubError::Cancelled
    );
}

#[tokio::test(start_paused = true)]
async fn oauth_rejections_do_not_echo_server_text() {
    for (error, expected) in [
        ("access_denied", GitHubError::Denied),
        ("incorrect_client_credentials", GitHubError::InvalidClient),
        ("device_flow_disabled", GitHubError::DeviceFlowDisabled),
        ("expired_token", GitHubError::Expired),
        ("unknown", GitHubError::Response),
    ] {
        let api = fixture(move |r| {
            if r.url().path() == "/login/device/code" {
                prompt()
            } else {
                reply(
                    200,
                    json!({"error": error, "error_description":"must-not-echo"}),
                )
            }
        });
        let prompt = api.begin_sign_in("example").await.unwrap();
        let failure = api.authorize(prompt).await.unwrap_err();
        assert_eq!(failure, expected);
        assert!(!failure.to_string().contains("must-not-echo"));
    }
    let api = fixture(|_| {
        reply(
            200,
            json!({
                "verification_uri":"https://example.invalid/", "expires_in":10,
                "user_code":"ABCD", "device_code":"code"
            }),
        )
    });
    assert_eq!(
        api.begin_sign_in("example").await.unwrap_err(),
        GitHubError::Response
    );
}

#[tokio::test]
async fn signed_in_data_is_public_only_with_dated_sorted_history_and_safe_links() {
    let api = fixture(|request| {
        let url = request.url();
        if url.host_str() == Some("avatars.githubusercontent.com") {
            assert_eq!(url.path(), "/u/7");
            assert!(request.headers().get("authorization").is_none());
            return reply(200, "not an image");
        }
        assert_eq!(url.host_str(), Some("api.github.com"));
        assert_eq!(request.headers()["authorization"], "Bearer synthetic");
        assert!(request.headers()["authorization"].is_sensitive());
        match url.path() {
            "/user" => reply(
                200,
                json!({
                    "id":7, "login":"example", "name":"Example", "followers":0, "following":3,
                    "public_repos":2, "location":null, "created_at":"2024-02-29T09:30:00Z",
                    "avatar_url":"https://example.invalid/u/7"
                }),
            ),
            "/users/example/events/public" => reply(
                200,
                json!([
                    {"created_at":"2026-01-01T10:00:00Z", "repo":{"name":"example/app"},
                     "type":"PushEvent", "payload":{"ref":"refs/heads/main"}},
                    {"created_at":"2026-01-02T10:00:00Z", "repo":{"name":"example/app"},
                     "type":"IssuesEvent", "payload":{"action":"opened", "issue":{
                         "number":7, "title":"Fix\n\u{202e} crash", "html_url":"file:///invalid"
                     }}},
                    {"created_at":"invalid", "repo":{"name":"example/app"}, "type":"PushEvent"},
                    {"created_at":"2026-01-02T10:00:00Z", "repo":{"name":"example/.."}, "type":"PushEvent"},
                    {"created_at":"2026-01-02T10:00:00Z", "repo":{"name":"example/app"}, "type":"PushEvent", "public":false}
                ]),
            ),
            "/users/example/repos" => reply(
                200,
                json!([
                    {"private":false, "name":"app", "language":"Rust", "stargazers_count":3},
                    {"private":true, "name":"internal"}, {"private":false, "name":".."}
                ]),
            ),
            _ => panic!("unexpected path"),
        }
    });
    let profile = api
        .me(&Session(Arc::new(SecretValue::new("synthetic"))))
        .await
        .unwrap();
    assert_eq!(profile.source, Source::SignedIn);
    assert_eq!(profile.url(), "https://github.com/example");
    assert_eq!(profile.followers, Some(0));
    assert_eq!(profile.public_repos, Some(2));
    assert_eq!(
        profile.joined.unwrap().date_naive().to_string(),
        "2024-02-29"
    );
    assert!(profile.avatar.is_none());
    let events = profile.events.unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].title, "Opened issue #7 · Fix crash");
    assert_eq!(events[0].url, "https://github.com/example/app/issues/7");
    assert_eq!(events[1].title, "Pushed to main");
    let repos = profile.repositories.unwrap();
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0].stars, Some(3));
}

#[tokio::test]
async fn public_lookup_never_sends_auth_and_optional_endpoints_can_fail() {
    let api = fixture(|request| {
        assert!(request.headers().get("authorization").is_none());
        match request.url().path() {
            "/users/example" => reply(200, json!({"login":"Example", "bio":null})),
            "/users/Example/events/public" => http::Response::builder()
                .status(403)
                .header("x-ratelimit-remaining", "0")
                .body("")
                .unwrap()
                .into(),
            "/users/Example/repos" => reply(200, "[]"),
            _ => panic!("unexpected path"),
        }
    });
    let profile = api.lookup(" @example ").await.unwrap();
    assert_eq!(profile.source, Source::Public);
    assert_eq!(profile.followers, None);
    assert_eq!(profile.events.unwrap_err(), GitHubError::RateLimited);
    assert!(profile.repositories.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_input_and_bad_or_oversized_responses_are_rejected() {
    let api = fixture(|_| panic!("invalid input must not cause a request"));
    for invalid in ["", "/", "example?name", "../path", "use r", "a\nb"] {
        assert_eq!(
            api.lookup(invalid).await.unwrap_err(),
            GitHubError::InvalidUsername
        );
    }
    assert_eq!(
        api.begin_sign_in("bad/id").await.unwrap_err(),
        GitHubError::InvalidClient
    );
    for (status, error) in [
        (401, GitHubError::InvalidSession),
        (403, GitHubError::Forbidden),
        (404, GitHubError::NotFound),
        (429, GitHubError::RateLimited),
        (302, GitHubError::Response),
        (200, GitHubError::Response),
    ] {
        let api = fixture(move |_| reply(status, "must-not-echo"));
        assert_eq!(api.lookup("example").await.unwrap_err(), error);
    }
    let api = fixture(|_| reply(200, " ".repeat(66000)));
    assert_eq!(
        api.body(api.client.get(VERIFICATION_URL), 65536, false)
            .await
            .unwrap_err(),
        GitHubError::Response
    );
}

#[derive(Default)]
struct FakeKeychain(Mutex<Option<SecretValue>>);

impl KeychainStore for FakeKeychain {
    fn set_secret(&self, account: &str, secret: &SecretValue) -> ForgeResult<()> {
        assert_eq!(account, "github.com/forge-profile");
        *self.0.lock() = Some(secret.clone());
        Ok(())
    }

    fn get_secret(&self, account: &str) -> ForgeResult<Option<SecretValue>> {
        assert_eq!(account, "github.com/forge-profile");
        Ok(self.0.lock().clone())
    }

    fn delete_secret(&self, account: &str) -> ForgeResult<()> {
        assert_eq!(account, "github.com/forge-profile");
        self.0.lock().take();
        Ok(())
    }
}

#[tokio::test]
async fn optional_store_uses_one_entry_and_sign_out_removes_it() {
    let store = SessionStore(Arc::new(tokio::sync::Mutex::new(Box::new(
        FakeKeychain::default(),
    ))));
    assert!(store.restore().await.unwrap().is_none());
    let session = Session(Arc::new(SecretValue::new("synthetic")));
    store.save(&session).await.unwrap();
    assert_eq!(store.restore().await.unwrap().unwrap().0, session.0);
    store.forget().await.unwrap();
    assert!(store.restore().await.unwrap().is_none());
    store
        .save(&Session(Arc::new(SecretValue::new("bad\nvalue"))))
        .await
        .unwrap();
    assert_eq!(
        store.restore().await.unwrap_err(),
        GitHubError::InvalidSession
    );
    let error = store
        .keychain::<()>(|_| Err(ForgeError::Keychain("must-not-echo".into())))
        .await
        .unwrap_err();
    assert_eq!(error, GitHubError::Keychain);
}

#[tokio::test]
async fn a_revoked_authorization_invalidates_the_whole_snapshot() {
    let api = fixture(|request| match request.url().path() {
        "/user" => reply(200, json!({"login":"example"})),
        "/users/example/repos" => reply(401, "expired"),
        _ => reply(200, "[]"),
    });
    let session = Session(Arc::new(SecretValue::new("synthetic")));
    assert_eq!(
        api.me(&session).await.unwrap_err(),
        GitHubError::InvalidSession
    );
}

#[tokio::test]
async fn repository_scope_is_separate_and_requests_are_origin_bound() {
    let api = fixture(|req| {
        if req.url().host_str() == Some("github.com") {
            let form = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
            assert_eq!(form, "client_id=Iv1.example&scope=repo");
            return prompt();
        }
        assert_eq!(req.url().host_str(), Some("api.github.com"));
        assert_eq!(req.headers()["authorization"], "Bearer fixture-only");
        assert!(!req.url().as_str().contains("fixture-only"));
        assert_eq!(req.method(), "POST");
        assert_eq!(req.url().path(), "/repos/owner/project/pulls");
        let body: serde_json::Value =
            serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(body["head"], "feature/ui");
        reply(201, json!({"title":"Update","number":27}))
    });
    api.begin_repository_sign_in("Iv1.example").await.unwrap();
    let session = Session(Arc::new(SecretValue::new("fixture-only")));
    let result = api
        .repositories(
            &session,
            &RepositoryRequest {
                operation: Operation::Pull,
                repo: "owner/project".into(),
                head: "feature/ui".into(),
                base: "main".into(),
                title: "Update".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(result[0].key, "27");
    assert!(result[0].pull);
}
