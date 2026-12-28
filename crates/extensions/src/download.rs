//! The only network boundary. No URL, repository or branch is read from JSON,
//! profile preferences, environment variables or an authenticated client.
use crate::{CATALOG_REPOSITORY, Error, Listing, Result, manifest::MAX_CATALOG};
use reqwest::{Client, Response, StatusCode};
use std::time::Duration;
use tokio::sync::OnceCell;

const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy)]
pub(crate) enum Source {
    Main,
    #[cfg(any(test, feature = "validation-catalog"))]
    Validation,
}

impl Source {
    pub const fn active() -> Self {
        #[cfg(feature = "validation-catalog")]
        if cfg!(debug_assertions) {
            return Self::Validation;
        }
        Self::Main
    }

    pub fn database(self) -> &'static str {
        match self {
            Self::Main => "extensions.sqlite",
            #[cfg(any(test, feature = "validation-catalog"))]
            Self::Validation => "extensions-validation.sqlite",
        }
    }

    fn url(self, asset: Asset<'_>) -> String {
        let branch = match self {
            Self::Main => "main",
            #[cfg(any(test, feature = "validation-catalog"))]
            Self::Validation => "codex/stable-validation",
        };
        let root =
            format!("https://raw.githubusercontent.com/{CATALOG_REPOSITORY}/{branch}/extensions");
        match asset {
            Asset::Catalog => format!("{root}/index.json"),
            Asset::Package(listing) => format!(
                "{root}/packages/{}/{}.json",
                listing.metadata.id, listing.metadata.version
            ),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Asset<'a> {
    Catalog,
    Package(&'a Listing),
}

#[cfg(test)]
type Replies = std::sync::Mutex<std::collections::VecDeque<Option<Response>>>;

#[derive(Debug)]
pub(crate) struct Remote {
    source: Source,
    // Initialized only by the first explicit network command. Snapshots share
    // the connection pool, but never credentials or cookies from the editor.
    client: OnceCell<Client>,
    #[cfg(test)]
    pub replies: Option<Replies>,
}

impl Remote {
    pub fn new(source: Source) -> Self {
        Self {
            source,
            client: OnceCell::new(),
            #[cfg(test)]
            replies: None,
        }
    }

    async fn request(&self, asset: Asset<'_>) -> Result<Response> {
        #[cfg(test)]
        if let Some(queue) = &self.replies {
            let reply = queue
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected download");
            return match reply {
                Some(reply) => Ok(reply),
                None => std::future::pending().await,
            };
        }
        let client = self
            .client
            .get_or_try_init(|| async { tokio::task::spawn_blocking(client).await? })
            .await?;
        client
            .get(self.source.url(asset))
            .send()
            .await
            .map_err(network)
    }

    pub async fn fetch(&self, asset: Asset<'_>) -> Result<Vec<u8>> {
        tokio::time::timeout(TIMEOUT, async {
            let response = self.request(asset).await?;
            let limit = match asset {
                Asset::Catalog => MAX_CATALOG,
                Asset::Package(listing) => listing.bytes,
            };
            read(response, limit).await
        })
        .await
        .map_err(|_| Error::Timeout)?
    }
}

fn client() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .no_proxy()
        .no_gzip()
        .no_brotli()
        .no_zstd()
        .no_deflate()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(7))
        .timeout(TIMEOUT)
        .user_agent(concat!("Wrenna/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(network)
}

fn network(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Network(error.without_url())
    }
}

async fn read(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    if response.status() != StatusCode::OK {
        return Err(Error::Http(response.status().as_u16()));
    }
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err(Error::TooLarge);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if chunk.len() > limit - bytes.len() {
            return Err(Error::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_200_and_bounded_bodies_are_accepted() {
        let response = |status, body: &'static str| {
            http::Response::builder()
                .status(status)
                .body(body)
                .unwrap()
                .into()
        };
        for code in [206, 301, 302, 307, 308, 404, 429, 500] {
            assert!(
                matches!(read(response(code, "bad"), 16).await, Err(Error::Http(n)) if n == code)
            );
        }
        assert!(matches!(
            read(response(200, "four"), 3).await,
            Err(Error::TooLarge)
        ));
        assert_eq!(read(response(200, "four"), 4).await.unwrap(), b"four");
    }

    #[test]
    fn requests_have_fixed_origins_and_never_include_authentication() {
        let catalog = crate::bundled();
        let package = &catalog.extensions[0];
        let live = Source::Main;
        let test = Source::Validation;
        assert_ne!(live.database(), test.database());
        let selected = if cfg!(all(feature = "validation-catalog", debug_assertions)) {
            test
        } else {
            live
        };
        assert_eq!(Source::active().database(), selected.database());
        assert_eq!(
            live.url(Asset::Catalog),
            "https://raw.githubusercontent.com/Saffy69/Wrenna/main/extensions/index.json"
        );
        assert_eq!(
            test.url(Asset::Catalog),
            "https://raw.githubusercontent.com/Saffy69/Wrenna/codex/stable-validation/extensions/index.json"
        );
        let request = client()
            .unwrap()
            .get(live.url(Asset::Package(package)))
            .build()
            .unwrap();
        assert_eq!(
            request.url().as_str(),
            format!(
                "https://raw.githubusercontent.com/Saffy69/Wrenna/main/extensions/packages/{}/{}.json",
                package.metadata.id, package.metadata.version
            )
        );
        for name in ["authorization", "cookie", "proxy-authorization"] {
            assert!(!request.headers().contains_key(name));
        }
    }
}
