use crate::{
    Completion, Error, Request, Result,
    agent::{self, Access, Run, Step},
    protocol, valid_model,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Protocol {
    #[default]
    OpenAi,
    Anthropic,
}
impl Protocol {
    pub fn path(self) -> &'static str {
        match self {
            Self::OpenAi => "chat/completions",
            Self::Anthropic => "messages",
        }
    }
}
use reqwest::{
    Client, Response, StatusCode, Url,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use std::{
    env,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::Duration,
};

/// A credential stays bound to one configured base URL. An endpoint chosen in
/// the UI never borrows a token from the environment, even if its URL matches.
#[derive(Clone)]
pub struct Provider {
    base: Url,
    local: bool,
    protocol: Protocol,
    endpoint: String,
    authorization: Option<HeaderValue>,
}

#[derive(Clone)]
pub struct Configured {
    pub provider: Provider,
    pub model: Option<String>,
}

impl Configured {
    /// Look up only FORGE's own launch settings. Call on user request. No
    /// project file, generic SDK key, shell command or OS keychain is used.
    pub fn from_env() -> Result<Option<Self>> {
        let read = |key| match env::var(key) {
            Ok(value) if value.trim().is_empty() => Ok(None),
            Ok(value) => Ok(Some(value)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(_) => Err(Error::Configuration),
        };
        let Some(base) = read("FORGE_AI_BASE_URL")? else {
            return Ok(None);
        };
        Self::from_values(&base, read("FORGE_AI_MODEL")?, read("FORGE_AI_API_KEY")?).map(Some)
    }

    pub(crate) fn from_values(
        base: &str,
        model: Option<String>,
        token: Option<String>,
    ) -> Result<Self> {
        Self::connect(Protocol::OpenAi, base, "chat/completions", model, token)
    }

    /// Relative paths only. No operation can switch origin or forward a
    /// credential after a redirect. Tokens are never attached to a second base.
    pub fn connect(
        protocol: Protocol,
        base: &str,
        endpoint: &str,
        model: Option<String>,
        token: Option<String>,
    ) -> Result<Self> {
        let mut provider = Provider::parse(base)?;
        let path = endpoint.strip_prefix('/').unwrap_or(endpoint);
        if path.len() > 512
            || path.split('/').any(|segment| {
                segment.is_empty()
                    || matches!(segment, "." | "..")
                    || !segment.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':')
                    })
            })
        {
            return Err(Error::Endpoint);
        }
        provider.protocol = protocol;
        provider.endpoint = path.into();
        if model.as_deref().is_some_and(|value| !valid_model(value)) {
            return Err(Error::Model);
        }
        if let Some(token) = token {
            if token.is_empty()
                || token.len() > 4096
                || !token.bytes().all(|c| c.is_ascii_graphic())
            {
                return Err(Error::Configuration);
            }
            let credential = match protocol {
                Protocol::OpenAi => format!("Bearer {token}"),
                Protocol::Anthropic => token,
            };
            let mut value = HeaderValue::from_str(&credential).map_err(|_| Error::Configuration)?;
            value.set_sensitive(true);
            provider.authorization = Some(value);
        }
        Ok(Self { provider, model })
    }
}

fn transport_error(err: reqwest::Error) -> Error {
    if err.is_timeout() {
        Error::Timeout
    } else {
        Error::Connection
    }
}

fn response_status(response: Response) -> Result<Response> {
    match response.status() {
        StatusCode::OK => Ok(response),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Error::Authentication),
        StatusCode::TOO_MANY_REQUESTS => Err(Error::RateLimit),
        status => Err(Error::Http(status.as_u16())),
    }
}

impl Provider {
    pub fn ollama() -> Self {
        Self::parse("http://127.0.0.1:11434/v1").expect("valid Ollama endpoint")
    }

    /// The base includes the API version, e.g. http://127.0.0.1:11434/v1.
    pub fn parse(base: &str) -> Result<Self> {
        if base.len() > 1024
            || !base.is_ascii()
            || base.bytes().any(|c| !c.is_ascii_graphic())
            || base.contains(['@', '?', '#', '\\'])
            || !(base.starts_with("https://") || base.starts_with("http://"))
        {
            return Err(Error::Endpoint);
        }
        let url = Url::parse(base).map_err(|_| Error::Endpoint)?;
        let hostname = url.host_str().ok_or(Error::Endpoint)?;
        let local = hostname == "localhost"
            || hostname
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|addr| addr.is_loopback());
        if (!local && url.scheme() != "https")
            || url.port() == Some(0)
            || !url.username().is_empty()
            || url.password().is_some()
            || url
                .path()
                .trim_end_matches('/')
                .ends_with("/chat/completions")
        {
            return Err(Error::Endpoint);
        }
        Ok(Self {
            base: url,
            local,
            protocol: Protocol::OpenAi,
            endpoint: Protocol::OpenAi.path().into(),
            authorization: None,
        })
    }

    pub fn is_local(&self) -> bool {
        self.local
    }

    pub fn base_url(&self) -> &str {
        self.base.as_str().trim_end_matches('/')
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
    pub fn protocol(&self) -> Protocol {
        self.protocol
    }
    pub fn destination(&self) -> String {
        format!("{}/{}", self.base_url(), self.endpoint)
    }
    pub fn has_key(&self) -> bool {
        self.authorization.is_some()
    }

    fn client(&self) -> Result<Client> {
        let mut builder = Client::builder()
            .user_agent(concat!("Wrenna/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(120))
            .timeout(Duration::from_secs(300));
        if self.local {
            builder = builder.no_proxy().resolve_to_addrs(
                "localhost",
                &[
                    (Ipv4Addr::LOCALHOST, 0).into(),
                    (Ipv6Addr::LOCALHOST, 0).into(),
                ],
            );
        } else {
            builder = builder.https_only(true);
        }
        builder.build().map_err(transport_error)
    }

    fn request(&self, method: reqwest::Method, path: &str) -> Result<reqwest::RequestBuilder> {
        let request = self
            .client()?
            .request(method, format!("{}/{path}", self.base_url()));
        let request = if self.protocol == Protocol::Anthropic {
            request.header("anthropic-version", "2023-06-01")
        } else {
            request
        };
        Ok(match (&self.authorization, self.protocol) {
            (Some(value), Protocol::OpenAi) => request.header(AUTHORIZATION, value.clone()),
            (Some(value), Protocol::Anthropic) => request.header("x-api-key", value.clone()),
            (None, _) => request,
        })
    }

    /// Explicit model discovery. This never sends chat or workspace data.
    pub async fn models(&self) -> Result<Vec<String>> {
        let request = self
            .request(reqwest::Method::GET, "models")?
            .header(ACCEPT, "application/json")
            .timeout(Duration::from_secs(20));
        let mut response = response_status(request.send().await.map_err(transport_error)?)?;
        let mut data = vec![];
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if data.len() + chunk.len() > 1024 * 1024 {
                return Err(Error::TooLarge);
            }
            data.extend_from_slice(&chunk);
        }
        protocol::models(&data)
    }

    async fn json_reply(&self, body: Vec<u8>, allowed: &[Access]) -> Result<Step> {
        let request = self
            .request(reqwest::Method::POST, &self.endpoint)?
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .body(body);
        let mut response = response_status(request.send().await.map_err(transport_error)?)?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if bytes.len() + chunk.len() > protocol::WIRE_LIMIT {
                return Err(Error::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        agent::parse(self.protocol, &bytes, allowed)
    }

    pub async fn step(&self, run: &Run, allowed: &[Access]) -> Result<Step> {
        let allowed = if run.count() >= agent::MAX_STEPS {
            &[][..]
        } else {
            allowed
        };
        self.json_reply(run.body(self.protocol, allowed)?, allowed)
            .await
    }

    /// Dropping this future closes the transport, with no detached retry.
    /// The callback receives only incremental plain answer text. Proposed
    /// edits are withheld until a complete, valid suggestion is available.
    pub async fn complete(
        &self,
        request: &Request,
        mut on_text: impl FnMut(&str),
    ) -> Result<Completion> {
        let body = request.body()?;
        if self.protocol == Protocol::Anthropic {
            let initial: Value = serde_json::from_slice(&body).map_err(|_| Error::Response)?;
            let mut messages = initial["messages"]
                .as_array()
                .cloned()
                .ok_or(Error::Response)?;
            let system = messages.remove(0)["content"]
                .as_str()
                .ok_or(Error::Response)?
                .to_owned();
            let request_body = agent::message_body(self.protocol, &request.model, system, messages);
            let Step::Done(text) = self
                .json_reply(
                    serde_json::to_vec(&request_body).map_err(|_| Error::Response)?,
                    &[],
                )
                .await?
            else {
                return Err(Error::Response);
            };
            if !request.suggest_edit {
                on_text(&text);
            }
            return request.finish(text);
        }
        let response = self
            .request(reqwest::Method::POST, &self.endpoint)?
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "text/event-stream, application/json")
            .body(body)
            .send()
            .await
            .map_err(transport_error)?;
        let mut response = response_status(response)?;
        let mut decoder = protocol::Decoder::default();
        let mut emit = |text: &str| {
            if !request.suggest_edit {
                on_text(text);
            }
        };
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if decoder.push(&chunk, &mut emit)? {
                break;
            }
        }
        request.finish(decoder.finish(emit)?)
    }
}

#[cfg(test)]
mod connection_tests {
    use super::*;
    #[test]
    fn custom_path_stays_on_origin_and_credentials_use_native_headers() {
        for path in [
            "https://other.test",
            "//other.test",
            "../v1",
            "a/./b",
            "messages?key=1",
            "a%2fb",
            "",
        ] {
            assert!(
                Configured::connect(Protocol::OpenAi, "https://example.test", path, None, None)
                    .is_err(),
                "{path}"
            );
        }
        for protocol in [Protocol::OpenAi, Protocol::Anthropic] {
            let p = Configured::connect(
                protocol,
                "https://example.test/api/",
                "/custom/messages",
                None,
                Some("secret".into()),
            )
            .unwrap()
            .provider;
            let request = p
                .request(reqwest::Method::POST, p.endpoint())
                .unwrap()
                .build()
                .unwrap();
            assert_eq!(
                request.url().as_str(),
                "https://example.test/api/custom/messages"
            );
            let headers = request.headers();
            if protocol == Protocol::OpenAi {
                assert_eq!(headers[AUTHORIZATION], "Bearer secret");
                assert!(!headers.contains_key("x-api-key"));
            } else {
                assert_eq!(headers["x-api-key"], "secret");
                assert!(!headers.contains_key(AUTHORIZATION));
                assert_eq!(headers["anthropic-version"], "2023-06-01");
            }
            assert!(!format!("{headers:?}").contains("secret"));
        }
    }
}
