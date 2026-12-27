use forge_common::{ForgeError, ForgeResult};
use std::future::Future;
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Dedicated bounded Tokio runtime bridged to GPUI's foreground UI loop.
/// Worker threads are capped to protect dual-core hardware from UI starvation.
pub struct AsyncRuntimeBridge {
    runtime: Runtime,
    root_cancel: CancellationToken,
}

impl AsyncRuntimeBridge {
    pub fn new() -> ForgeResult<Self> {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        // Reserve headroom for the GPUI UI thread on 2-core / 4-thread CPUs.
        let workers = cpus.clamp(2, 4);

        let runtime = Builder::new_multi_thread()
            .worker_threads(workers)
            .max_blocking_threads(4)
            .thread_name("forge-tokio")
            .enable_all()
            .build()
            .map_err(|e| ForgeError::Storage(format!("failed to start Tokio runtime: {e}")))?;

        Ok(Self {
            runtime,
            root_cancel: CancellationToken::new(),
        })
    }

    pub fn handle(&self) -> Handle {
        self.runtime.handle().clone()
    }

    pub fn child_token(&self) -> CancellationToken {
        self.root_cancel.child_token()
    }

    pub fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.runtime.spawn(future)
    }

    /// Run a lightweight async delay on the Tokio runtime to verify responsiveness.
    pub fn spawn_delay(&self, duration: std::time::Duration) -> JoinHandle<()> {
        self.runtime.spawn(async move {
            tokio::time::sleep(duration).await;
        })
    }

    pub fn shutdown_all(&self) {
        self.root_cancel.cancel();
    }
}

impl Drop for AsyncRuntimeBridge {
    fn drop(&mut self) {
        self.root_cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokio_bridge_executes_async_work() {
        let bridge = AsyncRuntimeBridge::new().expect("create runtime");
        let handle = bridge.spawn(async { 21 + 21 });
        let value = bridge.handle().block_on(handle).expect("join");
        assert_eq!(value, 42);
    }
}
