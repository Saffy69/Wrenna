//! A single-flight host for provider tools. The provider never owns a
//! workspace or runs code. Action approval and sharing the result are two
//! separate decisions bound to a project, chat, connection and one ticket.
mod editor_context;
mod extension_list;
pub(in crate::shell) mod files;
mod github;
#[cfg(debug_assertions)]
mod smoke;
mod view;

use super::*;
use forge_assistant::agent::{Access, Action, Call, Decision, EditorView, MAX_RESULT, Run, Step};
use forge_storage::{ActivityDecision, ActivityStatus};
use language::Checked;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

pub(super) const TOOLS: [(&str, &str, &str, Access); 10] = [
    (
        "doc",
        "Read files",
        "Search files, inspect open tabs and selections, and read symbols and diagnostics.",
        Access::Read,
    ),
    (
        "editor",
        "Edit files",
        "Review exact replacements or new files before saving a batch.",
        Access::Edit,
    ),
    (
        "log",
        "Run commands",
        "Execute a shell command with your user permissions. This can access files outside the project.",
        Access::Shell,
    ),
    (
        "branch",
        "Inspect Git",
        "Read branches, history, status and diffs.",
        Access::GitRead,
    ),
    (
        "save",
        "Change Git",
        "Stage, unstage, commit or switch local branches.",
        Access::GitWrite,
    ),
    (
        "globe",
        "Read GitHub",
        "Query the connected account, reviews and repository activity.",
        Access::GitHubRead,
    ),
    (
        "open",
        "Change GitHub",
        "Manage repositories, sync branches, issues and reviews.",
        Access::GitHubWrite,
    ),
    (
        "team",
        "Collaboration",
        "Prepare a local channel draft. Only you can send it.",
        Access::Collaboration,
    ),
    (
        "package",
        "Extensions",
        "List installed packs and open enabled templates in new buffers.",
        Access::Extensions,
    ),
    (
        "plan",
        "Project planning",
        "Create mission drafts and connect project map nodes.",
        Access::Project,
    ),
];

impl Session {
    pub(super) fn tool_enabled(&self, index: usize) -> bool {
        if index < 2 {
            self.permissions[index]
        } else {
            self.tool_access[index - 2]
        }
    }
    pub(super) fn toggle_tool(&mut self, index: usize) {
        if self.models.agent.is_some() {
            self.stop_chat();
        }
        if index < 2 {
            self.permissions[index] = !self.permissions[index];
        } else {
            self.tool_access[index - 2] = !self.tool_access[index - 2];
        }
    }
    pub(super) fn allowed(&self) -> Vec<Access> {
        std::iter::once(Access::Plan)
            .chain(
                TOOLS
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| self.tool_enabled(*i))
                    .filter(|(_, (_, _, _, access))| *access != Access::Edit || self.permissions[0])
                    .map(|(_, t)| t.3),
            )
            .collect()
    }
}

pub(super) fn tool_summary(allowed: &[Access]) -> String {
    let enabled = TOOLS
        .iter()
        .filter(|t| allowed.contains(&t.3))
        .map(|t| t.1)
        .collect::<Vec<_>>();
    if enabled.is_empty() {
        "Planning only".into()
    } else {
        enabled.join(", ")
    }
}

enum Prepared {
    Direct,
    Files(Vec<files::Patch>),
    Git(Box<project_tools::GitReview>),
    Transfer((String, String)),
    Issue(Box<forge_app_core::github::RepositoryRequest>),
}

impl Prepared {
    fn needs_snapshot(action: &Action) -> bool {
        matches!(action, Action::Edit { .. } | Action::GitWrite { .. })
            || matches!(action, Action::GitHubWrite { action, .. } if matches!(action.as_str(), "push" | "pull_ff"))
    }

    fn snapshot(
        root: &std::path::Path,
        change: &Action,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        match change {
            Action::Edit { changes } => files::prepare(root, changes, cancel).map(Self::Files),
            Action::GitWrite { .. } => project_tools::GitReview::prepare(root, change)
                .map(|git| Self::Git(Box::new(git)))
                .map_err(|e| e.to_string()),
            Action::GitHubWrite { .. } => {
                forge_app_core::github::local_branch_tip(root).map(Self::Transfer)
            }
            _ => unreachable!(),
        }
    }
}

enum Pending {
    Approval { call: Call, prepared: Prepared },
    Result { call: Call, output: String },
    Executing(Call),
}

pub(super) struct Agent {
    id: Uuid,
    root: PathBuf,
    chat: usize,
    connection: Uuid,
    allowed: Vec<Access>,
    run: Run,
    pending: Option<Pending>,
    ticket: Uuid,
    job: Option<tokio::task::AbortHandle>,
    cancel: Arc<AtomicBool>,
    command: Option<Arc<AtomicBool>>,
    remote: Option<forge_app_core::github::CancellationToken>,
    issue: Option<github::ViewedIssue>,
    activity: Option<activity::Record>,
    pub(super) reviewing: bool,
    review_text: view::ReviewText,
    review_buttons: [gpui::FocusHandle; 2],
}

impl Agent {
    pub(super) fn activity_id(&self) -> Option<i64> {
        self.activity.as_ref().map(activity::Record::id)
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort();
        }
        if let Some(token) = self.remote.take() {
            token.cancel();
        }
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(stop) = &self.command {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(activity) = &mut self.activity {
            activity.finish(ActivityStatus::Interrupted);
        }
    }
}

fn bounded(mut output: String) -> String {
    if output.is_empty() {
        return "No results.".into();
    }
    if output.len() > MAX_RESULT {
        output.truncate(output.floor_char_boundary(MAX_RESULT - 64));
        output.push_str("\n[Truncated to 32 KiB. Request a smaller section.]");
    }
    output
}

/// Long compiler logs usually put their summary and exit details at the
/// bottom. Preserve both ends of the task output in the result review.
fn command_excerpt(output: String) -> String {
    if output.len() <= MAX_RESULT {
        return output;
    }
    let prefix = output.floor_char_boundary(MAX_RESULT / 4);
    let suffix = output.ceil_char_boundary(output.len() - (MAX_RESULT - prefix - 80));
    format!(
        "{}\n[Middle of command output omitted to fit 32 KiB.]\n{}",
        &output[..prefix],
        &output[suffix..]
    )
}

impl ForgeShell {
    pub(in crate::shell) fn track_agent_github(
        &mut self,
        token: forge_app_core::github::CancellationToken,
    ) {
        if let Some(a) = &mut self.ui.models.agent {
            a.remote = Some(token);
        }
    }
    fn active_agent(&self, id: Uuid) -> bool {
        self.ui.models.agent.as_ref().is_some_and(|a| {
            a.id == id
                && self.workspace.root.as_ref() == Some(&a.root)
                && a.chat == self.ui.chats.current
                && self.ui.models.instance == a.connection
        })
    }
    fn task_answer(&mut self) -> &mut Answer {
        let chat = self.ui.chats.active_mut();
        chat.updated = chrono::Local::now();
        chat.scroll.scroll_to_bottom();
        &mut chat.turns.last_mut().expect("agent always has an answer").1
    }
    pub(super) fn start_agent(
        &mut self,
        share: sharing::Share,
        allowed: Vec<Access>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = share.root else {
            self.ui.chats.notice = Some("Open a project to start an agent.".into());
            return;
        };
        let run = match Run::new(share.request) {
            Ok(run) => run,
            Err(e) => {
                self.ui.chats.notice = Some(e.to_string());
                return;
            }
        };
        let id = Uuid::new_v4();
        let activity = self.start_activity(run.request.role);
        self.ui.send(Answer {
            activity: "Starting agent…".into(),
            detail: format!(
                "{}\n{}",
                self.ui.models.destination(),
                tool_summary(&allowed)
            ),
            exchange: Some(provider::Exchange {
                instance: share.instance,
                model: run.request.model.clone(),
                state: provider::State::Streaming,
                edit: false,
            }),
            ..Default::default()
        });
        self.ui.models.agent = Some(Agent {
            id,
            root,
            chat: share.chat,
            connection: share.instance,
            allowed,
            run,
            pending: None,
            ticket: Uuid::new_v4(),
            job: None,
            cancel: Arc::new(AtomicBool::new(false)),
            command: None,
            remote: None,
            issue: None,
            activity,
            reviewing: false,
            review_text: view::ReviewText::default(),
            review_buttons: std::array::from_fn(|_| cx.focus_handle()),
        });
        self.next_step(id, cx);
    }

    fn next_step(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if !self.active_agent(id) {
            return;
        }
        let Some(provider) = self.ui.models.provider().cloned() else {
            return;
        };
        let a = self.ui.models.agent.as_mut().unwrap();
        let allowed = a.allowed.clone();
        a.reviewing = false;
        let run = a.run.clone();
        let n = run.count() + 1;
        let task = self
            .runtime
            .spawn(async move { provider.step(&run, &allowed).await });
        a.job = Some(task.abort_handle());
        let limit = forge_assistant::agent::MAX_STEPS;
        self.task_answer().activity = if n > limit {
            "Agent  ·  Preparing summary…".into()
        } else {
            format!("Agent  ·  Step {n} of {limit}  ·  Thinking…")
        };
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .map_err(|_| "Agent request stopped.".to_owned())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |s, cx| {
                if !s.active_agent(id) {
                    return;
                }
                s.ui.models.agent.as_mut().unwrap().job = None;
                match result {
                    Ok(Step::Done(answer)) => s.end_agent(Ok(answer)),
                    Err(error) => s.end_agent(Err(error)),
                    Ok(Step::Tool(call)) => {
                        if !s.ui.allowed().contains(&call.action.access()) {
                            s.end_agent(Err("Tool disabled.".into()));
                        } else if let Action::Plan { steps } = &call.action {
                            s.task_answer().plan = Some(steps.clone());
                            s.record_action(id, call, String::new(), Decision::PlanRecorded, cx);
                        } else if matches!(&call.action, Action::GitHubWrite { action, .. } if matches!(action.as_str(), "edit" | "clear_body")) {
                            let issue = s.ui.models.agent.as_mut().unwrap().issue.take();
                            match github::edit(issue, &call.action) {
                                Ok(query) => s.review_agent_call(call, Prepared::Issue(Box::new(query)), cx),
                                Err(error) => s.review_result(call, format!("No changes made. {error}"), cx),
                            }
                        } else if Prepared::needs_snapshot(&call.action) {
                            let change = call.action.clone();
                            let root = s.workspace.root.clone().unwrap();
                            let cancel = s.ui.models.agent.as_ref().unwrap().cancel.clone();
                            s.task_answer().activity = "Preparing changes for review…".into();
                            cx.spawn(async move |this, cx| {
                                let prepared = cx
                                    .background_executor()
                                    .spawn(
                                        async move { Prepared::snapshot(&root, &change, &cancel) },
                                    )
                                    .await;
                                let _ = this.update(cx, |s, cx| {
                                    if !s.active_agent(id) {
                                        return;
                                    }
                                    match prepared {
                                        Ok(prepared) => s.review_agent_call(call, prepared, cx),
                                        Err(error) => s.review_result(
                                            call,
                                            format!("No changes made. {error}"),
                                            cx,
                                        ),
                                    }
                                    cx.notify();
                                });
                            })
                            .detach();
                        } else {
                            s.review_agent_call(call, Prepared::Direct, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn review_agent_call(&mut self, call: Call, prepared: Prepared, cx: &mut Context<Self>) {
        self.begin_review(Pending::Approval { call, prepared }, cx);
        self.task_answer().activity = "Agent  ·  Waiting for your approval".into();
    }

    fn begin_review(&mut self, pending: Pending, cx: &mut Context<Self>) {
        let a = self.ui.models.agent.as_mut().unwrap();
        a.ticket = Uuid::new_v4();
        a.review_text = view::ReviewText::new(&pending);
        a.pending = Some(pending);
        a.command = None;
        a.reviewing = true;
        // A key held across a fast request or a mouse click can never leave
        // the next action focused for approval.
        a.review_buttons = std::array::from_fn(|_| cx.focus_handle());
    }

    fn review_result(&mut self, call: Call, output: String, cx: &mut Context<Self>) {
        self.begin_review(
            Pending::Result {
                call,
                output: bounded(output),
            },
            cx,
        );
        self.task_answer().activity = "Agent  ·  Review the result before sharing".into();
    }

    fn record_action(
        &mut self,
        id: Uuid,
        call: Call,
        output: String,
        decision: Decision,
        cx: &mut Context<Self>,
    ) {
        if !self.active_agent(id) {
            return;
        }
        let name = view::label(&call.action);
        let access = call.action.access();
        let a = self.ui.models.agent.as_mut().unwrap();
        if matches!(&call.action, Action::GitHubRead { action, .. } if action == "view")
            && decision != Decision::Shared
        {
            a.issue = None;
        }
        let count = a.run.count() + 1;
        if let Err(error) = a.run.record(call, bounded(output), decision) {
            self.end_agent(Err(error.to_string()));
            return;
        }
        if let Some(activity) = &mut a.activity {
            match decision {
                Decision::Shared => activity.decision(access, ActivityDecision::Shared),
                Decision::Declined => activity.decision(access, ActivityDecision::Declined),
                Decision::Withheld => activity.decision(access, ActivityDecision::Withheld),
                Decision::PlanRecorded => activity.plan(),
            }
        }
        self.refresh_activity();
        let status = match decision {
            Decision::Shared => "Shared",
            Decision::Declined => "Declined",
            Decision::Withheld => "Withheld",
            Decision::PlanRecorded => "Recorded",
        };
        self.task_answer()
            .lines
            .push((format!("{count}   {name}"), status.into()));
        self.next_step(id, cx);
    }

    fn end_agent(&mut self, result: Result<String, String>) {
        if let Some(mut agent) = self.ui.models.agent.take()
            && let Some(activity) = &mut agent.activity
        {
            activity.finish(if result.is_ok() {
                ActivityStatus::Completed
            } else {
                ActivityStatus::Failed
            });
        }
        self.refresh_activity();
        let answer = self.task_answer();
        match result {
            Ok(text) => {
                answer.text = text;
                answer.finish_exchange(provider::State::Complete, "Agent finished");
            }
            Err(error) => {
                answer.failure = Some(error);
                answer.finish_exchange(provider::State::Failed, "Agent stopped");
            }
        }
    }

    fn decide(&mut self, ticket: Uuid, approve: bool, cx: &mut Context<Self>) {
        let Some(a) = &self.ui.models.agent else {
            return;
        };
        let id = a.id;
        if ticket != a.ticket || !a.reviewing || !self.active_agent(id) || self.ui.sheet.is_some() {
            return;
        }
        let a = self.ui.models.agent.as_mut().unwrap();
        a.reviewing = false;
        a.review_text = view::ReviewText::default();
        match a.pending.take() {
            Some(Pending::Result { call, output }) => {
                if approve {
                    self.record_action(id, call, output, Decision::Shared, cx);
                } else {
                    self.record_action(id, call, String::new(), Decision::Withheld, cx);
                }
            }
            Some(Pending::Approval { call, prepared }) => {
                if !approve {
                    self.record_action(id, call, String::new(), Decision::Declined, cx);
                    return;
                }
                if !self.ui.allowed().contains(&call.action.access()) {
                    self.end_agent(Err("This permission changed.".into()));
                    return;
                }
                let action = call.action.clone();
                let agent = self.ui.models.agent.as_mut().unwrap();
                if let Some(activity) = &mut agent.activity {
                    activity.decision(action.access(), ActivityDecision::Allowed);
                }
                agent.pending = Some(Pending::Executing(call));
                self.refresh_activity();
                self.task_answer().activity = format!("Agent  ·  {}…", view::label(&action));
                self.execute_action(id, action, prepared, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(in crate::shell) fn agent_result(
        &mut self,
        id: Uuid,
        output: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        if !self.active_agent(id) {
            return;
        }
        if let Some(Pending::Executing(call)) =
            self.ui.models.agent.as_mut().unwrap().pending.take()
        {
            self.review_result(call, output.unwrap_or_else(|e| format!("Error: {e}")), cx);
            cx.notify();
        }
    }

    /// Wait for the language servers to finish with the latest edits. Returns
    /// false if there are none and only the syntax check is available.
    fn agent_checks(&mut self, id: Uuid, root: PathBuf, cx: &mut Context<Self>) -> bool {
        let visible = |path: &Path| {
            path.to_str()
                .is_some_and(|p| files::visible(&p.replace(std::path::MAIN_SEPARATOR, "/")))
        };
        if self.agent_diagnostics(Duration::ZERO, visible).is_none() {
            return false;
        }
        cx.spawn(async move |this, cx| {
            let started = std::time::Instant::now();
            loop {
                let done = this.update(cx, |s, cx| {
                    if !s.active_agent(id) || s.workspace.root.as_ref() != Some(&root) {
                        return true;
                    }
                    let result = match s.agent_diagnostics(started.elapsed(), visible) {
                        Some(Checked::Waiting) => return false,
                        Some(Checked::Done(text)) => Ok(text),
                        None => Err(
                            "The language server stopped. Call diagnostics again for a syntax check."
                                .into(),
                        ),
                    };
                    s.agent_result(id, result, cx);
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
        })
        .detach();
        true
    }

    pub(in crate::shell) fn agent_command_complete(
        &mut self,
        stop: &Arc<AtomicBool>,
        output: String,
        cx: &mut Context<Self>,
    ) {
        let Some(a) = &self.ui.models.agent else {
            return;
        };
        if a.command
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, stop))
        {
            self.agent_result(a.id, Ok(command_excerpt(output)), cx);
        }
    }

    fn execute_action(
        &mut self,
        id: Uuid,
        action: Action,
        prepared: Prepared,
        cx: &mut Context<Self>,
    ) {
        let root = self.workspace.root.clone().unwrap();
        let cancel = self.ui.models.agent.as_ref().unwrap().cancel.clone();
        if matches!(
            action,
            Action::Shell { .. }
                | Action::GitWrite { .. }
                | Action::Edit { .. }
                | Action::GitHubWrite { .. }
        ) && (self.project.writing_git() || self.project.running.is_some())
        {
            self.agent_result(
                id,
                Err("Wait for the current project task or Git operation.".into()),
                cx,
            );
            return;
        }
        if let Prepared::Files(patches) = &prepared
            && patches.iter().any(|p| {
                self.workspace
                    .tabs
                    .iter()
                    .any(|t| t.path == p.path && t.dirty)
            })
        {
            self.agent_result(
                id,
                Err("Save modified tabs first. No edits applied.".into()),
                cx,
            );
            return;
        }
        let result = match action {
            Action::Read { .. }
            | Action::Outline { .. }
            | Action::List { .. }
            | Action::Search { .. }
            | Action::GitRead { .. }
            | Action::GitWrite { .. }
            | Action::Edit { .. } => {
                let live = match &action {
                    Action::Read { path, .. } | Action::Outline { path } => self
                        .workspace
                        .tabs
                        .iter()
                        .find(|tab| !tab.scratch && tab.path == std::path::Path::new(path))
                        .and_then(|tab| tab.state.as_ref())
                        .map(|state| state.read(cx).text().clone()),
                    _ => None,
                };
                let writes = matches!(action, Action::GitWrite { .. } | Action::Edit { .. });
                if matches!(&action,Action::GitWrite{action,..} if matches!(action.as_str(),"branch"|"switch"))
                    && self.workspace.tabs.iter().any(|t| t.dirty)
                {
                    self.agent_result(
                        id,
                        Err("Save modified tabs before changing branches.".into()),
                        cx,
                    );
                    return;
                }
                let write_guard = writes.then(|| self.project.begin_agent_write());
                let changed_root = writes.then(|| root.clone());
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let _write_guard = write_guard;
                            if cancel.load(Ordering::Relaxed) {
                                return Err("Cancelled".into());
                            }
                            match &action {
                                Action::Read { path, start } => {
                                    files::inspect(&root, path, live, Some(start), &cancel)
                                }
                                Action::Outline { path } => {
                                    files::inspect(&root, path, live, None, &cancel)
                                }
                                Action::Edit { .. } => match prepared {
                                    Prepared::Files(patches) => {
                                        files::apply(&root, &patches, &cancel)
                                    }
                                    _ => Err("Missing file review.".into()),
                                },
                                Action::GitWrite { .. } => match prepared {
                                    Prepared::Git(review) => {
                                        review.apply(&root).map_err(|e| e.to_string())
                                    }
                                    _ => Err("Missing Git review.".into()),
                                },
                                Action::GitRead { .. } => project_tools::git_tool(&root, &action)
                                    .map_err(|e| e.to_string()),
                                _ => files::explore(&root, &action, &cancel),
                            }
                        })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        // Even an interrupted batch can have completed writes.
                        // Refresh the originating workspace, never a new one.
                        if changed_root.is_some() && s.workspace.root == changed_root {
                            s.workspace.refresh_after_git();
                            s.refresh_git(cx);
                        }
                        s.agent_result(id, result, cx);
                    });
                })
                .detach();
                return;
            }
            Action::Open { path, line } => {
                let path = PathBuf::from(path);
                match editor::checked_file(&root, &path) {
                    Ok(_) => {
                        self.workspace.select(&path, false);
                        match self.workspace.current().map(|tab| &tab.surface) {
                            Some(editor::Surface::Text) => {
                                self.ui.jump =
                                    Some((line.parse::<u32>().unwrap_or(1).saturating_sub(1), 0));
                                Ok(format!("Opened {} at line {line}", path.display()))
                            }
                            Some(editor::Surface::Unavailable(error)) => Err(error.clone()),
                            _ => Err("Choose a text file to navigate by line.".into()),
                        }
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Action::Editor {
                view: EditorView::Tabs,
            } => Ok(editor_context::tabs(&self.workspace)),
            Action::Editor {
                view: EditorView::Selection,
            } => editor_context::selection(&self.workspace, cx),
            Action::Problems {} if self.agent_checks(id, root.clone(), cx) => return,
            Action::Problems {} => {
                let outline = &self.ui.outline;
                let current = self.workspace.current().filter(|tab| {
                    !tab.scratch
                        && tab.path.to_str().is_some_and(|p| {
                            files::visible(&p.replace(std::path::MAIN_SEPARATOR, "/"))
                        })
                });
                if let Some(tab) = current
                    && let Some(state) = &tab.state
                    && outline.matches(state)
                {
                    if let Some(error) = &outline.message {
                        Err(error.clone())
                    } else {
                        let items = outline
                            .problems()
                            .map(|item| format!("{} {}", item.detail, item.label))
                            .collect::<Vec<_>>();
                        Ok(if items.is_empty() {
                            format!("{} • No syntax errors reported.", tab.path.display())
                        } else {
                            format!("{}\n{}", tab.path.display(), items.join("\n"))
                        })
                    }
                } else {
                    Err("No current diagnostics. Use outline_file on a project file to check its syntax.".into())
                }
            }
            Action::Shell { command } => {
                self.start_project_task(command, false, cx);
                if let Some(stop) = self.project.running.clone() {
                    self.ui.models.agent.as_mut().unwrap().command = Some(stop);
                    return;
                }
                Err("Could not start command.".into())
            }
            Action::GitHubRead { .. } | Action::GitHubWrite { .. } => {
                if let Prepared::Issue(query) = prepared {
                    self.dispatch_hub(*query, Some(id), cx);
                    return;
                }
                if matches!(&action, Action::GitHubRead { action, .. } if action == "view") {
                    self.ui.models.agent.as_mut().unwrap().issue = None;
                }
                let reviewed_tip = match prepared {
                    Prepared::Transfer(tip) => Some(tip),
                    _ => None,
                };
                self.agent_github(id, action, reviewed_tip, cx);
                return;
            }
            Action::Collaborate { text } => self.agent_team_draft(text),
            Action::Mission { text } => self
                .write_mission(None, Some(text))
                .map(|()| "Mission draft created.".into())
                .map_err(|e| e.to_string()),
            Action::Map { kind, label, from } => self.agent_map_node(kind, label, from),
            Action::Extensions { action, name } => match action.as_str() {
                "browse" => {
                    self.run_command("env.extensions", cx);
                    Ok("Opened Extensions.".into())
                }
                "list" => self
                    .ui
                    .extensions
                    .registry()
                    .map(extension_list::describe)
                    .ok_or("Extension registry not ready.".into()),
                _ => {
                    if let Some((_, template)) = self
                        .ui
                        .extensions
                        .registry()
                        .and_then(|r| r.templates().find(|(_, t)| t.name == name))
                    {
                        self.workspace.add_template(&template.name, &template.body);
                        Ok(format!("Opened an unsaved {name} buffer."))
                    } else {
                        Err("No matching enabled template.".into())
                    }
                }
            },
            Action::Plan { .. } => unreachable!(),
        };
        self.agent_result(id, result, cx);
    }
}
