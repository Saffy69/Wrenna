//! Single supervisor per live session. Each participant writes to its own
//! project database. All database and archive work is serialized off Tokio.
//! Only a host can order updates. Its database commit precedes every echo.

mod guest;
mod host;
mod pipe;
mod wire;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use forge_sessions::{Post, Store};
use tokio::{
    sync::mpsc,
    task::{JoinHandle, spawn_blocking},
};
use uuid::Uuid;

use crate::{Error, Invite, Mode, Result};

/// Same storage scope as `forge_sessions::Store::open`.
#[derive(Clone)]
pub struct Profile {
    pub data_dir: PathBuf,
    pub project: Option<Uuid>,
}

/// Public, self-asserted metadata. Identity is fixed per connection. Imported
/// history is unsigned and may contain any participant ID or name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: Uuid,
    pub name: String,
}

impl Member {
    fn matches(&self, post: &Post) -> bool {
        self.id == post.participant && self.name == post.author
    }
}

/// Reload from Store off-thread at Ready, Changed, Received and Accepted. Coalesce
/// invalidations when a reload is already in progress. Host is first in lists.
pub enum Event {
    Ready {
        me: Member,
        members: Vec<Member>,
        /// Only the host has an invite. Expose only on explicit user action.
        invite: Option<Invite>,
        publisher: Publisher,
    },
    Presence(Vec<Member>),
    /// Catch-up merge. All announced additions are already durable.
    Changed,
    /// A new live post from a peer, saved locally. Excludes replays and catch-up.
    Received(Uuid),
    /// Both the host and this device have saved this post.
    Accepted(Uuid),
    /// No acknowledgement. Keep the draft.
    Rejected(Uuid, Error),
}

/// Cheap to clone for use from the UI thread. Does not keep a session alive.
#[derive(Clone)]
pub struct Publisher {
    me: Member,
    commands: mpsc::Sender<Post>,
}

impl Publisher {
    /// Only queues a post. Keep its draft until Accepted. On terminal errors
    /// delivery is uncertain. Reload on rejoin and retry with the same post ID.
    pub fn send(&self, post: Post) -> Result<()> {
        post.validate()?;
        if !self.me.matches(&post) {
            return Err(Error::Protocol);
        }
        self.commands.try_send(post).map_err(|err| match err {
            mpsc::error::TrySendError::Full(_) => Error::Busy,
            mpsc::error::TrySendError::Closed(_) => Error::Closed,
        })
    }
}

/// Create inside a Tokio task and continuously drain `next` there. Abort that
/// task on project switch, exit or stop. Drop aborts all live work without
/// waiting for sockets or disk. A started SQLite transaction may still finish.
pub struct Live {
    events: mpsc::Receiver<Event>,
    task: JoinHandle<Result<()>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Live {
    /// Load and host one saved session with a new invite.
    pub fn host(profile: Profile, id: Uuid, mode: Mode, name: String) -> Self {
        let (events, rx) = mpsc::channel(256);
        let task = tokio::spawn(host::run(profile, id, mode, name, events));
        Self { events: rx, task }
    }

    /// Pass None for first join. For an existing copy require explicit consent
    /// to share the *entire* named session, and pass Some(invite.session()).
    /// The consent check runs before connecting.
    pub fn join(profile: Profile, invite: Invite, name: String, share: Option<Uuid>) -> Self {
        let (events, rx) = mpsc::channel(256);
        let task = tokio::spawn(guest::run(profile, invite, name, share, events));
        Self { events: rx, task }
    }

    /// Cancellation safe. First event is Ready. Stop polling after any error.
    pub async fn next(&mut self) -> Result<Event> {
        if let Some(event) = self.events.recv().await {
            return Ok(event);
        }
        Err(match (&mut self.task).await {
            Ok(Err(error)) => error,
            _ => Error::Closed,
        })
    }
}

type Events = mpsc::Sender<Event>;

fn emit(events: &Events, event: Event) -> Result<()> {
    events.try_send(event).map_err(|_| Error::Busy)
}

fn ready(
    events: &Events,
    me: Member,
    members: Vec<Member>,
    invite: Option<Invite>,
) -> Result<mpsc::Receiver<Post>> {
    let (commands, rx) = mpsc::channel(1);
    let publisher = Publisher {
        me: me.clone(),
        commands,
    };
    emit(
        events,
        Event::Ready {
            me,
            members,
            invite,
            publisher,
        },
    )?;
    Ok(rx)
}

impl From<forge_sessions::Error> for Error {
    fn from(e: forge_sessions::Error) -> Self {
        use forge_sessions::Error::*;
        match e {
            Conflict => Self::Conflict,
            Full => Self::Full,
            Invalid(_) | Format(_) | Version => Self::Protocol,
            _ => Self::Storage,
        }
    }
}

struct Db {
    id: Uuid,
    store: Arc<Mutex<Store>>,
}

impl Db {
    async fn open(profile: Profile, id: Uuid) -> Result<Self> {
        let store = spawn_blocking(move || Store::open(profile.data_dir, profile.project))
            .await
            .map_err(|_| Error::Storage)??;
        Ok(Self {
            id,
            store: Arc::new(Mutex::new(store)),
        })
    }

    async fn run<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Store, Uuid) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = self.store.clone();
        let id = self.id;
        spawn_blocking(move || {
            let mut db = store.lock().map_err(|_| Error::Storage)?;
            work(&mut db, id)
        })
        .await
        .map_err(|_| Error::Storage)?
    }
}

#[cfg(test)]
mod tests;
