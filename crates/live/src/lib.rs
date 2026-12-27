//! User-initiated encrypted links for live collaboration. No discovery, persistent
//! endpoint key, or network activity until `Host::bind` or `Peer::connect`.

mod invite;
mod stream;
mod sync;
pub use sync::{Event, Live, Member, Profile, Publisher};

use std::{sync::Weak, time::Duration};

use iroh::{
    Endpoint, RelayMode,
    endpoint::{Incoming, QuicTransportConfig, presets},
};
use subtle::ConstantTimeEq;
use thiserror::Error;
use tokio::{
    runtime::Handle,
    task::{JoinHandle, JoinSet},
    time::timeout,
};
use uuid::Uuid;

pub use invite::{Invite, MAX_INVITE_LEN, Mode};
pub use stream::{MAX_FRAME, Peer, Receiver, Sender};

const ALPN: &[u8] = b"forge/live/1";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_GUESTS: usize = 8;

pub type Result<T> = std::result::Result<T, Error>;

/// Deliberately exclude addresses, underlying network diagnostics and invite data.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("Invalid or unsupported live invite")]
    InvalidInvite,
    #[error("Unable to start the live connection")]
    Unavailable,
    #[error("Could not reach the host. Check the invite and network.")]
    Connect,
    #[error("The host did not accept this invite")]
    Rejected,
    #[error("Live connection timed out")]
    Timeout,
    #[error("Live connection closed")]
    Closed,
    #[error("Invalid live message size")]
    FrameSize,
    #[error("Confirm sharing this saved session with the host before joining")]
    Consent,
    #[error("Choose a display name of 1 to 80 bytes without control characters")]
    Name,
    #[error("That display name or participant is already connected")]
    Duplicate,
    #[error("A session or message ID has conflicting content")]
    Conflict,
    #[error("Session exceeds 24 MiB or 10,000 messages")]
    Full,
    #[error("Could not read or save the local session")]
    Storage,
    #[error("Invalid live session data")]
    Protocol,
    #[error("Too many pending updates")]
    Busy,
}

// QUIC needs a running endpoint to deliver close notifications. Spawn the
// drain separately so cancelling bind, connect or close never blocks teardown
// and never cancels an in-progress Iroh shutdown.
struct Socket {
    endpoint: Endpoint,
    runtime: Handle,
    closing: bool,
}

impl Socket {
    fn shutdown(&mut self) -> JoinHandle<()> {
        self.closing = true;
        let endpoint = self.endpoint.clone();
        self.runtime.spawn(async move { endpoint.close().await })
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        if !self.closing {
            drop(self.shutdown());
        }
    }
}

async fn bind(mode: Mode, host: bool) -> Result<Socket> {
    // Minimal has no DNS publishing, address lookup or discovery. Do not use
    // the N0 preset even for internet connections.
    let relay = match mode {
        Mode::Lan => RelayMode::Disabled,
        Mode::Internet => RelayMode::Default,
    };
    let config = QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(u32::from(host).into())
        .max_concurrent_uni_streams(0u32.into())
        .receive_window((2u32 << 20).into())
        .send_window(2 << 20)
        .build();
    let mut builder = Endpoint::builder(presets::Minimal)
        .relay_mode(relay)
        .transport_config(config);
    if host {
        builder = builder.alpns(vec![ALPN.to_vec()]);
    }
    Ok(Socket {
        endpoint: builder.bind().await.map_err(|_| Error::Unavailable)?,
        runtime: Handle::current(),
        closing: false,
    })
}

/// Accept repeatedly on one task. Idle or rejected clients cannot serialize
/// other guests' handshakes. Both pending and active peers count toward the cap.
pub struct Host {
    socket: Socket,
    invite: Invite,
    pending: JoinSet<Result<Peer>>,
    active: Vec<Weak<stream::Link>>,
}

impl Host {
    /// Use a new host (and invite) even when resuming an existing session.
    pub async fn bind(session: Uuid, mode: Mode) -> Result<Self> {
        if session.is_nil() {
            return Err(Error::InvalidInvite);
        }
        timeout(CONNECT_TIMEOUT, async {
            let socket = bind(mode, true).await?;
            if mode == Mode::Internet {
                socket.endpoint.online().await;
            }
            let invite = Invite::new(session, mode, socket.endpoint.addr())?;
            Ok(Self {
                socket,
                invite,
                pending: JoinSet::new(),
                active: Vec::new(),
            })
        })
        .await
        .map_err(|_| Error::Timeout)?
    }

    pub fn invite(&self) -> &Invite {
        &self.invite
    }

    /// Cancellation safe. Only returns successfully authenticated peers.
    pub async fn accept(&mut self) -> Result<Peer> {
        loop {
            tokio::select! {
                biased;
                result = self.pending.join_next(), if !self.pending.is_empty() => {
                    if let Some(Ok(Ok(peer))) = result {
                        self.active.push(peer.weak_link());
                        return Ok(peer);
                    }
                }
                incoming = self.socket.endpoint.accept() => {
                    let incoming = incoming.ok_or(Error::Closed)?;
                    self.active.retain(|link| link.strong_count() != 0);
                    if self.active.len() + self.pending.len() >= MAX_GUESTS {
                        incoming.refuse();
                        continue;
                    }
                    let auth = self.invite.auth();
                    self.pending.spawn(async move {
                        timeout(HANDSHAKE_TIMEOUT, accept(incoming, auth)).await
                            .map_err(|_| Error::Timeout)?
                    });
                }
            }
        }
    }

    /// Allow a brief graceful shutdown. Simply dropping the host also stops it.
    pub async fn close(mut self) {
        self.stop();
        let _ = timeout(Duration::from_secs(2), self.socket.shutdown()).await;
    }

    fn stop(&mut self) {
        self.pending.abort_all();
        for link in self.active.drain(..).filter_map(|link| link.upgrade()) {
            link.close();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Invite {
    fn auth(&self) -> [u8; 33] {
        let mut auth = [0; 33];
        auth[..16].copy_from_slice(self.session().as_bytes());
        auth[16..32].copy_from_slice(self.secret.as_bytes());
        auth[32] = u8::from(self.mode() == Mode::Internet);
        auth
    }
}

async fn accept(incoming: Incoming, auth: [u8; 33]) -> Result<Peer> {
    let connection = incoming.await.map_err(|_| Error::Connect)?;
    let (mut tx, mut rx) = connection.accept_bi().await.map_err(|_| Error::Closed)?;
    let mut hello = [0; 33];
    rx.read_exact(&mut hello).await.map_err(|_| Error::Closed)?;
    if !bool::from(hello.ct_eq(&auth)) {
        connection.close(1u32.into(), b"rejected");
        return Err(Error::Rejected);
    }
    tx.write_all(&[1]).await.map_err(|_| Error::Closed)?;
    Ok(Peer::new(connection, tx, rx, None))
}

impl Peer {
    /// Authenticate the host via its pinned Iroh ID before presenting the secret.
    /// No 0-RTT, addressing services or persistent keys.
    pub async fn connect(invite: &Invite) -> Result<Self> {
        timeout(CONNECT_TIMEOUT, async {
            let socket = bind(invite.mode(), false).await?;
            let connection = socket
                .endpoint
                .connect(invite.addr.clone(), ALPN)
                .await
                .map_err(|_| Error::Connect)?;
            let (mut tx, mut rx) = connection.open_bi().await.map_err(|_| Error::Closed)?;
            tx.write_all(&invite.auth())
                .await
                .map_err(|_| Error::Closed)?;
            let mut ack = [0];
            rx.read_exact(&mut ack).await.map_err(|_| Error::Rejected)?;
            if ack != [1] {
                return Err(Error::Rejected);
            }
            Ok(Self::new(connection, tx, rx, Some(socket)))
        })
        .await
        .map_err(|_| Error::Timeout)?
    }
}

#[cfg(test)]
mod tests;
