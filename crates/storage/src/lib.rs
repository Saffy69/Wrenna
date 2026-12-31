//! Persistent configuration (TOML), local state (SQLite WAL), and OS keychain storage for FORGE.

pub mod config;
pub mod keychain;
pub mod paths;
pub mod sqlite;

pub use config::{
    ForgeConfig, KeybindingEntry, KeyboardPreferences, Keymap, LayoutState, TypographyConfig,
};
pub use keychain::{KeychainStore, OsKeychainStore, SecretValue};
pub use paths::ForgePaths;
pub use sqlite::{
    ActivityDecision, ActivityEvent, ActivityRole, ActivityStatus, ActivityTool, AgentActivity,
    MissionDraft, PreviewSelection, StateStore,
};
