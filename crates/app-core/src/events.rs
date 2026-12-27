use forge_common::{
    BackgroundTaskInfo, EnvironmentView, LayoutPreset, Notification, NotificationId,
    WorkspaceRecord,
};

/// Typed events broadcast from `AppCore` to UI or headless subscribers.
#[derive(Debug, Clone)]
pub enum AppEvent {
    EnvironmentChanged(EnvironmentView),
    LayoutUpdated,
    LayoutPresetApplied(LayoutPreset),
    ThemeChanged(String),
    GlassModeToggled(bool),
    WorkspaceOpened(WorkspaceRecord),
    NotificationPushed(Notification),
    NotificationDismissed(NotificationId),
    BackgroundTaskUpdated(BackgroundTaskInfo),
    CommandPaletteToggled(bool),
}
