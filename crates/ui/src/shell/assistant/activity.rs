//! Project-local agent activity. This data is separate from conversations
//! and never enters provider context or conversation exports.
use super::*;
use chrono::{Local, Utc};
use forge_app_core::state::AgentActivityStore;
use forge_assistant::{Role, agent::Access};
use forge_storage::{
    ActivityDecision, ActivityEvent, ActivityRole, ActivityStatus, ActivityTool, AgentActivity,
};

pub(super) struct Record {
    store: AgentActivityStore,
    id: i64,
    activity: AgentActivity,
}

impl Record {
    fn new(store: AgentActivityStore, role: Role) -> Option<Self> {
        let role = match role {
            Role::Developer => ActivityRole::Developer,
            Role::Reviewer => ActivityRole::Reviewer,
            Role::Researcher => ActivityRole::Researcher,
        };
        let activity = AgentActivity::new(role, Utc::now());
        let id = match store.start(&activity) {
            Ok(id) => id?,
            Err(_) => {
                tracing::warn!("Could not begin local agent activity.");
                return None;
            }
        };
        Some(Self {
            store,
            id,
            activity,
        })
    }

    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn decision(&mut self, access: Access, decision: ActivityDecision) {
        let tool = match access {
            Access::Plan => return,
            Access::Read => ActivityTool::Files,
            Access::Edit => ActivityTool::Edits,
            Access::Shell => ActivityTool::Shell,
            Access::GitRead => ActivityTool::GitRead,
            Access::GitWrite => ActivityTool::GitWrite,
            Access::GitHubRead => ActivityTool::GitHubRead,
            Access::GitHubWrite => ActivityTool::GitHubWrite,
            Access::Collaboration => ActivityTool::Collaboration,
            Access::Extensions => ActivityTool::Extensions,
            Access::Project => ActivityTool::Project,
        };
        self.activity.push(ActivityEvent::Tool(tool, decision));
        self.save();
    }

    pub fn plan(&mut self) {
        self.activity.push(ActivityEvent::PlanRecorded);
        self.save();
    }

    pub fn finish(&mut self, status: ActivityStatus) {
        if self.activity.status == ActivityStatus::Running {
            self.activity.status = status;
            self.activity.ended_at = Some(Utc::now());
            self.save();
        }
    }

    fn save(&self) {
        if self.store.update(self.id, &self.activity).is_err() {
            tracing::warn!("Could not update local agent activity.");
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    enabled: bool,
    entries: Vec<(i64, AgentActivity)>,
    expanded: Option<i64>,
    confirm_clear: bool,
    error: Option<&'static str>,
}

fn labels(event: ActivityEvent) -> (&'static str, &'static str) {
    match event {
        ActivityEvent::PlanRecorded => ("Plan", "Recorded"),
        ActivityEvent::Tool(tool, decision) => (
            match tool {
                ActivityTool::Files => "Read files",
                ActivityTool::Edits => "Edit files",
                ActivityTool::Shell => "Run command",
                ActivityTool::GitRead => "Inspect Git",
                ActivityTool::GitWrite => "Change Git",
                ActivityTool::GitHubRead => "Read GitHub",
                ActivityTool::GitHubWrite => "Change GitHub",
                ActivityTool::Collaboration => "Collaboration",
                ActivityTool::Extensions => "Extensions",
                ActivityTool::Project => "Project",
            },
            match decision {
                ActivityDecision::Allowed => "Allowed",
                ActivityDecision::Declined => "Declined",
                ActivityDecision::Shared => "Result shared",
                ActivityDecision::Withheld => "Result withheld",
            },
        ),
    }
}

impl ForgeShell {
    pub(super) fn activity_store(&self) -> Option<AgentActivityStore> {
        let core = self.core.lock();
        if self.workspace.is_installed_sierra(&core.paths().data_dir) {
            return None;
        }
        core.agent_activity_store(self.workspace.project_id(&core)?)
    }

    pub(super) fn start_activity(&self, role: Role) -> Option<Record> {
        Record::new(self.activity_store()?, role)
    }

    pub(super) fn toggle_activity(&mut self, cx: &mut Context<Self>) {
        if self.ui.chats.activity.take().is_some() {
            self.ui.chats.find = true;
        } else {
            self.ui.chats.activity = Some(Panel::default());
            self.ui.chats.query = None;
            self.refresh_activity();
        }
        cx.notify();
    }

    pub(super) fn refresh_activity(&mut self) {
        if self.ui.chats.activity.is_none() {
            return;
        }
        let Some(store) = self.activity_store() else {
            self.ui.chats.activity = None;
            return;
        };
        let panel = self.ui.chats.activity.as_mut().unwrap();
        match store
            .enabled()
            .and_then(|enabled| store.list().map(|entries| (enabled, entries)))
        {
            Ok((enabled, entries)) => {
                panel.enabled = enabled;
                panel.entries = entries;
                panel.error = None;
            }
            Err(_) => panel.error = Some("Could not load local agent activity."),
        }
    }

    fn set_activity_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if let Some(store) = self.activity_store() {
            if store.set_enabled(enabled).is_ok() {
                self.refresh_activity();
            } else if let Some(panel) = &mut self.ui.chats.activity {
                panel.error = Some("Could not change the activity setting.");
            }
        }
        cx.notify();
    }

    fn clear_activity(&mut self, cx: &mut Context<Self>) {
        if let Some(store) = self.activity_store()
            && let Some(panel) = &mut self.ui.chats.activity
        {
            if !panel.confirm_clear {
                panel.confirm_clear = true;
            } else if store.clear().is_ok() {
                panel.confirm_clear = false;
                panel.expanded = None;
                self.refresh_activity();
            } else {
                panel.error = Some("Could not clear local activity.");
            }
        }
        cx.notify();
    }

    pub(super) fn activity_panel(&self, u: &Ui, panel: &Panel, cx: &mut Context<Self>) -> Div {
        let on = panel.enabled;
        let active = self
            .ui
            .models
            .agent
            .as_ref()
            .and_then(agent::Agent::activity_id);
        let mut history = col()
            .id("local-agent-activity-list")
            .overflow_y_scroll()
            .flex_1()
            .gap(u.p(5.));
        if panel.entries.is_empty() {
            history = history.child(
                col()
                    .p(u.p(12.))
                    .gap(u.p(4.))
                    .child(u.text("No saved runs"))
                    .child(options::detail(
                        u,
                        if on {
                            "The next agent run in this project will appear here."
                        } else {
                            "Turn on saving to keep activity for future runs in this project."
                        },
                    )),
            );
        }
        for (id, entry) in &panel.entries {
            let id = *id;
            let expanded = panel.expanded == Some(id);
            let (status, tone) = match entry.status {
                ActivityStatus::Running if active == Some(id) => ("Running", u.active()),
                ActivityStatus::Running => ("No final status", u.text_muted),
                ActivityStatus::Completed => ("Completed", u.status_success),
                ActivityStatus::Failed => ("Failed", u.status_warning),
                ActivityStatus::Interrupted => ("Interrupted", u.text_muted),
            };
            let role = match entry.role {
                ActivityRole::Developer => "Developer",
                ActivityRole::Reviewer => "Reviewer",
                ActivityRole::Researcher => "Researcher",
            };
            let start = entry
                .started_at
                .with_timezone(&Local)
                .format("%b %-d, %H:%M");
            let title = row()
                .gap(u.p(8.))
                .child(surfaces::glyph(u, "history", 30., tone))
                .child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .child(u.text(role))
                        .child(u.sub(start.to_string())),
                )
                .child(surfaces::chip(u, status, tone))
                .child(u.mark(if expanded { "down" } else { "right" }, 13., u.text_muted));
            let mut details = col().gap(u.p(4.)).px(u.p(12.)).pb(u.p(10.));
            if let Some(ended_at) = entry.ended_at {
                details = details.child(u.sub(format!(
                    "Ended {}",
                    ended_at.with_timezone(&Local).format("%b %-d, %H:%M"),
                )));
            }
            if entry.events().is_empty() {
                details = details.child(u.sub("No recorded decisions"));
            }
            for &event in entry.events() {
                let (tool, result) = labels(event);
                details = details.child(
                    row()
                        .gap(u.p(8.))
                        .child(u.text(tool))
                        .child(space())
                        .child(u.sub(result)),
                );
            }
            history = history.child(
                col()
                    .flex_none()
                    .rounded(u.p(11.))
                    .bg(u.bg_elevated)
                    .border_1()
                    .border_color(u.hairline())
                    .child(
                        u.hit(format!("agent-activity-{id}"), cx, move |s, _| {
                            if let Some(panel) = &mut s.ui.chats.activity {
                                panel.expanded = (!expanded).then_some(id);
                            }
                        })
                        .w_full()
                        .p(u.p(8.))
                        .aria_expanded(expanded)
                        .child(title.w_full()),
                    )
                    .when(expanded, |d| d.child(details)),
            );
        }
        col()
            .flex_1()
            .min_h_0()
            .gap(u.p(8.))
            .child(
                row().flex_wrap().gap(u.p(7.))
                    .child(
                        u.hit("agent-activity-opt-in", cx, move |s, cx| s.set_activity_enabled(!on, cx))
                            .aria_label(if on { "Turn off saving agent activity" } else { "Save future agent activity" })
                            .aria_selected(on)
                            .gap(u.p(8.)).px(u.p(8.)).h(u.p(32.))
                            .bg(u.bg_elevated)
                            .child(u.text("Save activity"))
                            .child(u.switch_track("agent-activity", on)),
                    )
                    .child(space())
                    .when(!panel.entries.is_empty(), |d| d.child(
                        u.hit("clear-agent-activity", cx, |s, cx| s.clear_activity(cx))
                            .px(u.p(8.)).h(u.p(26.))
                            .bg(u.hover())
                            .child(u.text(if panel.confirm_clear { "Confirm clear" } else { "Clear" })),
                    ))
                    .when(panel.confirm_clear, |d| d.child(
                        u.hit("keep-agent-activity", cx, |s, _| {
                            if let Some(panel) = &mut s.ui.chats.activity {
                                panel.confirm_clear = false;
                            }
                        })
                        .px(u.p(8.)).h(u.p(26.))
                        .child(u.text("Cancel")),
                    )),
            )
            .child(options::detail(u, "Saves roles, times, status and decisions on this device for up to 30 runs per project and 300 overall. Excludes chat text, files and results. Turning off saving keeps earlier entries."))
            .when_some(panel.error, |d, error| d.child(options::detail(u, error).text_color(u.status_warning)))
            .child(history)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_storage::ForgePaths;

    #[test]
    fn record_lifecycle_keeps_scope_and_shutdown_is_terminal() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = ForgePaths::from_dirs(tmp.path().join("config"), tmp.path().join("data"));
        let mut core = AppCore::initialize(paths).unwrap();
        let project = core.open_workspace(tmp.path()).unwrap().id;
        let store = core.agent_activity_store(project).unwrap();
        assert!(Record::new(store.clone(), Role::Reviewer).is_none());
        store.set_enabled(true).unwrap();
        let mut record = Record::new(store.clone(), Role::Developer).unwrap();
        record.plan();
        record.decision(Access::Edit, ActivityDecision::Declined);
        record.decision(Access::Read, ActivityDecision::Allowed);
        record.decision(Access::Read, ActivityDecision::Withheld);
        let other = core.open_workspace(tmp.path().join("data")).unwrap().id;
        assert!(core.agent_activity_store(project).is_none());
        assert!(
            core.agent_activity_store(other)
                .unwrap()
                .list()
                .unwrap()
                .is_empty()
        );
        record.finish(ActivityStatus::Completed);
        record.finish(ActivityStatus::Interrupted);
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0].1;
        assert_eq!(entry.status, ActivityStatus::Completed);
        assert!(entry.ended_at.is_some());
        assert_eq!(
            entry.events(),
            [
                ActivityEvent::PlanRecorded,
                ActivityEvent::Tool(ActivityTool::Edits, ActivityDecision::Declined),
                ActivityEvent::Tool(ActivityTool::Files, ActivityDecision::Allowed),
                ActivityEvent::Tool(ActivityTool::Files, ActivityDecision::Withheld),
            ]
        );
        core.disable_agent_activity();
        assert!(core.agent_activity_store(other).is_none());
    }
}
