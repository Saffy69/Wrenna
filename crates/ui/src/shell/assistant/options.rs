//! Assistant roles, local permissions and connection controls.
use super::*;
use forge_assistant::{Protocol, Role};

pub(in crate::shell) const AGENTS: [(&str, &str, &str); 3] = [
    (
        "Developer",
        "Plan an implementation and suggest how to test it.",
        "Help me implement ",
    ),
    (
        "Reviewer",
        "Find defects, regressions and missing tests.",
        "Review the attached code for ",
    ),
    (
        "Researcher",
        "Trace behavior and separate evidence from assumptions.",
        "Explain how ",
    ),
];

const ROLES: [Role; 3] = [Role::Developer, Role::Reviewer, Role::Researcher];

pub(super) fn role_name(role: Role) -> &'static str {
    match role {
        Role::Developer => AGENTS[0].0,
        Role::Reviewer => AGENTS[1].0,
        Role::Researcher => AGENTS[2].0,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Item {
    Agent(usize),
    Sessions,
    Tool(usize),
    Source(Source),
    Configure(Protocol),
    Subscription(bool),
    Restore,
    Forget,
    ChooseModel,
    Refresh,
    Cockpit,
}

// Pointer actions, keyboard navigation and focus use this same ordering.
const AGENT_ITEMS: &[Item] = &[
    Item::Agent(0),
    Item::Agent(1),
    Item::Agent(2),
    Item::Sessions,
];
const TOOL_ITEMS: &[Item] = &[
    Item::Tool(0),
    Item::Tool(1),
    Item::Tool(2),
    Item::Tool(3),
    Item::Tool(4),
    Item::Tool(5),
    Item::Tool(6),
    Item::Tool(7),
    Item::Tool(8),
    Item::Tool(9),
];
const MODEL_ITEMS: &[Item] = &[
    Item::Source(Source::Offline),
    Item::Configure(Protocol::OpenAi),
    Item::Configure(Protocol::Anthropic),
    Item::Source(Source::Ollama),
    Item::Source(Source::Launch),
    Item::ChooseModel,
    Item::Refresh,
    Item::Restore,
    Item::Forget,
    Item::Subscription(false),
    Item::Subscription(true),
    Item::Cockpit,
];
impl Session {
    pub(super) fn option_items(&self) -> &'static [Item] {
        if self.last_view == Some(View::ModelCockpit) || self.assistant == 3 {
            return if self.models.provider().is_some() {
                MODEL_ITEMS
            } else {
                &[
                    Item::Source(Source::Offline),
                    Item::Configure(Protocol::OpenAi),
                    Item::Configure(Protocol::Anthropic),
                    Item::Source(Source::Ollama),
                    Item::Source(Source::Launch),
                    Item::Restore,
                    Item::Forget,
                    Item::Subscription(false),
                    Item::Subscription(true),
                    Item::Cockpit,
                ]
            };
        }
        match self.assistant {
            1 => AGENT_ITEMS,
            2 => TOOL_ITEMS,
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
        let chat = self.chats.active_mut();
        chat.role = ROLES[i];
        chat.agent = true;
    }

    pub(in crate::shell) fn assistant_draft(&mut self, body: &str) {
        // Never replace an in-progress message or send a command on selection.
        self.create_chat();
        self.prompt = Message::plain(body);
        self.composer = None;
    }
}

impl ForgeShell {
    pub(super) fn activate_option(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(&item) = self.ui.option_items().get(index) else {
            return;
        };
        self.ui.focus_request = Some(FocusTarget::AssistantOptions);
        self.ui.chats.option = Some(index);
        match item {
            Item::Agent(i) => self.open(Some(Sheet::Agent(i))),
            Item::Sessions => self.open(Some(Sheet::Sessions)),
            Item::Tool(i) => self.ui.toggle_tool(i),
            Item::Source(source) => {
                if self.ui.models.source != source || self.ui.models.issue.is_some() {
                    self.ui.activate_provider(source);
                }
            }
            Item::Configure(protocol) => self.configure_provider(protocol),
            Item::Restore => self.keychain_action(models::Vault::Load, cx),
            Item::Forget => self.keychain_action(models::Vault::Forget, cx),
            Item::Subscription(claude) => self.launch_subscription(claude, cx),
            Item::ChooseModel => self.open(Some(Sheet::ModelId)),
            Item::Refresh => self.refresh_models(cx),
            Item::Cockpit if self.ui.last_view == Some(View::ModelCockpit) => {
                self.ui.show_chat();
                self.run_command("env.ai", cx);
            }
            Item::Cockpit => {
                self.ui.chats.option = None;
                self.run_command("env.model_cockpit", cx)
            }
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
            "escape" if self.ui.last_view == Some(View::ModelCockpit) => {
                self.ui.show_chat();
                self.run_command("env.ai", cx);
            }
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
        if page == 3 {
            return self.model_options(u, width, false, cx);
        }
        let book = &self.ui.chats;
        let scroll = &book.options_scroll;
        let (title, subtitle) = match page {
            1 => (
                "Agents",
                "Start with a role and an editable goal. Follow the plan and approve tools as the agent works.",
            ),
            2 => (
                "Tool permissions",
                "Each action needs your approval. Changing access stops a running agent. Additional permissions reset when you switch projects.",
            ),
            _ => unreachable!(),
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
            let ready = self.ui.permissions[0] && self.ui.permissions[1];
            let hint = match (self.ui.permissions[0], self.ui.permissions[1]) {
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
                Item::Tool(i) => {
                    let (icon, title, detail, _) = agent::TOOLS[i];
                    (icon, title, detail)
                }
                Item::Sessions => {
                    let label = "View agent sessions";
                    body = body.child(
                        hit.mt(u.p(7.))
                            .aria_label(label)
                            .justify_center()
                            .child(
                                u.label(label, 13.5, u.active())
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(u.mark("right", 15., u.active())),
                    );
                    continue;
                }
                _ => unreachable!(),
            };
            let tone = match item {
                Item::Agent(1) | Item::Tool(3 | 4) => u.status_success,
                Item::Agent(2) | Item::Tool(7..=9) => u.violet(),
                Item::Tool(2 | 6) => u.status_warning,
                _ => u.active(),
            };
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
                        .child(detail(u, description)),
                );
            entry = match item {
                Item::Agent(_) => entry.child(u.icon("right", 14.)),
                Item::Tool(i) => {
                    let on = self.ui.tool_enabled(i);
                    entry
                        .aria_selected(on)
                        .aria_value(if on { "Enabled" } else { "Disabled" })
                        .child(u.switch_track(name, on))
                }
                _ => unreachable!(),
            };
            let first = page == 1 || matches!(index, 0 | 3 | 5 | 7);
            let last = page == 1 || matches!(index, 2 | 4 | 6 | 9);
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
            let group = if page == 2 {
                match index {
                    0 => Some("Workspace"),
                    3 => Some("Local Git"),
                    5 => Some("GitHub"),
                    7 => Some("Project and team"),
                    _ => None,
                }
            } else {
                None
            };
            body = body.child(
                col()
                    .flex_none()
                    .when_some(group, |d, name| {
                        d.child(
                            u.label(name, 12., u.text_secondary)
                                .font_weight(FontWeight::SEMIBOLD)
                                .mt(u.p(12.))
                                .mb(u.p(7.)),
                        )
                    })
                    .when(page == 1, |d| {
                        d.mb(u.p(10.))
                            .border_l_2()
                            .border_color(tone.opacity(0.68))
                            .pl(u.p(8.))
                    })
                    .child(group_row),
            );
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

pub(super) fn detail(u: &Ui, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_color(u.text_secondary)
        .text_size(u.p(13. * u.type_scale))
        .line_height(u.p(19. * u.type_scale))
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_focus_points_to_the_first_missing_permission_without_granting_it() {
        let mut ui = Session::default();
        ui.create_chat();
        ui.prompt = Message::plain("Keep my draft");
        for (read, edit, expected) in [(false, false, 0), (false, true, 0), (true, false, 1)] {
            let permissions = [read, edit];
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
            assert_eq!(ui.chats.active().role, ROLES[i]);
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
