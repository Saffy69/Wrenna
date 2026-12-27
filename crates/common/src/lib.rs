//! Shared domain identifiers, error types, and event primitives for FORGE.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use thiserror::Error;
use uuid::Uuid;

/// Unique identifier for a workspace registered in FORGE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceId(pub Uuid);

impl WorkspaceId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for WorkspaceId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Unique identifier for a background task tracked by the application shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TaskId(pub Uuid);

impl TaskId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for TaskId {
    fn default() -> Self {
        Self::new()
    }
}

/// Unique identifier for a user-facing toast notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NotificationId(pub Uuid);

impl NotificationId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for NotificationId {
    fn default() -> Self {
        Self::new()
    }
}

/// FORGE's primary user environments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum EnvironmentView {
    #[default]
    MissionControl,
    Editor,
    Ai,
    Collaboration,
    ModelCockpit,
    Extensions,
    Settings,
}

impl EnvironmentView {
    pub const ALL: [Self; 7] = [
        Self::MissionControl,
        Self::Editor,
        Self::Ai,
        Self::Collaboration,
        Self::ModelCockpit,
        Self::Extensions,
        Self::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MissionControl => "Mission Control",
            Self::Editor => "Editor",
            Self::Ai => "Assistant",
            Self::Collaboration => "Collaboration",
            Self::ModelCockpit => "Model Cockpit",
            Self::Extensions => "Extensions",
            Self::Settings => "Settings",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::MissionControl => "MISSIONS",
            Self::Editor => "EDITOR",
            Self::Ai => "AGENTS",
            Self::Collaboration => "COLLAB",
            Self::ModelCockpit => "MODELS",
            Self::Extensions => "EXTENSIONS",
            Self::Settings => "SETTINGS",
        }
    }
}

/// Layout presets for panels and docks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum LayoutPreset {
    #[default]
    EditorPreview,
    MissionFocus,
    CodeFocus,
    SplitReview,
    Zen,
}

impl LayoutPreset {
    pub const ALL: [Self; 5] = [
        Self::EditorPreview,
        Self::MissionFocus,
        Self::CodeFocus,
        Self::SplitReview,
        Self::Zen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::EditorPreview => "Editor & Preview",
            Self::MissionFocus => "Mission Focus",
            Self::CodeFocus => "Code Focus",
            Self::SplitReview => "Split Review",
            Self::Zen => "Zen Mode",
        }
    }
}

/// Metadata for a recently opened workspace folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub id: WorkspaceId,
    pub name: String,
    pub root_path: PathBuf,
    pub last_opened: DateTime<Utc>,
}

/// Severity level for UI notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NotificationLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// A transient or persistent user notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub id: NotificationId,
    pub level: NotificationLevel,
    pub title: String,
    pub detail: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl Notification {
    pub fn new(level: NotificationLevel, title: impl Into<String>, detail: Option<String>) -> Self {
        Self {
            id: NotificationId::new(),
            level,
            title: title.into(),
            detail,
            created_at: Utc::now(),
        }
    }
}

/// State of an asynchronous background task surfaced in the status bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackgroundTaskStatus {
    Running,
    Completed,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundTaskInfo {
    pub id: TaskId,
    pub label: String,
    pub status: BackgroundTaskStatus,
    pub started_at: DateTime<Utc>,
}

/// Common error type for cross-crate domain operations.
#[derive(Debug, Error)]
pub enum ForgeError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("validation error: {0}")]
    Validation(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("keychain error: {0}")]
    Keychain(String),
}

pub type ForgeResult<T> = Result<T, ForgeError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_views_have_labels() {
        assert_eq!(EnvironmentView::ALL.len(), 7);
        for view in EnvironmentView::ALL {
            assert!(!view.label().is_empty());
            assert!(!view.short_label().is_empty());
        }
    }

    #[test]
    fn workspace_id_roundtrip_serde() {
        let id = WorkspaceId::new();
        let json = serde_json::to_string(&id).expect("serialize");
        let parsed: WorkspaceId = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(id, parsed);
    }
}
