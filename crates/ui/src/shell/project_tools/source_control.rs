//! The repository UI belongs to the current workspace. Reviews are local,
//! and a late result never replaces a different project's state or sheet.
use super::repository::{self, Branches, CommitPlan, Restore};
use super::*;

#[derive(Default)]
pub(super) struct SourceControl {
    request: Option<Arc<()>>,
    writing: bool,
    message: Option<(String, bool)>,
    commit: Option<CommitPlan>,
    branches: Option<Branches>,
    switch_to: String,
    branch_scroll: gpui::ScrollHandle,
    restore: Option<Restore>,
}

enum Action {
    Stage {
        path: String,
        code: String,
        stage: bool,
    },
    ReadCommit,
    Commit(CommitPlan, String),
    ReadBranches,
    Switch(Branches, String, bool),
    ReadRestore(String, String),
    Restore(Restore, PathBuf),
}

enum Outcome {
    Changed(String),
    Commit(CommitPlan),
    Branches(Branches),
    Restore(Restore),
}

impl Action {
    fn perform(self, root: &Path) -> io::Result<Outcome> {
        Ok(match self {
            Self::Stage { path, code, stage } => {
                Outcome::Changed(repository::set_stage(root, &path, &code, stage)?)
            }
            Self::ReadCommit => Outcome::Commit(CommitPlan::read(root)?),
            Self::Commit(plan, message) => Outcome::Changed(plan.commit(root, &message)?),
            Self::ReadBranches => Outcome::Branches(Branches::read(root)?),
            Self::Switch(list, name, create) => Outcome::Changed(list.switch(root, &name, create)?),
            Self::ReadRestore(path, code) => Outcome::Restore(Restore::read(root, &path, &code)?),
            Self::Restore(review, data) => Outcome::Changed(review.restore(root, &data)?),
        })
    }
}

impl ProjectTools {
    pub(in crate::shell) fn writing_git(&self) -> bool {
        self.source.writing || self.agent_write.strong_count() > 0
    }

    pub(in crate::shell) fn begin_agent_write(&mut self) -> Arc<()> {
        let operation = Arc::new(());
        self.agent_write = Arc::downgrade(&operation);
        operation
    }
}

impl ForgeShell {
    fn perform_git(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        if self.project.source.request.is_some() {
            return;
        }
        let writing = !matches!(
            action,
            Action::ReadCommit | Action::ReadBranches | Action::ReadRestore(..)
        );
        if writing && self.project.running.is_some() {
            self.project.source.message = Some((
                "Wait for the running command or stop it first.".into(),
                true,
            ));
            return;
        }
        if writing && self.project.writing_git() {
            self.project.source.message = Some((
                "Wait for the current project change to finish.".into(),
                true,
            ));
            return;
        }
        let reload = matches!(action, Action::Switch(..) | Action::Restore(..));
        if reload && self.workspace.tabs.iter().any(|tab| tab.dirty) {
            self.project.source.message = Some(("Save or close modified tabs first.".into(), true));
            return;
        }
        let origin = self.ui.sheet;
        let request = Arc::new(());
        let state = &mut self.project.source;
        state.request = Some(request.clone());
        state.writing = writing;
        state.message = None;
        let in_dock = origin.is_none();
        cx.spawn(async move |this, cx| {
            let project = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move { action.perform(&project) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.workspace.root.as_ref() != Some(&root)
                    || !s
                        .project
                        .source
                        .request
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(active, &request))
                {
                    return;
                }
                let state = &mut s.project.source;
                state.request = None;
                state.writing = false;
                let visible = s.ui.sheet == origin;
                match result {
                    Ok(Outcome::Changed(message)) => {
                        state.message = Some((message.clone(), false));
                        s.core.lock().push_notification(
                            NotificationLevel::Success,
                            "Source control",
                            Some(message),
                        );
                        if reload {
                            s.workspace.refresh_after_git();
                            s.ui.outline = Default::default();
                            s.ui.last_editor = None;
                        }
                        if visible && !in_dock {
                            s.open(Some(Sheet::GitStatus));
                        }
                        s.refresh_git(cx);
                    }
                    Ok(Outcome::Commit(review)) if visible => state.commit = Some(review),
                    Ok(Outcome::Branches(list)) if visible => state.branches = Some(list),
                    Ok(Outcome::Restore(review)) if visible => state.restore = Some(review),
                    Ok(_) => {}
                    Err(error) => {
                        let text = error.to_string();
                        state.message = Some((text.clone(), true));
                        s.core.lock().push_notification(
                            NotificationLevel::Error,
                            "Source control",
                            Some(text),
                        );
                        if writing {
                            s.refresh_git(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::shell) fn start_git_review(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        if self.project.source.request.is_some() {
            return;
        }
        let action = match sheet {
            Sheet::Commit => {
                self.project.source.commit = None;
                Action::ReadCommit
            }
            Sheet::Branch => {
                self.project.source.branches = None;
                self.project.source.branch_scroll = Default::default();
                Action::ReadBranches
            }
            _ => return,
        };
        self.open(Some(sheet));
        self.perform_git(action, cx);
    }

    pub(in crate::shell) fn submit_git(
        &mut self,
        sheet: Sheet,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let state = &self.project.source;
        let action = match sheet {
            Sheet::Commit => {
                let Some(review) = &state.commit else { return };
                Action::Commit(review.clone(), text)
            }
            Sheet::Discard => {
                let Some(review) = &state.restore else { return };
                let data = self.core.lock().paths().data_dir.clone();
                Action::Restore(review.clone(), data)
            }
            Sheet::CreateBranch | Sheet::ConfirmBranch => {
                let Some(list) = &state.branches else { return };
                let create = sheet == Sheet::CreateBranch;
                let name = if create {
                    text
                } else {
                    state.switch_to.clone()
                };
                Action::Switch(list.clone(), name, create)
            }
            _ => return,
        };
        self.perform_git(action, cx);
    }

    pub(super) fn git_notice(&self, u: &Ui) -> Div {
        let state = &self.project.source;
        let (text, tint) = if state.request.is_some() {
            ("Working with Git…".to_string(), u.accent_primary)
        } else if let Some((message, failed)) = &state.message {
            (
                message.clone(),
                if *failed {
                    u.status_error
                } else {
                    u.status_success
                },
            )
        } else {
            return div();
        };
        div()
            .flex_none()
            .px(u.p(6.))
            .py(u.p(3.))
            .text_color(tint)
            .text_size(u.p(12.5))
            .line_height(u.p(18.))
            .child(text)
    }

    pub(super) fn git_controls(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let count = self
            .project
            .rows
            .iter()
            .filter(|(code, _)| repository::staged(code))
            .count();
        let ready = self.project.source.request.is_none() && !self.project.reading_git();
        row()
            .flex_none()
            .w_full()
            .gap(u.p(7.))
            .child(
                u.hit("local-branches", cx, move |s, cx| {
                    if ready {
                        s.start_git_review(Sheet::Branch, cx)
                    }
                })
                .gap(u.p(7.))
                .h(u.p(34.))
                .px(u.p(11.))
                .bg(u.bg_canvas)
                .opacity(if ready { 1. } else { 0.6 })
                .child(u.icon("branch", 16.))
                .child(u.text("Branches")),
            )
            .child(space())
            .child(
                u.hit("commit-index", cx, move |s, cx| {
                    if ready && count > 0 {
                        s.start_git_review(Sheet::Commit, cx)
                    }
                })
                .gap(u.p(7.))
                .h(u.p(34.))
                .px(u.p(11.))
                .bg(u.select())
                .opacity(if ready && count > 0 { 1. } else { 0.5 })
                .tooltip(u.hint(if count > 0 {
                    "Review staged changes before committing"
                } else {
                    "Stage a file with + to enable commit"
                }))
                .child(u.icon("check", 16.))
                .child(u.text(format!("Commit staged ({count})"))),
            )
    }

    pub(super) fn file_controls(
        &self,
        u: &Ui,
        file: &str,
        code: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut actions = row().flex_none().gap(u.p(2.));
        let ready = self.project.source.request.is_none() && !self.project.reading_git();
        if repository::conflicted(code) {
            return actions.child(u.label("Conflict", 12., u.status_warning));
        }
        if matches!(code, " M" | "MM" | "AM") {
            let path = file.to_owned();
            let status = code.to_owned();
            actions = actions.child(
                u.button(format!("restore-{file}"), "reply", cx, move |s, cx| {
                    if !ready || s.project.source.request.is_some() {
                        return;
                    }
                    s.open(Some(Sheet::Discard));
                    s.project.source.restore = None;
                    s.perform_git(Action::ReadRestore(path.clone(), status.clone()), cx);
                })
                .size(u.p(25.))
                .aria_label(format!("Restore working copy of {file}"))
                .tooltip(u.hint("Restore unstaged changes…")),
            );
        }
        for (stage, visible, title, symbol) in [
            (false, repository::staged(code), "Unstage", "−"),
            (true, repository::unstaged(code), "Stage", "+"),
        ] {
            if !visible {
                continue;
            }
            let name = file.to_owned();
            let status = code.to_owned();
            let hint = format!("{title} {file}");
            actions = actions.child(
                u.hit(format!("{title}-{file}"), cx, move |s, cx| {
                    if ready {
                        s.perform_git(
                            Action::Stage {
                                path: name.clone(),
                                code: status.clone(),
                                stage,
                            },
                            cx,
                        );
                    }
                })
                .size(u.p(25.))
                .justify_center()
                .aria_label(hint.clone())
                .tooltip(u.hint(hint))
                .child(u.label(symbol, 18., u.accent_primary)),
            );
        }
        actions.opacity(if ready { 1. } else { 0.5 })
    }

    pub(in crate::shell) fn git_review(&self, u: &Ui, sheet: Sheet, cx: &mut Context<Self>) -> Div {
        let state = &self.project.source;
        let mut panel = col().gap(u.p(8.)).flex_none().child(self.git_notice(u));
        let note = |text: String| {
            div()
                .flex_none()
                .text_color(u.text_secondary)
                .text_size(u.p(13.))
                .line_height(u.p(20.))
                .child(text)
        };
        let busy = state.request.is_some();
        let mut action = None;
        match sheet {
            Sheet::Commit => {
                if let Some(review) = &state.commit {
                    let count = review.paths.len();
                    let noun = if count == 1 { "path" } else { "paths" };
                    panel = panel.child(note(format!(
                        "Commit {count} staged {noun} on {}. Git uses your identity and configured hooks. This will not push to a remote.",
                        review.branch
                    )));
                    for path in review.paths.iter().take(100) {
                        panel = panel.child(
                            row()
                                .gap(u.p(7.))
                                .child(u.icon("checked", 16.))
                                .child(u.text(path.clone()).text_ellipsis_middle()),
                        );
                    }
                    if count > 100 {
                        let extra = count - 100;
                        let noun = if extra == 1 { "path" } else { "paths" };
                        panel = panel.child(note(format!(
                            "{extra} more staged {noun} in Source control."
                        )));
                    }
                    action = Some("Commit staged changes");
                }
            }
            Sheet::Branch => {
                if let Some(list) = &state.branches {
                    let create = u
                        .hit("create-branch", cx, |s, _| {
                            s.project.source.message = None;
                            s.open(Some(Sheet::CreateBranch))
                        })
                        .gap(u.p(8.))
                        .px(u.p(10.))
                        .h(u.p(38.))
                        .flex_none()
                        .when(self.ui.selected == 0, |r| r.bg(u.select()))
                        .child(u.icon("plus", 17.))
                        .child(u.text("Create branch…"));
                    panel = panel
                        .child(note("Switching requires a clean working tree. Save or close modified tabs first.".into()))
                        .child(create);
                    let mut names = col()
                        .id("branch-list")
                        .max_h(u.p((u.height - 370.).clamp(110., 320.)))
                        .overflow_y_scroll()
                        .track_scroll(&state.branch_scroll);
                    for (index, name) in list.names.iter().enumerate() {
                        let name = name.clone();
                        let current = name == list.current;
                        let target = name.clone();
                        names = names.child(
                            u.hit(format!("branch-{name}"), cx, move |s, _| {
                                if !current {
                                    s.project.source.switch_to = target.clone();
                                    s.project.source.message = None;
                                    s.open(Some(Sheet::ConfirmBranch));
                                }
                            })
                            .gap(u.p(8.))
                            .px(u.p(10.))
                            .h(u.p(36.))
                            .flex_none()
                            .when(self.ui.selected == index + 1, |r| r.bg(u.select()))
                            .child(u.icon(if current { "checked" } else { "branch" }, 16.))
                            .child(u.text(name).flex_1().text_ellipsis_middle())
                            .when(current, |r| r.child(u.sub("Current"))),
                        );
                    }
                    panel = panel.child(names);
                }
            }
            Sheet::CreateBranch | Sheet::ConfirmBranch => {
                let create = sheet == Sheet::CreateBranch;
                let title = if create {
                    "Create a local branch at the current commit and switch to it.".to_owned()
                } else {
                    format!("Switch to local branch {}?", state.switch_to)
                };
                let caution = "This updates files in your checkout and may run configured Git hooks. Open files will be refreshed.";
                panel = panel.child(note(title)).child(note(caution.into()));
                action = Some(if create {
                    "Create and switch"
                } else {
                    "Switch branch"
                });
            }
            Sheet::Discard => {
                if let Some(review) = &state.restore {
                    let prompt = format!(
                        "Restore {} from the index? This replaces the unstaged changes on disk and keeps the index intact.",
                        review.path
                    );
                    let recovery = "Wrenna saves the previous file in your profile’s recovery folder. The notification includes the backup path.";
                    panel = panel.child(note(prompt)).child(note(recovery.into()));
                    action = Some("Restore working copy");
                }
            }
            _ => {}
        }
        if let Some(title) = action {
            let needs_input = matches!(sheet, Sheet::CreateBranch | Sheet::Commit)
                && self.ui.draft.trim().is_empty();
            panel = panel.child(
                u.hit("confirm-git", cx, move |s, cx| {
                    if !busy && !needs_input {
                        let text =
                            s.ui.field
                                .as_ref()
                                .map(|v| v.read(cx).text().to_string())
                                .unwrap_or_default();
                        s.submit_git(sheet, text.trim().into(), cx);
                    }
                })
                .h(u.p(40.))
                .gap(u.p(8.))
                .px(u.p(12.))
                .bg(u.select())
                .opacity(if busy || needs_input { 0.5 } else { 1. })
                .child(u.icon("check", 16.))
                .child(u.text(title)),
            );
        }
        panel.child(
            u.hit("back-to-changes", cx, |s, cx| {
                s.project.source.message = None;
                s.git_status(cx)
            })
            .gap(u.p(8.))
            .h(u.p(35.))
            .px(u.p(12.))
            .child(u.icon("branch", 16.))
            .child(u.text("Back to source control")),
        )
    }
}

impl ForgeShell {
    pub(in crate::shell) fn git_sheet_key(
        &mut self,
        key: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = key.modifiers;
        if m.shift || m.alt {
            return false;
        }
        let ctrl = m.platform || m.control;
        match (self.ui.sheet, key.key.as_str(), ctrl) {
            (Some(Sheet::GitStatus), "r", true) => self.refresh_git(cx),
            (Some(Sheet::GitStatus), "b", true) => self.start_git_review(Sheet::Branch, cx),
            (Some(Sheet::GitStatus), "enter", true) => self.start_git_review(Sheet::Commit, cx),
            (Some(Sheet::GitStatus), "up" | "down", false) => {
                let end = self.project.rows.len().saturating_sub(1);
                if key.key == "up" {
                    self.ui.selected = self.ui.selected.saturating_sub(1)
                } else {
                    self.ui.selected = (self.ui.selected + 1).min(end)
                }
                self.project
                    .changes_scroll
                    .scroll_to_item(self.ui.selected, gpui::ScrollStrategy::Nearest);
            }
            (Some(Sheet::GitStatus), "enter" | "space", false) => {
                if self.project.reading_git() || self.project.source.request.is_some() {
                    return true;
                }
                let Some((code, path)) = self.project.rows.get(self.ui.selected).cloned() else {
                    return true;
                };
                if key.key == "space" {
                    if !repository::conflicted(&code) {
                        let stage = !repository::staged(&code);
                        self.perform_git(Action::Stage { path, code, stage }, cx);
                    }
                } else if code == "??" {
                    self.workspace.select(Path::new(&path), false);
                    self.run_command("env.editor", cx);
                } else {
                    self.show_diff(path, cx);
                }
            }
            (Some(Sheet::Diff), "backspace", false) => self.git_status(cx),
            (Some(Sheet::Branch), "up" | "down" | "enter", false) => {
                let Some(list) = &self.project.source.branches else {
                    return true;
                };
                if key.key == "up" {
                    self.ui.selected = self.ui.selected.saturating_sub(1)
                } else if key.key == "down" {
                    self.ui.selected = (self.ui.selected + 1).min(list.names.len())
                } else if self.ui.selected == 0 {
                    self.open(Some(Sheet::CreateBranch));
                } else if let Some(name) = list
                    .names
                    .get(self.ui.selected - 1)
                    .filter(|s| **s != list.current)
                {
                    self.project.source.switch_to = name.clone();
                    self.open(Some(Sheet::ConfirmBranch));
                }
                if self.ui.selected > 0 {
                    self.project
                        .source
                        .branch_scroll
                        .scroll_to_item(self.ui.selected - 1);
                }
            }
            (Some(Sheet::ConfirmBranch), "enter", false) => {
                self.submit_git(Sheet::ConfirmBranch, String::new(), cx)
            }
            _ => return false,
        }
        true
    }
}
