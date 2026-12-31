//! Snapshot only the visible buffers expressly chosen for this request.
//! No file picker, path lookup on disk, or implicit editor context.
use super::*;
use forge_assistant::{Document, Request, Turn, agent::Access};
use std::path::{Component, Path};
use uuid::Uuid;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub root: PathBuf,
    pub path: PathBuf,
    pub buffer: Uuid,
    pub before: String,
    pub disk: String,
}

impl Snapshot {
    fn from_tab(root: &Path, tab: &editor::Tab, text: String) -> Self {
        Self {
            root: root.to_owned(),
            path: tab.path.clone(),
            buffer: tab.id,
            before: text,
            disk: tab.body.clone(),
        }
    }
}

impl editor::Tab {
    pub(super) fn share_name(&self) -> Option<String> {
        if self.scratch || !matches!(self.surface, editor::Surface::Text) {
            return None;
        }
        self.path
            .components()
            .map(|c| match c {
                Component::Normal(name) => name.to_str().filter(|name| !name.contains('\\')),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(|parts| parts.join("/"))
    }
}

pub(in crate::shell) struct Share {
    pub(super) root: Option<PathBuf>,
    pub(super) chat: usize,
    pub(super) instance: Uuid,
    pub(super) request: Request,
    pub(super) target: Option<Snapshot>,
    /// Some (including planning-only) means this confirmation permits tool calls.
    pub(super) tools: Option<Vec<Access>>,
    buffers: Vec<Uuid>,
    previous: Option<Turn>,
    page: usize,
}

impl Chat {
    /// History is a one-request opt-in to the latest successful exchange of
    /// this chat with this exact connection and model. Never replay files.
    fn previous(&self, instance: Uuid, model: &str) -> Option<Turn> {
        self.turns.iter().rev().find_map(|(message, answer)| {
            let info = answer.exchange.as_ref()?;
            (info.instance == instance
                && info.model == model
                && info.state == provider::State::Complete)
                .then(|| Turn {
                    question: message.text.clone(),
                    answer: answer.text.clone(),
                })
        })
    }
}

impl Share {
    fn same_request(&self, other: &Self) -> bool {
        let (left, right) = (&self.request, &other.request);
        self.root == other.root
            && self.chat == other.chat
            && self.instance == other.instance
            && self.buffers == other.buffers
            && self.target == other.target
            && self.tools == other.tools
            && left.prompt == right.prompt
            && left.model == right.model
            && left.role == right.role
            && left.suggest_edit == right.suggest_edit
            && left.documents.len() == right.documents.len()
            && left
                .documents
                .iter()
                .zip(&right.documents)
                .all(|(a, b)| a.name == b.name && a.text == b.text)
            && left.history.len() == right.history.len()
            && left
                .history
                .iter()
                .zip(&right.history)
                .all(|(a, b)| a.question == b.question && a.answer == b.answer)
    }

    fn toggle_history(&mut self) {
        self.page = 0;
        if self.request.history.is_empty() {
            self.request.history.extend(self.previous.clone());
        } else {
            self.request.history.clear();
        }
    }

    fn text(&self) -> String {
        let mut text = self.request.prompt.clone();
        if let Some(previous) = self.request.history.first() {
            text.push_str("\n\nPrevious question\n");
            text.push_str(&previous.question);
            text.push_str("\n\nPrevious answer\n");
            text.push_str(&previous.answer);
        }
        text
    }
}

impl ForgeShell {
    pub(in crate::shell) fn attach_tab(&mut self, index: usize) {
        self.ui.show_chat();
        if !self.ui.permissions[0] {
            self.ui.chats.notice =
                Some("Enable Read files in Tools before attaching a tab.".into());
            return;
        }
        let Some((root, tab)) = self
            .workspace
            .root
            .as_ref()
            .zip(self.workspace.tabs.get(index))
        else {
            self.ui.chats.notice = Some("Open a project and choose a text tab.".into());
            return;
        };
        if tab.share_name().is_none() {
            self.ui.chats.notice = Some(
                "Choose an available project text tab. Save a scratch tab before attaching it."
                    .into(),
            );
            return;
        }
        self.ui.prompt.attach(root.join(&tab.path));
    }

    pub(super) fn attachable_tabs(&self) -> Vec<usize> {
        self.workspace
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| self.workspace.root.is_some() && tab.share_name().is_some())
            .map(|(i, _)| i)
            .collect()
    }

    pub(super) fn pick_attachments(&mut self, _: &mut Context<Self>) {
        if !self.ui.permissions[0] {
            self.ui.review_tools();
        } else {
            self.open(Some(Sheet::AttachTab));
        }
    }

    fn build_share(&self, include: bool, cx: &App) -> Result<Share, String> {
        let models = &self.ui.models;
        let chat = self.ui.chats.active();
        let prompt = &self.ui.prompt;
        if chat.agent && self.workspace.root.is_none() {
            return Err("Open a project before starting an agent.".into());
        }
        if models.running() || chat.sample || prompt.text.trim_start().starts_with('/') {
            return Err("Start a new chat and enter a prompt to use this model.".into());
        }
        let model = models
            .model()
            .ok_or("Choose a model in Models or press Ctrl 5 to open Model Cockpit.")?;
        if !self.ui.permissions[0] && !prompt.files.is_empty() {
            return Err("Enable Read files in Tools or remove the attached tabs.".into());
        }
        let mut request = Request {
            model: model.to_owned(),
            role: chat.role,
            prompt: prompt.text.clone(),
            suggest_edit: prompt.suggest_edit,
            ..Default::default()
        };
        let previous = chat.previous(models.instance, model);
        if include {
            request.history.extend(previous.clone());
        }
        let mut buffers = vec![];
        let mut target = None;
        let mut total = 0;
        if prompt.files.len() > 8 {
            return Err(forge_assistant::Error::Context.to_string());
        }
        for file in &prompt.files {
            let root = self
                .workspace
                .root
                .as_ref()
                .ok_or("Open a project to attach files.")?;
            let path = file
                .strip_prefix(root)
                .map_err(|_| "Remove attachments from outside this project.")?;
            let tab = self
                .workspace
                .tabs
                .iter()
                .find(|t| !t.scratch && t.path == path)
                .ok_or(
                    "An attached tab was closed or renamed. Reopen it or remove the attachment.",
                )?;
            let name = tab
                .share_name()
                .ok_or("Attach only available project text tabs.")?;
            // Avoid copying an arbitrarily large buffer into the preview.
            let live = tab.state.as_ref().map(|state| state.read(cx).text());
            let len = live.map_or(tab.body.len(), |text| text.len());
            if total + len > 96 * 1024 || (request.suggest_edit && tab.body.len() > 192 * 1024) {
                return Err(forge_assistant::Error::Context.to_string());
            }
            let text = live.map_or_else(|| tab.endings.load(&tab.body), ToString::to_string);
            total += text.len();
            if request.suggest_edit {
                target = Some(Snapshot::from_tab(root, tab, text.clone()));
            }
            buffers.push(tab.id);
            request.documents.push(Document { name, text });
        }
        request.validate().map_err(|error| error.to_string())?;
        let tools = (chat.agent && !request.suggest_edit).then(|| self.ui.allowed());
        Ok(Share {
            root: self.workspace.root.clone(),
            chat: self.ui.chats.current,
            instance: models.instance,
            request,
            target,
            tools,
            buffers,
            previous,
            page: 0,
        })
    }

    pub(super) fn review_prompt(&mut self, cx: &mut Context<Self>) {
        if self.ui.models.model().is_none() {
            self.ui.assistant_mode(3);
            return;
        }
        if !self.ui.permissions[0] && !self.ui.prompt.files.is_empty() {
            self.ui.review_tools();
            return;
        }
        match self.build_share(false, cx) {
            Ok(share) => {
                self.ui.chats.notice = None;
                self.open(Some(Sheet::SharePrompt));
                self.ui.models.pending = Some(share);
            }
            Err(error) => self.ui.chats.notice = Some(error),
        }
        cx.notify();
    }

    pub(in crate::shell) fn confirm_prompt(&mut self, cx: &mut Context<Self>) {
        if self.ui.sheet != Some(Sheet::SharePrompt) {
            return;
        }
        let Some(share) = self.ui.models.pending.take() else {
            return;
        };
        self.open(None);
        self.ui.show_chat();
        match self.build_share(!share.request.history.is_empty(), cx) {
            Ok(fresh) if share.same_request(&fresh) => self.start_chat(share, cx),
            Ok(_) => {
                self.ui.chats.notice = Some(
                    "The draft, attachments or tool permissions changed. Review the request again."
                        .into(),
                )
            }
            Err(error) => self.ui.chats.notice = Some(error),
        }
    }

    pub(in crate::shell) fn share_panel(&self, u: &Ui, panel: Div, cx: &mut Context<Self>) -> Div {
        let Some(share) = &self.ui.models.pending else {
            return panel;
        };
        let request = &share.request;
        let previous = !request.history.is_empty();
        let history = if previous {
            "1 prior exchange"
        } else {
            "No chat history"
        };
        let attachments = match request.documents.len() {
            0 => "No files".into(),
            1 => "1 open buffer".into(),
            n => format!("{n} open buffers"),
        };
        let mode = if request.suggest_edit {
            "Suggest edit"
        } else if share.tools.is_some() {
            "Agent"
        } else {
            "Chat"
        };
        let mut details = col()
            .id("share-details")
            .overflow_y_scroll()
            .min_h_0()
            .track_scroll(&self.ui.shortcut_scroll)
            .gap(u.p(8.))
            .px(u.p(21.))
            .py(u.p(12.))
            .child(options::detail(u, self.ui.models.destination()).text_color(u.text_primary))
            .child(
                options::detail(
                    u,
                    format!(
                        "{}  ·  {}  ·  {mode}",
                        request.model,
                        role_name(request.role)
                    ),
                )
                .text_color(u.text_primary),
            )
            .child(u.sub(format!("{attachments}   ·   {history}")).flex_none());
        if let Some(tools) = &share.tools {
            details = details.child(
                options::detail(
                    u,
                    format!(
                        "Tools available for review • {}. The agent can make up to 24 tool calls. Plan updates are automatic. You approve other actions and choose which results to share.",
                        agent::tool_summary(tools)
                    ),
                )
                .text_color(u.ink()),
            );
        }
        for file in &request.documents {
            details = details.child(
                row()
                    .gap(u.p(8.))
                    .flex_none()
                    .items_start()
                    .child(u.document(Path::new(&file.name), 16.))
                    .child(
                        options::detail(u, file.name.clone())
                            .flex_1()
                            .text_color(u.text_primary),
                    )
                    .child(u.sub(format!("{} B", file.text.len())).flex_none()),
            );
        }
        if !request.documents.is_empty() {
            details = details.child(options::detail(u, "Includes the full text, including unsaved changes. Check for secrets before sending."));
        }
        if let Some(turn) = &share.previous {
            let allowed = turn.question.len() + turn.answer.len() <= 64 * 1024;
            let title = if allowed {
                "Include last exchange"
            } else {
                "Last exchange exceeds 64 KiB"
            };
            let toggle = u
                .hit("share-history", cx, move |s, _| {
                    if allowed && let Some(share) = &mut s.ui.models.pending {
                        share.toggle_history();
                    }
                })
                .h(u.p(32.))
                .flex_none()
                .gap(u.p(8.))
                .px(u.p(7.))
                .bg(u.hover())
                .aria_label(title)
                .aria_selected(previous)
                .child(u.text(title))
                .child(space())
                .when(allowed, |d| {
                    d.child(u.sub("Alt H"))
                        .child(u.switch_track("include-history", previous))
                })
                .when(!allowed, |d| d.cursor_default());
            details = details.child(toggle);
        }
        let text = share.text();
        let ranges = response::pages(&text);
        let page = share.page.min(ranges.len() - 1);
        details = details.child(
            col()
                .flex_none()
                .gap(u.p(6.))
                .p(u.p(11.))
                .rounded(u.p(9.))
                .bg(u.bg_canvas)
                .child(u.sub("Your prompt").font_weight(FontWeight::SEMIBOLD))
                .child(
                    options::detail(u, text[ranges[page].clone()].to_string())
                        .text_color(u.text_primary),
                )
                .when(ranges.len() > 1, |d| {
                    d.child(response::pager(
                        u,
                        "share",
                        page,
                        ranges.len(),
                        cx,
                        |s, page| {
                            if let Some(share) = &mut s.ui.models.pending {
                                share.page = page;
                            }
                            s.ui.shortcut_scroll.scroll_to_item(0);
                        },
                    ))
                }),
        );
        let actions = row()
            .flex_none()
            .gap(u.p(10.))
            .p(u.p(15.))
            .child(u.sub("Review before sharing").flex_1())
            .child(
                u.hit("cancel-share", cx, |s, _| s.open(None))
                    .h(u.p(34.))
                    .px(u.p(13.))
                    .bg(u.hover())
                    .child(u.text("Cancel")),
            )
            .child(
                u.choice(
                    "send-share",
                    Some(u.color(0x147ceb, 0x086ddd)),
                    cx,
                    Self::confirm_prompt,
                )
                .h(u.p(34.))
                .px(u.p(15.))
                .gap(u.p(8.))
                .aria_label("Confirm and send")
                .tooltip(u.hint("Confirm and send  ·  Ctrl Enter"))
                .child(
                    u.label("Send", 13.5, gpui::white())
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(u.label("Ctrl Enter", 12., gpui::white().opacity(0.9))),
            );
        panel.child(details).child(u.line()).child(actions)
    }

    pub(in crate::shell) fn share_history_key(&mut self) {
        if let Some(share) = &mut self.ui.models.pending
            && share
                .previous
                .as_ref()
                .is_some_and(|t| t.question.len() + t.answer.len() <= 64 * 1024)
        {
            share.toggle_history();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_changes_and_switching_modes_invalidate_a_pending_preview() {
        let instance = Uuid::new_v4();
        let preview = |tools| Share {
            root: Some(PathBuf::from("project")),
            chat: 0,
            instance,
            request: Request {
                prompt: "Check the current file".into(),
                model: "local".into(),
                ..Default::default()
            },
            target: None,
            tools,
            buffers: Vec::new(),
            previous: None,
            page: 0,
        };
        let confirmed = preview(Some(vec![Access::Plan, Access::Read]));
        assert!(confirmed.same_request(&preview(Some(vec![Access::Plan, Access::Read]))));
        assert!(!confirmed.same_request(&preview(Some(vec![Access::Plan]))));
        assert!(!confirmed.same_request(&preview(Some(vec![
            Access::Plan,
            Access::Read,
            Access::Shell
        ]))));
        assert!(!confirmed.same_request(&preview(None)));
    }
}
