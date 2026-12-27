//! A separate SQLite connection serializes small view preferences by workspace
//! ID. An in-flight write never follows the user into a different project.
use super::*;
use forge_common::WorkspaceId;
use forge_storage::{StateStore, sqlite::ExtensionPreferences};
use tokio::sync::mpsc;

type Request = (WorkspaceId, Option<ExtensionPreferences>);

#[derive(Default)]
pub(super) struct Preferences {
    current: Option<Option<WorkspaceId>>,
    last: ExtensionPreferences,
    sample: ExtensionPreferences,
    loading: bool,
    pub failed: bool,
    sender: Option<mpsc::UnboundedSender<Request>>,
}

impl Extensions {
    fn remember(&self) -> ExtensionPreferences {
        ExtensionPreferences {
            selected: self.catalog.item().id.clone(),
            section: self.section.name().into(),
        }
    }

    fn unchanged(&self) -> bool {
        self.preferences.last.selected == self.catalog.item().id
            && self.preferences.last.section == self.section.name()
    }

    fn restore_view(&mut self, prefs: &ExtensionPreferences) {
        self.catalog.restore(&prefs.selected);
        self.section = Section::ALL
            .into_iter()
            .find(|s| s.name() == prefs.section)
            .unwrap_or_default();
        self.menu = None;
        self.show_selected();
        self.preferences.last = self.remember();
    }

    fn sync_view(&mut self, id: Option<WorkspaceId>) -> Option<Request> {
        if self.preferences.current != Some(id) {
            self.preferences.current = Some(id);
            self.preferences.failed = false;
            self.preferences.loading = id.is_some();
            self.hidden = false;
            let initial = if id.is_none() {
                self.preferences.sample.clone()
            } else {
                Default::default()
            };
            self.restore_view(&initial);
            return id.map(|id| (id, None));
        }
        if self.unchanged() || self.preferences.failed || self.preferences.loading {
            return None;
        }
        self.preferences.last = self.remember();
        if let Some(id) = id {
            Some((id, Some(self.preferences.last.clone())))
        } else {
            self.preferences.sample = self.preferences.last.clone();
            None
        }
    }

    fn loaded_view(&mut self, id: WorkspaceId, prefs: ExtensionPreferences) {
        if self.preferences.current == Some(Some(id)) {
            self.preferences.loading = false;
            // Never interrupt new navigation with a late result.
            if self.unchanged() && !self.catalog.filtered() && self.menu.is_none() {
                self.restore_view(&prefs);
            }
        }
    }
}

impl ForgeShell {
    pub(super) fn sync_extension_preferences(&mut self, cx: &mut Context<Self>) {
        let id = self.workspace.project_id(&self.core.lock());
        let ext = &mut self.ui.extensions;
        let Some(request) = ext.sync_view(id) else {
            return;
        };
        let sender = ext.preferences.sender.get_or_insert_with(|| {
            let (send, mut receive) = mpsc::unbounded_channel::<Request>();
            let path = self.core.lock().paths().db_file.clone();
            let handle = self.runtime.handle();
            cx.spawn(async move |this, cx| {
                let mut store = None;
                while let Some((workspace, save)) = receive.recv().await {
                    let db = path.clone();
                    let task = handle.spawn_blocking(move || {
                        let result = (|| {
                            if store.is_none() {
                                store = Some(StateStore::open(&db)?);
                            }
                            let db = store.as_ref().unwrap();
                            if let Some(prefs) = save {
                                db.save_extension_preferences(workspace, &prefs)
                                    .map(|_| None)
                            } else {
                                db.load_extension_preferences(workspace).map(Some)
                            }
                        })();
                        (store, result)
                    });
                    let result = match task.await {
                        Ok((db, result)) => {
                            store = db;
                            result.map_err(|err| err.to_string())
                        }
                        Err(error) => {
                            store = None;
                            Err(error.to_string())
                        }
                    };
                    if let Ok(None) = result {
                        continue;
                    }
                    if this.update(cx, |s, cx| {
                        let ext = &mut s.ui.extensions;
                        if ext.preferences.current != Some(Some(workspace)) { return; }
                        match result {
                            Ok(Some(prefs)) => ext.loaded_view(workspace, prefs),
                            Err(error) => {
                                tracing::warn!(%error, "Cannot load or save extension preferences");
                                ext.preferences.failed = true;
                            }
                            Ok(None) => {}
                        }
                        cx.notify();
                    }).is_err() { break; }
                }
            })
            .detach();
            send
        });
        if sender.send(request).is_err() {
            ext.preferences.failed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_storage::ForgePaths;

    #[test]
    fn browser_state_round_trips_by_canonical_project_id_and_the_sample_is_isolated() {
        let temp = tempfile::tempdir().unwrap();
        let projects = ["one", "two"].map(|p| {
            let path = temp.path().join(p).join("same-name");
            std::fs::create_dir_all(&path).unwrap();
            path
        });
        let paths = ForgePaths::from_dirs(temp.path().join("config"), temp.path().join("data"));
        let core = Mutex::new(AppCore::initialize(paths.clone()).unwrap());
        let store = StateStore::open(&paths.db_file).unwrap();
        let mut ext = Extensions::default();
        let one = core.lock().open_workspace(&projects[0]).unwrap().id;
        let ws = Workspace::from_core(&core);
        assert_eq!(ws.project_id(&core.lock()), Some(one));
        assert_eq!(ext.sync_view(Some(one)), Some((one, None)));
        ext.loaded_view(one, Default::default());
        ext.refine(Filter::All, "rsfreq".into());
        ext.section(Section::Contents);
        let (id, Some(saved)) = ext.sync_view(Some(one)).unwrap() else {
            panic!()
        };
        let two = core.lock().open_workspace(&projects[1]).unwrap().id;
        assert_eq!(ws.project_id(&core.lock()), None);
        assert_ne!(one, two);
        assert_eq!(ext.sync_view(Some(two)), Some((two, None)));
        store.save_extension_preferences(id, &saved).unwrap();
        ext.loaded_view(one, saved.clone());
        assert_eq!(ext.section, Section::Overview);
        ext.loaded_view(two, store.load_extension_preferences(two).unwrap());
        assert_eq!(ext.section, Section::Overview);
        assert_eq!(ext.sync_view(None), None);
        ext.section(Section::Changelog);
        assert_eq!(ext.sync_view(None), None);
        assert_eq!(
            store.load_extension_preferences(two).unwrap(),
            ExtensionPreferences::default()
        );
        ext.sync_view(Some(one));
        ext.loaded_view(one, store.load_extension_preferences(one).unwrap());
        assert_eq!(ext.section, Section::Contents);
        assert_eq!(ext.catalog.item().id, "forge.rust-tools");
        ext.sync_view(None);
        assert_eq!(ext.section, Section::Changelog);
        for path in projects {
            assert!(path.read_dir().unwrap().next().is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn canonical_project_is_stable_through_symlinked_parents() {
        let temp = tempfile::tempdir().unwrap();
        let real = temp.path().join("private/var");
        let alias = temp.path().join("var");
        std::fs::create_dir_all(real.join("project")).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let paths = ForgePaths::from_dirs(temp.path().join("config"), temp.path().join("data"));
        let core = Mutex::new(AppCore::initialize(paths).unwrap());
        let project = core.lock().open_workspace(alias.join("project")).unwrap();
        let ws = Workspace::from_core(&core);
        assert_eq!(ws.project_id(&core.lock()), Some(project.id));
        let again = core.lock().open_workspace(real.join("project")).unwrap();
        assert_eq!(again.id, project.id);
        assert_eq!(ws.project_id(&core.lock()), Some(again.id));
    }

    #[test]
    fn late_preference_load_does_not_replace_new_navigation() {
        let mut ext = Extensions::default();
        let one = WorkspaceId::new();
        ext.sync_view(Some(one));
        ext.refine(Filter::All, "line_summary.rs".into());
        ext.loaded_view(
            one,
            ExtensionPreferences {
                selected: "forge.review-lab".into(),
                section: "Changelog".into(),
            },
        );
        assert_eq!(ext.catalog.item().id, "forge.rust-tools");
        assert_eq!(ext.section, Section::Overview);
        assert_eq!(ext.sync_view(Some(one)), Some((one, Some(ext.remember()))));
    }
}
