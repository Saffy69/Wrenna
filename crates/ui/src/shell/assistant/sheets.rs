//! Keyboard and pointer actions share the same model, tab and session rows.
use super::*;
use Sheet::{Agent, AttachTab, ModelId, Sessions, SharePrompt};
use provider::State;

#[derive(Clone)]
enum Choice {
    Model(String),
    Tab(usize),
    Session(usize),
    Role(usize),
    Activity,
}

impl ForgeShell {
    pub(in crate::shell) fn role_context(&self, u: &Ui) -> Div {
        let project = if self.workspace.root.is_some() {
            self.workspace.name()
        } else {
            "Open a project to run this task".into()
        };
        let mut context = col()
            .flex_none()
            .rounded(u.p(12.))
            .border_1()
            .border_color(u.hairline())
            .bg(u.bg_canvas)
            .px(u.p(12.));
        for (icon, name, value) in [
            ("folder", "Project", project),
            (
                "models",
                "Model",
                self.ui
                    .models
                    .model()
                    .unwrap_or("Choose a model before sending")
                    .to_owned(),
            ),
            ("config", "Tools", agent::tool_summary(&self.ui.allowed())),
        ] {
            if name != "Project" {
                context = context.child(u.line());
            }
            context = context.child(
                row()
                    .py(u.p(10.))
                    .gap(u.p(8.))
                    .child(u.mark(icon, 15., u.active()))
                    .child(u.sub(name).w(u.p(56. * u.type_scale)).flex_none())
                    .child(
                        options::detail(u, value)
                            .flex_1()
                            .text_color(u.text_primary),
                    ),
            );
        }
        context
    }

    fn chat_choices(&self, sheet: Sheet) -> Vec<Choice> {
        match sheet {
            ModelId => {
                let id = self.ui.draft.trim();
                let query = id.to_lowercase();
                let values = &self.ui.models.ids;
                let manual =
                    forge_assistant::valid_model(id) && !values.iter().any(|name| name == id);
                values
                    .iter()
                    .filter(|name| name.to_lowercase().contains(&query))
                    .cloned()
                    .map(Choice::Model)
                    .chain(manual.then(|| Choice::Model(id.into())))
                    .collect()
            }
            AttachTab => self
                .attachable_tabs()
                .into_iter()
                .map(Choice::Tab)
                .collect(),
            Sessions => {
                let chats = &self.ui.chats;
                chats
                    .recent()
                    .into_iter()
                    .filter(|i| {
                        let chat = &chats.items[*i];
                        chat.agent
                            || chat
                                .turns
                                .iter()
                                .any(|(_, answer)| answer.exchange.is_some())
                    })
                    .map(Choice::Session)
                    .chain((0..AGENTS.len()).map(Choice::Role))
                    .chain(self.activity_store().is_some().then_some(Choice::Activity))
                    .collect()
            }
            _ => vec![],
        }
    }

    fn choose_chat_item(&mut self, item: Choice, cx: &mut Context<Self>) {
        match item {
            Choice::Model(id) => {
                self.ui.select_model(id);
                self.open(None);
            }
            Choice::Tab(i) => {
                self.open(None);
                self.attach_tab(i);
            }
            Choice::Role(i) => self.open(Some(Agent(i))),
            Choice::Activity => {
                self.open(None);
                self.run_command("env.ai", cx);
                self.ui.open_chat_history();
                self.toggle_activity(cx);
            }
            Choice::Session(i) => {
                self.ui.switch_chat(i);
                self.run_command("env.ai", cx);
            }
        }
    }

    pub(in crate::shell) fn start_role(&mut self, index: usize, cx: &mut Context<Self>) {
        self.open(None);
        self.ui.agent_draft(index);
        if self.ui.last_view != Some(View::Ai)
            && !self
                .ui
                .last_view
                .is_some_and(|view| self.ui.assistant_visible(view))
        {
            self.run_command("env.ai", cx);
        }
    }

    pub(in crate::shell) fn assistant_sheet_key(
        &mut self,
        key: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(sheet) = self.ui.sheet else {
            return false;
        };
        let ctrl = key.modifiers.control || key.modifiers.platform;
        match sheet {
            SharePrompt => match key.key.as_str() {
                "enter" if ctrl && !key.modifiers.alt && !key.modifiers.shift => {
                    self.confirm_prompt(cx)
                }
                "h" if key.modifiers.alt && !ctrl => self.share_history_key(),
                "enter" | "space" => (),
                "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {
                    let scroll = &self.ui.shortcut_scroll;
                    let mut offset = scroll.offset();
                    let bottom = -scroll.max_offset().y;
                    let page = scroll.bounds().size.height * 0.8;
                    match key.key.as_str() {
                        "up" => offset.y += px(38.),
                        "down" => offset.y -= px(38.),
                        "pageup" => offset.y += page,
                        "pagedown" => offset.y -= page,
                        "home" => offset.y = px(0.),
                        _ => offset.y = bottom,
                    }
                    offset.y = offset.y.clamp(bottom, px(0.));
                    scroll.set_offset(offset);
                }
                _ => return false,
            },
            Agent(i) if key.key == "enter" && !ctrl => self.start_role(i, cx),
            Sessions if key.modifiers.alt && key.key == "s" => self.ui.stop_chat(),
            ModelId | AttachTab | Sessions if !ctrl && !key.modifiers.alt => {
                if !matches!(
                    key.key.as_str(),
                    "up" | "down" | "pageup" | "pagedown" | "enter"
                ) {
                    return false;
                }
                let choices = self.chat_choices(sheet);
                let n = choices.len();
                if n == 0 {
                    return true;
                }
                let i = self.ui.selected.min(n - 1);
                self.ui.selected = match key.key.as_str() {
                    "up" => (i + n - 1) % n,
                    "down" => (i + 1) % n,
                    "pageup" => i.saturating_sub(4),
                    "pagedown" => (i + 4).min(n - 1),
                    _ => {
                        self.choose_chat_item(choices[i].clone(), cx);
                        return true;
                    }
                };
                self.ui
                    .picker_scroll
                    .scroll_to_item(self.ui.selected, gpui::ScrollStrategy::Top);
            }
            _ => return false,
        }
        true
    }

    pub(in crate::shell) fn assistant_choices(
        &self,
        u: &Ui,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> Div {
        let choices = self.chat_choices(sheet);
        let count = choices.len();
        let n = if u.height < 710. { 4 } else { 7 };
        let rows = count.min(n);
        let label = match sheet {
            ModelId if count == 0 && !self.ui.draft.trim().is_empty() => {
                "Use a model ID with up to 256 printable ASCII characters and no spaces."
            }
            ModelId if self.ui.models.ids.is_empty() => {
                "Enter an exact model ID, or go back and refresh the model list."
            }
            ModelId => "Choose a model from the last refresh or enter its exact ID.",
            Sessions
                if !choices
                    .iter()
                    .any(|item| matches!(item, Choice::Session(_))) =>
            {
                "No model chats yet. Start a chat with a role."
            }
            Sessions => "Resume a chat in this project or start one with a new role.",
            AttachTab if count == 0 => {
                "Open a text file in this project first. Save scratch tabs before attaching them."
            }
            _ => {
                "Choose an open text tab. Sharing includes unsaved changes and requires confirmation."
            }
        };
        let mut panel = col()
            .gap(u.p(9.))
            .px(u.p(16.))
            .py(u.p(13.))
            .child(options::detail(u, label));
        if sheet == Sessions && self.ui.models.running() {
            panel = panel.child(
                u.hit("stop-session", cx, |s, _| s.ui.stop_chat())
                    .px(u.p(10.))
                    .gap(u.p(8.))
                    .h(u.p(32.))
                    .flex_none()
                    .child(u.icon("stop", 16.).text_color(u.status_error))
                    .child(u.text("Stop current request"))
                    .child(space())
                    .child(u.sub("Alt S")),
            );
        }
        if count == 0 {
            return panel;
        }
        let style = u.clone();
        let height = 51. * u.type_scale;
        let scroll = &self.ui.picker_scroll;
        let list = gpui::uniform_list(
            "assistant-choices",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let item = choices[i].clone();
                        let u = &style;
                        let (icon, title, description) = match &item {
                            Choice::Activity => (
                                "history",
                                "Recent agent activity".into(),
                                "Review local decisions or change what this project saves.".into(),
                            ),
                            Choice::Model(model) => (
                                "models",
                                model.clone(),
                                if s.ui.models.model() == Some(model) {
                                    "Selected"
                                } else if s.ui.models.ids.contains(model) {
                                    "From model list"
                                } else {
                                    "Use this ID"
                                }
                                .to_owned(),
                            ),
                            Choice::Tab(index) => {
                                let tab = &s.workspace.tabs[*index];
                                (
                                    "doc",
                                    tab.path.display().to_string(),
                                    if tab.dirty {
                                        "Unsaved changes"
                                    } else {
                                        tab.language()
                                    }
                                    .to_string(),
                                )
                            }
                            Choice::Role(index) => (
                                ["agent0", "agent1", "agent2"][*index],
                                format!("New {} chat", AGENTS[*index].0),
                                AGENTS[*index].1.into(),
                            ),
                            Choice::Session(index) => {
                                let chat = &s.ui.chats.items[*index];
                                let exchange = chat
                                    .turns
                                    .iter()
                                    .rev()
                                    .find_map(|(_, answer)| answer.exchange.as_ref());
                                let status = match exchange.map(|e| e.state) {
                                    Some(State::Streaming) => "Running",
                                    Some(State::Complete) => "Completed",
                                    Some(State::Failed) => "Failed",
                                    Some(State::Interrupted) => "Stopped",
                                    None if chat.turns.is_empty() => "Draft",
                                    None => "Local",
                                };
                                (
                                    "chat",
                                    s.ui.chat_name(*index),
                                    format!(
                                        "{}  ·  {status}  ·  {}  ·  {}",
                                        role_name(chat.role),
                                        chat.updated.format("%H:%M"),
                                        exchange.map_or("Offline", |e| &e.model)
                                    ),
                                )
                            }
                        };
                        let selected = i == s.ui.selected;
                        let branded = matches!(item, Choice::Model(_));
                        u.choice(
                            format!("assistant-choice-{i}"),
                            selected.then(|| u.select()),
                            cx,
                            move |s, cx| s.choose_chat_item(item.clone(), cx),
                        )
                        .h(u.p(height))
                        .w_full()
                        .px(u.p(10.))
                        .gap(u.p(11.))
                        .aria_selected(selected)
                        .tooltip(u.hint(title.clone()))
                        .when(branded, |d| d.child(u.brand(24.)))
                        .when(!branded, |d| d.child(u.icon(icon, 18.)))
                        .child(
                            col()
                                .flex_1()
                                .gap(u.p(2.))
                                .child(u.text(title).font_weight(FontWeight::MEDIUM))
                                .child(u.sub(description)),
                        )
                        .when(selected, |d| d.child(u.sub("Enter")))
                    })
                    .collect()
            }),
        )
        .track_scroll(scroll)
        .size_full();
        panel.child(
            div()
                .relative()
                .flex_none()
                .h(u.p(height * rows as f32))
                .overflow_hidden()
                .child(list)
                .when(count > rows, |d| {
                    d.child(gpui_component::scroll::Scrollbar::vertical(scroll))
                }),
        )
    }
}
