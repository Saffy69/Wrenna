//! One independent reader and writer per guest. Full queues eject a slow
//! reader instead of blocking a room. A guest can have only one complete
//! frame waiting on the shared inbound queue, plus one being read.
use std::{sync::Arc, time::Duration};

use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, mpsc},
    task::JoinHandle,
    time::{sleep, timeout},
};

use crate::{MAX_FRAME, Peer};

pub(super) struct Input {
    pub key: usize,
    pub frame: Option<Vec<u8>>,
}

struct Packet {
    bytes: Arc<Vec<u8>>,
    _permit: OwnedSemaphorePermit,
    close: bool,
}

pub(super) struct Pipe {
    worker: JoinHandle<()>,
    budget: Arc<Semaphore>,
    packets: mpsc::Sender<Packet>,
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

impl Pipe {
    pub fn new(peer: Peer, key: usize, input: mpsc::Sender<Input>) -> Self {
        let (mut tx, mut rx) = peer.split();
        let (packets, mut queue) = mpsc::channel::<Packet>(64);
        let worker = tokio::spawn(async move {
            let read = async {
                let mut received = 0;
                loop {
                    let result = if received < 2 {
                        // Deadline includes waiting for the first byte.
                        let Ok(result) = timeout(Duration::from_secs(150), rx.recv()).await else {
                            break;
                        };
                        received += 1;
                        result
                    } else {
                        rx.recv().await
                    };
                    let Ok(frame) = result else { break };
                    if input
                        .send(Input {
                            key,
                            frame: Some(frame),
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            };
            let write = async {
                while let Some(packet) = queue.recv().await {
                    if tx.send(&packet.bytes).await.is_err() {
                        break;
                    }
                    if packet.close {
                        // Give the terminal refusal a chance to reach the guest.
                        sleep(Duration::from_secs(2)).await;
                        break;
                    }
                }
            };
            tokio::select! { _ = read => (), _ = write => () }
            tx.close();
            let _ = input.send(Input { key, frame: None }).await;
        });
        Self {
            worker,
            budget: Arc::new(Semaphore::new(MAX_FRAME + 1024 * 1024)),
            packets,
        }
    }

    pub fn queue(&self, bytes: Arc<Vec<u8>>, close: bool) -> bool {
        let Ok(permit) = self
            .budget
            .clone()
            .try_acquire_many_owned(bytes.len() as u32)
        else {
            return false;
        };
        self.packets
            .try_send(Packet {
                bytes,
                _permit: permit,
                close,
            })
            .is_ok()
    }
}
