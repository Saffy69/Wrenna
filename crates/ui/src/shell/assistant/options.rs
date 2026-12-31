//! Assistant roles, local permissions and connection controls.
use super::surfaces as studio;
use super::*;
use forge_assistant::{Protocol, Role};

pub(in crate::shell) const AGENTS: [(&str, &str, &str); 3] = [
    (
        "Developer",
        "Plan a change, edit the code and run checks.",
        "Help me implement ",
    ),
    (
        "Reviewer",
        "Find regressions and missing tests in your changes.",
        "Review the attached code for ",
    ),
    (
        "Researcher",
        "Trace a code path and explain how the pieces fit together.",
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
    Item::ChooseModel,
    Item::Refresh,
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
];
impl Session {
    /// Count effective permissions, including the read prerequisite for editing.
    pub(in crate::shell) fn permission_count_label(&self) -> String {
        let count = (0..agent::TOOLS.len())
            .filter(|&i| self.tool_enabled(i) && (i != 1 || self.permissions[0]))
            .count();
        format!("{count} of {} enabled", agent::TOOLS.len())
    }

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
        self.chats.confirm_forget = false;
        self.chats.option = Some(index);
        // The heading is the first child of the scroll view.
        self.chats.options_scroll.scroll_to_item(index + 1);
    }

    pub(super) fn reveal_connection(&mut self) {
        // Connecting inserts model selection and discovery above the sources.
        // Never keep an index that would now activate a different control.
        self.chats.option = self.models.provider().is_some().then_some(0);
        self.chats.confirm_forget = false;
        self.chats.options_scroll.scroll_to_item(0);
    }

    fn move_option(&mut self, backward: bool) {
        let count = self.option_items().len();
        if count == 0 {
            return;
        }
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
        self.ui.chats.confirm_forget = false;
        self.ui.chats.option = Some(index);
        match item {
            Item::Agent(i) => self.open(Some(Sheet::Agent(i))),
            Item::Sessions => self.open(Some(Sheet::Sessions)),
            Item::Tool(i) => self.ui.toggle_tool(i),
            Item::Source(source) => {
                if self.ui.models.source != source || self.ui.models.issue.is_some() {
                    self.ui.activate_provider(source);
                }
                self.ui.reveal_connection();
            }
            Item::Configure(protocol) => self.configure_provider(protocol),
            Item::Restore => self.keychain_action(models::Vault::Load, cx),
            Item::Forget => {
                self.ui.chats.confirm_forget = true;
                self.ui.chats.options_scroll.scroll_to_item(index + 1);
            }
            Item::Subscription(claude) => {
                self.launch_subscription(claude, cx);
                if self.ui.models.issue.is_some() {
                    self.ui.reveal_connection();
                }
            }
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
            "enter" if self.ui.chats.confirm_forget && key.modifiers.shift => {
                self.keychain_action(models::Vault::Forget, cx);
            }
            "tab" => self.ui.move_option(key.modifiers.shift),
            "up" => self.ui.move_option(true),
            "down" => self.ui.move_option(false),
            "home" | "pageup" => {
                self.ui.choose_option(0);
                self.ui.chats.options_scroll.scroll_to_item(0);
            }
            "end" | "pagedown" => self.ui.choose_option(self.ui.option_items().len() - 1),
            "escape" if self.ui.chats.confirm_forget => self.ui.chats.confirm_forget = false,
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
        let tiny = width < 315. * u.type_scale;
        let page = self.ui.assistant;
        if page == 3 {
            return self.model_options(u, width, false, cx);
        }
        let illustrated = full && width >= 630. * u.type_scale;
        let book = &self.ui.chats;
        let scroll = &book.options_scroll;
        let (title, subtitle) = match page {
            1 => (
                "Agents",
                "Start with a role. You can edit the task before sending it.",
            ),
            2 => (
                "Tool permissions",
                "Choose what agents can request in this project.",
            ),
            _ => unreachable!(),
        };
        let mut header = studio::header(u, title, subtitle, width, false, cx);
        let permissions = &self.ui.permissions;
        let (label, explanation, icon, tone) = if page == 1 {
            match (self.workspace.root.is_some(), self.ui.models.model()) {
                (false, _) => (
                    "Open a project to run an agent",
                    "Drafts stay available in Chat.",
                    "folder",
                    u.active(),
                ),
                (true, None) => (
                    "Connect a model",
                    "You can write a draft while offline.",
                    "models",
                    u.active(),
                ),
                (true, Some(model)) => (
                    model,
                    "Plans update automatically. You approve other actions and sharing.",
                    "check",
                    u.status_success,
                ),
            }
        } else {
            (
                "Approval required",
                "Plans update automatically. Review other actions before sharing results.",
                "lock",
                u.status_success,
            )
        };
        header = header.child(
            row()
                .flex_none()
                .gap(u.p(10.))
                .p(u.p(if compact { 11. } else { 14. }))
                .rounded(u.p(13.))
                .bg(studio::material(u, tone, 0.1))
                .border_1()
                .border_color(tone.opacity(0.21))
                .when(!illustrated, |r| r.child(studio::glyph(u, icon, 30., tone)))
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(4.))
                        .child(
                            u.label(
                                label.to_owned(),
                                if compact { 15. } else { 18. },
                                u.text_primary,
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_ellipsis_middle(),
                        )
                        .child(detail(u, explanation))
                        .when(page == 2, |d| {
                            let mut meter = row().gap(u.p(3.));
                            for i in 0..agent::TOOLS.len() {
                                let enabled = self.ui.tool_enabled(i) && (i != 1 || permissions[0]);
                                meter =
                                    meter.child(div().w(u.p(8.)).h(u.p(11.)).rounded(u.p(2.)).bg(
                                        if enabled {
                                            tone
                                        } else {
                                            u.text_secondary.opacity(0.18)
                                        },
                                    ));
                            }
                            d.child(
                                row()
                                    .mt(u.p(4.))
                                    .gap(u.p(10.))
                                    .flex_wrap()
                                    .child(meter)
                                    .child(
                                        u.label(self.ui.permission_count_label(), 12., tone)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    ),
                            )
                        })
                        .when(page == 1, |d| {
                            let project = self.workspace.root.is_none();
                            let model = self.ui.models.model().is_none();
                            let action = if project {
                                "Open project"
                            } else if model {
                                "Choose model"
                            } else {
                                "Review tools"
                            };
                            d.child(
                                row().mt(u.p(3.)).child(
                                    u.hit("agent-setup", cx, move |s, _| {
                                        if project {
                                            s.open(Some(Sheet::Projects));
                                        } else {
                                            s.ui.assistant_mode(if model { 3 } else { 2 });
                                        }
                                    })
                                    .role(gpui::Role::Button)
                                    .aria_label(action)
                                    .bg(u.select())
                                    .px(u.p(9.))
                                    .gap(u.p(5.))
                                    .h(u.p(27.))
                                    .child(
                                        u.label(action, 12.5, u.active())
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(u.mark(
                                        "right",
                                        12.,
                                        u.active(),
                                    )),
                                ),
                            )
                        }),
                )
                .when(illustrated && page == 1, |r| {
                    r.child(studio::agent_art(u, tone))
                })
                .when(illustrated && page == 2, |r| {
                    r.child(studio::illustration(u, "assistant-access.svg", tone))
                }),
        );
        if book.review_permissions {
            let ready = self.ui.permissions[0] && self.ui.permissions[1];
            let hint = match (self.ui.permissions[0], self.ui.permissions[1]) {
                (false, false) => "Enable Read files and Edit files to change the editor.",
                (false, true) => "Enable Read files to check the original file.",
                (true, false) => "Enable Edit files to apply the proposed change.",
                (true, true) => "Permissions enabled. Return to Chat to review the proposed edit.",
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
            .pt(u.p(if compact { 14. } else { 27. }))
            .pb(u.p(20.))
            .child(header.mb(u.p(if compact { 15. } else { 22. })));
        for (index, &item) in self.ui.option_items().iter().enumerate() {
            let selected = book.option == Some(index);
            let hit = u
                .choice(
                    format!("assistant-option-{page}-{index}"),
                    selected.then(|| u.active().opacity(0.075)),
                    cx,
                    move |s, cx| s.activate_option(index, cx),
                )
                .flex_none()
                .gap(u.p(if tiny { 8. } else { 12. }))
                .px(u.p(if compact { 7. } else { 12. }))
                .py(u.p(if compact { 9. } else { 11. }))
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
                    let label = "Agent sessions";
                    let count = book
                        .items
                        .iter()
                        .filter(|chat| chat.agent && !chat.sample)
                        .count();
                    body = body.child(
                        studio::frame(
                            u,
                            hit.role(gpui::Role::Button)
                                .when(selected, |d| d.aria_active_descendant())
                                .aria_label(label)
                                .child(studio::glyph(u, "history", 31., u.active()))
                                .child(
                                    col()
                                        .flex_1()
                                        .child(
                                            u.label(label, 14., u.text_primary)
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(detail(u, format!("{count} in this project"))),
                                )
                                .child(u.mark("right", 15., u.active())),
                            true,
                            true,
                        )
                        .mt(u.p(4.)),
                    );
                    continue;
                }
                _ => unreachable!(),
            };
            let tone = match item {
                Item::Agent(1) | Item::Tool(3 | 4) => u.status_success,
                Item::Agent(2) => u.color(0xc7a6ff, 0x7041af),
                Item::Tool(7..=9) => u.violet(),
                Item::Tool(2 | 6) => u.status_warning,
                _ => u.active(),
            };
            let mut entry = hit
                .aria_label(name)
                .when(selected, |d| d.aria_active_descendant())
                .child(studio::glyph(
                    u,
                    icon,
                    if compact { 30. } else { 37. },
                    tone,
                ))
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(3.))
                        .child(
                            u.label(name, if compact { 13.5 } else { 14.5 }, u.text_primary)
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(detail(u, description))
                        .when(
                            matches!(item, Item::Tool(1)) && !permissions[0] && permissions[1],
                            |d| {
                                d.child(u.label(
                                    "Paused until Read files is on",
                                    12.,
                                    u.status_warning,
                                ))
                            },
                        ),
                );
            entry = match item {
                Item::Agent(_) => entry
                    .role(gpui::Role::Button)
                    .tooltip(u.hint(format!("Start a {name} draft")))
                    .child(u.icon("right", 14.)),
                Item::Tool(i) => {
                    let on = self.ui.tool_enabled(i);
                    let needs_read = i == 1 && !permissions[0];
                    entry
                        .role(gpui::Role::Switch)
                        .aria_toggled(if on {
                            gpui::Toggled::True
                        } else {
                            gpui::Toggled::False
                        })
                        .aria_value(if needs_read {
                            "Requires Read files"
                        } else if on {
                            "Enabled"
                        } else {
                            "Disabled"
                        })
                        .when(needs_read && !tiny, |d| {
                            d.tooltip(u.hint("Edit files also requires Read files"))
                        })
                        .child(u.switch_track(name, on))
                }
                _ => unreachable!(),
            };
            let first = page == 1 || matches!(index, 0 | 3 | 5 | 7);
            let last = page == 1 || matches!(index, 2 | 4 | 6 | 9);
            let group_row = studio::frame(u, entry, first, last);
            let group = if page == 2 {
                match index {
                    0 => Some("Workspace"),
                    3 => Some("Local Git"),
                    5 => Some("GitHub"),
                    7 => Some("Project and team"),
                    _ => None,
                }
            } else {
                (index == 0).then_some("Roles")
            };
            body = body.child(
                col()
                    .flex_none()
                    .when_some(group, |d, name| d.child(studio::caption(u, name)))
                    .when(first && page == 2 && index > 0, |d| d.mt(u.p(15.)))
                    .when(page == 1, |d| d.mb(u.p(8.)))
                    .child(group_row),
            );
        }
        if page == 2 {
            body = body.child(
                detail(u, "Changing access stops a running agent. Extra permissions reset when you switch projects.")
                    .flex_none()
                    .mt(u.p(13.))
                    .mx(u.p(2.)),
            );
        }
        studio::panel(u, body, scroll).track_focus(&self.options_focus)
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
    fn provider_actions_refocus_the_new_model_list_and_cancel_removal() {
        let mut ui = Session::default();
        ui.assistant_mode(3);
        ui.chats.confirm_forget = true;
        ui.choose_option(3);
        assert!(!ui.chats.confirm_forget);
        ui.activate_provider(Source::Ollama);
        ui.reveal_connection();
        assert_eq!(ui.chats.option, Some(0));
        assert!(matches!(ui.option_items()[0], Item::ChooseModel));
        ui.activate_provider(Source::Offline);
        ui.reveal_connection();
        assert_eq!(ui.chats.option, None);
        ui.chats.confirm_forget = true;
        ui.assistant_mode(2);
        assert!(!ui.chats.confirm_forget);
    }

    #[test]
    fn context_tool_count_agrees_with_effective_access() {
        let mut ui = Session {
            permissions: [false, true],
            ..Default::default()
        };
        assert_eq!(ui.permission_count_label(), "0 of 10 enabled");
        ui.toggle_tool(0);
        ui.toggle_tool(5);
        assert_eq!(ui.permission_count_label(), "3 of 10 enabled");
    }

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
