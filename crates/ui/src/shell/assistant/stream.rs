use super::*;
use gpui::{ClipboardItem, Keystroke};
use gpui_component::input::{
    Enter, Escape, IndentInline, Input, InputState, MoveDown, MoveUp, Search,
};

pub(super) const MODES: [(&str, &str); 4] = [
    ("Chat", "chat"),
    ("Agents", "bot"),
    ("Tools", "config"),
    ("Models", "models"),
];
type Command = (&'static str, &'static str, &'static str);
const COMMANDS: [Command; 3] = [
    ("/outline", "List symbols in the active file", "list"),
    ("/changes", "Summarize Git changes", "branch"),
    ("/files", "List open files", "doc"),
];

#[derive(Clone, Copy)]
enum Suggestion {
    Action(Command),
    Tab(usize),
    OpenTabs,
}

fn mention(text: &str) -> Option<&str> {
    text.rsplit(char::is_whitespace).next()?.strip_prefix('@')
}

pub(super) fn tool(
    u: &Ui,
    id: impl Into<SharedString>,
    icon: &str,
    tip: &'static str,
    cx: &mut Context<ForgeShell>,
    action: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
) -> gpui::Stateful<Div> {
    u.button(id, icon, cx, action)
        .size(u.p(29.))
        .aria_label(tip)
        .tooltip(u.hint(tip))
}
pub(super) fn paragraph(u: &Ui, text: String, full: bool) -> Div {
    let size = if full { 16. } else { 15. };
    div()
        .min_w_0()
        .flex_none()
        .text_size(u.p(size * u.type_scale))
        .line_height(u.p((if full { 25. } else { 22. }) * u.type_scale))
        .child(text)
}
impl ForgeShell {
    pub(in crate::shell) fn chat_search_focused(&self, window: &Window, cx: &App) -> bool {
        self.ui
            .chats
            .query
            .as_ref()
            .is_some_and(|q| q.read(cx).focus_handle(cx).is_focused(window))
    }

    fn suggestions(&self, cx: &App) -> Vec<Suggestion> {
        let book = &self.ui.chats;
        let text = &self.ui.prompt.text;
        if book.suggestions_hidden
            || book.menu
            || !self.ui.composer_focused
            || !self
                .ui
                .composer
                .as_ref()
                .is_some_and(|input| input.read(cx).selected_range() == (text.len()..text.len()))
        {
            return vec![];
        }
        if text.starts_with('/') {
            return COMMANDS
                .into_iter()
                .filter(|(cmd, _, _)| *cmd != text && cmd.starts_with(text))
                .map(Suggestion::Action)
                .collect();
        }
        let Some(fragment) = mention(text) else {
            return vec![];
        };
        let fragment = fragment.to_lowercase();
        let tabs = self
            .attachable_tabs()
            .into_iter()
            .rev()
            .filter(|i| {
                self.workspace.tabs[*i]
                    .name()
                    .to_lowercase()
                    .contains(&fragment)
            })
            .map(Suggestion::Tab)
            .collect::<Vec<_>>();
        if tabs.is_empty() {
            vec![Suggestion::OpenTabs]
        } else {
            tabs
        }
    }

    fn accept_suggestion(&mut self, suggestion: Suggestion, cx: &mut Context<Self>) {
        match suggestion {
            Suggestion::Action((command, _, _)) => {
                self.ui.prompt.text = command.to_string();
                self.ui.composer = None;
                self.ui.show_chat();
            }
            Suggestion::OpenTabs => self.pick_attachments(cx),
            Suggestion::Tab(i) => {
                let text = &mut self.ui.prompt.text;
                if let Some(fragment) = mention(text) {
                    text.truncate(text.len() - fragment.len() - 1);
                }
                self.ui.composer = None;
                self.attach_tab(i);
            }
        }
    }

    pub(in crate::shell) fn assistant_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.ui.last_view else {
            return false;
        };
        let ctrl = key.modifiers.control || key.modifiers.platform;
        let cockpit = view == View::ModelCockpit;
        if !cockpit && !self.ui.assistant_visible(view) {
            return false;
        }
        let prompt = self
            .ui
            .composer
            .as_ref()
            .is_some_and(|c| c.read(cx).focus_handle(cx).is_focused(window));
        let search = self.chat_search_focused(window, cx);
        let focused = cockpit
            || view == View::Ai
            || prompt
            || search
            || self.options_focus.is_focused(window);
        if self.agent_review_key(key, window, focused, cx) {
            return true;
        }
        if focused
            && (cockpit || self.ui.assistant == 3)
            && ctrl
            && !key.modifiers.alt
            && key.key == "r"
            && self.ui.models.provider().is_some()
        {
            self.refresh_models(cx);
            return true;
        }
        if cockpit {
            return !ctrl && !key.modifiers.alt && self.option_key(key, cx);
        }
        if key.modifiers.alt {
            if focused && !ctrl && !key.modifiers.shift {
                match key.key.as_str() {
                    "s" if self.ui.models.running() => {
                        self.ui.stop_chat();
                        self.refresh_activity();
                    }
                    "f" if self.ui.composer_visible(view) => self.pick_attachments(cx),
                    "e" if self.ui.composer_visible(view) => self.toggle_edit(),
                    _ => return false,
                }
                return true;
            }
            return focused && self.review_key(key, window, cx);
        }
        if focused && !ctrl && self.option_key(key, cx) {
            return true;
        }
        if focused && ctrl && key.key == "tab" {
            let step = if key.modifiers.shift {
                MODES.len() - 1
            } else {
                1
            };
            self.ui
                .assistant_mode((self.ui.assistant + step) % MODES.len());
            return true;
        }
        if key.modifiers.shift {
            return false;
        }
        if ctrl {
            if focused {
                match key.key.as_str() {
                    "n" => self.ui.create_chat(),
                    "f" => self.ui.open_chat_history(),
                    _ => return false,
                }
                return true;
            }
            return false;
        }
        // A submit-on-enter textarea propagates Enter. Consume that key so
        // the platform cannot also append a newline to the submitted draft.
        // Suggestions own Enter while their menu is visible.
        if prompt
            && key.key == "enter"
            && !self.ui.chats.menu
            && self.suggestions(cx).is_empty()
            && let Some(input) = &self.ui.composer
            && !input.read(cx).is_composing()
        {
            self.ui.prompt.text = input.read(cx).text().to_string();
            self.submit_prompt(cx);
            return true;
        }
        if view == View::Ai
            && !prompt
            && !search
            && self.ui.assistant == 0
            && !self.ui.chats.history
        {
            let scroll = &self.ui.chats.active().scroll;
            let mut pos = scroll.offset();
            let bottom = -scroll.max_offset().y;
            let page = scroll.bounds().size.height * 0.88;
            match key.key.as_str() {
                "up" => pos.y += px(40.),
                "down" => pos.y -= px(40.),
                "pageup" => pos.y += page,
                "pagedown" => pos.y -= page,
                "home" => pos.y = px(0.),
                "end" => pos.y = bottom,
                "enter" | "escape" => (),
                _ => return false,
            }
            if !matches!(key.key.as_str(), "enter" | "escape") {
                pos.y = pos.y.clamp(bottom, px(0.));
                scroll.set_offset(pos);
                return true;
            }
        }
        if view == View::Ai && !prompt && !search && key.key == "enter" && !self.ui.chats.menu {
            if self.ui.chats.history {
                self.ui.chats.find = true;
            } else {
                self.ui.show_chat();
            }
            return true;
        }
        key.key == "escape" && (focused || self.ui.chats.menu) && self.dismiss_chat_popup()
    }

    fn dismiss_chat_popup(&mut self) -> bool {
        let book = &mut self.ui.chats;
        if !(book.history || book.menu || book.notice.is_some()) {
            return false;
        }
        if book.menu {
            book.menu = false;
        } else if book.activity.take().is_some() {
            book.find = true;
            return true;
        } else {
            book.reset_panels();
        }
        self.ui.focus_assistant();
        true
    }

    // GPUI dispatches the input's editing actions before ordinary key-down
    // listeners. Capture only the actions belonging to the visible list.
    fn list_keys(frame: Div, count: usize, cx: &mut Context<Self>) -> Div {
        frame
            .capture_action(
                cx.listener(move |s, _: &MoveDown, _, cx| s.move_choice(count, true, cx)),
            )
            .capture_action(
                cx.listener(move |s, _: &MoveUp, _, cx| s.move_choice(count, false, cx)),
            )
    }

    fn move_choice(&mut self, count: usize, down: bool, cx: &mut Context<Self>) {
        if count == 0 {
            return;
        }
        let book = &mut self.ui.chats;
        book.selection = (book.selection + if down { 1 } else { count - 1 }) % count;
        if book.history {
            book.history_scroll.scroll_to_item(book.selection);
        } else {
            book.suggestions_scroll.scroll_to_item(book.selection);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn input_keys(frame: Div, cx: &mut Context<Self>) -> Div {
        frame
            .capture_action(cx.listener(|s, _: &Search, _, cx| {
                s.ui.open_chat_history();
                cx.stop_propagation();
                cx.notify();
            }))
            .capture_action(cx.listener(|s, _: &Escape, window, cx| {
                if !s.suggestions(cx).is_empty() {
                    s.ui.chats.suggestions_hidden = true;
                } else if !s.dismiss_chat_popup() {
                    s.ui.focus_request = Some(FocusTarget::Editor);
                    s.focus_handle.focus(window, cx);
                    s.ui.last_editor = None;
                }
                cx.stop_propagation();
                cx.notify();
            }))
    }

    pub(super) fn prepare_chat_search(
        &mut self,
        view: View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ui.chats.history
            || self.ui.chats.activity.is_some()
            || self.ui.sheet.is_some()
            || !self.ui.assistant_visible(view)
        {
            return;
        }
        let book = &mut self.ui.chats;
        if book.query.is_none() {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder("Search conversations"));
            cx.subscribe(&input, |s, input, e: &InputEvent, cx| {
                if s.ui.chats.query.as_ref() != Some(&input) || s.ui.sheet.is_some() {
                    return;
                }
                match e {
                    InputEvent::Change => {
                        s.ui.chats.selection = 0;
                        s.ui.chats.history_scroll.scroll_to_item(0);
                    }
                    InputEvent::PressEnter { .. } => {
                        if let Some(&i) = s.history_matches(cx).get(s.ui.chats.selection) {
                            s.ui.switch_chat(i)
                        }
                    }
                    _ => {}
                }
                cx.notify();
            })
            .detach();
            book.query = Some(input);
            book.find = true;
        }
        if book.find
            && let Some(q) = &book.query
        {
            q.update(cx, |q, cx| q.focus(window, cx));
            book.find = false;
        }
    }
    fn history_matches(&self, cx: &App) -> Vec<usize> {
        let book = &self.ui.chats;
        let query = book
            .query
            .as_ref()
            .map(|q| q.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        book.recent()
            .into_iter()
            .filter(|&i| {
                let item = &book.items[i];
                query.is_empty()
                    || item.name().to_lowercase().contains(&query)
                    || self
                        .ui
                        .chat_draft(i)
                        .summary()
                        .to_lowercase()
                        .contains(&query)
                    || item.turns.iter().any(|(m, a)| {
                        m.summary().to_lowercase().contains(&query)
                            || a.copy_text().to_lowercase().contains(&query)
                    })
            })
            .collect()
    }
    pub(super) fn history_view(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let book = &self.ui.chats;
        if let Some(panel) = &book.activity {
            return col()
                .flex_1()
                .w_full()
                .max_w(u.p(760.))
                .p(u.p(14.))
                .gap(u.p(12.))
                .child(
                    row()
                        .gap(u.p(7.))
                        .child(tool(
                            u,
                            "chat-activity-back",
                            "left",
                            "Conversations  ·  Esc",
                            cx,
                            |s, cx| s.toggle_activity(cx),
                        ))
                        .child(u.title("Recent agent activity"))
                        .child(space())
                        .child(tool(
                            u,
                            "close-chat-activity",
                            "close",
                            "Return to chat",
                            cx,
                            |s, _| s.ui.show_chat(),
                        )),
                )
                .child(self.activity_panel(u, panel, cx));
        }
        let matches = self.history_matches(cx);
        let frame = Self::list_keys(col(), matches.len(), cx);
        let mut list = col()
            .id("history-scroll")
            .track_scroll(&book.history_scroll)
            .overflow_y_scroll()
            .flex_1()
            .gap(u.p(4.));
        if matches.is_empty() {
            list = list.child(u.sub("No conversations found").p(u.p(12.)))
        }
        for (position, i) in matches.into_iter().enumerate() {
            let chat = &book.items[i];
            let on = position == book.selection;
            let draft = self.ui.chat_draft(i);
            let desc = if draft.ready() {
                format!("Draft · {}", draft.summary())
            } else {
                chat.turns
                    .last()
                    .map(|(m, _)| m.summary())
                    .unwrap_or_else(|| "Empty chat".into())
            };
            list = list.child(
                u.choice(
                    format!("open-chat-{i}"),
                    on.then(|| u.selected_row()),
                    cx,
                    move |s, _| s.ui.switch_chat(i),
                )
                .h(u.p(56. * u.type_scale))
                .flex_none()
                .px(u.p(10.))
                .gap(u.p(10.))
                .aria_selected(on)
                .child(
                    u.icon("chat", 17.)
                        .when(i == book.current, |d| d.text_color(u.active())),
                )
                .child(
                    col()
                        .flex_1()
                        .overflow_hidden()
                        .gap(u.p(4.))
                        .child(
                            row()
                                .gap(u.p(8.))
                                .child(u.text(self.ui.chat_name(i)).font_weight(FontWeight::MEDIUM))
                                .when(chat.sample, |d| d.child(u.sub("Example").flex_none())),
                        )
                        .child(u.sub(desc.replace(['\n', '\r'], " "))),
                ),
            )
        }
        Self::input_keys(frame, cx)
            .flex_1()
            .w_full()
            .max_w(u.p(760.))
            .p(u.p(14.))
            .gap(u.p(12.))
            .child(
                row()
                    .gap(u.p(9.))
                    .child(u.title("Conversations"))
                    .child(space())
                    .when(self.activity_store().is_some(), |d| {
                        d.child(tool(
                            u,
                            "chat-local-activity",
                            "history",
                            "Recent agent activity",
                            cx,
                            |s, cx| s.toggle_activity(cx),
                        ))
                    })
                    .child(tool(
                        u,
                        "close-chat-history",
                        "close",
                        "Close history  ·  Esc",
                        cx,
                        |s, _| s.ui.show_chat(),
                    )),
            )
            .when_some(book.query.as_ref(), |d, q| {
                d.child(Input::new(q).cleanable(true))
            })
            .child(list)
    }
    fn side_toolbar(&self, u: &Ui, w: f32, cx: &mut Context<Self>) -> Div {
        let book = &self.ui.chats;
        let bar = row()
            .h(u.p(u.tab_h()))
            .flex_none()
            .px(u.p(9.))
            .gap(u.p(if w >= 365. { 7. } else { 2. }))
            .bg(u.bg_surface)
            .border_b_1()
            .border_color(u.hairline())
            .child(
                u.hit("assistant-sections", cx, |s, _| {
                    s.ui.chats.menu = !s.ui.chats.menu;
                })
                .min_w_0()
                .px(u.p(6.))
                .gap(u.p(7.))
                .h(u.p(29.))
                .aria_label("Assistant sections")
                .tooltip(u.hint("Chat, agents, tools, models and file preview"))
                .child(u.brand(22.))
                .when(w >= 300., |d| {
                    d.child(
                        u.text(if self.ui.assistant == 0 {
                            "Assistant"
                        } else {
                            MODES[self.ui.assistant].0
                        })
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                })
                .child(u.icon("down", 12.)),
            )
            .child(space());
        bar.child(
            tool(
                u,
                "history",
                "history",
                "Conversation history",
                cx,
                |s, _| s.toggle_history(),
            )
            .when(book.history, |d| d.bg(u.select())),
        )
        .child(tool(
            u,
            "new-thread",
            "compose",
            "New conversation  ·  Ctrl N",
            cx,
            |s, _| s.ui.create_chat(),
        ))
        .child(tool(
            u,
            "expand-chat",
            "expand",
            "Expand assistant",
            cx,
            |s, cx| s.run_command("env.ai", cx),
        ))
        .child(tool(
            u,
            "close-assistant",
            "close",
            "Close inspector  ·  Ctrl Shift B",
            cx,
            |s, cx| s.run_command("dock.toggle_right", cx),
        ))
    }
    fn section_menu(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let mut menu = col()
            .flex_none()
            .bg(u.bg_elevated)
            .p(u.p(6.))
            .border_b_1()
            .border_color(u.hairline());
        for (i, (name, icon)) in MODES.into_iter().enumerate() {
            let on = i == self.ui.assistant;
            menu = menu.child(
                u.choice(
                    format!("mode-{i}"),
                    on.then(|| u.select()),
                    cx,
                    move |s, _| s.ui.assistant_mode(i),
                )
                .aria_selected(on)
                .aria_label(name)
                .px(u.p(10.))
                .gap(u.p(9.))
                .h(u.p(32.))
                .child(u.icon(icon, 16.))
                .child(u.text(name)),
            )
        }
        menu.child(
            u.hit("switch-preview", cx, |s, _| {
                s.ui.show_assistant = false;
                s.ui.chats.reset_panels();
                s.ui.focus_request = Some(FocusTarget::Editor);
            })
            .h(u.p(32.))
            .px(u.p(10.))
            .gap(u.p(9.))
            .child(u.icon("preview", 16.))
            .child(u.text("File preview")),
        )
    }
    fn suggestion_row(
        &self,
        u: &Ui,
        item: Suggestion,
        position: Option<usize>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let on = position == Some(self.ui.chats.selection);
        let id = match item {
            Suggestion::Action((cmd, _, _)) => cmd.into(),
            Suggestion::Tab(i) => format!("mention-file-{i}"),
            Suggestion::OpenTabs => "attach-other".into(),
        };
        let row = u
            .choice(id, on.then(|| u.select()), cx, move |s, cx| {
                s.accept_suggestion(item, cx)
            })
            .flex_none()
            .aria_selected(on)
            .gap(u.p(8.))
            .px(u.p(8.))
            .h(u.p(32.));
        match item {
            Suggestion::Action((cmd, label, icon)) => row
                .tooltip(u.hint(label))
                .child(u.icon(icon, 16.))
                .child(u.text(label))
                .child(space())
                .child(u.sub(cmd).flex_none()),
            Suggestion::Tab(i) => {
                let tab = &self.workspace.tabs[i];
                row.tooltip(u.hint(tab.description()))
                    .child(u.document(&tab.path, 16.))
                    .child(u.text(tab.name()))
            }
            Suggestion::OpenTabs => row
                .child(u.icon("attach", 16.))
                .child(u.text("Choose an open tab…")),
        }
    }

    fn empty_chat(&self, u: &Ui, full: bool, cx: &mut Context<Self>) -> Div {
        let chat = self.ui.chats.active();
        let title = if chat.agent {
            format!("{} chat", role_name(chat.role))
        } else {
            "New conversation".into()
        };
        let info = if let Some(model) = self.ui.models.model() {
            format!("{}  ·  {model}", role_name(chat.role))
        } else {
            self.ui.models.summary().to_string()
        };
        if full {
            let mut body = col()
                .flex_1()
                .min_h(u.p(306. * u.type_scale))
                .justify_center()
                .items_center()
                .gap(u.p(9.))
                .child(u.brand(55.))
                .child(
                    u.label(title, 22., u.text_primary)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(u.sub(info).max_w_full());
            if self.ui.prompt.text.is_empty() {
                let mut actions = col()
                    .flex_none()
                    .mt(u.p(14.))
                    .w_full()
                    .max_w(u.p(380. * u.type_scale))
                    .gap(u.p(7.));
                for action in COMMANDS {
                    actions = actions.child(
                        self.suggestion_row(u, Suggestion::Action(action), None, cx)
                            .h(u.p(42. * u.type_scale))
                            .px(u.p(14.))
                            .gap(u.p(12.))
                            .rounded(u.p(11.))
                            .border_1()
                            .border_color(u.hairline())
                            .bg(u.bg_surface),
                    );
                }
                body = body.child(actions);
            }
            return body;
        }
        col()
            .flex_1()
            .min_h(u.p(264.))
            .justify_center()
            .items_center()
            .gap(u.p(12.))
            .child(u.brand(43.))
            .child(
                u.label(title, 17., u.text_primary)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(u.sub(info).max_w_full())
            .when(self.ui.prompt.text.is_empty(), |d| {
                let mut actions = col().flex_none().mt(u.p(8.)).w_full().max_w(u.p(340.));
                for action in COMMANDS {
                    actions =
                        actions.child(self.suggestion_row(u, Suggestion::Action(action), None, cx));
                }
                d.child(actions)
            })
    }
    fn toggle_edit(&mut self) {
        self.ui.show_chat();
        if self.ui.prompt.suggest_edit {
            self.ui.prompt.suggest_edit = false;
        } else if self.ui.chats.active().sample {
            self.ui.chats.notice =
                Some("Start a new chat with Ctrl N to suggest edits outside this example.".into());
        } else if self.ui.models.model().is_none() {
            self.ui.assistant_mode(3);
        } else if self.ui.prompt.files.len() != 1 {
            self.ui.chats.notice =
                Some("Attach one open text tab with Alt F to suggest an edit.".into());
        } else {
            self.ui.prompt.suggest_edit = true;
        }
    }

    fn retry_prompt(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.ui.models.running() {
            return;
        }
        let Some((message, answer)) = self.ui.chats.active().turns.get(index) else {
            return;
        };
        if !answer.interrupted() {
            return;
        }
        let mut message = message.clone();
        message.suggest_edit = answer.exchange.as_ref().is_some_and(|e| e.edit);
        let role = self.ui.chats.active().role;
        let agent = self.ui.chats.active().agent;
        if self.ui.prompt.ready() || !self.ui.prompt.text.is_empty() {
            self.ui.create_chat();
            self.ui.chats.active_mut().role = role;
            self.ui.chats.active_mut().agent = agent;
        }
        self.ui.prompt = message;
        self.ui.composer = None;
        self.ui.show_chat();
        self.review_prompt(cx);
    }

    pub(super) fn chat_input(&self, u: &Ui, w: f32, cx: &mut Context<Self>) -> Div {
        let msg = &self.ui.prompt;
        let mut frame = Self::input_keys(u.composer_frame(self.ui.composer_focused), cx)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.ui.focus_assistant();
                    cx.notify();
                }),
            );
        {
            let suggestions = self.suggestions(cx);
            if let Some(&selected) = suggestions.get(self.ui.chats.selection) {
                frame = Self::list_keys(frame, suggestions.len(), cx)
                    .capture_action(cx.listener(move |s, _: &IndentInline, _, cx| {
                        s.accept_suggestion(selected, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .capture_action(cx.listener(move |s, enter: &Enter, _, cx| {
                        if !enter.shift && !enter.secondary {
                            s.accept_suggestion(selected, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }));
                let mut menu = col()
                    .id("assistant-suggestions")
                    .flex_none()
                    .max_h(u.p(if u.height < 740. { 100. } else { 160. }))
                    .overflow_y_scroll()
                    .track_scroll(&self.ui.chats.suggestions_scroll);
                for (i, item) in suggestions.into_iter().enumerate() {
                    menu = menu.child(self.suggestion_row(u, item, Some(i), cx));
                }
                frame = frame.child(menu).child(u.line());
            }
        }
        if !msg.files.is_empty() {
            let mut files = row()
                .id("assistant-attachments")
                .flex_wrap()
                .gap(u.p(5.))
                .max_h(u.p(72.))
                .overflow_y_scroll();
            for (i, path) in msg.files.iter().enumerate() {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                files = files.child(
                    u.hit(format!("remove-{i}"), cx, move |s, _| {
                        s.ui.prompt.files.remove(i);
                        s.ui.prompt.suggest_edit = false;
                        s.ui.show_chat();
                    })
                    .aria_label(format!("Remove {name}"))
                    .tooltip(u.hint(path.display().to_string()))
                    .gap(u.p(6.))
                    .px(u.p(9.))
                    .h(u.p(27.))
                    .bg(u.hover())
                    .child(u.document(path, 16.))
                    .child(u.sub(name).max_w(u.p(146.)))
                    .child(u.icon("close", 12.)),
                )
            }
            frame = frame.child(files);
        }
        let models = &self.ui.models;
        let chat = self.ui.chats.active();
        let short = w < 362. * u.type_scale;
        let route = if chat.sample {
            "Example"
        } else {
            models.label()
        };
        let sending = models.running();
        let remote = models.source != Source::Offline && !chat.sample;
        let edit = msg.suggest_edit;
        let can_edit = remote && models.model().is_some() && msg.files.len() == 1;
        frame
            .when_some(self.ui.composer.as_ref(), |d, input| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(u.p(3.))
                        .text_size(u.p(14.5 * u.type_scale))
                        .child(
                            Textarea::new(input)
                                .appearance(false)
                                .bordered(false)
                                .aria_label("Assistant message"),
                        ),
                )
            })
            .when(remote, |frame| {
                frame.child(
                    row()
                        .min_w_0()
                        .gap(u.p(6.))
                        .child(
                            u.hit("chat-role", cx, |s, _| s.ui.assistant_mode(1))
                                .px(u.p(5.))
                                .h(u.p(23.))
                                .gap(u.p(5.))
                                .tooltip(u.hint("Choose a role for a new chat"))
                                .child(u.brand(16.))
                                .child(u.sub(role_name(chat.role))),
                        )
                        .child(space())
                        .when(can_edit || edit, |r| {
                            r.child(
                                u.choice("suggest-edit", edit.then(|| u.select()), cx, |s, _| {
                                    s.toggle_edit()
                                })
                                .h(u.p(25.))
                                .gap(u.p(5.))
                                .px(u.p(7.))
                                .aria_label("Suggest edit")
                                .aria_selected(edit)
                                .tooltip(u.hint("Suggest a reviewed edit  ·  Alt E"))
                                .child(u.mark(
                                    if edit { "check" } else { "pencil" },
                                    13.,
                                    u.active(),
                                ))
                                .child(u.label(
                                    if short { "Edit" } else { "Suggest edit" },
                                    12.5,
                                    if edit { u.active() } else { u.text_secondary },
                                )),
                            )
                        })
                        .when(!(can_edit || edit || short), |r| {
                            r.child(u.sub("Review before sending"))
                        }),
                )
            })
            .child(
                row()
                    .gap(u.p(if short { 3. } else { 6. }))
                    .child(tool(
                        u,
                        "attach",
                        "plus-circle",
                        "Attach open tab  ·  Alt F",
                        cx,
                        Self::pick_attachments,
                    ))
                    .child(u.separator())
                    .child(
                        u.hit("route", cx, |s, _| s.ui.assistant_mode(3))
                            .gap(u.p(5.))
                            .px(u.p(5.))
                            .h(u.p(29.))
                            .min_w_0()
                            .aria_label("Choose a model")
                            .tooltip(u.hint(if chat.sample {
                                "Sierra examples stay offline. Start a new chat to use your model."
                                    .to_string()
                            } else {
                                format!("Models  ·  {route}  ·  {}", models.destination())
                            }))
                            .child(u.sub(route.to_owned()).font_weight(FontWeight::MEDIUM))
                            .child(u.icon("down", 12.)),
                    )
                    .child(space())
                    .when(self.workspace.current().is_some(), |d| {
                        d.child(tool(
                            u,
                            "current-file",
                            "add-file",
                            "Attach current tab",
                            cx,
                            |s, _| s.attach_tab(s.workspace.current_index()),
                        ))
                    })
                    .when(sending, |d| {
                        d.child(
                            tool(
                                u,
                                "stop-chat",
                                "stop",
                                "Stop request  ·  Alt S",
                                cx,
                                |s, _| s.ui.stop_chat(),
                            )
                            .bg(u.status_error.opacity(0.10)),
                        )
                    })
                    .when(!sending, |d| {
                        d.child(u.send_control("send-prompt", msg.ready(), cx, Self::submit_prompt))
                    }),
            )
    }
}

impl ForgeShell {
    fn user_bubble(
        &self,
        u: &Ui,
        msg: &Message,
        index: usize,
        w: f32,
        full: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut bubble = col()
            .flex_none()
            .gap(u.p(6.))
            .max_w(u.p((w * 0.91).min(if full { 614. } else { w }).min(w - 32.)))
            .py(u.p(13.))
            .px(u.p(16.))
            .bg(if u.light() { u.bg_rail } else { u.bg_elevated })
            .rounded(u.p(15.));
        for (j, path) in msg.files.iter().enumerate() {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let p = path.clone();
            bubble = bubble.child(
                u.hit(format!("chat-file-{index}-{j}"), cx, move |s, _| {
                    s.ui.prompt.attach(p.clone());
                    s.ui.show_chat();
                })
                .gap(u.p(7.))
                .h(u.p(25.))
                .tooltip(u.hint(format!("Attach again  ·  {}", path.display())))
                .child(u.document(path, 18.))
                .child(u.label(name, 13., u.active())),
            )
        }
        let edit = tool(
            u,
            format!("reuse-{index}"),
            "pencil",
            "Reuse message",
            cx,
            move |s, _| {
                let old = s.ui.chats.active().turns[index].0.clone();
                if !s.ui.prompt.text.is_empty() {
                    s.ui.prompt.text.push('\n')
                }
                s.ui.prompt.text.push_str(&old.text);
                for f in old.files {
                    s.ui.prompt.attach(f);
                }
                s.ui.composer = None;
                s.ui.show_chat();
            },
        )
        .invisible()
        .group_hover("question", |s| s.visible());
        row()
            .flex_none()
            .w_full()
            .justify_end()
            .group("question")
            .gap(u.p(3.))
            .child(edit)
            .child(bubble.when(!msg.text.trim().is_empty(), |d| {
                d.child(paragraph(u, msg.text.trim().to_string(), false))
            }))
    }
    fn answer_view(
        &self,
        u: &Ui,
        a: &Answer,
        i: usize,
        full: bool,
        w: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let gap = if a.proposal.is_some() {
            13.
        } else if full {
            19.
        } else {
            15.
        };
        let mut answer = col().flex_none().gap(u.p(gap));
        let example = full && i == 0 && self.ui.chats.active().sample;
        if !a.activity.is_empty() {
            answer = answer
                .child(
                    u.hit(format!("activity-{i}"), cx, move |s, _| {
                        let entry = &mut s.ui.chats.active_mut().turns[i].1;
                        entry.expanded = !entry.expanded
                    })
                    .gap(u.p(7.))
                    .h(u.p(23.))
                    .child(
                        u.icon(if a.expanded { "down" } else { "right" }, 13.)
                            .text_color(u.text_muted),
                    )
                    .child(
                        u.label(a.activity.clone(), 13., u.text_muted)
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .when(example, |d| d.child(u.sub("·  Example").flex_none())),
                )
                .when(a.expanded, |d| {
                    d.child(
                        div()
                            .pl(u.p(13.))
                            .border_l_2()
                            .border_color(u.border_subtle)
                            .text_size(u.p(13.))
                            .line_height(u.p(19.))
                            .text_color(u.text_secondary)
                            .child(a.detail.clone()),
                    )
                })
        } else if example {
            answer = answer.child(u.sub("Sierra example"));
        }
        if let Some(plan) = &a.plan {
            answer = answer.child(
                col()
                    .gap(u.p(7.))
                    .p(u.p(12.))
                    .rounded(u.p(11.))
                    .bg(u.bg_surface)
                    .child(
                        row()
                            .gap(u.p(8.))
                            .child(u.mark("plan", 16., u.active()))
                            .child(
                                u.label("Plan", 13., u.ink())
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(options::detail(u, plan.clone())),
            );
        }
        if !a.text.is_empty() {
            answer = if a.exchange.is_some() {
                answer.child(a.response(u, i, full, cx))
            } else {
                answer.child(paragraph(u, a.text.clone(), full))
            };
        }
        if let Some(error) = &a.failure {
            answer = answer.child(
                col()
                    .gap(u.p(6.))
                    .p(u.p(11.))
                    .rounded(u.p(10.))
                    .bg(u.status_warning.opacity(0.08))
                    .child(options::detail(u, error.clone()).text_color(u.text_primary))
                    .when(self.ui.chats.active().agent && !a.lines.is_empty(), |d| {
                        d.child(options::detail(u, "Retry starts a new request. Check for completed changes before repeating an action."))
                    })
                    .when(!self.ui.models.running(), |d| {
                        d.child(
                            u.hit(format!("retry-{i}"), cx, move |s, cx| s.retry_prompt(i, cx))
                                .gap(u.p(7.))
                                .px(u.p(7.))
                                .h(u.p(28.))
                                .child(u.mark("refresh", 15., u.active()))
                                .child(u.label("Review and retry", 13., u.active())),
                        )
                    }),
            );
        }
        if let Some(p) = &a.proposal {
            answer = answer.child(p.card(u, i, w, self, cx));
            if p.example() {
                answer = answer.child(paragraph(u, review::SUMMARY.into(), full));
            }
        }
        if !a.lines.is_empty() {
            let mut table = col().flex_none().gap(u.p(if full { 9. } else { 14. }));
            let total = a.lines.len();
            let mut skip = 0;
            if a.exchange.is_some() && total > 4 {
                let expanded = a.steps_expanded;
                let label = if expanded {
                    "Show recent steps".to_string()
                } else {
                    skip = total - 3;
                    format!("Show all {total} steps")
                };
                table = table.child(
                    u.hit(format!("agent-steps-{i}"), cx, move |s, _| {
                        s.ui.chats.active_mut().turns[i].1.steps_expanded = !expanded;
                    })
                    .gap(u.p(6.))
                    .h(u.p(25.))
                    .aria_expanded(expanded)
                    .aria_label(label.clone())
                    .child(u.mark(if expanded { "down" } else { "right" }, 13., u.active()))
                    .child(
                        u.label(label, 13., u.active())
                            .font_weight(FontWeight::MEDIUM),
                    ),
                );
            }
            for (j, (label, value)) in a.lines.iter().enumerate().skip(skip) {
                table = table.child(
                    row()
                        .gap(u.p(9.))
                        .flex_none()
                        .when(a.source.is_some(), |d| {
                            d.child(
                                u.icon(if j == 0 { "arrow" } else { "send-up" }, 15.)
                                    .text_color(u.text_muted),
                            )
                        })
                        .child(
                            u.label(label.clone(), 13.5, u.text_secondary)
                                .flex_1()
                                .text_ellipsis_middle(),
                        )
                        .child(
                            u.label(value.clone(), 13.5, u.text_primary)
                                .font_weight(FontWeight::MEDIUM),
                        ),
                )
            }
            answer = answer.child(table);
        }
        if let Some(card) = self.agent_card(u, i, cx) {
            answer = answer.child(card);
        }
        if let Some((file, start, end)) = &a.source {
            let path = file.clone();
            let line = *start;
            answer = answer.child(u.line()).child(
                u.hit(format!("source-{i}"), cx, move |s, cx| {
                    if s.ui
                        .select_source(&mut s.workspace, &path, (line.saturating_sub(1), 0))
                    {
                        s.run_command("env.editor", cx)
                    }
                })
                .gap(u.p(8.))
                .h(u.p(25.))
                .child(u.document(file, 17.))
                .child(
                    u.label(
                        file.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        14.,
                        u.active(),
                    )
                    .font_weight(FontWeight::MEDIUM),
                )
                .child(u.sub(format!("Lines {start}–{end}"))),
            )
        }
        if a.exchange.is_some() && a.text.is_empty() {
            return answer;
        }
        let mut bar = row().gap(u.p(3.)).child(tool(
            u,
            format!("copy-answer-{i}"),
            "copy",
            "Copy response",
            cx,
            move |s, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    s.ui.chats.active().turns[i].1.copy_text(),
                ));
                s.ui.chats.notice = Some("Copied response".into());
            },
        ));
        for (icon, up, label) in [
            ("thumb", true, "Helpful for this session"),
            ("thumb-down", false, "Unhelpful for this session"),
        ] {
            let on = a.vote == Some(up);
            bar = bar.child(
                tool(u, format!("{icon}-{i}"), icon, label, cx, move |s, _| {
                    s.ui.chats.active_mut().turns[i].1.vote = (!on).then_some(up)
                })
                .aria_selected(on)
                .when(on, |d| d.bg(u.select())),
            )
        }
        bar = bar.child(tool(
            u,
            format!("reuse-answer-{i}"),
            "reply",
            "Quote response in draft",
            cx,
            move |s, _| {
                let text = s.ui.chats.active().turns[i].1.copy_text();
                if !s.ui.prompt.text.is_empty() && !s.ui.prompt.text.ends_with('\n') {
                    s.ui.prompt.text.push('\n');
                }
                for l in text.lines() {
                    s.ui.prompt.text.push_str(&format!("> {l}\n"));
                }
                s.ui.composer = None;
                s.ui.show_chat();
            },
        ));
        if let Some(p) = &a.proposal {
            let status = p.status_line(u, self, cx);
            if w > 625. * u.type_scale {
                bar = bar.child(u.separator().mx(u.p(10.))).child(status);
            } else {
                answer = answer.child(status);
            }
            let actions = p.actions(u, i, self, cx);
            if w < 370. * u.type_scale {
                return answer.child(bar).child(actions);
            }
            bar = bar.child(space()).child(actions);
        }
        answer.child(bar)
    }
    pub(super) fn stream(
        &self,
        u: &Ui,
        chat: &Chat,
        full: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let pad = if full {
            26.
        } else if width < 340. {
            15.
        } else {
            22.
        };
        let w = (width - 2. * pad).min(756.);
        let mut body = col()
            .w(u.p(w))
            .flex_none()
            .gap(u.p(if full { 31. } else { 24. }))
            .pt(u.p(if full && u.height >= 790. {
                40.
            } else if full {
                22.
            } else {
                9.
            }))
            .pb(u.p(16.));
        for (i, (msg, answer)) in chat.turns.iter().enumerate() {
            let gap = if full {
                31.
            } else if i == 0 {
                24.
            } else {
                15.
            };
            body = body.child(
                col()
                    .flex_none()
                    .gap(u.p(gap))
                    .child(self.user_bubble(u, msg, i, w, full, cx))
                    .child(self.answer_view(u, answer, i, full, w, cx)),
            );
        }
        let feed = col()
            .id("assistant-feed")
            .absolute()
            .inset_0()
            .size_full()
            .items_center()
            .overflow_y_scroll()
            .track_scroll(&chat.scroll)
            .when(chat.turns.is_empty(), |d| {
                d.child(self.empty_chat(u, full, cx).w(u.p(w)))
            })
            .when(!chat.turns.is_empty(), |d| d.child(body));
        let input_w = (width - if full { 40. } else { 30. }).min(768.);
        let notice = self.ui.chats.notice.clone();
        col()
            .flex_1()
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .overflow_hidden()
                    .child(feed)
                    .child(gpui_component::scroll::Scrollbar::vertical(&chat.scroll)),
            )
            .when_some(notice, |d, n| {
                d.child(
                    row()
                        .justify_center()
                        .gap(u.p(6.))
                        .px(u.p(10.))
                        .child(
                            div()
                                .min_w_0()
                                .text_size(u.p(12.5 * u.type_scale))
                                .text_color(u.text_secondary)
                                .child(n),
                        )
                        .child(tool(u, "close-notice", "close", "Dismiss", cx, |s, _| {
                            s.ui.chats.notice = None
                        })),
                )
            })
            .child(
                row()
                    .flex_none()
                    .pt(u.p(if full { 9. } else { 7. }))
                    .pb(u.p(if full { 16. } else { 12. }))
                    .justify_center()
                    .child(self.chat_input(u, input_w, cx).w(u.p(input_w))),
            )
    }
    pub(in crate::shell) fn assistant(
        &self,
        u: &Ui,
        full: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        if full {
            return self.assistant_page(u, width, cx);
        }
        let book = &self.ui.chats;
        let chat = book.active();
        let mut panel = col()
            .h_full()
            .flex_1()
            .bg(u.bg_surface)
            .child(self.side_toolbar(u, width, cx));
        if book.menu {
            panel = panel.child(self.section_menu(u, cx));
        }
        if book.history {
            return panel.child(
                row()
                    .justify_center()
                    .flex_1()
                    .min_h_0()
                    .child(self.history_view(u, cx).h_full()),
            );
        }
        if self.ui.assistant != 0 {
            return panel.child(self.assistant_options(u, width, full, cx));
        }
        if !chat.turns.is_empty() {
            panel = panel.child(
                row()
                    .px(u.p(22.))
                    .pt(u.p(7.))
                    .h(u.p(55.))
                    .flex_none()
                    .gap(u.p(6.))
                    .child(
                        u.title(chat.name())
                            .id("side-title")
                            .tooltip(u.hint(chat.name())),
                    )
                    .child(space())
                    .when(chat.sample, |d| d.child(u.sub("Example").flex_none()))
                    .child(tool(
                        u,
                        "chat-copy",
                        "copy",
                        "Copy conversation",
                        cx,
                        Self::copy_conversation,
                    )),
            );
        }
        panel.child(self.stream(u, chat, full, width, cx))
    }
}
