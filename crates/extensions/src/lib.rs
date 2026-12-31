//! Data-only FORGE extensions. Opening a profile and browsing a snapshot are
//! offline operations. Only explicit refresh and install requests use GitHub.
#![forbid(unsafe_code)]

pub use semver::Version;

/// The official GitHub repository for catalog downloads, links and install prompts.
pub const CATALOG_REPOSITORY: &str = "Saffy69/Wrenna";

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Invalid extension data: {0}.")]
    Invalid(&'static str),
    #[error("This extension needs a newer version of Forge. Update Wrenna to use it.")]
    Incompatible,
    #[error("The extension is no longer available for this action.")]
    Unavailable,
    #[error("The extension profile changed. Reload before trying again.")]
    Stale,
    #[error("GitHub returned an older or conflicting catalog. Try refreshing later.")]
    Conflict,
    #[error("Extension content does not match the catalog. Refresh and try again.")]
    Integrity,
    #[error("The GitHub download exceeded the permitted size.")]
    TooLarge,
    #[error("GitHub returned HTTP {0}. Try refreshing later.")]
    Http(u16),
    #[error("The GitHub download timed out. Check your connection and try again.")]
    Timeout,
    #[error("Could not download from GitHub. Check your connection and try again.")]
    Network(#[source] reqwest::Error),
    #[error("Cannot open the extension profile: {0}")]
    Profile(#[from] std::io::Error),
    #[error("Cannot read or save the extension profile: {0}")]
    Storage(#[from] rusqlite::Error),
    #[error("The extension operation could not finish. Reload before trying again.")]
    Worker(#[from] tokio::task::JoinError),
    #[error("The extension operation was cancelled.")]
    Cancelled,
}

mod download;
mod manifest;
mod store;

#[cfg(test)]
mod tests;

use download::{Asset, Remote, Source};
use manifest::{Catalog, MAX_ENTRIES};
pub use manifest::{
    Contributions, Listing, Metadata, Prompt, Snippet, SnippetInfo, Template, TemplateInfo,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};
use store::{Change, State};

fn bundled() -> &'static Catalog {
    static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
        Catalog::decode(include_bytes!("../../../extensions/index.json"))
            .expect("bundled registry must pass repository validation")
    });
    &CATALOG
}

/// Available even if the profile could not be opened. No installation state.
pub fn bundled_catalog() -> &'static [Listing] {
    &bundled().extensions
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogSource {
    Bundled,
    Cached,
    /// Browsing the built-in catalog because the cache failed validation.
    InvalidCache,
}

#[derive(Debug)]
struct Installed {
    listing: Listing,
    enabled: bool,
    data: Option<Contributions>,
}

impl Installed {
    fn check_successor(&self, next: &Listing) -> Result<()> {
        // A syntactically valid pin can itself be damaged. Do not let it veto
        // repair of the same version from an independently checked catalog.
        // A working pin still requires exact identity, even when disabled.
        if self.data.is_none() && self.listing.metadata.version == next.metadata.version {
            return Ok(());
        }
        self.listing.check_successor(next)
    }
}

/// One catalog item, or a local installation no longer listed in the registry.
#[derive(Debug)]
pub struct Entry {
    latest: Option<Listing>,
    installed: Option<Installed>,
}

impl Entry {
    pub fn id(&self) -> &str {
        &self.listing().metadata.id
    }

    /// Preferred metadata for browsing. Installed actions always refer to the
    /// pinned version, which may differ from the one shown in the catalog.
    pub fn listing(&self) -> &Listing {
        self.latest()
            .or_else(|| self.installed())
            .expect("entry has a listing")
    }

    pub fn latest(&self) -> Option<&Listing> {
        self.latest.as_ref()
    }

    pub fn installed(&self) -> Option<&Listing> {
        self.installed.as_ref().map(|i| &i.listing)
    }

    pub fn enabled(&self) -> bool {
        self.contributions().is_some()
    }

    pub fn damaged(&self) -> bool {
        self.installed.as_ref().is_some_and(|i| i.data.is_none())
    }

    /// Only verified, enabled and compatible installations expose action bodies.
    pub fn contributions(&self) -> Option<&Contributions> {
        self.installed
            .as_ref()
            .filter(|i| i.enabled && i.listing.compatible())
            .and_then(|i| i.data.as_ref())
    }

    pub fn update_available(&self) -> bool {
        matches!((self.installed(), self.latest()), (Some(old), Some(new))
            if new.compatible() && old.metadata.version < new.metadata.version)
    }

    /// Covers first installation, compatible upgrade or exact repair.
    pub fn can_install(&self) -> bool {
        self.latest().is_some_and(|latest| {
            latest.compatible()
                && (self.installed.is_none()
                    || self.update_available()
                    || (self.damaged() && self.installed() == Some(latest)))
        })
    }
}

#[derive(Debug)]
struct Profile {
    database: PathBuf,
    remote: Remote,
    // A cancelled caller can return while SQLite is finishing its commit.
    // A subsequent reload on this profile must observe the outcome first.
    commit: Mutex<()>,
}

/// Immutable, cheap-to-clone snapshot. Replace it with the returned snapshot
/// after a successful command. On [Error::Stale], reload and let the user retry.
#[derive(Debug, Clone)]
pub struct Registry {
    profile: Arc<Profile>,
    entries: Arc<[Entry]>,
    generation: i64,
    revision: u64,
    source: CatalogSource,
    unreadable: Arc<[String]>,
}

impl Registry {
    /// Call on a blocking worker with the existing app data directory. Does
    /// not create a file on first run. No project or workspace paths are used.
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self> {
        Self::open_from(data_dir.as_ref(), Source::active())
    }

    fn open_from(data_dir: &Path, source: Source) -> Result<Self> {
        let profile = Arc::new(Profile {
            database: data_dir.canonicalize()?.join(source.database()),
            remote: Remote::new(source),
            commit: Mutex::new(()),
        });
        let state = store::load(&profile.database)?;
        Ok(Self::assemble(profile, state))
    }

    fn assemble(profile: Arc<Profile>, mut state: State) -> Self {
        let (catalog, source) = match state.cache {
            Some(bytes) => match Catalog::decode(&bytes) {
                Ok(c) if c.revision < bundled().revision => {
                    (bundled().clone(), CatalogSource::Bundled)
                }
                Ok(c)
                    if bundled().check_successor(&c).is_ok()
                        && c.extensions.iter().all(|next| {
                            state
                                .installed
                                .get(&next.metadata.id)
                                .is_none_or(|pin| pin.check_successor(next).is_ok())
                        }) =>
                {
                    (c, CatalogSource::Cached)
                }
                _ => (bundled().clone(), CatalogSource::InvalidCache),
            },
            None => (bundled().clone(), CatalogSource::Bundled),
        };
        let mut entries = Vec::with_capacity(catalog.extensions.len() + state.installed.len());
        for latest in catalog.extensions {
            let installed = state.installed.remove(&latest.metadata.id).filter(|pin| {
                if pin.data.is_none()
                    && pin.listing.metadata.version == latest.metadata.version
                    && pin.listing != latest
                {
                    // Display the catalog details for repair. Leave the row and
                    // its enabled preference untouched until the user confirms.
                    state.unreadable.push(latest.metadata.id.clone());
                    return false;
                }
                true
            });
            entries.push(Entry {
                installed,
                latest: Some(latest),
            });
        }
        entries.extend(state.installed.into_values().map(|i| Entry {
            latest: None,
            installed: Some(i),
        }));
        Self {
            profile,
            entries: entries.into(),
            generation: state.generation,
            revision: catalog.revision,
            source,
            unreadable: state.unreadable.into(),
        }
    }

    pub fn source(&self) -> CatalogSource {
        self.source
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id() == id)
    }

    /// Corrupt local pins are isolated until explicitly removed or reinstalled.
    pub fn unreadable(&self) -> &[String] {
        &self.unreadable
    }

    /// Local installations, including disabled, damaged and retired packs.
    pub fn installed(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.installed().is_some())
    }

    pub fn enabled(&self) -> impl Iterator<Item = (&str, &Contributions)> {
        self.entries
            .iter()
            .filter_map(|e| Some((e.id(), e.contributions()?)))
    }

    /// Language labels match the editor, for example "Rust" and "TypeScript".
    pub fn snippets<'a>(
        &'a self,
        language: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a Snippet)> {
        self.enabled().flat_map(move |(id, data)| {
            data.snippets
                .iter()
                .filter(move |s| s.language == language)
                .map(move |s| (id, s))
        })
    }

    pub fn templates(&self) -> impl Iterator<Item = (&str, &Template)> {
        self.enabled()
            .flat_map(|(id, data)| data.templates.iter().map(move |t| (id, t)))
    }

    pub fn prompts(&self) -> impl Iterator<Item = (&str, &Prompt)> {
        self.enabled()
            .flat_map(|(id, data)| data.prompts.iter().map(move |p| (id, p)))
    }

    /// Re-read changes made in another window, offline, on a blocking worker.
    pub fn reload(&self) -> Result<Self> {
        let state = {
            let _guard = self
                .profile
                .commit
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            store::load(&self.profile.database)?
        };
        Ok(Self::assemble(self.profile.clone(), state))
    }

    /// Offline, on a blocking worker. Installed versions remain pinned.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<Self> {
        let entry = self.entry(id).ok_or(Error::Unavailable)?;
        let installed = entry.installed().ok_or(Error::Unavailable)?;
        if enabled && !installed.compatible() {
            return Err(Error::Incompatible);
        }
        if enabled && entry.damaged() {
            return Err(Error::Integrity);
        }
        self.save(Change::Enabled(id, enabled), || false)
    }

    /// Offline, on a blocking worker. Includes retired and damaged installations.
    pub fn remove(&self, id: &str) -> Result<Self> {
        if self.entry(id).and_then(Entry::installed).is_none()
            && !self.unreadable.iter().any(|item| item == id)
        {
            return Err(Error::Unavailable);
        }
        self.save(Change::Remove(id), || false)
    }

    fn save(&self, change: Change<'_>, cancelled: impl Fn() -> bool) -> Result<Self> {
        let state = {
            let _guard = self
                .profile
                .commit
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            store::save(&self.profile.database, self.generation, change, cancelled)?
        };
        Ok(Self::assemble(self.profile.clone(), state))
    }

    /// Explicit GitHub operation. Refreshing never updates installed packages.
    pub async fn refresh(&self) -> Result<Self> {
        let bytes = self.profile.remote.fetch(Asset::Catalog).await?;
        self.commit(None, bytes).await
    }

    /// Explicit GitHub operation. Installs the exact displayed version, preserving
    /// any disabled state on updates. Run on Tokio, as for [Self::refresh].
    pub async fn install(&self, id: &str) -> Result<Self> {
        let listing = self.candidate(id)?;
        let bytes = self.profile.remote.fetch(Asset::Package(listing)).await?;
        self.commit(Some(id.to_owned()), bytes).await
    }

    fn candidate(&self, id: &str) -> Result<&Listing> {
        let entry = self.entry(id).ok_or(Error::Unavailable)?;
        let listing = entry.latest().ok_or(Error::Unavailable)?;
        if !listing.compatible() {
            return Err(Error::Incompatible);
        }
        if !entry.can_install() {
            return Err(Error::Unavailable);
        }
        if entry.installed.is_none()
            && !self.unreadable.iter().any(|s| s == id)
            && self
                .entries
                .iter()
                .filter(|e| e.installed.is_some())
                .count()
                + self.unreadable.len()
                >= MAX_ENTRIES
        {
            return Err(Error::Invalid(
                "remove another extension before installing more",
            ));
        }
        Ok(listing)
    }

    async fn commit(&self, id: Option<String>, bytes: Vec<u8>) -> Result<Self> {
        let snapshot = self.clone();
        let (send, receive) = tokio::sync::oneshot::channel();
        // Dropping the caller cancels the HTTP future directly. If a write is
        // already queued, the worker checks for cancellation before COMMIT.
        tokio::task::spawn_blocking(move || {
            if send.is_closed() {
                return;
            }
            let result = snapshot.apply(id.as_deref(), &bytes, || send.is_closed());
            let _ = send.send(result);
        });
        receive.await.map_err(|_| Error::Cancelled)?
    }

    fn apply(&self, id: Option<&str>, bytes: &[u8], cancelled: impl Fn() -> bool) -> Result<Self> {
        if let Some(id) = id {
            let listing = self.candidate(id)?;
            listing.verify(bytes)?;
            return self.save(Change::Install(listing, bytes), cancelled);
        }
        let next = Catalog::decode(bytes)?;
        let current = Catalog {
            schema: bundled().schema,
            revision: self.revision,
            extensions: self
                .entries
                .iter()
                .filter_map(|e| e.latest().cloned())
                .collect(),
        };
        current.check_successor(&next)?;
        // A previously retired ID may be reintroduced after a gap.
        bundled().check_successor(&next)?;
        for pin in self.entries.iter().filter_map(|e| e.installed.as_ref()) {
            if let Some(candidate) = next.find(&pin.listing.metadata.id) {
                pin.check_successor(candidate)?;
            }
        }
        self.save(Change::Catalog(bytes), cancelled)
    }
}
