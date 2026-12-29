//! One repository controller for the workbench and explicitly approved agent
//! requests. Only this layer can resolve the account to an opaque session.
mod view;
use super::*;
use api::{Operation as Op, RepositoryRequest as Query, RepositoryRow as Row};
use forge_assistant::agent::Action as Tool;
use gpui::{AppContext, Entity, Keystroke};
use gpui_component::input::{InputState, TextareaState};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Repo,
    Number,
    Title,
    Head,
    Base,
    Destination,
}
impl Field {
    fn label(self, op: Op) -> &'static str {
        match self {
            Self::Repo if op == Op::CreateRepo => "New repository name",
            Self::Repo => "Owner / repository",
            Self::Number => "Issue or PR number",
            Self::Title => "Title",
            Self::Base => "Base branch or commit",
            Self::Head => "Head branch or commit",
            Self::Destination => "New folder · absolute path",
        }
    }
}

struct Job {
    id: Uuid,
    cancel: api::CancellationToken,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub(in crate::shell) struct Hub {
    query: Query,
    fields: Vec<(Field, Entity<InputState>)>,
    body: Option<Entity<TextareaState>>,
    initialized: bool,
    review: bool,
    rows: Vec<Row>,
    status: String,
    failed: bool,
    job: Option<Job>,
    scroll: ScrollHandle,
    cloned: Option<PathBuf>,
    selected_pull: bool,
}

impl Hub {
    fn capture(&mut self, cx: &App) {
        for (field, state) in &self.fields {
            let text = state.read(cx).text().to_string().trim().to_owned();
            match field {
                Field::Repo => self.query.repo = text,
                Field::Number | Field::Destination => self.query.target = text,
                Field::Title => self.query.title = text,
                Field::Head => self.query.head = text,
                Field::Base => self.query.base = text,
            }
        }
        if let Some(field) = &self.body {
            self.query.body = field.read(cx).text().to_string();
        }
    }
    fn reset_fields(&mut self) {
        self.initialized = false;
        self.fields.clear();
        self.body = None;
        self.review = false;
        self.scroll = ScrollHandle::new();
    }
    fn choose(&mut self, op: Op, cx: &App) {
        self.capture(cx);
        let old = std::mem::take(&mut self.query);
        self.query = Query {
            operation: op,
            page: 1,
            repo: if op == Op::CreateRepo || old.operation == Op::CreateRepo {
                String::new()
            } else {
                old.repo
            },
            target: if op.numbered() && old.operation.numbered() {
                old.target
            } else {
                String::new()
            },
            ..Default::default()
        };
        self.rows.clear();
        self.failed = false;
        self.status = String::new();
        self.cloned = None;
        self.reset_fields();
    }
    fn error(&mut self, error: impl ToString) {
        self.failed = true;
        self.status = error.to_string();
    }
}

fn to_request(tool: Tool) -> Result<Query, String> {
    let (name, mut query) = match tool {
        Tool::GitHubRead {
            action,
            repo,
            target,
        } => {
            let mut query = Query {
                repo,
                target,
                ..Default::default()
            };
            if action == "compare" {
                let Some((base, head)) = query.target.split_once("...") else {
                    return Err("Expected base...head".into());
                };
                query.base = base.into();
                query.head = head.into();
            }
            (action, query)
        }
        Tool::GitHubWrite {
            action,
            repo,
            target,
            title,
            body,
            base,
            head,
        } => (
            action,
            Query {
                repo,
                target,
                title,
                body,
                base,
                head,
                ..Default::default()
            },
        ),
        _ => return Err("Expected a GitHub tool".into()),
    };
    query.operation = Op::from_tool(&name).ok_or("Unknown GitHub operation.")?;
    query.validate().map_err(|e| e.to_string())?;
    Ok(query)
}

async fn execute(
    root: Option<PathBuf>,
    query: Query,
    session: Option<api::Session>,
    cancel: api::CancellationToken,
) -> Result<Vec<Row>, String> {
    if cancel.is_cancelled() {
        return Err("Cancelled".into());
    }
    let op = query.operation;
    if op.local() || op.transfer() {
        return tokio::task::spawn_blocking(move || {
            if op.local() {
                let dir = root.as_deref().ok_or("Open a local project.")?;
                if op == Op::LocalHistory {
                    api::local_history(dir, query.page)
                } else {
                    api::local_compare(dir, &query.base, &query.head)
                }
            } else {
                let msg = api::transfer(
                    root.as_deref(),
                    &query,
                    session.as_ref().ok_or("Connect GitHub first.")?,
                    &cancel,
                )?;
                Ok(vec![Row {
                    key: String::new(),
                    title: msg,
                    detail: String::new(),
                    pull: false,
                }])
            }
        })
        .await
        .map_err(|_| "Git job interrupted.")?;
    }
    let session = session.ok_or("Connect GitHub first.")?;
    api::GitHub::new(cancel)
        .map_err(|e| e.to_string())?
        .repositories(&session, &query)
        .await
        .map_err(|e| e.to_string())
}

impl ForgeShell {
    pub(in crate::shell) fn show_hub(&mut self, cx: &mut Context<Self>) {
        self.open(Some(Sheet::Hub));
        if self.ui.hub.job.is_some() {
            return;
        }
        let repo = self
            .workspace
            .root
            .as_deref()
            .and_then(api::origin)
            .unwrap_or_default();
        let signed_in = self.profile.signed_in().is_some();
        let operation = if !signed_in && self.workspace.root.is_some() {
            Op::LocalHistory
        } else {
            Op::Repos
        };
        self.ui.hub = Hub {
            query: Query {
                repo,
                operation,
                page: 1,
                ..Default::default()
            },
            ..Default::default()
        };
        if signed_in || operation.local() {
            self.submit_hub(cx);
        }
    }
    fn choose_hub(&mut self, op: Op, cx: &mut Context<Self>) {
        let hub = &mut self.ui.hub;
        if hub.job.is_some() {
            return;
        }
        hub.choose(op, cx);
        if op.transfer() && op != Op::Clone {
            hub.query.head = self.project.branch.clone();
            if hub.query.repo.is_empty() {
                hub.query.repo = self
                    .workspace
                    .root
                    .as_deref()
                    .and_then(api::origin)
                    .unwrap_or_default();
            }
        }
        if !op.writes() && hub.query.validate().is_ok() {
            self.submit_hub(cx);
        }
    }
    fn choose_row(&mut self, i: usize, cx: &mut Context<Self>) {
        let hub = &mut self.ui.hub;
        if hub.job.is_some() {
            return;
        }
        let Some(item) = hub.rows.get(i) else {
            return;
        };
        let key = item.key.clone();
        let pull = item.pull;
        if key.is_empty() {
            return;
        }
        let op = hub.query.operation;
        match op {
            Op::Repos | Op::CreateRepo => {
                hub.choose(Op::Issues, cx);
                hub.query.repo = key;
                self.submit_hub(cx);
            }
            Op::Issues | Op::Pulls | Op::Pull | Op::Issue | Op::Close | Op::Reopen | Op::Edit => {
                hub.choose(Op::View, cx);
                hub.query.target = key;
                hub.selected_pull = pull;
                self.submit_hub(cx);
            }
            Op::Commits | Op::Branches | Op::LocalHistory => {
                hub.choose(
                    if op == Op::LocalHistory {
                        Op::LocalCompare
                    } else {
                        Op::Compare
                    },
                    cx,
                );
                hub.query.head = key;
                if op == Op::LocalHistory {
                    hub.query.base = "HEAD".into();
                }
            }
            _ => {}
        }
    }
    pub(in crate::shell) fn prepare_hub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = &mut self.ui.hub;
        if hub.initialized {
            return;
        }
        hub.initialized = true;
        let q = &hub.query;
        let op = q.operation;
        let mut specs = vec![];
        if op != Op::Repos && !op.local() {
            specs.push((Field::Repo, &q.repo));
        }
        if op.numbered() {
            specs.push((Field::Number, &q.target));
        }
        if op == Op::Clone {
            specs.push((Field::Destination, &q.target));
        }
        if matches!(op, Op::Issue | Op::Pull | Op::Edit) {
            specs.push((Field::Title, &q.title));
        }
        if matches!(op, Op::Pull | Op::Compare | Op::LocalCompare) {
            specs.push((Field::Base, &q.base));
            specs.push((Field::Head, &q.head));
        }
        for (field, value) in specs {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(field.label(op))
                    .default_value(value.clone())
                    .validate(|s, _| s.len() <= 4096 && !s.chars().any(char::is_control))
            });
            hub.fields.push((field, input));
        }
        if matches!(
            op,
            Op::CreateRepo
                | Op::Issue
                | Op::Pull
                | Op::Comment
                | Op::Approve
                | Op::RequestChanges
                | Op::Edit
        ) {
            hub.body = Some(cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder("Description or review · Markdown supported")
                    .default_value(q.body.clone())
            }));
        }
    }

    pub(in crate::shell) fn hub_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let hub = &mut self.ui.hub;
        match key.key.as_str() {
            "escape" if hub.review => hub.review = false,
            "escape" => self.open(None),
            "enter" if key.modifiers.control || key.modifiers.platform => {
                if !hub.review {
                    self.submit_hub(cx);
                }
            }
            "tab" if !hub.review => {
                let handles = hub
                    .fields
                    .iter()
                    .map(|(_, f)| f.read(cx).focus_handle(cx))
                    .chain(hub.body.iter().map(|f| f.read(cx).focus_handle(cx)))
                    .collect::<Vec<_>>();
                let n = handles.len();
                if n == 0 {
                    return false;
                }
                let i = handles
                    .iter()
                    .position(|f| f.is_focused(window))
                    .unwrap_or(n - 1);
                handles[(i + if key.modifiers.shift { n - 1 } else { 1 }) % n].focus(window, cx);
            }
            _ => return false,
        }
        true
    }

    fn submit_hub(&mut self, cx: &mut Context<Self>) {
        let hub = &mut self.ui.hub;
        if hub.job.is_some() {
            return;
        }
        if !hub.review {
            hub.capture(cx);
        }
        let op = hub.query.operation;
        if let Err(error) = hub.query.validate() {
            hub.error(error);
            return;
        }
        if !op.local() && self.profile.signed_in().is_none() {
            hub.error("Connect GitHub to use this operation.");
            return;
        }
        if op.writes() && !hub.review {
            hub.review = true;
            hub.status.clear();
            hub.scroll = ScrollHandle::new();
            return;
        }
        hub.review = false;
        let request = hub.query.clone();
        self.dispatch_hub(request, None, cx);
    }

    pub(in crate::shell) fn agent_github(&mut self, id: Uuid, tool: Tool, cx: &mut Context<Self>) {
        let write = matches!(tool, Tool::GitHubWrite { .. });
        let query = to_request(tool).and_then(|mut q| {
            if q.operation.writes() != write {
                return Err("Permission mismatch".into());
            }
            if q.operation == Op::Clone {
                let path = std::path::Path::new(&q.target);
                if path.components().count() != 1
                    || !matches!(
                        path.components().next(),
                        Some(std::path::Component::Normal(_))
                    )
                    || q.target.starts_with('.')
                    || q.target.contains(['/', '\\', ':'])
                {
                    return Err(
                        "Agent clones require one new visible folder name in this project.".into(),
                    );
                }
                q.target = self
                    .workspace
                    .root
                    .as_ref()
                    .ok_or("Open a project first.")?
                    .join(path)
                    .to_str()
                    .ok_or("Invalid path.")?
                    .into();
            }
            Ok(q)
        });
        match query {
            Ok(request) => self.dispatch_hub(request, Some(id), cx),
            Err(e) => self.agent_result(id, Err(e), cx),
        }
    }

    fn dispatch_hub(&mut self, query: Query, agent: Option<Uuid>, cx: &mut Context<Self>) {
        let op = query.operation;
        let session = self
            .profile
            .signed_in()
            .and_then(|account| account.session.clone());
        let error = if self.ui.hub.job.is_some() {
            Some("Wait for the active GitHub operation.")
        } else if op.transfer() && (self.project.running.is_some() || self.project.writing_git()) {
            Some("Wait for the current task before transferring Git data.")
        } else if op == Op::FastForward && self.workspace.tabs.iter().any(|t| t.dirty) {
            Some("Save all open files before pulling.")
        } else if !op.local() && session.is_none() {
            Some("Connect a GitHub account first.")
        } else {
            None
        };
        if let Some(msg) = error {
            if let Some(id) = agent {
                self.agent_result(id, Err(msg.into()), cx);
            } else {
                self.ui.hub.error(msg);
            }
            return;
        }
        let root = self.workspace.root.clone();
        let id = Uuid::new_v4();
        let cancel = self.runtime.child_token();
        if agent.is_some() {
            self.track_agent_github(cancel.clone());
        }
        let hub = &mut self.ui.hub;
        hub.job = Some(Job {
            id,
            cancel: cancel.clone(),
        });
        if agent.is_none() {
            hub.rows.clear();
            hub.scroll = ScrollHandle::new();
            hub.failed = false;
            hub.status = "Working…".into();
        }
        let target = query.target.clone();
        let task = self
            .runtime
            .spawn(execute(root.clone(), query, session, cancel));
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .map_err(|_| "GitHub task interrupted.".to_string())
                .and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if !s.ui.hub.job.as_ref().is_some_and(|j| j.id == id) {
                    return;
                }
                s.ui.hub.job = None;
                if s.workspace.root != root {
                    return;
                }
                if op.transfer() {
                    s.workspace.refresh_after_git();
                    s.refresh_git(cx);
                }
                if let Some(agent) = agent {
                    let output = result.map(|rows| {
                        rows.into_iter()
                            .map(|v| format!("{}\n{}", v.title, v.detail))
                            .collect::<Vec<_>>()
                            .join("\n\n")
                    });
                    s.agent_result(agent, output, cx);
                } else {
                    let hub = &mut s.ui.hub;
                    match result {
                        Ok(rows) => {
                            if op == Op::Clone {
                                hub.cloned = Some(PathBuf::from(&target));
                            }
                            if op == Op::View {
                                hub.selected_pull = rows.first().is_some_and(|row| row.pull);
                            }
                            hub.status = if op.writes() {
                                "Completed".into()
                            } else if rows.is_empty() {
                                "No results".into()
                            } else {
                                format!("{} results", rows.len())
                            };
                            hub.rows = rows;
                        }
                        Err(error) => hub.error(error),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
