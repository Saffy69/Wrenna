use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::time::{Instant, timeout, timeout_at};

use crate::{Error, Result, Socket};

/// Enough for an encoded snapshot plus a small protocol envelope.
pub const MAX_FRAME: usize = forge_sessions::MAX_BYTES + 1024;
const FRAME_TIMEOUT: Duration = Duration::from_secs(120);

pub(crate) struct Link {
    connection: Connection,
    // A guest owns an entire endpoint. On the server the Host owns it instead.
    _endpoint: Option<Socket>,
}

impl Link {
    pub(crate) fn close(&self) {
        self.connection.close(0u32.into(), b"");
    }
}

pub struct Peer(Sender, Receiver);

impl Peer {
    pub(crate) fn new(
        connection: Connection,
        tx: SendStream,
        rx: RecvStream,
        endpoint: Option<Socket>,
    ) -> Self {
        let link = Arc::new(Link {
            connection,
            _endpoint: endpoint,
        });
        Self(
            Sender {
                link: link.clone(),
                tx,
            },
            Receiver {
                link,
                rx,
                header: [0; 4],
                filled: 0,
                body: Vec::new(),
                deadline: None,
            },
        )
    }

    pub(crate) fn weak_link(&self) -> Weak<Link> {
        Arc::downgrade(&self.0.link)
    }

    /// Run a single writer and reader concurrently. Dropping either closes
    /// the connection. Stop both tasks to release all endpoint resources.
    pub fn split(self) -> (Sender, Receiver) {
        (self.0, self.1)
    }

    pub fn close(self) {
        self.0.link.close();
    }
}

pub struct Sender {
    link: Arc<Link>,
    tx: SendStream,
}

impl Sender {
    /// Cancelling a send closes this link to avoid reusing a partial frame.
    /// Successful return means queued locally. The protocol must acknowledge storage.
    pub async fn send(&mut self, bytes: &[u8]) -> Result<()> {
        if !(1..=MAX_FRAME).contains(&bytes.len()) {
            return Err(Error::FrameSize);
        }
        let mut guard = CloseOnCancel(Some(&self.link));
        timeout(FRAME_TIMEOUT, async {
            self.tx
                .write_all(&(bytes.len() as u32).to_be_bytes())
                .await?;
            self.tx.write_all(bytes).await
        })
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Closed)?;
        guard.0 = None;
        Ok(())
    }

    pub fn close(&self) {
        self.link.close();
    }
}

struct CloseOnCancel<'a>(Option<&'a Link>);

impl Drop for CloseOnCancel<'_> {
    fn drop(&mut self) {
        if let Some(link) = self.0 {
            link.close();
        }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.close();
    }
}

pub struct Receiver {
    link: Arc<Link>,
    rx: RecvStream,
    header: [u8; 4],
    filled: usize,
    body: Vec<u8>,
    deadline: Option<Instant>,
}

impl Receiver {
    /// Cancellation safe, including midway through a frame. Idle links wait
    /// for the next message. A partial message must complete within two minutes.
    pub async fn recv(&mut self) -> Result<Vec<u8>> {
        let result = self.read_frame().await;
        if result.is_err() {
            self.close();
        }
        result
    }

    async fn read_frame(&mut self) -> Result<Vec<u8>> {
        if self.deadline.is_none() {
            self.filled = self
                .rx
                .read(&mut self.header)
                .await
                .map_err(|_| Error::Closed)?
                .ok_or(Error::Closed)?;
            self.deadline = Some(Instant::now() + FRAME_TIMEOUT);
        }
        let deadline = self.deadline.expect("frame started");
        while self.filled < self.header.len() {
            let n = timeout_at(deadline, self.rx.read(&mut self.header[self.filled..]))
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Closed)?
                .ok_or(Error::Closed)?;
            self.filled += n;
        }
        let len = u32::from_be_bytes(self.header) as usize;
        if !(1..=MAX_FRAME).contains(&len) {
            return Err(Error::FrameSize);
        }
        // Allocate only as data arrives, never on the strength of a header.
        while self.body.len() < len {
            let chunk = timeout_at(deadline, self.rx.read_chunk(len - self.body.len()))
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Closed)?
                .ok_or(Error::Closed)?;
            self.body.extend_from_slice(&chunk);
        }
        self.deadline = None;
        Ok(std::mem::take(&mut self.body))
    }

    pub fn close(&self) {
        self.link.close();
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Host, Mode, tests::pair};
    use uuid::Uuid;

    #[tokio::test]
    async fn cancelled_reads_preserve_partial_frames_and_size_errors_close() {
        let mut host = Host::bind(Uuid::new_v4(), Mode::Lan).await.unwrap();
        let (server, guest) = pair(&mut host).await;
        let (_sender, mut receiver) = server.split();
        let (mut writer, _reader) = guest.split();
        assert_eq!(writer.send(&[]).await, Err(Error::FrameSize));
        for fragment in [&[0, 0][..], &[0, 3, 1][..]] {
            writer.tx.write_all(fragment).await.unwrap();
            assert!(
                timeout(Duration::from_millis(100), receiver.recv())
                    .await
                    .is_err()
            );
        }
        writer.tx.write_all(&[2, 3]).await.unwrap();
        writer.send(b"next").await.unwrap();
        assert_eq!(receiver.recv().await.unwrap(), vec![1, 2, 3]);
        assert_eq!(receiver.recv().await.unwrap(), b"next");
        writer.tx.write_all(&u32::MAX.to_be_bytes()).await.unwrap();
        assert_eq!(receiver.recv().await, Err(Error::FrameSize));
    }
}
