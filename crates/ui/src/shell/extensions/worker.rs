//! One profile-wide operation at a time. Downloads run on the app's Tokio
//! runtime. Profile reads, writes and indexing never run on the GPUI thread.
use super::*;
use forge_extensions::{CatalogSource, Error, Registry, Result};
use tokio::sync::oneshot;

#[derive(Clone)]
pub(super) enum Operation {
    Open,
    Reload,
    Refresh,
    Change(String, Change),
}

impl Operation {
    fn network(&self) -> bool {
        matches!(self, Self::Refresh)
            || matches!(self, Self::Change(_, change) if change.downloads())
    }

    fn progress(&self) -> String {
        match self {
            Self::Open | Self::Reload => "Reading installed extensions…".into(),
            Self::Refresh => "Checking the catalog on GitHub…".into(),
            Self::Change(id, change) if change.downloads() => {
                format!("Downloading {id} from GitHub…")
            }
            Self::Change(id, _) => format!("Saving changes to {id}…"),
        }
    }

    fn success(&self, registry: &Registry) -> Option<String> {
        Some(match self {
            Self::Open => return None,
            Self::Reload => "Reloaded installed extensions.".into(),
            Self::Refresh => {
                let n = registry
                    .entries()
                    .iter()
                    .filter(|e| e.update_available())
                    .count();
                let status = match n {
                    0 => "No updates available.".into(),
                    1 => "One update available.".into(),
                    _ => format!("{n} updates available."),
                };
                format!("Catalog refreshed. {status}")
            }
            Self::Change(id, change) => {
                let verb = match change {
                    Change::Install => "Installed",
                    Change::Repair => "Repaired",
                    Change::Update => "Updated",
                    Change::Enable => "Enabled",
                    Change::Disable => "Disabled",
                    Change::Uninstall => "Uninstalled",
                };
                match registry.entry(id).and_then(|e| e.installed()) {
                    Some(l) => format!("{verb} {} v{}.", l.metadata.name, l.metadata.version),
                    None => format!("{verb} {id}."),
                }
            }
        })
    }

    async fn run(self, registry: Option<Registry>, path: PathBuf) -> Result<Registry> {
        let Some(registry) = registry else {
            return tokio::task::spawn_blocking(move || Registry::open(path)).await?;
        };
        match self {
            Self::Refresh => registry.refresh().await,
            Self::Change(id, change) if change.downloads() => registry.install(&id).await,
            _ => {
                tokio::task::spawn_blocking(move || match self {
                    Self::Change(id, Change::Uninstall) => registry.remove(&id),
                    Self::Change(id, Change::Enable) => registry.set_enabled(&id, true),
                    Self::Change(id, Change::Disable) => registry.set_enabled(&id, false),
                    _ => registry.reload(),
                })
                .await?
            }
        }
    }
}

pub(super) struct Notice {
    pub text: String,
    pub warning: bool,
    pub retry: Option<Operation>,
}

impl Notice {
    pub fn success(text: String) -> Self {
        Self {
            text,
            warning: false,
            retry: None,
        }
    }

    fn error(error: Error, retry: Operation) -> Self {
        tracing::warn!(%error, "Extension operation failed");
        let text = match error {
            Error::Storage(_) | Error::Profile(_) => {
                "Cannot read or save the extension profile. Check disk space and permissions."
                    .into()
            }
            _ => error.to_string(),
        };
        Self {
            text,
            warning: true,
            retry: Some(retry),
        }
    }
}

#[derive(Default)]
pub(super) struct Worker {
    pub busy: Option<String>,
    pub cancel: Option<oneshot::Sender<()>>,
    pub notice: Option<Notice>,
}

impl Worker {
    pub fn idle(&self) -> bool {
        self.busy.is_none()
    }

    pub fn clear_success(&mut self) {
        if self.notice.as_ref().is_some_and(|notice| !notice.warning) {
            self.notice = None;
        }
    }

    pub fn cancel(&mut self) {
        if let Some(signal) = self.cancel.take() {
            self.busy = Some("Stopping the download…".into());
            let _ = signal.send(());
        }
    }
}

async fn execute(
    operation: Operation,
    current: Option<Registry>,
    path: PathBuf,
    mut cancel: oneshot::Receiver<()>,
) -> (Option<Snapshot>, Option<Notice>) {
    let request = operation.clone().run(current.clone(), path);
    let result = if operation.network() {
        tokio::select! {
            result = request => result,
            _ = &mut cancel => Err(Error::Cancelled),
        }
    } else {
        request.await
    };
    let (next, mut notice) = match result {
        Ok(registry) => {
            let notice = operation.success(&registry).map(Notice::success);
            (registry, notice)
        }
        // A cancel can race the commit. Never assume the old pin is current.
        Err(error @ (Error::Stale | Error::Cancelled)) => {
            let Some(registry) = current else {
                return (None, Some(Notice::error(error, Operation::Reload)));
            };
            let warning = matches!(error, Error::Stale);
            let reload = tokio::task::spawn_blocking(move || registry.reload()).await;
            match reload.unwrap_or_else(|e| Err(e.into())) {
                Ok(next) => (next, Some(Notice {
                    text: if warning {
                        "Another window changed your extensions. Reloaded the profile. Try again."
                    } else {
                        "Reloaded installed extensions after the stop request."
                    }.into(),
                    warning,
                    retry: None,
                })),
                Err(error) => return (None, Some(Notice::error(error, Operation::Reload))),
            }
        }
        Err(error) => return (None, Some(Notice::error(error, operation))),
    };
    if next.source() == CatalogSource::InvalidCache {
        notice = Some(Notice {
            text: "The saved catalog is damaged. Using the bundled catalog.".into(),
            warning: true,
            retry: Some(Operation::Refresh),
        });
    }
    (Some(Snapshot::from_registry(next)), notice)
}

impl ForgeShell {
    pub(in crate::shell) fn load_extensions(&mut self, cx: &mut Context<Self>) {
        self.extension_operation(Operation::Open, cx);
    }

    pub(super) fn extension_operation(&mut self, operation: Operation, cx: &mut Context<Self>) {
        let ext = &mut self.ui.extensions;
        if !ext.worker.idle() {
            return;
        }
        ext.clear_action();
        ext.menu = None;
        let current = ext.catalog.snapshot.registry.clone();
        let path = self.core.lock().paths().data_dir.clone();
        let (signal, cancel) = oneshot::channel();
        ext.worker = Worker {
            busy: Some(operation.progress()),
            cancel: operation.network().then_some(signal),
            notice: None,
        };
        let task = self
            .runtime
            .spawn(execute(operation, current, path, cancel));
        cx.spawn(async move |this, cx| {
            let (snapshot, notice) = task
                .await
                .unwrap_or_else(|err| (None, Some(Notice::error(err.into(), Operation::Reload))));
            let _ = this.update(cx, |s, cx| {
                let ext = &mut s.ui.extensions;
                ext.worker = Worker {
                    notice,
                    ..Default::default()
                };
                ext.clear_action();
                ext.menu = None;
                if let Some(snapshot) = snapshot {
                    ext.catalog.replace(snapshot);
                    ext.show_selected();
                    // No completion menu, including one parked in the other
                    // pane, may continue offering an old or disabled body.
                    for state in s.workspace.tabs.iter().filter_map(|t| t.state.as_ref()) {
                        state.update(cx, |v, cx| v.dismiss_completion_overlay(cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_are_explicit_and_local_changes_are_offline() {
        assert!(Operation::Refresh.network());
        for (change, expected) in [
            (Change::Install, true),
            (Change::Repair, true),
            (Change::Update, true),
            (Change::Disable, false),
            (Change::Enable, false),
            (Change::Uninstall, false),
        ] {
            assert_eq!(
                Operation::Change("forge.test".into(), change).network(),
                expected
            );
        }
        assert!(!Operation::Open.network() && !Operation::Reload.network());
    }

    #[tokio::test]
    async fn broken_profile_supports_retry_and_does_not_create_a_fake_install() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("missing");
        let (_, cancel) = oneshot::channel();
        let (result, notice) = execute(Operation::Open, None, path.clone(), cancel).await;
        assert!(result.is_none());
        let error = notice.unwrap();
        assert!(error.warning);
        std::fs::create_dir(&path).unwrap();
        let (_, cancel) = oneshot::channel();
        let (result, notice) = execute(error.retry.unwrap(), None, path, cancel).await;
        assert!(notice.is_none());
        let registry = result.unwrap().registry.unwrap();
        assert_eq!(registry.enabled().count(), 0);
        assert!(registry.entries().iter().all(|e| e.installed().is_none()));
    }
}
