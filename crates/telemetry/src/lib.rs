//! Structured logging and lightweight runtime performance metrics for FORGE.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tracing_subscriber::{EnvFilter, fmt};

/// Initialize structured tracing once per process.
pub fn init_logging() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"));

    let _ = fmt()
        .with_env_filter(filter)
        .with_target(true)
        .with_thread_names(true)
        .compact()
        .try_init();
}

/// Snapshot of local process resource usage for hardware benchmarking.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResourceSnapshot {
    pub rss_kib: Option<u64>,
    pub startup_ms: Option<f64>,
}

/// Tracks process startup timing and Linux RSS memory reads.
#[derive(Debug, Clone)]
pub struct StartupMetrics {
    started_at: Instant,
    first_frame_elapsed: Option<Duration>,
}

impl StartupMetrics {
    pub fn start() -> Self {
        Self {
            started_at: Instant::now(),
            first_frame_elapsed: None,
        }
    }

    pub fn record_first_frame(&mut self) -> Duration {
        let elapsed = self.started_at.elapsed();
        if self.first_frame_elapsed.is_none() {
            self.first_frame_elapsed = Some(elapsed);
            tracing::info!(
                startup_ms = elapsed.as_secs_f64() * 1000.0,
                rss_kib = read_current_rss_kib(),
                "Wrenna first frame recorded"
            );
        }
        elapsed
    }

    pub fn snapshot(&self) -> ResourceSnapshot {
        ResourceSnapshot {
            rss_kib: read_current_rss_kib(),
            startup_ms: self.first_frame_elapsed.map(|d| d.as_secs_f64() * 1000.0),
        }
    }
}

/// Read current resident set size (VmRSS) in KiB on Linux.
pub fn read_current_rss_kib() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        parse_vm_rss_kib(&status)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_vm_rss_kib(proc_status: &str) -> Option<u64> {
    for line in proc_status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let num = rest.split_whitespace().next()?;
            return num.parse::<u64>().ok();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_status_vm_rss() {
        let sample = "Name:\tforge\nVmPeak:\t120000 kB\nVmRSS:\t  48256 kB\n";
        assert_eq!(parse_vm_rss_kib(sample), Some(48256));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_live_rss_on_linux() {
        let rss = read_current_rss_kib();
        assert!(rss.is_some_and(|v| v > 0));
    }
}
