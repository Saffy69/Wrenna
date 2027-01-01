use crate::config::LayoutState;
use chrono::{DateTime, Utc};
use forge_common::{ForgeError, ForgeResult, WorkspaceId, WorkspaceRecord};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use uuid::Uuid;

mod agent_activity;
mod missions;
pub use agent_activity::{
    ActivityDecision, ActivityEvent, ActivityRole, ActivityStatus, ActivityTool, AgentActivity,
};
pub use missions::MissionDraft;

/// The visible, workspace-relative file names. Preview contents stay on disk.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewSelection {
    pub left: Option<PathBuf>,
    pub right: Option<PathBuf>,
    pub focus_right: bool,
}

/// Per-project browser position, independent of the profile-wide registry.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionPreferences {
    pub selected: String,
    pub section: String,
}

/// Embedded SQLite WAL state store for workspaces, layouts, and app metadata.
pub struct StateStore {
    conn: Connection,
}

impl StateStore {
    pub fn open(path: &Path) -> ForgeResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .map_err(|e| ForgeError::Storage(format!("failed to open sqlite db: {e}")))?;
        let store = Self { conn };
        store.configure_and_migrate()?;
        Ok(store)
    }

    pub fn open_in_memory() -> ForgeResult<Self> {
        let conn = Connection::open_in_memory()
            .map_err(|e| ForgeError::Storage(format!("failed to open in-memory db: {e}")))?;
        let store = Self { conn };
        store.configure_and_migrate()?;
        Ok(store)
    }

    fn configure_and_migrate(&self) -> ForgeResult<()> {
        self.conn
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA foreign_keys = ON;
                 CREATE TABLE IF NOT EXISTS schema_meta (
                     key TEXT PRIMARY KEY,
                     value TEXT NOT NULL
                 );",
            )
            .map_err(|e| ForgeError::Storage(format!("sqlite pragma/meta init failed: {e}")))?;

        let current: i64 = self
            .conn
            .query_row(
                "SELECT value FROM schema_meta WHERE key = 'schema_version'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| ForgeError::Storage(e.to_string()))?
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);

        if current < 1 {
            self.conn
                .execute_batch(
                    "BEGIN IMMEDIATE;
                     CREATE TABLE IF NOT EXISTS recent_workspaces (
                         id TEXT PRIMARY KEY,
                         name TEXT NOT NULL,
                         root_path TEXT NOT NULL UNIQUE,
                         last_opened TEXT NOT NULL
                     );
                     CREATE TABLE IF NOT EXISTS kv_state (
                         key TEXT PRIMARY KEY,
                         json_value TEXT NOT NULL,
                         updated_at TEXT NOT NULL
                     );
                     INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('schema_version', '1');
                     COMMIT;",
                )
                .map_err(|e| ForgeError::Storage(format!("sqlite migration v1 failed: {e}")))?;
        }
        if current < 2 {
            self.conn
                .execute_batch(
                    "BEGIN IMMEDIATE;
                     CREATE TABLE IF NOT EXISTS mission_drafts (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         scope TEXT NOT NULL,
                         text TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS mission_drafts_scope_id
                         ON mission_drafts(scope, id DESC);
                     INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('schema_version', '2');
                     COMMIT;",
                )
                .map_err(|e| ForgeError::Storage(format!("sqlite migration v2 failed: {e}")))?;
        }
        if current < 3 {
            self.conn
                .execute_batch(
                    "BEGIN IMMEDIATE;
                     CREATE TABLE IF NOT EXISTS agent_activity_opt_in (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         workspace TEXT UNIQUE NOT NULL
                     );
                     CREATE TABLE IF NOT EXISTS agent_activity (
                         id INTEGER PRIMARY KEY AUTOINCREMENT,
                         workspace TEXT NOT NULL,
                         consent INTEGER NOT NULL,
                         body TEXT NOT NULL CHECK(length(CAST(body AS BLOB)) <= 8192)
                     );
                     CREATE INDEX IF NOT EXISTS agent_activity_workspace_id
                         ON agent_activity(workspace, id DESC);
                     INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('schema_version', '3');
                     COMMIT;",
                )
                .map_err(|e| ForgeError::Storage(format!("sqlite migration v3 failed: {e}")))?;
        }
        Ok(())
    }

    pub fn upsert_workspace(&self, record: &WorkspaceRecord) -> ForgeResult<WorkspaceId> {
        let path_str = record.root_path.to_string_lossy();
        // A project may already exist outside the in-memory recent list.
        let id: String = self
            .conn
            .query_row(
                "INSERT INTO recent_workspaces (id, name, root_path, last_opened)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(root_path) DO UPDATE SET
                     name = excluded.name,
                     last_opened = excluded.last_opened
                 RETURNING id",
                params![
                    record.id.to_string(),
                    record.name,
                    path_str.as_ref(),
                    record.last_opened.to_rfc3339()
                ],
                |row| row.get(0),
            )
            .map_err(|e| ForgeError::Storage(format!("upsert_workspace failed: {e}")))?;
        Uuid::parse_str(&id)
            .map(WorkspaceId)
            .map_err(|e| ForgeError::Storage(e.to_string()))
    }

    pub fn list_recent_workspaces(&self, limit: usize) -> ForgeResult<Vec<WorkspaceRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, root_path, last_opened
                 FROM recent_workspaces
                 ORDER BY last_opened DESC
                 LIMIT ?1",
            )
            .map_err(|e| ForgeError::Storage(e.to_string()))?;

        let rows = stmt
            .query_map(params![limit as i64], |row| {
                let id_str: String = row.get(0)?;
                let name: String = row.get(1)?;
                let root_path: String = row.get(2)?;
                let last_opened_str: String = row.get(3)?;
                Ok((id_str, name, root_path, last_opened_str))
            })
            .map_err(|e| ForgeError::Storage(e.to_string()))?;

        let mut out = Vec::new();
        for item in rows {
            let (id_str, name, root_path, last_opened_str) =
                item.map_err(|e| ForgeError::Storage(e.to_string()))?;
            let id = Uuid::parse_str(&id_str)
                .map(WorkspaceId)
                .map_err(|e| ForgeError::Storage(e.to_string()))?;
            let last_opened = DateTime::parse_from_rfc3339(&last_opened_str)
                .map(|dt| dt.with_timezone(&Utc))
                .map_err(|e| ForgeError::Storage(e.to_string()))?;
            out.push(WorkspaceRecord {
                id,
                name,
                root_path: PathBuf::from(root_path),
                last_opened,
            });
        }
        Ok(out)
    }

    pub fn save_layout(&self, layout: &LayoutState) -> ForgeResult<()> {
        self.save_state("layout_state", layout)
    }

    pub fn load_layout(&self) -> ForgeResult<Option<LayoutState>> {
        self.load_state("layout_state")
    }

    pub fn save_previews(&self, id: WorkspaceId, selection: &PreviewSelection) -> ForgeResult<()> {
        self.save_state(&format!("previews/{id}"), selection)
    }

    pub fn load_previews(&self, id: WorkspaceId) -> ForgeResult<Option<PreviewSelection>> {
        self.load_state(&format!("previews/{id}"))
    }

    /// Whether the user lets a language server run this project's code.
    /// `None` until they decide.
    pub fn load_language_choice(&self, id: WorkspaceId) -> ForgeResult<Option<bool>> {
        self.load_state(&format!("language/{id}"))
    }

    pub fn save_language_choice(&self, id: WorkspaceId, allowed: bool) -> ForgeResult<()> {
        self.save_state(&format!("language/{id}"), &allowed)
    }

    pub fn load_extension_preferences(&self, id: WorkspaceId) -> ForgeResult<ExtensionPreferences> {
        Ok(self
            .load_state(&format!("extensions/browser/{id}"))?
            .unwrap_or_default())
    }

    pub fn save_extension_preferences(
        &self,
        id: WorkspaceId,
        preferences: &ExtensionPreferences,
    ) -> ForgeResult<()> {
        self.save_state(&format!("extensions/browser/{id}"), preferences)
    }

    fn save_state(&self, key: &str, value: &impl Serialize) -> ForgeResult<()> {
        let json = serde_json::to_string(value)
            .map_err(|e| ForgeError::Storage(format!("serialize {key} failed: {e}")))?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO kv_state (key, json_value, updated_at)
                 VALUES (?1, ?2, ?3)",
                params![key, json, Utc::now().to_rfc3339()],
            )
            .map_err(|e| ForgeError::Storage(format!("save {key} failed: {e}")))?;
        Ok(())
    }

    fn load_state<T: DeserializeOwned>(&self, key: &str) -> ForgeResult<Option<T>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT json_value FROM kv_state WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| ForgeError::Storage(e.to_string()))?;

        raw.map(|json| serde_json::from_str(&json))
            .transpose()
            .map_err(|e| ForgeError::Storage(format!("parse {key} failed: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_common::LayoutPreset;

    #[test]
    fn corrupt_extension_preferences_are_reported_and_separate_from_editor_state() {
        let store = StateStore::open_in_memory().unwrap();
        let id = WorkspaceId::new();
        store
            .save_state(&format!("extensions/browser/{id}"), &"invalid preferences")
            .unwrap();
        assert!(store.load_extension_preferences(id).is_err());
        assert_eq!(store.load_previews(id).unwrap(), None);
        assert_eq!(store.load_layout().unwrap(), None);
        assert_eq!(
            store
                .load_extension_preferences(WorkspaceId::new())
                .unwrap(),
            ExtensionPreferences::default()
        );
    }

    #[test]
    fn extension_preferences_ignore_legacy_simulated_installs_and_toggles() {
        let store = StateStore::open_in_memory().unwrap();
        let project = WorkspaceId::new();
        store.save_state("extensions/installs", &"unused").unwrap();
        let legacy = serde_json::json!({"selected": "forge.rust-tools", "section": "Overview", "settings": {}});
        store
            .save_state(&format!("extensions/workspaces/{project}"), &legacy)
            .unwrap();
        assert_eq!(
            store.load_extension_preferences(project).unwrap(),
            ExtensionPreferences::default()
        );
        let new = ExtensionPreferences {
            selected: "forge.python-data".into(),
            section: "Contents".into(),
        };
        store.save_extension_preferences(project, &new).unwrap();
        assert_eq!(store.load_extension_preferences(project).unwrap(), new);
        assert_eq!(
            store
                .load_state::<serde_json::Value>(&format!("extensions/workspaces/{project}"))
                .unwrap(),
            Some(legacy)
        );
    }

    #[test]
    fn allowing_a_language_server_applies_to_one_project_and_can_be_undone() {
        let store = StateStore::open_in_memory().unwrap();
        let (project, other) = (WorkspaceId::new(), WorkspaceId::new());
        assert_eq!(store.load_language_choice(project).unwrap(), None);
        for allowed in [true, false] {
            store.save_language_choice(project, allowed).unwrap();
            let saved = store.load_language_choice(project).unwrap();
            assert_eq!(saved, Some(allowed));
        }
        assert_eq!(store.load_language_choice(other).unwrap(), None);
    }

    #[test]
    fn sqlite_persists_workspaces_and_layout() {
        let store = StateStore::open_in_memory().expect("open memory db");
        let rec = WorkspaceRecord {
            id: WorkspaceId::new(),
            name: "forge".into(),
            root_path: PathBuf::from("/tmp/forge"),
            last_opened: Utc::now(),
        };
        store.upsert_workspace(&rec).expect("upsert");
        let reopened = WorkspaceRecord {
            id: WorkspaceId::new(),
            ..rec.clone()
        };
        assert_eq!(store.upsert_workspace(&reopened).expect("reopen"), rec.id);
        let list = store.list_recent_workspaces(10).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "forge");

        let mut layout = LayoutState::default();
        layout.apply_preset(LayoutPreset::SplitReview);
        store.save_layout(&layout).expect("save layout");
        let restored = store.load_layout().expect("load layout").expect("present");
        assert_eq!(restored, layout);
    }
}
