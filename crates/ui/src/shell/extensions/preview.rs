//! A profile-wide install list and per-workspace preferences. SQLite keys
//! use stable package IDs and the same workspace UUIDs as editor previews.
use super::*;
use forge_common::WorkspaceId;
use forge_storage::sqlite::{ExtensionPreferences, PreviewInstall};
use gpui::ScrollAnchor;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    Overview,
    Commands,
    Changelog,
    Dependencies,
}

impl Section {
    pub const ALL: [Self; 4] = [
        Self::Overview,
        Self::Commands,
        Self::Changelog,
        Self::Dependencies,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Commands => "Commands",
            Self::Changelog => "Changelog",
            Self::Dependencies => "Dependencies",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Sample,
    Setting(usize),
    Command(usize),
    Resource(usize),
}

#[derive(Default)]
pub(super) struct Preview {
    workspace: Option<WorkspaceId>,
    initialized: bool,
    preferences: ExtensionPreferences,
    changed: bool,
    pub error: Option<&'static str>,
    pub section: Section,
    pub action: Option<Action>,
    pub anchor: Option<ScrollAnchor>,
    pub copied: Option<&'static str>,
}

impl Extensions {
    fn storage_error(&mut self, error: forge_common::ForgeError, message: &'static str) {
        tracing::warn!(%error, "Extension preview storage unavailable");
        self.preview.error = Some(message);
    }

    fn restore_preview(&mut self, core: &AppCore, id: Option<WorkspaceId>) {
        self.catalog = Catalog::default();
        self.preview = Preview {
            workspace: id,
            initialized: true,
            ..Default::default()
        };
        let warning = "Couldn’t read extension preferences. Changes will last for this session.";
        match core.load_preview_installs() {
            Ok(saved) => {
                for (i, item) in LISTINGS.iter().enumerate() {
                    if let Some(state) = saved.get(item.id) {
                        self.catalog.installed[i] = state.as_ref().map(|value| catalog::Install {
                            enabled: value.enabled,
                            current: item.previous != Some(value.version.as_str()),
                        });
                    }
                }
            }
            Err(error) => self.storage_error(error, warning),
        }
        let preferences = if id.is_some() {
            core.load_extension_preferences()
        } else {
            Ok(self.sample_preferences.clone())
        };
        match preferences {
            Ok(mut prefs) => {
                self.catalog.restore(&prefs.selected);
                self.preview.section = Section::ALL
                    .into_iter()
                    .find(|s| s.name() == prefs.section)
                    .unwrap_or_default();
                prefs.selected = LISTINGS[self.catalog.selected()].id.into();
                prefs.section = self.preview.section.name().into();
                self.preview.preferences = prefs;
            }
            Err(error) => self.storage_error(error, warning),
        }
        self.show_selected();
    }

    pub(super) fn sync_preview(&mut self, core: &AppCore, workspace: &Workspace) {
        let id = workspace.project_id(core);
        if !self.preview.initialized || self.preview.workspace != id {
            self.restore_preview(core, id);
            return;
        }
        // Never replace an unreadable preference row with defaults.
        let preview = &mut self.preview;
        let prefs = &mut preview.preferences;
        let selected = LISTINGS[self.catalog.selected()].id;
        if preview.error.is_some()
            || (!preview.changed
                && prefs.selected == selected
                && prefs.section == preview.section.name())
        {
            return;
        }
        prefs.selected = selected.into();
        prefs.section = preview.section.name().into();
        preview.changed = false;
        if id.is_none() {
            self.sample_preferences.clone_from(prefs);
        } else if let Err(error) = core.save_extension_preferences(prefs) {
            self.storage_error(
                error,
                "Couldn’t save preferences. Further changes will last for this session.",
            );
        }
    }

    pub(super) fn persist_install(&mut self, core: &AppCore, i: usize) {
        if self.preview.error.is_some() {
            return;
        }
        let install = self.catalog.installed[i].map(|state| PreviewInstall {
            version: self.catalog.version(i).into(),
            enabled: state.enabled,
        });
        if let Err(error) = core.save_preview_install(LISTINGS[i].id, install) {
            self.storage_error(
                error,
                "Couldn’t save the install list. Further changes will last for this session.",
            );
        }
    }

    pub(super) fn listing(&self) -> Listing {
        LISTINGS[self.catalog.selected()]
    }

    pub(super) fn settings(&self) -> [bool; 2] {
        let item = self.listing();
        std::array::from_fn(|index| {
            self.preview
                .preferences
                .settings
                .get(&item.setting_key(index))
                .copied()
                .unwrap_or(item.guide.settings[index].default)
        })
    }

    pub(super) fn sample(&self) -> String {
        (self.listing().guide.example)(self.settings())
    }

    fn toggle_setting(&mut self, index: usize) {
        let key = self.listing().setting_key(index);
        let next = !self.settings()[index];
        self.preview.preferences.settings.insert(key, next);
        self.preview.changed = true;
    }

    pub(super) fn section(&mut self, tab: Section) {
        self.preview.section = tab;
        self.clear_action();
        self.focus = Some(false);
        self.details.scroll_to_top_of_item(0);
    }

    pub(super) fn cycle_section(&mut self, reverse: bool) {
        let index = self.preview.section as usize;
        self.section(Section::ALL[(index + if reverse { 3 } else { 1 }) % 4]);
    }

    pub(super) fn clear_action(&mut self) {
        self.preview.action = None;
        self.preview.anchor = None;
        self.preview.copied = None;
    }

    pub(super) fn workspace_settings(&mut self) {
        self.section(Section::Overview);
        self.focus_action(Action::Setting(0));
    }

    fn focus_action(&mut self, action: Action) {
        self.preview.action = Some(action);
        self.preview.anchor = Some(ScrollAnchor::for_handle(self.details.clone()));
        self.focus = Some(false);
    }

    pub(super) fn cycle_action(&mut self, reverse: bool) {
        use Action::*;
        let mut actions = match self.preview.section {
            Section::Overview => vec![Sample, Setting(0), Setting(1)],
            Section::Commands => vec![Command(0), Command(1), Sample],
            _ => vec![],
        };
        actions.extend([Resource(0), Resource(1), Resource(2)]);
        let len = actions.len();
        let index = actions.iter().position(|a| Some(*a) == self.preview.action);
        let next = match (index, reverse) {
            (None, false) => 0,
            (None, true) => len - 1,
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
        };
        self.focus_action(actions[next]);
    }
}

impl ForgeShell {
    pub(super) fn extension_copy(
        &mut self,
        value: String,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(value));
        self.ui.extensions.preview.copied = Some(label);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.ui.extensions.preview.copied == Some(label) {
                    s.ui.extensions.preview.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn extension_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let ext = &mut self.ui.extensions;
        ext.focus = Some(false);
        let guide = ext.listing().guide;
        match action {
            Action::Setting(index) => ext.toggle_setting(index),
            Action::Command(index) => {
                self.extension_copy(guide.commands[index].1.into(), "Copied", cx)
            }
            Action::Resource(index) => cx.open_url(guide.resources[index].1),
            Action::Sample => {
                let body = ext.sample();
                self.workspace.add_scratch(guide.file.into());
                let index = self.workspace.current_index();
                self.workspace.tabs[index].body = body;
                self.run_command("env.editor", cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_storage::ForgePaths;

    #[test]
    fn exploring_the_memory_sample_never_reads_or_saves_the_last_projects_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let paths = ForgePaths::from_dirs(temp.path().join("cfg"), temp.path().join("data"));
        let mut core = AppCore::initialize(paths).unwrap();
        let project = core.open_workspace(temp.path()).unwrap();
        let disk = Workspace::new(Some(project.root_path), None);
        let sample = Workspace::new(None, None);
        let mut ext = Extensions::default();
        ext.sync_preview(&core, &disk);
        ext.toggle_setting(0);
        ext.section(Section::Commands);
        ext.sync_preview(&core, &disk);
        let saved = core.load_extension_preferences().unwrap();
        assert_eq!(saved.section, "Commands");
        ext.sync_preview(&core, &sample);
        assert_eq!(ext.preview.section, Section::Overview);
        assert_eq!(ext.settings(), [true, true]);
        ext.toggle_setting(1);
        ext.section(Section::Changelog);
        ext.sync_preview(&core, &sample);
        assert_eq!(core.load_extension_preferences().unwrap(), saved);
        ext.sync_preview(&core, &disk);
        assert_eq!(ext.preview.section, Section::Commands);
        assert_eq!(ext.settings(), [false, true]);
        ext.sync_preview(&core, &sample);
        assert_eq!(ext.preview.section, Section::Changelog);
        assert_eq!(ext.settings(), [true, false]);
    }

    #[test]
    fn installs_survive_relaunch_and_preferences_follow_workspace_ids() {
        let temp = tempfile::tempdir().unwrap();
        let paths = ForgePaths::from_dirs(temp.path().join("config"), temp.path().join("data"));
        let projects = ["one", "two"].map(|name| {
            let path = temp.path().join(name).join("same-name");
            std::fs::create_dir_all(&path).unwrap();
            path
        });
        let first_id = {
            let core = Mutex::new(AppCore::initialize(paths.clone()).unwrap());
            let id = core.lock().open_workspace(&projects[0]).unwrap().id;
            // Use the shell's canonical root, even when the temp directory is a symlink.
            let one = Workspace::from_core(&core);
            let core = core.lock();
            let mut ext = Extensions::default();
            ext.sync_preview(&core, &one);
            assert_eq!(ext.preview.workspace, Some(id));
            ext.toggle_setting(0);
            for (i, change) in [
                (0, Change::Toggle),
                (1, Change::Update),
                (4, Change::Install),
                (3, Change::Uninstall),
            ] {
                ext.catalog.change(i, change);
                ext.persist_install(&core, i);
            }
            ext.section(Section::Commands);
            ext.sync_preview(&core, &one);
            assert!(ext.preview.error.is_none());
            assert_eq!(core.load_preview_installs().unwrap()[LISTINGS[3].id], None);
            let saved = core.load_extension_preferences().unwrap();
            assert_eq!(saved.selected, LISTINGS[3].id);
            assert!(!saved.settings["rust-lang.rust-analyzer.inlayHints"]);
            id
        };
        let core = Mutex::new(AppCore::initialize(paths).unwrap());
        let one = Workspace::from_core(&core);
        let mut ext = Extensions::default();
        ext.sync_preview(&core.lock(), &one);
        assert_eq!(ext.preview.workspace, Some(first_id));
        assert_eq!(ext.preview.section, Section::Commands);
        assert_eq!(ext.listing().id, LISTINGS[3].id);
        assert_eq!(ext.catalog.group, Group::Recommended);
        assert!(!ext.catalog.can_navigate(true));
        assert!(!ext.catalog.installed[0].unwrap().enabled);
        assert!(ext.catalog.installed[1].unwrap().current);
        assert!(ext.catalog.installed[4].is_some());
        assert!(ext.catalog.installed[3].is_none());
        let second_id = core.lock().open_workspace(&projects[1]).unwrap().id;
        assert_ne!(first_id, second_id);
        assert_eq!(one.project_id(&core.lock()), None);
        let two = Workspace::from_core(&core);
        ext.sync_preview(&core.lock(), &two);
        assert_eq!(ext.preview.workspace, Some(second_id));
        assert_eq!(ext.preview.section, Section::Overview);
        assert_eq!(ext.settings(), [true, true]);
        assert!(!ext.catalog.installed[0].unwrap().enabled);
        ext.toggle_setting(1);
        ext.sync_preview(&core.lock(), &two);
        core.lock().open_workspace(&projects[0]).unwrap();
        let one = Workspace::from_core(&core);
        ext.sync_preview(&core.lock(), &one);
        assert_eq!(ext.preview.workspace, Some(first_id));
        ext.select(Group::Installed, 0);
        assert_eq!(ext.settings(), [false, true]);
        for path in projects {
            assert!(path.read_dir().unwrap().next().is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn preferences_follow_the_same_project_through_a_symlinked_parent() {
        let temp = tempfile::tempdir().unwrap();
        let paths = ForgePaths::from_dirs(temp.path().join("config"), temp.path().join("data"));
        let real = temp.path().join("private/var");
        let alias = temp.path().join("var");
        std::fs::create_dir_all(real.join("project")).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();

        let core = Mutex::new(AppCore::initialize(paths).unwrap());
        let opened = core.lock().open_workspace(alias.join("project")).unwrap();
        let workspace = Workspace::from_core(&core);
        let mut ext = Extensions::default();
        ext.sync_preview(&core.lock(), &workspace);
        assert_eq!(ext.preview.workspace, Some(opened.id));
        ext.section(Section::Commands);
        ext.sync_preview(&core.lock(), &workspace);

        let reopened = core.lock().open_workspace(real.join("project")).unwrap();
        assert_eq!(reopened.id, opened.id);
        let workspace = Workspace::from_core(&core);
        let mut restored = Extensions::default();
        restored.sync_preview(&core.lock(), &workspace);
        assert_eq!(restored.preview.section, Section::Commands);
    }

    #[test]
    fn bundled_guides_have_distinct_stable_preferences_and_plain_source() {
        let mut ext = Extensions::default();
        let mut keys = std::collections::HashSet::new();
        for (i, item) in LISTINGS.iter().enumerate() {
            ext.select(Group::Installed, i);
            assert!(keys.insert(item.id.to_owned()));
            let sample = ext.sample();
            assert_eq!(sample.lines().count(), 5);
            for index in 0..2 {
                assert!(keys.insert(item.setting_key(index)));
                let original = ext.settings();
                ext.toggle_setting(index);
                assert_ne!(original[index], ext.settings()[index]);
                if item.guide.language == "rust" {
                    assert_eq!(ext.sample(), sample);
                    assert!(!sample.contains(":f32"));
                } else {
                    assert_ne!(ext.sample(), sample);
                }
                ext.toggle_setting(index);
            }
            for (_, link) in item.guide.resources {
                assert!(link.starts_with("https://"));
            }
        }
    }

    #[test]
    fn keyboard_cycles_sections_and_resets_focus_on_search_and_navigation() {
        let mut ext = Extensions::default();
        ext.cycle_section(true);
        assert_eq!(ext.preview.section, Section::Dependencies);
        ext.cycle_action(true);
        assert_eq!(ext.preview.action, Some(Action::Resource(2)));
        ext.workspace_settings();
        assert_eq!(ext.preview.action, Some(Action::Setting(0)));
        ext.cycle_action(false);
        assert_eq!(ext.preview.action, Some(Action::Setting(1)));
        ext.refine(Filter::All, "docker".into());
        assert_eq!(ext.preview.action, None);
        ext.cycle_section(false);
        ext.cycle_action(false);
        assert_eq!(ext.preview.action, Some(Action::Command(0)));
        ext.navigate(true);
        assert_eq!(ext.preview.action, None);
        assert_eq!(ext.catalog.selected(), 0);
        ext.navigate(false);
        assert_eq!(ext.listing().name, "Docker");
    }
}
