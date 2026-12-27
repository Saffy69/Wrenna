//! Assistant sections share the current conversation. Models and agent roles
//! are preferences and examples only. No provider, job or process is started.
use super::*;

pub(in crate::shell) const AGENTS: [(&str, &str, &str); 3] = [
    ("Developer Agent", "Outline the active file", "/outline"),
    ("Reviewer Agent", "Summarize Git changes", "/changes"),
    ("Researcher Agent", "List open files", "/files"),
];

#[derive(Clone, Copy)]
enum Item {
    Agent(usize),
    Sessions,
    Tool(usize),
    Route(usize),
    Cockpit,
}

// Keep the same ordering for pointer actions, focus and keyboard navigation.
// Local permissions come first. The other two switches are previews only.
const AGENT_ITEMS: &[Item] = &[
    Item::Agent(0),
    Item::Agent(1),
    Item::Agent(2),
    Item::Sessions,
];
const TOOL_ITEMS: &[Item] = &[Item::Tool(0), Item::Tool(2), Item::Tool(1), Item::Tool(3)];
const MODEL_ITEMS: &[Item] = &[
    Item::Route(0),
    Item::Route(1),
    Item::Route(2),
    Item::Cockpit,
];

impl Session {
    fn option_items(&self) -> &'static [Item] {
        match self.assistant {
            1 => AGENT_ITEMS,
            2 => TOOL_ITEMS,
            3 => MODEL_ITEMS,
            _ => &[],
        }
    }

    pub(super) fn review_tools(&mut self) {
        self.assistant_mode(2);
        self.chats.review_permissions = true;
        self.chats.option = Some(usize::from(self.permissions[0]));
    }

    fn choose_option(&mut self, index: usize) {
        self.chats.option = Some(index);
        // The heading is the first child of the scroll view.
        self.chats.options_scroll.scroll_to_item(index + 1);
    }

    fn move_option(&mut self, backward: bool) {
        let count = self.option_items().len();
        let next = match (self.chats.option, backward) {
            (Some(i), true) => (i + count - 1) % count,
            (Some(i), false) => (i + 1) % count,
            (None, true) => count - 1,
            (None, false) => 0,
        };
        self.choose_option(next);
    }

    pub(in crate::shell) fn agent_draft(&mut self, i: usize) {
        self.assistant_draft(AGENTS[i].2);
    }

    pub(in crate::shell) fn assistant_draft(&mut self, body: &str) {
        // Never replace an in-progress message or send a command on selection.
        self.create_chat();
        self.prompt = Message::plain(body);
        self.composer = None;
    }
}

impl ForgeShell {
    fn activate_option(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(&item) = self.ui.option_items().get(index) else {
            return;
        };
        self.ui.focus_assistant();
        self.ui.chats.option = Some(index);
        match item {
            Item::Agent(i) => self.open(Some(Sheet::Agent(i))),
            Item::Sessions => self.open(Some(Sheet::Sessions)),
            Item::Tool(i) => self.ui.permissions[i] = !self.ui.permissions[i],
            Item::Route(i) => self.ui.route = i,
            Item::Cockpit => self.run_command("env.model_cockpit", cx),
        }
    }

    pub(super) fn option_key(&mut self, key: &gpui::Keystroke, cx: &mut Context<Self>) -> bool {
        if self.ui.chats.menu || self.ui.option_items().is_empty() {
            return false;
        }
        match key.key.as_str() {
            "tab" => self.ui.move_option(key.modifiers.shift),
            "up" => self.ui.move_option(true),
            "down" => self.ui.move_option(false),
            "home" | "pageup" => {
                self.ui.choose_option(0);
                self.ui.chats.options_scroll.scroll_to_item(0);
            }
            "end" | "pagedown" => self.ui.choose_option(self.ui.option_items().len() - 1),
            "escape" => self.ui.show_chat(),
            "enter" | "space" => {
                if let Some(i) = self.ui.chats.option {
                    self.activate_option(i, cx);
                } else {
                    self.ui.choose_option(0);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn assistant_options(
        &self,
        u: &Ui,
        width: f32,
        full: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = !full || width < 500. * u.type_scale;
        let tiny = width < 355. * u.type_scale;
        let page = self.ui.assistant;
        let book = &self.ui.chats;
        let scroll = &book.options_scroll;
        let (title, subtitle) = match page {
            1 => (
                "Agent previews",
                "Explore a role and draft a local command. No agents are running.",
            ),
            2 => (
                "Tool permissions",
                "Local permissions apply to all projects until you quit Forge.",
            ),
            _ => (
                "Model routing",
                "No provider connected. Your selection updates the composer preview only.",
            ),
        };
        let back = u
            .hit("back-to-chat", cx, |s, _| s.ui.show_chat())
            .flex_none()
            .gap(u.p(4.))
            .pl(u.p(4.))
            .pr(u.p(7.))
            .h(u.p(29.))
            .aria_label("Back to Chat")
            .tooltip(u.hint("Back to Chat  ·  Esc"))
            .child(u.mark("left", 14., u.active()))
            .child(
                u.label(if tiny { "Chat" } else { "Back to Chat" }, 13., u.active())
                    .font_weight(FontWeight::MEDIUM),
            );
        let heading = row()
            .flex_none()
            .gap(u.p(4.))
            .child(
                u.label(title, if compact { 16. } else { 21. }, u.text_primary)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(space())
            .child(back);
        let mut header = col()
            .flex_none()
            .gap(u.p(7.))
            .mb(u.p(if compact { 15. } else { 23. }))
            .child(heading)
            .child(detail(u, subtitle));
        if book.review_permissions {
            let ready = self.ui.permissions[0] && self.ui.permissions[2];
            let hint = match (self.ui.permissions[0], self.ui.permissions[2]) {
                (false, false) => "Enable Read files and Edit files to change the editor.",
                (false, true) => "Enable Read files to check the original file.",
                (true, false) => "Enable Edit files to change the editor without saving.",
                (true, true) => "Permissions enabled. Return to Chat to apply or undo the edit.",
            };
            header = header.child(
                row()
                    .mt(u.p(5.))
                    .gap(u.p(9.))
                    .p(u.p(11.))
                    .rounded(u.p(10.))
                    .bg(u.active().opacity(0.09))
                    .child(u.mark(if ready { "check" } else { "lock" }, 17., u.active()))
                    .child(detail(u, hint).flex_1().text_color(u.text_primary)),
            );
        }

        let mut body = col()
            .id("assistant-options")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .px(u.p(if tiny {
                11.
            } else if compact {
                17.
            } else {
                30.
            }))
            .pt(u.p(if compact { 17. } else { 39. }))
            .pb(u.p(20.))
            .child(header);
        for (index, &item) in self.ui.option_items().iter().enumerate() {
            let selected = book.option == Some(index);
            let hit = u
                .hit(
                    format!("assistant-option-{page}-{index}"),
                    cx,
                    move |s, cx| s.activate_option(index, cx),
                )
                .flex_none()
                .gap(u.p(if tiny { 8. } else { 12. }))
                .px(u.p(if compact { 7. } else { 12. }))
                .py(u.p(if compact { 9. } else { 14. }))
                .border_1()
                .border_color(if selected {
                    u.border_focus
                } else {
                    gpui::transparent_black()
                });
            let (icon, name, description) = match item {
                Item::Agent(i) => (["agent0", "agent1", "agent2"][i], AGENTS[i].0, AGENTS[i].1),
                Item::Tool(i) => [
                    (
                        "doc",
                        "Read files",
                        "Use /outline, open source links and check files before edits.",
                    ),
                    (
                        "search",
                        "Search workspace",
                        "Preview access to project search.",
                    ),
                    (
                        "editor",
                        "Edit files",
                        "Apply or undo reviewed changes without saving.",
                    ),
                    (
                        "log",
                        "Run terminal",
                        "Preview requests for shell commands.",
                    ),
                ][i],
                Item::Route(i) => (
                    ["swap", "box", "globe"][i],
                    ROUTES[i],
                    [
                        "Choose a model based on the task.",
                        "Prefer a model on this computer.",
                        "Prefer a model from a remote provider.",
                    ][i],
                ),
                Item::Sessions | Item::Cockpit => {
                    let (label, arrow) = match item {
                        Item::Sessions => ("View all previews", "right"),
                        _ => ("Open Model Cockpit", "diagonal"),
                    };
                    body = body.child(
                        hit.mt(u.p(7.))
                            .aria_label(label)
                            .justify_center()
                            .child(
                                u.label(label, 13.5, u.active())
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(u.mark(arrow, 15., u.active())),
                    );
                    continue;
                }
            };
            let paused = matches!(item, Item::Agent(i) if self.ui.paused[i]);
            let tone = if paused { u.text_muted } else { u.active() };
            let mut entry = hit
                .aria_label(name)
                .when(!tiny, |d| {
                    d.child(
                        row()
                            .justify_center()
                            .flex_none()
                            .size(u.p(if compact { 30. } else { 36. }))
                            .rounded(u.p(9.))
                            .bg(tone.opacity(0.10))
                            .child(
                                u.icon(icon, if compact { 17. } else { 20. })
                                    .text_color(tone),
                            ),
                    )
                })
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(3.))
                        .child(
                            u.label(name, if compact { 13.5 } else { 14.5 }, u.text_primary)
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(detail(
                            u,
                            if paused {
                                "Preview paused"
                            } else {
                                description
                            },
                        )),
                );
            entry = match item {
                Item::Agent(i) => entry
                    .when(!compact, |d| d.child(u.sub(AGENTS[i].2)))
                    .child(u.icon("right", 14.)),
                Item::Tool(i) => {
                    let on = self.ui.permissions[i];
                    entry
                        .aria_selected(on)
                        .aria_value(if on { "Enabled" } else { "Disabled" })
                        .child(u.switch_track(name, on))
                }
                Item::Route(i) => {
                    let on = self.ui.route == i;
                    entry.aria_selected(on).child(
                        row()
                            .flex_none()
                            .justify_center()
                            .size(u.p(18.))
                            .rounded_full()
                            .border_1()
                            .border_color(if on { u.accent_primary } else { u.text_muted })
                            .when(on, |d| {
                                d.bg(u.accent_primary).child(u.dot(7., gpui::white()))
                            }),
                    )
                }
                _ => unreachable!(),
            };

            let tools = page == 2;
            let first = index == 0 || (tools && index == 2);
            let last = if tools {
                index == 1 || index == 3
            } else {
                index == 2
            };
            let group_row = col()
                .flex_none()
                .px(u.p(4.))
                .bg(if full { u.bg_surface } else { u.bg_canvas })
                .border_x_1()
                .border_color(u.hairline())
                .when(first, |d| d.rounded_t(u.p(13.)).border_t_1().pt(u.p(4.)))
                .when(!first, |d| {
                    d.child(div().mx(u.p(9.)).h(px(1.)).bg(u.hairline()))
                })
                .when(last, |d| d.rounded_b(u.p(13.)).border_b_1().pb(u.p(4.)))
                .child(entry);
            body = body.child(col().flex_none()
                .when(tools && index == 2, |d| d
                    .mt(u.p(if compact { 19. } else { 26. }))
                    .child(u.title("Preview only").mb(u.p(5.)))
                    .child(detail(u, "No provider connected. These switches cannot search files or run commands.").mb(u.p(12.))))
                .child(group_row));
        }
        row()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .justify_center()
            .items_stretch()
            .track_focus(&self.options_focus)
            .child(
                div()
                    .flex_1()
                    .max_w(u.p(708.))
                    .relative()
                    .overflow_hidden()
                    .child(body)
                    .child(gpui_component::scroll::Scrollbar::vertical(scroll)),
            )
    }
}

fn detail(u: &Ui, text: &'static str) -> Div {
    div()
        .min_w_0()
        .text_color(u.text_secondary)
        .text_size(u.p(13. * u.type_scale))
        .line_height(u.p(19. * u.type_scale))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_focus_points_to_the_first_missing_permission_without_granting_it() {
        let mut ui = Session::default();
        ui.create_chat();
        ui.prompt = Message::plain("Keep my draft");
        for (read, edit, expected) in [(false, false, 0), (false, true, 0), (true, false, 2)] {
            let permissions = [read, false, edit, false];
            ui.permissions = permissions;
            ui.review_tools();
            assert!(ui.chats.review_permissions);
            assert!(
                matches!(ui.option_items()[ui.chats.option.unwrap()], Item::Tool(i) if i == expected)
            );
            assert_eq!(ui.permissions, permissions);
            assert!(ui.focus_request == Some(FocusTarget::AssistantOptions));
            ui.show_chat();
            assert!(!ui.chats.review_permissions);
            assert!(ui.focus_request == Some(FocusTarget::Composer));
            assert_eq!(ui.prompt.text, "Keep my draft");
        }
    }

    #[test]
    fn selecting_an_agent_command_keeps_the_old_draft_and_never_sends() {
        let mut ui = Session::default();
        ui.create_chat();
        ui.prompt = Message::plain("Original");
        ui.prompt.attach("first.rs".into());
        let original = ui.prompt.clone();
        for (i, (_, _, command)) in AGENTS.iter().enumerate() {
            ui.assistant_mode(1);
            ui.agent_draft(i);
            assert_eq!(ui.prompt, Message::plain(command));
            assert_eq!(ui.assistant, 0);
            assert!(ui.chats.active().turns.is_empty());
        }
        ui.switch_chat(0);
        assert_eq!(ui.prompt, original);
    }

    #[test]
    fn option_navigation_wraps_and_stays_separate_from_search_selection() {
        let mut ui = Session::default();
        for section in 1..=3 {
            ui.assistant_mode(section);
            ui.move_option(true);
            assert_eq!(ui.chats.option, Some(ui.option_items().len() - 1));
            ui.move_option(false);
            assert_eq!(ui.chats.option, Some(0));
            ui.open_chat_history();
            assert_eq!(ui.chats.option, None);
            assert_eq!(ui.chats.selection, 0);
        }
    }
}
