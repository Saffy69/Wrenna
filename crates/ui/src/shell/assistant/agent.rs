//! A single-flight host for provider tools. The provider never owns a
//! workspace or runs code. Action approval and sharing the result are two
//! separate decisions bound to a project, chat, connection and one ticket.
mod files;
mod view;

use super::*;
use forge_assistant::agent::{Access, Action, Call, MAX_RESULT, Run, Step};
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;

pub(super) const TOOLS: [(&str, &str, &str, Access); 10] = [
    (
        "doc",
        "Read files",
        "Search saved files, inspect open buffers and read diagnostics.",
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
        "Inspect enabled packs and create buffers from installed templates.",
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
    fn allowed(&self) -> Vec<Access> {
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
    pub(super) fn tool_summary(&self) -> String {
        let allowed = self.allowed();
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
}

enum Pending {
    Approval {
        call: Call,
        patches: Vec<files::Patch>,
    },
    Result {
        call: Call,
        output: String,
    },
    Executing(Call),
}

pub(super) struct Agent {
    id: Uuid,
    root: PathBuf,
    chat: usize,
    connection: Uuid,
    run: Run,
    pending: Option<Pending>,
    ticket: Uuid,
    job: Option<tokio::task::AbortHandle>,
    cancel: Arc<AtomicBool>,
    command: Option<Arc<AtomicBool>>,
    remote: Option<forge_app_core::github::CancellationToken>,
    pub(super) reviewing: bool,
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
    pub(super) fn start_agent(&mut self, share: sharing::Share, cx: &mut Context<Self>) {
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
        self.ui.send(Answer {
            activity: "Starting agent…".into(),
            detail: format!(
                "{}\n{}",
                self.ui.models.destination(),
                self.ui.tool_summary()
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
            run,
            pending: None,
            ticket: Uuid::new_v4(),
            job: None,
            cancel: Arc::new(AtomicBool::new(false)),
            command: None,
            remote: None,
            reviewing: false,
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
        let allowed = self.ui.allowed();
        let a = self.ui.models.agent.as_mut().unwrap();
        a.reviewing = false;
        let run = a.run.clone();
        let n = run.count() + 1;
        let task = self
            .runtime
            .spawn(async move { provider.step(&run, &allowed).await });
        a.job = Some(task.abort_handle());
        self.task_answer().activity = format!("Agent  ·  Step {n}  ·  Thinking…");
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
                            s.record_action(id, call, "Plan updated.".into(), "Recorded", cx);
                        } else if let Action::Edit { changes } = &call.action {
                            let changes = changes.clone();
                            let root = s.workspace.root.clone().unwrap();
                            s.task_answer().activity = "Checking edit targets…".into();
                            cx.spawn(async move |this, cx| {
                                let prepared = cx
                                    .background_executor()
                                    .spawn(async move { files::prepare(&root, &changes) })
                                    .await;
                                let _ = this.update(cx, |s, cx| {
                                    if !s.active_agent(id) {
                                        return;
                                    }
                                    match prepared {
                                        Ok(patches) => s.review_agent_call(call, patches),
                                        Err(error) => s.review_result(
                                            call,
                                            format!("No files changed. {error}"),
                                        ),
                                    }
                                    cx.notify();
                                });
                            })
                            .detach();
                        } else {
                            s.review_agent_call(call, vec![]);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn review_agent_call(&mut self, call: Call, patches: Vec<files::Patch>) {
        let a = self.ui.models.agent.as_mut().unwrap();
        a.ticket = Uuid::new_v4();
        a.pending = Some(Pending::Approval { call, patches });
        a.reviewing = true;
        self.task_answer().activity = "Agent  ·  Waiting for your approval".into();
    }

    fn review_result(&mut self, call: Call, output: String) {
        let a = self.ui.models.agent.as_mut().unwrap();
        a.ticket = Uuid::new_v4();
        a.pending = Some(Pending::Result {
            call,
            output: bounded(output),
        });
        a.command = None;
        a.reviewing = true;
        self.task_answer().activity = "Agent  ·  Review the result before sharing".into();
    }

    fn record_action(
        &mut self,
        id: Uuid,
        call: Call,
        output: String,
        status: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.active_agent(id) {
            return;
        }
        let name = call.action.name();
        let a = self.ui.models.agent.as_mut().unwrap();
        let count = a.run.count() + 1;
        if let Err(error) = a.run.record(call, bounded(output)) {
            self.end_agent(Err(error.to_string()));
            return;
        }
        self.task_answer().lines.push((
            format!("{count}   {}", name.replace('_', " ")),
            status.into(),
        ));
        self.next_step(id, cx);
    }

    fn end_agent(&mut self, result: Result<String, String>) {
        self.ui.models.agent = None;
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
        match a.pending.take() {
            Some(Pending::Result { call, output }) => {
                if approve {
                    self.record_action(id, call, output, "Shared", cx);
                } else {
                    self.record_action(
                        id,
                        call,
                        "User withheld the result. Do not repeat this action.".into(),
                        "Withheld",
                        cx,
                    );
                }
            }
            Some(Pending::Approval { call, patches }) => {
                if !approve {
                    self.record_action(
                        id,
                        call,
                        "User denied this action. Do not repeat it.".into(),
                        "Declined",
                        cx,
                    );
                    return;
                }
                if !self.ui.allowed().contains(&call.action.access()) {
                    self.end_agent(Err("This permission changed.".into()));
                    return;
                }
                let action = call.action.clone();
                self.ui.models.agent.as_mut().unwrap().pending = Some(Pending::Executing(call));
                self.task_answer().activity =
                    format!("Agent  ·  Running {}", action.name().replace('_', " "));
                self.execute_action(id, action, patches, cx);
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
            self.review_result(call, output.unwrap_or_else(|e| format!("Error: {e}")));
            cx.notify();
        }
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
            self.agent_result(a.id, Ok(output), cx);
        }
    }

    fn execute_action(
        &mut self,
        id: Uuid,
        action: Action,
        patches: Vec<files::Patch>,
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
        if matches!(action, Action::Edit { .. })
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
        if let Action::Read { path, start } = &action
            && let Some(tab) = self
                .workspace
                .tabs
                .iter()
                .find(|tab| !tab.scratch && tab.path == std::path::Path::new(path))
            && let Some(state) = &tab.state
        {
            let output = files::excerpt(&state.read(cx).text().to_string(), start);
            self.agent_result(id, Ok(output), cx);
            return;
        }
        let result = match action {
            Action::Read { .. }
            | Action::List { .. }
            | Action::Search { .. }
            | Action::GitRead { .. }
            | Action::GitWrite { .. }
            | Action::Edit { .. } => {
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
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            if cancel.load(Ordering::Relaxed) {
                                return Err("Cancelled".into());
                            }
                            match &action {
                                Action::Edit { .. } => files::apply(&root, &patches),
                                Action::GitRead { .. } | Action::GitWrite { .. } => {
                                    project_tools::git_tool(&root, &action)
                                        .map_err(|e| e.to_string())
                                }
                                _ => files::explore(&root, &action, &cancel),
                            }
                        })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        if s.active_agent(id) && writes {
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
                        self.ui.jump =
                            Some((line.parse::<u32>().unwrap_or(1).saturating_sub(1), 0));
                        Ok(format!("Opened {}", path.display()))
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Action::Problems {} => {
                let items = self
                    .ui
                    .outline
                    .problems()
                    .map(|item| format!("{} {}", item.detail, item.label))
                    .collect::<Vec<_>>();
                Ok(if items.is_empty() {
                    "No active editor diagnostics are available.".into()
                } else {
                    items.join("\n")
                })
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
                self.agent_github(id, action, cx);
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
                    .map(|r| {
                        r.enabled()
                            .map(|(id, data)| {
                                format!(
                                    "{} • templates: {}",
                                    id,
                                    data.templates
                                        .iter()
                                        .map(|t| t.name.clone())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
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
