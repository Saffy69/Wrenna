use super::{StateStore, params};
use forge_common::{ForgeError, ForgeResult, WorkspaceId};

/// A locally saved plan. Mission drafts do not start a process or a model request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissionDraft {
    pub id: i64,
    pub text: String,
}

fn scope(workspace: Option<WorkspaceId>) -> String {
    workspace.map_or_else(|| "sample".into(), |id| id.to_string())
}

fn changed() -> ForgeError {
    ForgeError::Validation(
        "This draft was changed or removed in another window. Reopen the draft list.".into(),
    )
}

fn storage(error: rusqlite::Error) -> ForgeError {
    ForgeError::Storage(error.to_string())
}

impl StateStore {
    pub fn load_mission_drafts(
        &self,
        workspace: Option<WorkspaceId>,
    ) -> ForgeResult<Vec<MissionDraft>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, text FROM mission_drafts WHERE scope = ?1 ORDER BY id DESC")
            .map_err(storage)?;
        stmt.query_map([scope(workspace)], |row| {
            Ok(MissionDraft {
                id: row.get(0)?,
                text: row.get(1)?,
            })
        })
        .map_err(storage)?
        .collect::<Result<_, _>>()
        .map_err(storage)
    }

    pub fn save_mission_draft(
        &self,
        workspace: Option<WorkspaceId>,
        previous: Option<&MissionDraft>,
        text: &str,
    ) -> ForgeResult<MissionDraft> {
        let text = text.trim();
        if text.is_empty() || text.chars().take(2001).count() > 2000 {
            return Err(ForgeError::Validation(
                "Enter a mission draft of up to 2,000 characters.".into(),
            ));
        }
        let scope = scope(workspace);
        let id = if let Some(previous) = previous {
            let rows = self.conn.execute(
                "UPDATE mission_drafts SET text = ?1 WHERE scope = ?2 AND id = ?3 AND text = ?4",
                params![text, scope, previous.id, previous.text],
            ).map_err(storage)?;
            if rows != 1 {
                return Err(changed());
            }
            previous.id
        } else {
            self.conn
                .query_row(
                    "INSERT INTO mission_drafts (scope, text) VALUES (?1, ?2) RETURNING id",
                    params![scope, text],
                    |row| row.get(0),
                )
                .map_err(storage)?
        };
        Ok(MissionDraft {
            id,
            text: text.into(),
        })
    }

    pub fn delete_mission_draft(
        &self,
        workspace: Option<WorkspaceId>,
        draft: &MissionDraft,
    ) -> ForgeResult<()> {
        let rows = self
            .conn
            .execute(
                "DELETE FROM mission_drafts WHERE scope = ?1 AND id = ?2 AND text = ?3",
                params![scope(workspace), draft.id, draft.text],
            )
            .map_err(storage)?;
        if rows == 1 { Ok(()) } else { Err(changed()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::PreviewSelection;
    use rusqlite::Connection;

    #[test]
    fn migrates_v1_and_keeps_drafts_private_to_each_scope_across_restart() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("forge.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(
            "CREATE TABLE schema_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO schema_meta VALUES ('schema_version', '1');
             CREATE TABLE kv_state (key TEXT PRIMARY KEY, json_value TEXT NOT NULL, updated_at TEXT NOT NULL);",
        ).unwrap();
        drop(connection);
        let first_project = WorkspaceId::new();
        let a = Some(first_project);
        let b = Some(WorkspaceId::new());
        let db = StateStore::open(&path).unwrap();
        db.save_previews(first_project, &PreviewSelection::default())
            .unwrap();
        let first = db.save_mission_draft(a, None, "  First plan  ").unwrap();
        let second = db.save_mission_draft(a, None, "Second plan").unwrap();
        let b1 = db.save_mission_draft(b, None, "Other project").unwrap();
        let sample = db.save_mission_draft(None, None, "Sample plan").unwrap();
        drop(db);
        let db = StateStore::open(&path).unwrap();
        assert_eq!(
            db.load_previews(first_project).unwrap(),
            Some(PreviewSelection::default())
        );
        assert_eq!(first.text, "First plan");
        assert_eq!(db.load_mission_drafts(a).unwrap(), [second, first]);
        assert_eq!(db.load_mission_drafts(b).unwrap(), [b1]);
        assert_eq!(db.load_mission_drafts(None).unwrap(), [sample]);
    }

    #[test]
    fn editing_and_deleting_check_the_scope_and_original_text() {
        let db = StateStore::open_in_memory().unwrap();
        let workspace = Some(WorkspaceId::new());
        let initial = db
            .save_mission_draft(workspace, None, "First plan")
            .unwrap();
        assert!(
            db.save_mission_draft(None, Some(&initial), "Wrong scope")
                .is_err()
        );
        assert!(db.delete_mission_draft(None, &initial).is_err());
        let edited = db
            .save_mission_draft(workspace, Some(&initial), "Edited plan")
            .unwrap();
        assert_eq!(edited.id, initial.id);
        assert!(
            db.save_mission_draft(workspace, Some(&initial), "Stale edit")
                .is_err()
        );
        assert!(db.delete_mission_draft(workspace, &initial).is_err());
        assert_eq!(
            db.load_mission_drafts(workspace).unwrap(),
            std::slice::from_ref(&edited)
        );
        db.delete_mission_draft(workspace, &edited).unwrap();
        assert!(db.load_mission_drafts(workspace).unwrap().is_empty());
        assert!(db.save_mission_draft(workspace, None, "  ").is_err());
        assert!(
            db.save_mission_draft(workspace, None, &"é".repeat(2049))
                .is_err()
        );
    }
}
