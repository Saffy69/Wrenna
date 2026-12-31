//! Read-only checks for the debug desktop smoke. No tool execution,
//! approval or modification of the assistant state is available here.
use super::*;

impl ForgeShell {
    #[doc(hidden)]
    pub fn agent_smoke_stage(&self) -> &'static str {
        let models = &self.ui.models;
        if models.source != Source::Launch
            || models.model() != Some("forge-agent-smoke")
            || !models
                .provider()
                .is_some_and(|p| p.is_local() && !p.has_key())
        {
            return "wrong connection";
        }
        let expected = [Access::Plan, Access::Read, Access::Edit];
        if self.ui.allowed() != expected {
            return "wrong permissions";
        }
        if self.ui.sheet == Some(Sheet::SharePrompt) {
            let Some(share) = &models.pending else {
                return "missing request";
            };
            if share.tools.as_deref() != Some(&expected[..]) {
                return "wrong request permissions";
            }
            if !share.request.documents.is_empty() || !share.request.history.is_empty() {
                return "unexpected context";
            }
            return if share.request.prompt.ends_with("\ntest") {
                "confirm"
            } else {
                "wrong draft"
            };
        }
        let Some((_, answer)) = self.ui.chats.active().turns.last() else {
            return if self.ui.chats.notice.is_some() {
                "request blocked"
            } else {
                "missing prompt"
            };
        };
        if answer.failure.is_some() {
            return "failed";
        }
        let Some(agent) = &models.agent else {
            return if answer.text == "Verified two changes."
                && answer.lines.iter().map(|(_, status)| status.as_str()).eq([
                    "Recorded", "Shared", "Shared", "Withheld", "Shared", "Shared", "Shared",
                    "Declined",
                ]) {
                "complete"
            } else {
                "unexpected outcome"
            };
        };
        if !self.active_agent(agent.id) || agent.allowed != expected || self.ui.sheet.is_some() {
            return "wrong context";
        }
        if !agent.reviewing {
            return "working";
        }
        if answer.plan.as_deref() != Some("Check the sample, update two files, verify changes.") {
            return "missing plan";
        }
        match agent.pending.as_ref() {
            Some(Pending::Approval { call, prepared }) => match &call.action {
                Action::Editor {
                    view: EditorView::Tabs,
                } => "tabs",
                Action::Editor {
                    view: EditorView::Selection,
                } => "selection",
                Action::Read { path, start } if path == "main.rs" && start == "1" => "read",
                Action::Edit { changes }
                    if changes.len() == 2
                        && matches!(prepared, Prepared::Files(patches) if patches.len() == 2)
                        && changes[0].path == "main.rs"
                        && changes[0].before == "before"
                        && changes[0].after == "after"
                        && changes[1].path == "src/status.rs"
                        && changes[1].before.is_empty()
                        && changes[1].after == "pub const READY: bool = true;\n" =>
                {
                    "edit"
                }
                Action::Outline { path } if path == "src/status.rs" => "outline",
                Action::Search { query, filter } if query == "READY" && filter == "src/" => {
                    "search"
                }
                Action::Open { path, .. } if path == "main.rs" => "decline",
                _ => "unexpected action",
            },
            Some(Pending::Result { call, output }) => match &call.action {
                Action::Editor {
                    view: EditorView::Tabs,
                } if output.contains("Active  ·  main.rs") => "tabs-result",
                Action::Editor {
                    view: EditorView::Selection,
                } if output.contains("Cursor 1:1") => "selection-result",
                Action::Read { .. } if output.contains("local-only-note") => "read-result",
                Action::Edit { .. } if output.starts_with("Saved main.rs, ") => "edit-result",
                Action::Outline { .. } if output.contains("Constant  READY") => "outline-result",
                Action::Search { .. } if output.contains("pub const READY") => "search-result",
                _ => "unexpected result",
            },
            _ => "missing review",
        }
    }
}
