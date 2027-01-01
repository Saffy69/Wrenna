use crate::commands::{CommandRegistry, KeymapRegistry};
use crate::events::AppEvent;
use chrono::Utc;
use forge_common::{
    BackgroundTaskInfo, BackgroundTaskStatus, EnvironmentView, ForgeError, ForgeResult,
    LayoutPreset, Notification, NotificationId, NotificationLevel, TaskId, WorkspaceId,
    WorkspaceRecord,
};
use forge_storage::{
    ForgeConfig, ForgePaths, KeyboardPreferences, LayoutState, PreviewSelection, StateStore,
};
use parking_lot::Mutex;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::broadcast;

/// A database handle scoped to a confirmed workspace. It remains valid when
/// a window changes projects, so a stopped run can record its final status.
#[derive(Clone)]
pub struct AgentActivityStore {
    db: Arc<Mutex<StateStore>>,
    project: WorkspaceId,
}

impl AgentActivityStore {
    pub fn enabled(&self) -> ForgeResult<bool> {
        self.db.lock().agent_activity_enabled(self.project)
    }

    pub fn set_enabled(&self, enabled: bool) -> ForgeResult<()> {
        self.db
            .lock()
            .set_agent_activity_enabled(self.project, enabled)
    }

    pub fn start(&self, activity: &forge_storage::AgentActivity) -> ForgeResult<Option<i64>> {
        self.db.lock().begin_agent_activity(self.project, activity)
    }

    pub fn update(&self, id: i64, activity: &forge_storage::AgentActivity) -> ForgeResult<()> {
        self.db
            .lock()
            .update_agent_activity(self.project, id, activity)
    }

    pub fn list(&self) -> ForgeResult<Vec<(i64, forge_storage::AgentActivity)>> {
        self.db.lock().list_agent_activity(self.project)
    }

    pub fn clear(&self) -> ForgeResult<()> {
        self.db.lock().clear_agent_activity(self.project)
    }
}

/// Central headless application controller.
/// Owns configuration, SQLite persistence, command/keymap registries, workspace state,
/// notifications, background task tracking, and typed event broadcasting.
pub struct AppCore {
    paths: ForgePaths,
    config: ForgeConfig,
    layout: LayoutState,
    store: Arc<Mutex<StateStore>>,
    allow_agent_activity: bool,
    commands: CommandRegistry,
    keymaps: KeymapRegistry,
    active_workspace: Option<WorkspaceRecord>,
    recent_workspaces: Vec<WorkspaceRecord>,
    notifications: Vec<Notification>,
    background_tasks: Vec<BackgroundTaskInfo>,
    palette_open: bool,
    events_tx: broadcast::Sender<AppEvent>,
}

impl AppCore {
    pub fn initialize(paths: ForgePaths) -> ForgeResult<Self> {
        paths.ensure_dirs()?;
        let config = ForgeConfig::load_or_create(&paths.config_file)?;
        let store = StateStore::open(&paths.db_file)?;
        let layout = store.load_layout()?.unwrap_or_else(|| {
            let mut l = LayoutState::default();
            l.apply_preset(config.default_layout);
            l
        });
        let recent_workspaces = store.list_recent_workspaces(12)?;
        let active_workspace = recent_workspaces
            .iter()
            .find(|ws| ws.root_path.is_dir())
            .cloned();
        let (commands, keymaps) = Self::registries(&config);
        let (events_tx, _) = broadcast::channel(128);

        Ok(Self {
            paths,
            config,
            layout,
            store: Arc::new(Mutex::new(store)),
            allow_agent_activity: true,
            commands,
            keymaps,
            active_workspace,
            recent_workspaces,
            notifications: Vec::new(),
            background_tasks: Vec::new(),
            palette_open: false,
            events_tx,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.events_tx.subscribe()
    }

    pub fn paths(&self) -> &ForgePaths {
        &self.paths
    }

    pub fn config(&self) -> &ForgeConfig {
        &self.config
    }

    pub fn layout(&self) -> &LayoutState {
        &self.layout
    }

    pub fn commands(&self) -> &CommandRegistry {
        &self.commands
    }

    pub fn keymaps(&self) -> &KeymapRegistry {
        &self.keymaps
    }

    pub fn active_workspace(&self) -> Option<&WorkspaceRecord> {
        self.active_workspace.as_ref()
    }

    pub fn recent_workspaces(&self) -> &[WorkspaceRecord] {
        &self.recent_workspaces
    }

    pub fn load_previews(&self) -> ForgeResult<Option<PreviewSelection>> {
        match &self.active_workspace {
            Some(workspace) => self.store.lock().load_previews(workspace.id),
            None => Ok(None),
        }
    }

    pub fn save_previews(&self, selection: &PreviewSelection) -> ForgeResult<()> {
        if let Some(workspace) = &self.active_workspace {
            self.store.lock().save_previews(workspace.id, selection)?;
        }
        Ok(())
    }

    pub fn language_choice(&self, project: WorkspaceId) -> ForgeResult<Option<bool>> {
        self.store.lock().load_language_choice(project)
    }

    pub fn set_language_choice(&self, project: WorkspaceId, allowed: bool) -> ForgeResult<()> {
        self.store.lock().save_language_choice(project, allowed)
    }

    /// Omit the local activity feature in sample and ephemeral profiles.
    pub fn disable_agent_activity(&mut self) {
        self.allow_agent_activity = false;
    }

    /// Capture the app-local database and project scope on the UI thread.
    /// The agent can write a final status after the active project changes.
    pub fn agent_activity_store(&self, project: WorkspaceId) -> Option<AgentActivityStore> {
        let active = self.active_workspace.as_ref()?;
        (self.allow_agent_activity && active.id == project).then(|| AgentActivityStore {
            db: self.store.clone(),
            project,
        })
    }

    pub fn load_missions(
        &self,
        project: Option<WorkspaceId>,
    ) -> ForgeResult<Vec<forge_storage::MissionDraft>> {
        self.store.lock().load_mission_drafts(project)
    }

    pub fn create_mission(
        &self,
        project: Option<WorkspaceId>,
        text: &str,
    ) -> ForgeResult<forge_storage::MissionDraft> {
        self.store.lock().save_mission_draft(project, None, text)
    }

    pub fn change_mission(
        &self,
        project: Option<WorkspaceId>,
        previous: &forge_storage::MissionDraft,
        replacement: Option<&str>,
    ) -> ForgeResult<()> {
        let store = self.store.lock();
        match replacement {
            Some(text) => store
                .save_mission_draft(project, Some(previous), text)
                .map(|_| ()),
            None => store.delete_mission_draft(project, previous),
        }
    }

    pub fn notifications(&self) -> &[Notification] {
        &self.notifications
    }

    pub fn background_tasks(&self) -> &[BackgroundTaskInfo] {
        &self.background_tasks
    }

    pub fn is_palette_open(&self) -> bool {
        self.palette_open
    }

    pub fn set_palette_open(&mut self, open: bool) {
        if self.palette_open != open {
            self.palette_open = open;
            let _ = self.events_tx.send(AppEvent::CommandPaletteToggled(open));
        }
    }

    pub fn set_environment(&mut self, env: EnvironmentView) -> ForgeResult<()> {
        self.layout.active_environment = env;
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::EnvironmentChanged(env));
        Ok(())
    }

    pub fn apply_layout_preset(&mut self, preset: LayoutPreset) -> ForgeResult<()> {
        let previous = self.layout.active_environment;
        self.layout.apply_preset(preset);
        self.persist_layout()?;
        if self.layout.active_environment != previous {
            let _ = self
                .events_tx
                .send(AppEvent::EnvironmentChanged(self.layout.active_environment));
        }
        let _ = self.events_tx.send(AppEvent::LayoutPresetApplied(preset));
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn toggle_left_dock(&mut self) -> ForgeResult<()> {
        self.layout.left_dock_open = !self.layout.left_dock_open;
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn toggle_right_dock(&mut self) -> ForgeResult<()> {
        self.layout.right_dock_open = !self.layout.right_dock_open;
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn toggle_bottom_dock(&mut self) -> ForgeResult<()> {
        self.layout.bottom_dock_open = !self.layout.bottom_dock_open;
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn toggle_split(&mut self) -> ForgeResult<()> {
        self.layout.split_active = !self.layout.split_active;
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn set_split_ratio(&mut self, ratio: f32) -> ForgeResult<()> {
        if !ratio.is_finite() {
            return Err(ForgeError::Validation("split ratio must be finite".into()));
        }
        let min = LayoutState::MIN_SPLIT_RATIO;
        let ratio = ratio.clamp(min, 1.0 - min);
        if self.layout.split_ratio != ratio {
            let mut next = self.layout.clone();
            next.split_ratio = ratio;
            self.store.lock().save_layout(&next)?;
            self.layout = next;
            let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        }
        Ok(())
    }

    pub fn adjust_left_dock_width(&mut self, delta_px: f32) -> ForgeResult<()> {
        self.layout.left_dock_width_px =
            (self.layout.left_dock_width_px + delta_px).clamp(180.0, 460.0);
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn adjust_right_dock_width(&mut self, delta_px: f32) -> ForgeResult<()> {
        self.layout.right_dock_width_px =
            (self.layout.right_dock_width_px + delta_px).clamp(220.0, 520.0);
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn adjust_bottom_dock_height(&mut self, delta_px: f32) -> ForgeResult<()> {
        self.layout.bottom_dock_height_px =
            (self.layout.bottom_dock_height_px + delta_px).clamp(120.0, 420.0);
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    /// Persist the native window's usable size for the next launch.
    pub fn set_window_size(&mut self, width_px: f32, height_px: f32) -> ForgeResult<()> {
        if !width_px.is_finite() || !height_px.is_finite() {
            return Err(ForgeError::Validation(
                "window dimensions must be finite".into(),
            ));
        }
        let width = width_px.clamp(820.0, 3840.0);
        let height = height_px.clamp(580.0, 2160.0);
        if (self.layout.window_width_px - width).abs() < 1.0
            && (self.layout.window_height_px - height).abs() < 1.0
        {
            return Ok(());
        }
        self.layout.window_width_px = width;
        self.layout.window_height_px = height;
        self.persist_layout()?;
        let _ = self.events_tx.send(AppEvent::LayoutUpdated);
        Ok(())
    }

    pub fn set_theme(&mut self, theme_id: impl Into<String>) -> ForgeResult<()> {
        let id = theme_id.into();
        let mut config = self.config.clone();
        config.theme = id.clone();
        config.save(&self.paths.config_file)?;
        self.config = config;
        let _ = self.events_tx.send(AppEvent::ThemeChanged(id));
        Ok(())
    }

    fn registries(config: &ForgeConfig) -> (CommandRegistry, KeymapRegistry) {
        let mut entries = config.keybindings.clone();
        entries.extend_from_slice(&config.keyboard.custom);
        (
            CommandRegistry::with_builtin_commands(&entries),
            KeymapRegistry::from_entries(&entries),
        )
    }

    pub fn set_keyboard_preferences(&mut self, keyboard: KeyboardPreferences) -> ForgeResult<()> {
        let mut config = self.config.clone();
        config.keyboard = keyboard;
        config.save(&self.paths.config_file)?;
        (self.commands, self.keymaps) = Self::registries(&config);
        self.config = config;
        Ok(())
    }

    pub fn set_editor_preferences(
        &mut self,
        size: f32,
        word_wrap: bool,
        reduce_motion: bool,
    ) -> ForgeResult<()> {
        if !size.is_finite() {
            return Err(ForgeError::Validation("Font size must be finite".into()));
        }
        let mut config = self.config.clone();
        config.typography.editor_font_size_px = size.clamp(11., 25.);
        config.word_wrap = word_wrap;
        config.reduce_motion = reduce_motion;
        config.save(&self.paths.config_file)?;
        self.config = config;
        Ok(())
    }

    pub fn set_inlay_hints(&mut self, shown: bool) -> ForgeResult<()> {
        let mut config = self.config.clone();
        config.inlay_hints = shown;
        config.save(&self.paths.config_file)?;
        self.config = config;
        Ok(())
    }

    pub fn toggle_theme(&mut self) -> ForgeResult<()> {
        self.toggle_theme_from(self.config.theme == "forge-daylight")
    }

    /// The window can resolve the appearance of custom themes, whose IDs
    /// don't tell the core whether the current palette is light or dark.
    pub fn toggle_theme_from(&mut self, light: bool) -> ForgeResult<()> {
        let (next, message) = if light {
            ("forge-obsidian", "Switched to Charcoal")
        } else {
            ("forge-daylight", "Switched to Ivory")
        };
        self.set_theme(next)?;
        self.push_notification(NotificationLevel::Info, message, None);
        Ok(())
    }

    pub fn is_glass_mode(&self) -> bool {
        self.config.glass_mode
    }

    pub fn toggle_glass_mode(&mut self) -> ForgeResult<bool> {
        let mut config = self.config.clone();
        config.glass_mode = !config.glass_mode;
        config.save(&self.paths.config_file)?;
        self.config = config;
        let _ = self
            .events_tx
            .send(AppEvent::GlassModeToggled(self.config.glass_mode));
        Ok(self.config.glass_mode)
    }

    pub fn open_workspace(&mut self, root_path: impl AsRef<Path>) -> ForgeResult<WorkspaceRecord> {
        let canonical = std::fs::canonicalize(root_path.as_ref()).map_err(|e| {
            ForgeError::Validation(format!(
                "workspace path '{}' is not accessible: {e}",
                root_path.as_ref().display()
            ))
        })?;
        if !canonical.is_dir() {
            return Err(ForgeError::Validation(format!(
                "workspace path '{}' is not a directory",
                canonical.display()
            )));
        }

        let name = canonical
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("workspace")
            .to_string();

        let mut record = WorkspaceRecord {
            id: WorkspaceId::new(),
            name,
            root_path: canonical,
            last_opened: Utc::now(),
        };

        {
            let store = self.store.lock();
            record.id = store.upsert_workspace(&record)?;
            self.recent_workspaces = store.list_recent_workspaces(12)?;
        }

        self.active_workspace = Some(record.clone());
        self.push_notification(
            NotificationLevel::Success,
            format!("Opened workspace: {}", record.name),
            Some(record.root_path.display().to_string()),
        );
        let _ = self
            .events_tx
            .send(AppEvent::WorkspaceOpened(record.clone()));
        Ok(record)
    }

    pub fn push_notification(
        &mut self,
        level: NotificationLevel,
        title: impl Into<String>,
        detail: Option<String>,
    ) -> NotificationId {
        let n = Notification::new(level, title, detail);
        let id = n.id;
        self.notifications.push(n.clone());
        if self.notifications.len() > 20 {
            self.notifications.remove(0);
        }
        let _ = self.events_tx.send(AppEvent::NotificationPushed(n));
        id
    }

    pub fn dismiss_notification(&mut self, id: NotificationId) {
        self.notifications.retain(|n| n.id != id);
        let _ = self.events_tx.send(AppEvent::NotificationDismissed(id));
    }

    pub fn start_background_task(&mut self, label: impl Into<String>) -> TaskId {
        let info = BackgroundTaskInfo {
            id: TaskId::new(),
            label: label.into(),
            status: BackgroundTaskStatus::Running,
            started_at: Utc::now(),
        };
        let id = info.id;
        self.background_tasks.push(info.clone());
        let _ = self.events_tx.send(AppEvent::BackgroundTaskUpdated(info));
        id
    }

    pub fn update_background_task(&mut self, id: TaskId, status: BackgroundTaskStatus) {
        if let Some(task) = self.background_tasks.iter_mut().find(|t| t.id == id) {
            task.status = status;
            let cloned = task.clone();
            let _ = self.events_tx.send(AppEvent::BackgroundTaskUpdated(cloned));
        }
    }

    pub fn running_task_count(&self) -> usize {
        self.background_tasks
            .iter()
            .filter(|t| matches!(t.status, BackgroundTaskStatus::Running))
            .count()
    }

    /// Execute a built-in command by ID. Returns true if handled.
    pub fn execute_command(&mut self, command_id: &str) -> ForgeResult<bool> {
        match command_id {
            "palette.toggle" => self.set_palette_open(!self.palette_open),
            "env.mission_control" => self.set_environment(EnvironmentView::MissionControl)?,
            "env.editor" => self.set_environment(EnvironmentView::Editor)?,
            "env.ai" => self.set_environment(EnvironmentView::Ai)?,
            "env.collaboration" => self.set_environment(EnvironmentView::Collaboration)?,
            "env.model_cockpit" => self.set_environment(EnvironmentView::ModelCockpit)?,
            "env.extensions" => self.set_environment(EnvironmentView::Extensions)?,
            "env.settings" => self.set_environment(EnvironmentView::Settings)?,
            "theme.toggle" => self.toggle_theme()?,
            "theme.toggle_glass" => {
                let enabled = self.toggle_glass_mode()?;
                self.push_notification(
                    NotificationLevel::Info,
                    format!(
                        "Glass Mode {}",
                        if enabled { "enabled" } else { "disabled" }
                    ),
                    None,
                );
            }
            "dock.toggle_left" => self.toggle_left_dock()?,
            "dock.toggle_right" => self.toggle_right_dock()?,
            "dock.toggle_bottom" => self.toggle_bottom_dock()?,
            "layout.toggle_split" => self.toggle_split()?,
            "layout.preset.editor" => self.apply_layout_preset(LayoutPreset::EditorPreview)?,
            "layout.preset.mission" => self.apply_layout_preset(LayoutPreset::MissionFocus)?,
            "layout.preset.code" => self.apply_layout_preset(LayoutPreset::CodeFocus)?,
            "layout.preset.split" => self.apply_layout_preset(LayoutPreset::SplitReview)?,
            "layout.preset.zen" => self.apply_layout_preset(LayoutPreset::Zen)?,
            "workspace.open_current" => {
                let cwd: PathBuf = std::env::current_dir()?;
                self.open_workspace(cwd)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn persist_layout(&self) -> ForgeResult<()> {
        self.store.lock().save_layout(&self.layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_geometry_is_bounded_and_survives_a_restart() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = ForgePaths::from_dirs(tmp.path().join("cfg"), tmp.path().join("data"));
        let mut core = AppCore::initialize(paths.clone()).expect("init");
        core.execute_command("env.settings").expect("settings");
        core.execute_command("layout.preset.split").expect("split");
        assert_eq!(core.layout().active_environment, EnvironmentView::Editor);
        core.set_split_ratio(1.5).expect("clamp right");
        assert_eq!(core.layout().split_ratio, 0.8);
        core.set_split_ratio(-1.).expect("clamp left");
        assert_eq!(core.layout().split_ratio, 0.2);
        core.set_split_ratio(0.63).expect("resize");
        assert!(core.set_split_ratio(f32::NAN).is_err());
        assert_eq!(core.layout().split_ratio, 0.63);
        core.toggle_split().expect("collapse");
        core.toggle_split().expect("reopen");
        drop(core);

        let mut restored = AppCore::initialize(paths).expect("restore");
        assert!(restored.layout().split_active);
        assert_eq!(restored.layout().split_ratio, 0.63);
        restored
            .execute_command("layout.preset.mission")
            .expect("dashboard");
        assert!(!restored.layout().split_active);
        assert_eq!(
            restored.layout().active_environment,
            EnvironmentView::MissionControl
        );
    }

    #[test]
    fn custom_bindings_survive_preset_changes_and_restart() {
        use forge_storage::config::{KeybindingEntry, Keymap};
        let tmp = tempfile::tempdir().unwrap();
        let paths = ForgePaths::from_dirs(tmp.path().join("cfg"), tmp.path().join("data"));
        let mut core = AppCore::initialize(paths.clone()).unwrap();
        assert_eq!(core.config().keyboard.preset, Keymap::VsCode);
        let mut prefs = KeyboardPreferences::default();
        prefs.custom.push(KeybindingEntry {
            command_id: "env.editor".into(),
            chord: "f7".into(),
        });
        core.set_keyboard_preferences(prefs.clone()).unwrap();
        prefs.preset = Keymap::Vim;
        core.set_keyboard_preferences(prefs.clone()).unwrap();
        assert_eq!(core.keymaps().resolve("F7"), Some("env.editor"));
        drop(core);
        let mut core = AppCore::initialize(paths).unwrap();
        assert_eq!(core.config().keyboard, prefs);
        assert_eq!(core.keymaps().resolve("F7"), Some("env.editor"));
        core.set_keyboard_preferences(KeyboardPreferences::default())
            .unwrap();
        assert_eq!(core.keymaps().resolve("F7"), None);
        assert_eq!(core.keymaps().resolve("Ctrl-2"), Some("env.editor"));
    }

    #[test]
    fn theme_toggle_uses_the_resolved_appearance_of_custom_themes() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = ForgePaths::from_dirs(tmp.path().join("cfg"), tmp.path().join("data"));
        let mut core = AppCore::initialize(paths.clone()).unwrap();
        for (light, expected) in [(false, "forge-daylight"), (true, "forge-obsidian")] {
            core.set_theme("custom").unwrap();
            core.toggle_theme_from(light).unwrap();
            assert_eq!(core.config().theme, expected);
        }
        drop(core);
        let mut core = AppCore::initialize(paths).unwrap();
        assert_eq!(core.config().theme, "forge-obsidian");
        core.execute_command("theme.toggle").unwrap();
        assert_eq!(core.config().theme, "forge-daylight");
    }

    #[test]
    fn app_core_persists_workspace_theme_and_layout_across_restarts() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let project_dir = tmp.path().join("sample-project");
        std::fs::create_dir_all(&project_dir).expect("mkdir");
        let paths = ForgePaths::from_dirs(tmp.path().join("cfg"), tmp.path().join("data"));

        {
            let mut core = AppCore::initialize(paths.clone()).expect("init 1");
            core.open_workspace(&project_dir).expect("open workspace");
            core.execute_command("env.editor").expect("switch env");
            core.execute_command("layout.preset.split")
                .expect("apply split");
            core.execute_command("theme.toggle").expect("toggle theme");
            core.set_window_size(1420.0, 860.0)
                .expect("persist window size");
            assert_eq!(core.config().theme, "forge-daylight");
            core.set_editor_preferences(18., true, true)
                .expect("editor settings");
            assert!(core.set_editor_preferences(f32::NAN, false, false).is_err());
            core.set_inlay_hints(false).expect("editor settings");
        }

        let restored = AppCore::initialize(paths).expect("init 2");
        assert_eq!(restored.config().theme, "forge-daylight");
        assert_eq!(restored.config().typography.editor_font_size_px, 18.);
        assert!(restored.config().word_wrap && restored.config().reduce_motion);
        assert!(!restored.config().inlay_hints);
        assert_eq!(
            restored.layout().active_environment,
            EnvironmentView::Editor
        );
        assert_eq!(restored.layout().preset, LayoutPreset::SplitReview);
        assert_eq!(restored.layout().window_width_px, 1420.0);
        assert_eq!(restored.layout().window_height_px, 860.0);
        assert!(restored.layout().split_active);
        assert_eq!(
            restored.active_workspace().map(|w| w.name.as_str()),
            Some("sample-project")
        );
    }
}
