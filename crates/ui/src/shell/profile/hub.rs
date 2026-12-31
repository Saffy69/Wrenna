//! One repository controller for the workbench and explicitly approved agent
//! requests. Only this layer can resolve the account to an opaque session.
mod navigation;
mod view;
use super::*;
use api::{Operation as Op, RepositoryRequest as Query, RepositoryRow as Row};
use forge_assistant::agent::Action as Tool;
use gpui::{AppContext, Entity, Keystroke};
use gpui_component::input::{InputEvent, InputState, TextareaState};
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
            Self::Base if matches!(op, Op::LocalCompare | Op::Compare) => "Base (optional)",
            Self::Base if op == Op::Pull => "Base branch",
            Self::Head if op == Op::Pull => "Source branch",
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

struct ReviewedPull {
    repository: String,
    number: String,
    pull: api::PullRequest,
}

// Retain the exact list and scroll position while inspecting a result.
// A local history page never needs to be re-read just to go back.
struct ResultList {
    query: Query,
    rows: Vec<Row>,
    selected: usize,
    status: String,
    scroll: ScrollHandle,
}

impl ReviewedPull {
    fn matches(&self, query: &Query) -> bool {
        self.repository.eq_ignore_ascii_case(&query.repo)
            && self.number.parse::<u64>().ok() == query.target.parse::<u64>().ok()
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
    navigation_scroll: ScrollHandle,
    navigation: Option<Op>,
    result_focus: Option<usize>,
    previous: Vec<ResultList>,
    cloned: Option<PathBuf>,
    selected_pull: bool,
    reviewed: Option<ReviewedPull>,
    expanded: std::collections::HashSet<usize>,
}

impl Hub {
    fn capture(&mut self, cx: &App) {
        let (repo, target) = (self.query.repo.clone(), self.query.target.clone());
        let mut revision_changed = false;
        for (field, state) in &self.fields {
            let text = state.read(cx).text().to_string().trim().to_owned();
            match field {
                Field::Repo => self.query.repo = text,
                Field::Number | Field::Destination => self.query.target = text,
                Field::Title => self.query.title = text,
                Field::Head | Field::Base => {
                    let reference = if *field == Field::Head {
                        &mut self.query.head
                    } else {
                        &mut self.query.base
                    };
                    revision_changed |= *reference != text;
                    *reference = text;
                }
            }
        }
        if let Some(field) = &self.body {
            self.query.body = field.read(cx).text().to_string();
        }
        let target_changed =
            !repo.eq_ignore_ascii_case(&self.query.repo) || target != self.query.target;
        if target_changed {
            self.selected_pull = false;
            self.reviewed = None;
            self.query.expected_tip = None;
        }
        if target_changed || revision_changed {
            self.query.page = 1;
            self.result_focus = None;
            self.rows.clear();
            self.expanded.clear();
            self.scroll = ScrollHandle::new();
            self.status.clear();
            self.failed = false;
            self.cloned = None;
            if self.query.operation == Op::Edit && self.query.original.take().is_some() {
                self.query.title.clear();
                self.query.body.clear();
                self.reset_fields();
            }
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
        self.navigation = None;
        self.capture(cx);
        let old = std::mem::take(&mut self.query);
        if !(op.numbered() && old.operation.numbered()) {
            self.previous.clear();
        }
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
        self.result_focus = None;
        self.rows.clear();
        self.expanded.clear();
        if !op.numbered() {
            self.reviewed = None;
            self.selected_pull = false;
        }
        self.failed = false;
        self.status = String::new();
        self.cloned = None;
        self.reset_fields();
    }
    fn selected_review(&self) -> Option<&api::PullRequest> {
        self.reviewed
            .as_ref()
            .filter(|pull| pull.matches(&self.query))
            .map(|review| &review.pull)
    }
    fn error(&mut self, error: impl ToString) {
        self.failed = true;
        self.status = error.to_string();
    }
}

fn to_request(tool: Tool, reviewed_tip: Option<(String, String)>) -> Result<Query, String> {
    let (name, mut query) = match tool {
        Tool::GitHubRead {
            action,
            repo,
            target,
            page,
        } => {
            let mut query = Query {
                repo,
                target,
                page,
                ..Default::default()
            };
            if action == "commit" {
                query.head = std::mem::take(&mut query.target);
            } else if action == "compare" {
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
    if matches!(query.operation, Op::Push | Op::FastForward) {
        let (branch, tip) = reviewed_tip.ok_or("Review the local branch and commit first.")?;
        if !query.head.is_empty() && query.head != branch {
            return Err("The requested branch does not match the reviewed branch.".into());
        }
        query.head = branch;
        query.expected_tip = Some(tip);
    }
    query.validate().map_err(|e| e.to_string())?;
    Ok(query)
}

// Keep identifiers and every filename on a page visible even when a single
// patch would otherwise consume the entire model result budget.
fn agent_output(op: Op, page: Option<u32>, rows: &[Row]) -> String {
    use forge_assistant::agent::MAX_RESULT;
    use std::fmt::Write;
    let mut output = String::new();
    if let Some(page) = page {
        let items = if matches!(op, Op::Review | Op::Compare) {
            rows.iter().filter(|row| row.file.is_some()).count()
        } else {
            rows.len()
        };
        let _ = writeln!(output, "Page {page} · {items} of up to 30 items");
    }
    let budget = MAX_RESULT.saturating_sub(output.len()) / rows.len().max(1);
    for row in rows {
        let start = output.len();
        let _ = writeln!(output, "{}", row.title);
        if let Some(pull) = &row.pull_request {
            let _ = writeln!(
                output,
                "Base {} at {}\nHead {} at {}\n{} changed files, +{} −{}",
                pull.base,
                pull.base_sha,
                pull.head,
                pull.head_sha,
                pull.changed_files,
                pull.additions,
                pull.deletions,
            );
        } else if matches!(op, Op::Commits | Op::Compare) && !row.key.is_empty() {
            let _ = writeln!(output, "Commit {}", row.key);
        }
        let limit = budget.saturating_sub(output.len() - start + 2);
        if page.is_some() && row.detail.len() > limit {
            const MARK: &str = "… [truncated]";
            let end = row
                .detail
                .floor_char_boundary(limit.saturating_sub(MARK.len()));
            output.push_str(&row.detail[..end]);
            output.push_str(MARK);
        } else {
            output.push_str(&row.detail);
        }
        output.push_str("\n\n");
        if output.len() >= MAX_RESULT {
            break;
        }
    }
    output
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
                    ..Default::default()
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
        let has_access = self.profile.signed_in().is_some_and(|account| {
            account.data.repository_access != api::RepositoryAccess::Profile
        });
        let operation = if !has_access && self.workspace.root.is_some() {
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
        if has_access || operation.local() {
            self.submit_hub(cx);
        }
    }
    fn choose_hub(&mut self, op: Op, cx: &mut Context<Self>) {
        let hub = &mut self.ui.hub;
        if hub.job.is_some() {
            return;
        }
        hub.choose(op, cx);
        if op == Op::LocalCompare {
            hub.query.head = "HEAD".into();
        }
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
        if op == Op::Edit || (!op.writes() && hub.query.validate().is_ok()) {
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
        if key.is_empty() || !hub.selectable(item) {
            return;
        }
        let op = hub.query.operation;
        let mut previous = std::mem::take(&mut hub.previous);
        if matches!(
            op,
            Op::Repos | Op::Issues | Op::Pulls | Op::Commits | Op::Branches | Op::LocalHistory
        ) {
            previous.push(ResultList {
                query: hub.query.clone(),
                rows: std::mem::take(&mut hub.rows),
                selected: i,
                status: std::mem::take(&mut hub.status),
                scroll: std::mem::take(&mut hub.scroll),
            });
        }
        match op {
            Op::Repos | Op::CreateRepo => {
                hub.choose(Op::Issues, cx);
                hub.query.repo = key;
            }
            Op::Issues | Op::Pulls | Op::Pull | Op::Issue | Op::Close | Op::Reopen | Op::Edit => {
                hub.choose(Op::View, cx);
                hub.query.target = key;
                hub.selected_pull = pull;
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
            }
            _ => return,
        }
        hub.previous = previous;
        self.submit_hub(cx);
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
        let editing = op == Op::Edit && q.original.is_some();
        if matches!(op, Op::Issue | Op::Pull) || editing {
            specs.push((Field::Title, &q.title));
        }
        if matches!(op, Op::Pull | Op::Compare | Op::LocalCompare) {
            specs.push((Field::Base, &q.base));
            specs.push((Field::Head, &q.head));
        }
        for (field, value) in specs {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(match (field, op) {
                        (Field::Base, Op::LocalCompare) => "First parent of the selected commit",
                        (Field::Base, Op::Compare) => "Leave blank to inspect one commit",
                        (Field::Head, Op::Pull) => "branch or owner:branch",
                        _ => field.label(op),
                    })
                    .default_value(value.clone())
                    .validate(|s, _| s.len() <= 4096 && !s.chars().any(char::is_control))
            });
            if field != Field::Title {
                cx.subscribe(&input, |s, input, event: &InputEvent, cx| {
                    let hub = &mut s.ui.hub;
                    if matches!(event, InputEvent::Change)
                        && hub.job.is_none()
                        && !hub.review
                        && hub.fields.iter().any(|(_, current)| current == &input)
                    {
                        hub.capture(cx);
                        cx.notify();
                    }
                })
                .detach();
            }
            hub.fields.push((field, input));
        }
        if matches!(
            op,
            Op::CreateRepo | Op::Issue | Op::Pull | Op::Comment | Op::Approve | Op::RequestChanges
        ) || editing
        {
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
        let command = key.modifiers.control || key.modifiers.platform;
        if !hub.review && hub.job.is_none() && key.modifiers.control && key.key == "tab" {
            self.focus_handle.focus(window, cx);
            hub.result_focus = None;
            hub.move_navigation(key.modifiers.shift);
            return true;
        }
        if let Some(op) = hub.navigation {
            if !self.focus_handle.is_focused(window) {
                hub.navigation = None;
            } else {
                match key.key.as_str() {
                    "up" | "left" => hub.move_navigation(true),
                    "down" | "right" => hub.move_navigation(false),
                    "enter" | "space" => self.choose_hub(op, cx),
                    "escape" => hub.navigation = None,
                    "tab" => {
                        hub.navigation = None;
                        return self.hub_key(key, window, cx);
                    }
                    _ => return false,
                }
                return true;
            }
        }
        let focused = self.focus_handle.is_focused(window);
        if !hub.review
            && !hub.query.operation.writes()
            && hub.job.is_none()
            && focused
            && key.modifiers.alt
            && key.key == "left"
            && hub.restore_list()
        {
            return true;
        }
        if !focused {
            hub.result_focus = None;
        }
        if focused && matches!(key.key.as_str(), "pageup" | "pagedown") {
            if command && !hub.review {
                if hub.change_page(key.key == "pagedown") {
                    self.submit_hub(cx);
                }
                return true;
            }
            let mut offset = hub.scroll.offset();
            let page = hub.scroll.bounds().size.height * 0.85;
            let delta = if key.key == "pageup" { page } else { -page };
            offset.y = (offset.y + delta).clamp(-hub.scroll.max_offset().y, px(0.));
            hub.scroll.set_offset(offset);
            return true;
        }
        if !hub.review && hub.job.is_none() && !key.modifiers.alt {
            let k = key.key.as_str();
            if (focused || command) && matches!(k, "up" | "down") && !hub.rows.is_empty() {
                self.focus_handle.focus(window, cx);
                hub.move_result(k == "up");
                return true;
            }
            if let Some(i) = hub.result_focus
                && let Some(row) = hub.rows.get(i)
            {
                match k {
                    "enter" | "space" if !command => {
                        if row.file.is_some() {
                            hub.toggle_patch(i);
                        } else {
                            self.choose_row(i, cx);
                        }
                        return true;
                    }
                    "c" if command
                        && matches!(hub.query.operation, Op::LocalHistory | Op::Commits) =>
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(row.key.clone()));
                        return true;
                    }
                    "escape" => {
                        hub.result_focus = None;
                        hub.scroll.scroll_to_item(0);
                        return true;
                    }
                    "tab" => {
                        hub.result_focus = None;
                        hub.scroll.scroll_to_item(0);
                    }
                    _ => {}
                }
            }
        }
        match key.key.as_str() {
            "escape" if hub.review => hub.review = false,
            "escape" => self.open(None),
            "enter" if command && !hub.review => self.submit_hub(cx),
            "enter" if command && key.modifiers.shift && hub.review => self.submit_hub(cx),
            "tab" if !hub.review && hub.job.is_none() => {
                let handles = hub
                    .fields
                    .iter()
                    .filter(|(field, _)| {
                        !(hub.query.original.is_some()
                            && matches!(field, Field::Repo | Field::Number))
                    })
                    .map(|(_, f)| f.read(cx).focus_handle(cx))
                    .chain(hub.body.iter().map(|f| f.read(cx).focus_handle(cx)))
                    .collect::<Vec<_>>();
                let n = handles.len();
                if n == 0 {
                    return false;
                }
                let next = match handles.iter().position(|f| f.is_focused(window)) {
                    Some(i) if key.modifiers.shift => (i + n - 1) % n,
                    Some(i) => (i + 1) % n,
                    None if key.modifiers.shift => n - 1,
                    None => 0,
                };
                handles[next].focus(window, cx);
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
        if op == Op::Edit && hub.query.original.is_none() {
            let load = Query {
                operation: Op::View,
                repo: hub.query.repo.clone(),
                target: hub.query.target.clone(),
                ..Default::default()
            };
            if let Err(error) = load.validate() {
                hub.error(error);
                return;
            }
            self.dispatch_hub(load, None, cx);
            return;
        }
        if op.needs_review_commit() && !hub.review {
            let Some(review) = hub.selected_review() else {
                hub.error("Open Changed files and review the current commit before continuing.");
                return;
            };
            if !review.open || review.merged || (op == Op::Merge && review.draft) {
                hub.error(if op == Op::Merge {
                    "Only open pull requests that are ready for review can be merged."
                } else {
                    "Only open pull requests can be reviewed."
                });
                return;
            }
            (hub.query.head, hub.query.base) = (review.head_sha.clone(), review.base_sha.clone());
        }
        if let Err(error) = hub.query.validate() {
            hub.error(error);
            return;
        }
        if !op.local() && self.profile.signed_in().is_none() {
            hub.error("Connect GitHub to use this operation.");
            return;
        }
        if op.writes() && !hub.review {
            if matches!(op, Op::Push | Op::FastForward) {
                let Some(root) = &self.workspace.root else {
                    hub.error("Open a repository first.");
                    return;
                };
                match api::local_branch_tip(root) {
                    Ok((branch, tip)) => {
                        hub.query.head = branch;
                        hub.query.expected_tip = Some(tip);
                    }
                    Err(error) => {
                        hub.error(error);
                        return;
                    }
                }
            }
            hub.result_focus = None;
            self.ui.restore_shell_focus = true;
            hub.review = true;
            hub.status.clear();
            hub.scroll = ScrollHandle::new();
            return;
        }
        hub.review = false;
        let request = hub.query.clone();
        self.dispatch_hub(request, None, cx);
    }

    pub(in crate::shell) fn agent_github(
        &mut self,
        id: Uuid,
        tool: Tool,
        reviewed_tip: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let write = matches!(tool, Tool::GitHubWrite { .. });
        let query = to_request(tool, reviewed_tip).and_then(|mut q| {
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

    pub(in crate::shell) fn dispatch_hub(
        &mut self,
        query: Query,
        agent: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        let op = query.operation;
        let account = self.profile.signed_in();
        let session = account.and_then(|account| account.session.clone());
        let error = if self.ui.hub.job.is_some() {
            Some("Wait for the active GitHub operation.")
        } else if op.transfer() && (self.project.running.is_some() || self.project.writing_git()) {
            Some("Wait for the current task before transferring Git data.")
        } else if op == Op::FastForward && self.workspace.tabs.iter().any(|t| t.dirty) {
            Some("Save all open files before pulling.")
        } else if !op.local() && session.is_none() {
            Some("Connect a GitHub account first.")
        } else if op.writes()
            && !matches!(op, Op::Clone | Op::Fetch | Op::FastForward)
            && account.is_some_and(|account| {
                account.data.repository_access == api::RepositoryAccess::Profile
            })
        {
            Some("Authorize repository access with GitHub before making changes.")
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
        hub.navigation = None;
        hub.job = Some(Job {
            id,
            cancel: cancel.clone(),
        });
        if agent.is_none() {
            hub.result_focus = None;
            hub.rows.clear();
            hub.expanded.clear();
            hub.scroll = ScrollHandle::new();
            hub.failed = false;
            hub.status = "Working…".into();
        }
        let target = query.target.clone();
        let repo = query.repo.clone();
        let paged = op.paged() || query.single_commit();
        let page = query.page.max(1);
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
                        let output = agent_output(op, paged.then_some(page), &rows);
                        if op == Op::View
                            && let [row] = rows.as_slice()
                        {
                            s.agent_issue_view(agent, &repo, &target, row, output.len());
                        }
                        output
                    });
                    s.agent_result(agent, output, cx);
                } else {
                    let hub = &mut s.ui.hub;
                    match result {
                        Ok(rows) => {
                            if op == Op::Clone {
                                hub.cloned = Some(PathBuf::from(&target));
                            }
                            if matches!(op, Op::View | Op::Review) {
                                hub.selected_pull = rows.first().is_some_and(|row| row.pull);
                            }
                            if hub.query.operation == Op::Edit {
                                if let Some(content) = rows.first().and_then(|r| r.content.as_ref())
                                {
                                    hub.query.title = content.title.clone();
                                    hub.query.body = content.body.clone();
                                    hub.query.original = Some(content.clone());
                                    hub.status.clear();
                                    hub.reset_fields();
                                } else {
                                    hub.error("Could not load the title and description.");
                                }
                                if op == Op::View {
                                    cx.notify();
                                    return;
                                }
                            }
                            if op.writes() {
                                hub.previous.clear();
                            }
                            if op == Op::Review
                                && let Some(pull) =
                                    rows.first().and_then(|row| row.pull_request.clone())
                            {
                                hub.reviewed = Some(ReviewedPull {
                                    repository: repo,
                                    number: target,
                                    pull,
                                });
                            } else if op == Op::View
                                && let Some(review) = &hub.reviewed
                                && rows
                                    .first()
                                    .and_then(|row| row.pull_request.as_ref())
                                    .is_some_and(|pull| {
                                        pull.head_sha != review.pull.head_sha
                                            || pull.base_sha != review.pull.base_sha
                                    })
                            {
                                hub.reviewed = None;
                            }
                            if matches!(op, Op::Merge | Op::Close | Op::Reopen) {
                                hub.reviewed = None;
                            }
                            if let Some(index) = rows.iter().position(|row| row.file.is_some()) {
                                hub.expanded.insert(index);
                            }
                            hub.status = if op.writes() {
                                "Completed".into()
                            } else if op == Op::Review {
                                let count = rows.len().saturating_sub(1);
                                if count == 0 {
                                    "No changed files on this page".into()
                                } else {
                                    format!("{} changed files on page {page}", count)
                                }
                            } else if rows.is_empty() {
                                "No results".into()
                            } else if rows.len() == 1 {
                                "1 result".into()
                            } else {
                                format!("{} results", rows.len())
                            };
                            hub.rows = rows;
                        }
                        Err(error) => {
                            if op == Op::Review || op.needs_review_commit() {
                                hub.reviewed = None;
                            }
                            hub.error(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
