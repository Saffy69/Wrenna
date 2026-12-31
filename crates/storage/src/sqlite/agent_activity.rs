//! Optional local records of agent decisions. Only fixed labels and times
//! reach storage. Prompts, tool arguments, results and error text stay out.
use super::{StateStore, params};
use chrono::{DateTime, Utc};
use forge_common::{ForgeError, ForgeResult, WorkspaceId};
use serde::{Deserialize, Serialize};

const PROJECT_LIMIT: i64 = 30;
const PROFILE_LIMIT: i64 = 300;
const OPT_IN_LIMIT: i64 = 200;
const EVENT_LIMIT: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityRole {
    Developer,
    Reviewer,
    Researcher,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityTool {
    Files,
    Edits,
    Shell,
    GitRead,
    GitWrite,
    GitHubRead,
    GitHubWrite,
    Collaboration,
    Extensions,
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityDecision {
    Allowed,
    Declined,
    Shared,
    Withheld,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityEvent {
    PlanRecorded,
    Tool(ActivityTool, ActivityDecision),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentActivity {
    pub role: ActivityRole,
    pub status: ActivityStatus,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    events: Vec<ActivityEvent>,
}

impl AgentActivity {
    pub fn new(role: ActivityRole, started_at: DateTime<Utc>) -> Self {
        Self {
            role,
            status: ActivityStatus::Running,
            started_at,
            ended_at: None,
            events: Vec::new(),
        }
    }

    pub fn events(&self) -> &[ActivityEvent] {
        &self.events
    }

    pub fn push(&mut self, event: ActivityEvent) {
        if self.events.len() < EVENT_LIMIT {
            self.events.push(event);
        }
    }
}

fn db(error: rusqlite::Error) -> ForgeError {
    ForgeError::Storage(error.to_string())
}

impl StateStore {
    pub fn agent_activity_enabled(&self, scope: WorkspaceId) -> ForgeResult<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_activity_opt_in WHERE workspace = ?1)",
                [scope.to_string()],
                |row| row.get(0),
            )
            .map_err(db)
    }

    pub fn set_agent_activity_enabled(&self, scope: WorkspaceId, enabled: bool) -> ForgeResult<()> {
        let transaction = self.conn.unchecked_transaction().map_err(db)?;
        if enabled {
            transaction
                .execute(
                    "INSERT OR IGNORE INTO agent_activity_opt_in(workspace) VALUES (?1)",
                    [scope.to_string()],
                )
                .map_err(db)?;
            transaction
                .execute(
                    "DELETE FROM agent_activity_opt_in WHERE id IN
                     (SELECT id FROM agent_activity_opt_in ORDER BY id DESC LIMIT -1 OFFSET ?1)",
                    [OPT_IN_LIMIT],
                )
                .map_err(db)?;
        } else {
            transaction
                .execute(
                    "DELETE FROM agent_activity_opt_in WHERE workspace = ?1",
                    [scope.to_string()],
                )
                .map_err(db)?;
        }
        transaction.commit().map_err(db)
    }

    pub fn begin_agent_activity(
        &self,
        scope: WorkspaceId,
        activity: &AgentActivity,
    ) -> ForgeResult<Option<i64>> {
        use rusqlite::OptionalExtension as _;
        let scope = scope.to_string();
        let body = serde_json::to_string(activity)
            .map_err(|error| ForgeError::Storage(error.to_string()))?;
        let transaction = self.conn.unchecked_transaction().map_err(db)?;
        let id = transaction
            .query_row(
                "INSERT INTO agent_activity(workspace, consent, body)
                 SELECT workspace, id, ?2 FROM agent_activity_opt_in WHERE workspace = ?1
                 RETURNING id",
                params![scope, body],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?;
        if id.is_some() {
            transaction
                .execute(
                    "DELETE FROM agent_activity WHERE id IN (SELECT id FROM agent_activity
                     WHERE workspace = ?1 ORDER BY id DESC LIMIT -1 OFFSET ?2)",
                    params![scope, PROJECT_LIMIT],
                )
                .map_err(db)?;
            transaction
                .execute(
                    "DELETE FROM agent_activity WHERE id IN
                     (SELECT id FROM agent_activity ORDER BY id DESC LIMIT -1 OFFSET ?1)",
                    [PROFILE_LIMIT],
                )
                .map_err(db)?;
        }
        transaction.commit().map_err(db)?;
        Ok(id)
    }

    pub fn update_agent_activity(
        &self,
        scope: WorkspaceId,
        id: i64,
        activity: &AgentActivity,
    ) -> ForgeResult<()> {
        let body = serde_json::to_string(activity)
            .map_err(|error| ForgeError::Storage(error.to_string()))?;
        self.conn
            .execute(
                "UPDATE agent_activity SET body = ?3 WHERE workspace = ?1 AND id = ?2
                 AND consent = (SELECT id FROM agent_activity_opt_in WHERE workspace = ?1)",
                params![scope.to_string(), id, body],
            )
            .map_err(db)?;
        Ok(())
    }

    pub fn list_agent_activity(
        &self,
        scope: WorkspaceId,
    ) -> ForgeResult<Vec<(i64, AgentActivity)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, body FROM agent_activity WHERE workspace = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(db)?;
        let rows = stmt
            .query_map(params![scope.to_string(), PROJECT_LIMIT], |row| {
                Ok((row.get(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db)?;
        rows.map(|row| {
            let (id, body) = row.map_err(db)?;
            let activity = serde_json::from_str::<AgentActivity>(&body)
                .map_err(|error| ForgeError::Storage(error.to_string()))?;
            Ok((id, activity))
        })
        .collect()
    }

    pub fn clear_agent_activity(&self, scope: WorkspaceId) -> ForgeResult<()> {
        self.conn
            .execute(
                "DELETE FROM agent_activity WHERE workspace = ?1",
                [scope.to_string()],
            )
            .map_err(db)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_is_opt_in_scoped_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("forge.db");
        let one = WorkspaceId::new();
        let two = WorkspaceId::new();
        let first = AgentActivity::new(ActivityRole::Developer, Utc::now());
        let second = AgentActivity::new(ActivityRole::Reviewer, Utc::now());
        let store = StateStore::open(&path).unwrap();
        assert!(!store.agent_activity_enabled(one).unwrap());
        assert_eq!(store.begin_agent_activity(one, &first).unwrap(), None);
        for scope in [one, two] {
            store.set_agent_activity_enabled(scope, true).unwrap();
        }
        let id = store.begin_agent_activity(one, &first).unwrap().unwrap();
        let id2 = store.begin_agent_activity(two, &second).unwrap().unwrap();
        store.update_agent_activity(two, id, &first).unwrap();
        drop(store);
        let store = StateStore::open(&path).unwrap();
        assert!(store.agent_activity_enabled(one).unwrap());
        assert_eq!(store.list_agent_activity(two).unwrap(), [(id2, second)]);
        assert_eq!(
            store.list_agent_activity(one).unwrap(),
            [(id, first.clone())]
        );
        store.set_agent_activity_enabled(one, false).unwrap();
        assert_eq!(store.begin_agent_activity(one, &first).unwrap(), None);
        store.set_agent_activity_enabled(one, true).unwrap();
        let mut finished = first.clone();
        finished.status = ActivityStatus::Completed;
        store.update_agent_activity(one, id, &finished).unwrap();
        assert_eq!(
            store.list_agent_activity(one).unwrap(),
            [(id, first.clone())]
        );
        store.clear_agent_activity(one).unwrap();
        // A live window cannot bring back a record that was cleared.
        store.update_agent_activity(one, id, &first).unwrap();
        assert!(store.list_agent_activity(one).unwrap().is_empty());
        assert_eq!(store.list_agent_activity(two).unwrap().len(), 1);
    }

    #[test]
    fn activity_and_preference_retention_are_bounded() {
        let store = StateStore::open_in_memory().unwrap();
        let scope = WorkspaceId::new();
        let mut activity = AgentActivity::new(ActivityRole::Developer, Utc::now());
        for _ in 0..EVENT_LIMIT + 1 {
            activity.push(ActivityEvent::Tool(
                ActivityTool::Collaboration,
                ActivityDecision::Withheld,
            ));
        }
        assert_eq!(activity.events().len(), EVENT_LIMIT);
        store.set_agent_activity_enabled(scope, true).unwrap();
        for _ in 0..PROJECT_LIMIT + 5 {
            store.begin_agent_activity(scope, &activity).unwrap();
        }
        let entries = store.list_agent_activity(scope).unwrap();
        assert_eq!(entries.len(), PROJECT_LIMIT as usize);
        assert_eq!(entries.first().unwrap().0, PROJECT_LIMIT + 5);
        assert_eq!(entries.last().unwrap().0, 6);
        for _ in 0..OPT_IN_LIMIT + 1 {
            let scope = WorkspaceId::new();
            store.set_agent_activity_enabled(scope, true).unwrap();
            for _ in 0..2 {
                store.begin_agent_activity(scope, &activity).unwrap();
            }
        }
        assert!(!store.agent_activity_enabled(scope).unwrap());
        assert!(store.list_agent_activity(scope).unwrap().is_empty());
        let n: i64 = store
            .conn
            .query_row("SELECT count(*) FROM agent_activity", [], |row| row.get(0))
            .unwrap();
        assert_eq!(n, PROFILE_LIMIT);
    }
}
