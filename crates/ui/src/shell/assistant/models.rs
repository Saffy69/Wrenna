//! Provider setup stays in the window. The optional keychain entry contains
//! the complete connection, so a key can never follow a changed URL.
use super::surfaces as studio;
use super::*;
use forge_assistant::{Configured, Protocol};
use forge_storage::{KeychainStore, OsKeychainStore, SecretValue};
use gpui_component::input::{Input, InputEvent, InputState};
use options::{Item, detail};
use serde::{Deserialize, Serialize};

const ACCOUNT: &str = "model.connection.v1";
const LABELS: [&str; 4] = ["API base URL", "Request path", "Model ID", "API key"];
const HINTS: [&str; 4] = [
    "https://gateway.example/v1",
    "Relative to the API base",
    "Enter an ID or discover models later",
    "Optional • kept in memory by default",
];
const FIELD_COUNT: usize = LABELS.len();
const REMEMBER: usize = FIELD_COUNT;
const CANCEL: usize = REMEMBER + 1;
const CONNECT: usize = CANCEL + 1;
const CHAT: usize = CONNECT + 1;
const RESPONSES: usize = CHAT + 1;
const FOCUS_COUNT: usize = RESPONSES + 1;
const PRESETS: [(usize, &str, &str); 2] = [
    (CHAT, "Chat Completions", "chat/completions"),
    (RESPONSES, "Responses", "responses"),
];

fn next_control(protocol: Protocol, current: Option<usize>, back: bool) -> usize {
    let order: &[usize] = match protocol {
        Protocol::OpenAi => &[0, 1, CHAT, RESPONSES, 2, 3, REMEMBER, CANCEL, CONNECT],
        Protocol::Anthropic => &[0, 1, 2, 3, REMEMBER, CANCEL, CONNECT],
    };
    let Some(i) = order.iter().position(|&id| Some(id) == current) else {
        return if back { CONNECT } else { 0 };
    };
    order[(i + if back { order.len() - 1 } else { 1 }) % order.len()]
}

#[derive(Serialize, Deserialize)]
pub(super) struct Connection {
    protocol: Protocol,
    base: String,
    endpoint: String,
    model: Option<String>,
    key: Option<String>,
}
impl Connection {
    fn connect(&self) -> Result<Configured, String> {
        Configured::connect(
            self.protocol,
            &self.base,
            &self.endpoint,
            self.model.clone(),
            self.key.clone(),
        )
        .map_err(|e| e.to_string())
    }
}

pub(in crate::shell) struct Setup {
    protocol: Protocol,
    fields: Vec<gpui::Entity<InputState>>,
    controls: Option<[gpui::FocusHandle; FOCUS_COUNT - FIELD_COUNT]>,
    scroll: gpui::ScrollHandle,
    remember: bool,
    error: Option<String>,
}

impl ForgeShell {
    pub(super) fn configure_provider(&mut self, protocol: Protocol) {
        self.open(Some(Sheet::Connection));
        self.ui.connection = Some(Setup {
            protocol,
            fields: vec![],
            controls: None,
            scroll: Default::default(),
            remember: false,
            error: None,
        });
    }
    pub(in crate::shell) fn prepare_connection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(setup) = &mut self.ui.connection else {
            return;
        };
        if !setup.fields.is_empty() {
            return;
        }
        let protocol = setup.protocol;
        let existing = self
            .ui
            .models
            .provider()
            .filter(|p| p.protocol() == protocol && self.ui.models.source == Source::Manual);
        let default = if protocol == Protocol::OpenAi {
            "https://api.openai.com/v1"
        } else {
            "https://api.anthropic.com/v1"
        };
        let values = [
            existing.map_or(default, |p| p.base_url()),
            existing.map_or(protocol.path(), |p| p.endpoint()),
            existing.and_then(|_| self.ui.models.model()).unwrap_or(""),
            "",
        ];
        for (i, initial) in values.into_iter().enumerate() {
            let field = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(HINTS[i])
                    .masked(i == 3)
                    .default_value(initial.to_owned())
                    .validate(|v, _| v.len() <= 4096 && !v.chars().any(char::is_control))
            });
            cx.subscribe(&field, |shell, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(form) = shell.ui.connection.as_mut()
                    && form.fields.contains(&input)
                {
                    form.error = None;
                    cx.notify();
                }
            })
            .detach();
            setup.fields.push(field);
        }
        setup.controls = Some(std::array::from_fn(|_| cx.focus_handle()));
        let index = if values[2].is_empty() { 2 } else { 3 };
        setup.scroll.scroll_to_item(index + 1);
        setup.fields[index].update(cx, |v, cx| v.focus(window, cx));
    }

    pub(in crate::shell) fn connection_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = key.modifiers;
        if m.control || m.platform || m.alt {
            return false;
        }
        if key.key == "escape" {
            self.open(None);
            return true;
        }
        let Some(form) = &self.ui.connection else {
            return false;
        };
        let Some(controls) = &form.controls else {
            return false;
        };
        let current = form
            .fields
            .iter()
            .position(|v| v.read(cx).focus_handle(cx).is_focused(window))
            .or_else(|| {
                controls
                    .iter()
                    .position(|v| v.is_focused(window))
                    .map(|i| i + FIELD_COUNT)
            });
        match key.key.as_str() {
            "tab" => {
                let next = next_control(form.protocol, current, m.shift);
                // The introduction precedes the fields. Both presets sit in
                // the path row. Cancel and Connect are pinned in the footer.
                match next {
                    CHAT | RESPONSES => form.scroll.scroll_to_item(2),
                    CANCEL | CONNECT => {}
                    _ => form.scroll.scroll_to_item(next + 1),
                }
                if next < FIELD_COUNT {
                    form.fields[next].update(cx, |v, cx| v.focus(window, cx));
                } else {
                    controls[next - FIELD_COUNT].focus(window, cx);
                }
            }
            "enter" | "space" if matches!(current, Some(CHAT | RESPONSES)) => {
                let path = if current == Some(CHAT) {
                    PRESETS[0].2
                } else {
                    PRESETS[1].2
                };
                form.fields[1].update(cx, |input, cx| input.set_value(path, window, cx));
            }
            "enter" | "space" if current == Some(REMEMBER) => self.toggle_connection_keychain(),
            "enter" | "space" if current == Some(CANCEL) => self.open(None),
            "enter" => self.connect_provider(cx),
            "space" if current == Some(CONNECT) => self.connect_provider(cx),
            _ => return false,
        }
        true
    }

    fn toggle_connection_keychain(&mut self) {
        if let Some(form) = &mut self.ui.connection {
            form.remember = !form.remember;
        }
    }

    /// The desktop smoke check reads navigation and opt-in state only.
    #[doc(hidden)]
    pub fn assistant_selection(&self) -> (&'static str, Option<bool>) {
        let mode = if matches!(self.ui.sheet, Some(Sheet::Agent(_))) {
            "Role"
        } else {
            stream::MODES[self.ui.assistant].0
        };
        (mode, self.ui.connection.as_ref().map(|form| form.remember))
    }

    fn use_connection(&mut self, connection: Configured) {
        self.ui.activate_provider(Source::Manual);
        self.ui.models.connection = Some(connection);
        self.ui.reveal_connection();
    }

    fn connect_provider(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.ui.connection else {
            return;
        };
        if setup.fields.len() != FIELD_COUNT {
            return;
        }
        let field = |i: usize| {
            setup.fields[i]
                .read(cx)
                .text()
                .to_string()
                .trim()
                .to_owned()
        };
        let value = Connection {
            protocol: setup.protocol,
            base: field(0),
            endpoint: field(1),
            model: Some(field(2)).filter(|v| !v.is_empty()),
            key: Some(field(3)).filter(|v| !v.is_empty()),
        };
        let connection = match value.connect() {
            Ok(connection) => connection,
            Err(e) => {
                setup.error = Some(e);
                setup.scroll.scroll_to_item(FIELD_COUNT + 3);
                return;
            }
        };
        let remember = setup.remember;
        self.open(None);
        self.use_connection(connection);
        if remember {
            self.keychain_action(Vault::Save(value), cx);
        }
    }

    pub(super) fn keychain_action(&mut self, action: Vault, cx: &mut Context<Self>) {
        if self.ui.vault_busy {
            return;
        }
        self.ui.vault_busy = true;
        self.ui.reveal_connection();
        let instance = self.ui.models.instance;
        self.ui.models.issue = None;
        self.ui.models.status = Some("Accessing the system keychain…".into());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { action.execute(&OsKeychainStore::forge_default()) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.ui.vault_busy = false;
                if instance == s.ui.models.instance {
                    s.ui.models.status = None;
                    match result {
                        Ok((connection, message)) => {
                            if let Some(connection) = connection {
                                s.use_connection(connection);
                            }
                            s.ui.models.status = Some(message.into());
                        }
                        Err(issue) => s.ui.models.issue = Some(issue),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::shell) fn connection_panel(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let Some(form) = &self.ui.connection else {
            return div();
        };
        let Some(controls) = &form.controls else {
            return div();
        };
        let focus = u.border_focus;
        let short = u.height < 720.;
        let introduction = if form.protocol == Protocol::OpenAi {
            "Use OpenAI or a compatible gateway with a custom path."
        } else {
            "Use Anthropic Messages. Include the version in the base URL."
        };
        let mut list = col()
            .id("connection-fields")
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .px(u.p(18.))
            .py(u.p(if short { 8. } else { 18. }))
            .gap(u.p(if short { 8. } else { 12. }))
            .child(detail(u, introduction));
        for (i, field) in form.fields.iter().enumerate() {
            list = list.child(
                col()
                    .flex_none()
                    .gap(u.p(5.))
                    .child(
                        u.label(LABELS[i], 12.5, u.ink())
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        div()
                            .id(("connection-input", i))
                            .track_focus(&field.read(cx).focus_handle(cx))
                            .focus(|s| s.border_color(focus))
                            .h(u.p(36.))
                            .bg(u.bg_canvas)
                            .border_1()
                            .border_color(u.hairline())
                            .rounded(u.p(9.))
                            .px(u.p(9.))
                            .child(
                                Input::new(field)
                                    .appearance(false)
                                    .bordered(false)
                                    .aria_label(LABELS[i]),
                            ),
                    )
                    .when(i == 1 && form.protocol == Protocol::OpenAi, |d| {
                        let path = field.read(cx).text().to_string();
                        let mut choices = row().flex_wrap().gap(u.p(5.));
                        for (id, label, value) in PRESETS {
                            let on = path.trim().trim_start_matches('/') == value;
                            let input = field.clone();
                            choices = choices.child(
                                row()
                                    .id(("api-preset", id))
                                    .track_focus(&controls[id - FIELD_COUNT])
                                    .role(gpui::Role::Button)
                                    .aria_label(format!("Use {label}"))
                                    .aria_selected(on)
                                    .cursor_pointer()
                                    .px(u.p(9.))
                                    .h(u.p(26.))
                                    .rounded(u.p(7.))
                                    .bg(if on { u.select() } else { u.bg_canvas })
                                    .border_1()
                                    .border_color(if on {
                                        u.active().opacity(0.27)
                                    } else {
                                        u.hairline()
                                    })
                                    .focus(|s| s.border_color(focus))
                                    .hover(|s| s.bg(u.hover()))
                                    .active(|s| s.opacity(0.72))
                                    .child(
                                        u.label(label, 12., if on { u.active() } else { u.ink() })
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .on_click(cx.listener(move |_, _, window, cx| {
                                        input.update(cx, |v, cx| v.set_value(value, window, cx));
                                        cx.stop_propagation();
                                    })),
                            );
                        }
                        d.child(choices)
                    }),
            );
        }
        let remember = u
            .hit("persist-model", cx, |s, _| s.toggle_connection_keychain())
            .track_focus(&controls[REMEMBER - FIELD_COUNT])
            .border_1()
            .border_color(gpui::transparent_black())
            .focus(|s| s.border_color(focus))
            .flex_none()
            .px(u.p(8.))
            .py(u.p(if short { 4. } else { 7. }))
            .gap(u.p(10.))
            .role(gpui::Role::Switch)
            .aria_label("Remember connection")
            .aria_toggled(if form.remember {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .child(u.switch_track("Remember connection", form.remember))
            .child(u.label("Remember in system keychain", 13., u.text_primary));
        list = list.child(remember).child(detail(
            u,
            if form.remember {
                "This replaces the saved connection. A blank key saves without a key."
            } else {
                "This window only. Remote connections require HTTPS."
            },
        ));
        if let Some(error) = &form.error {
            list = list.child(detail(u, error.clone()).text_color(u.status_error));
        }
        col().min_h_0().child(list).child(u.line()).child(
            row()
                .flex_none()
                .px(u.p(18.))
                .py(u.p(12.))
                .justify_end()
                .gap(u.p(10.))
                .child(
                    u.hit("cancel-setup", cx, |s, _| s.open(None))
                        .track_focus(&controls[CANCEL - FIELD_COUNT])
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .focus(|s| s.border_color(focus))
                        .role(gpui::Role::Button)
                        .aria_label("Cancel")
                        .px(u.p(12.))
                        .h(u.p(32.))
                        .child(u.sub("Cancel")),
                )
                .child(
                    u.choice(
                        "use-model",
                        Some(u.accent_primary),
                        cx,
                        Self::connect_provider,
                    )
                    .track_focus(&controls[CONNECT - FIELD_COUNT])
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .focus(|s| s.border_color(gpui::white()))
                    .role(gpui::Role::Button)
                    .aria_label("Use connection")
                    .px(u.p(14.))
                    .h(u.p(34.))
                    .child(
                        u.label(
                            "Use connection",
                            13.,
                            if u.light() {
                                gpui::white()
                            } else {
                                u.bg_canvas
                            },
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    ),
                ),
        )
    }

    pub(in crate::shell) fn model_options(
        &self,
        u: &Ui,
        width: f32,
        cockpit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = width < 470. * u.type_scale;
        let tiny = width < 310. * u.type_scale;
        let m = &self.ui.models;
        let scroll = &self.ui.chats.options_scroll;
        let ready = m.model().is_some();
        let tone = if m.issue.is_some() {
            u.status_warning
        } else if ready {
            u.status_success
        } else {
            u.active()
        };
        let route = match m.provider() {
            Some(p) if p.is_local() => "Local endpoint",
            Some(_) => "Remote endpoint",
            None if m.source == Source::Offline => "On this device",
            None => "Setup required",
        };
        let destination = m.provider().map(|p| p.destination());
        let active = col()
            .flex_none()
            .gap(u.p(11.))
            .p(u.p(if compact { 13. } else { 17. }))
            .rounded(u.p(16.))
            .bg(studio::material(u, tone, 0.14))
            .border_1()
            .border_color(tone.opacity(0.24))
            .child(
                row()
                    .gap(u.p(if compact { 8. } else { 12. }))
                    .child(u.brand(if compact { 33. } else { 44. }))
                    .child(
                        col()
                            .flex_1()
                            .gap(u.p(4.))
                            .child(
                                u.label("Current connection", 12., u.text_secondary)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                u.label(
                                    m.label().to_owned(),
                                    if compact { 17. } else { 20. },
                                    u.text_primary,
                                )
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_ellipsis_middle(),
                            )
                            .child(
                                row()
                                    .flex_wrap()
                                    .gap(u.p(5.))
                                    .child(studio::chip(u, route, tone))
                                    .when_some(m.provider(), |d, p| {
                                        d.child(studio::chip(
                                            u,
                                            if p.has_key() {
                                                "API key set"
                                            } else {
                                                "No API key"
                                            },
                                            u.ink(),
                                        ))
                                    }),
                            ),
                    )
                    .when(width >= 630. * u.type_scale, |r| {
                        r.child(studio::illustration(u, "assistant-layers.svg", tone))
                    }),
            )
            .when_some(destination, |d, address| {
                d.child(
                    row()
                        .gap(u.p(7.))
                        .child(u.mark("link", 13., u.text_secondary))
                        .child(u.sub(address).flex_1().text_ellipsis_middle()),
                )
            })
            .when(m.source == Source::Offline, |d| {
                d.child(detail(
                    u,
                    "Local notes and commands are available. No model requests are sent.",
                ))
            })
            .when_some(m.status.clone(), |d, msg| d.child(detail(u, msg)))
            .when_some(m.issue.clone(), |d, msg| {
                d.child(detail(u, msg).text_color(u.status_warning))
            });
        let header = studio::header(
            u,
            if cockpit { "Model Cockpit" } else { "Models" },
            "Use a local model, a provider API or your own gateway.",
            width,
            cockpit,
            cx,
        )
        .child(active);
        let mut body = col()
            .id("assistant-models")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .px(u.p(if compact { 12. } else { 28. }))
            .pt(u.p(if compact { 14. } else { 27. }))
            .pb(u.p(20.))
            .child(header.mb(u.p(if compact { 15. } else { 22. })));
        for (i, &item) in self.ui.option_items().iter().enumerate() {
            let (icon, title, description, selected) = match item {
                Item::Source(Source::Offline) => (
                    "lock",
                    "Offline",
                    "Notes and local commands only",
                    m.source == Source::Offline,
                ),
                Item::Source(Source::Ollama) => (
                    "log",
                    "Ollama",
                    "Local server on port 11434",
                    m.source == Source::Ollama,
                ),
                Item::Source(Source::Launch) => (
                    "config",
                    "Launch environment",
                    "Use FORGE_AI_BASE_URL and optional key",
                    m.source == Source::Launch,
                ),
                Item::Configure(Protocol::OpenAi) => (
                    "globe",
                    "OpenAI & compatible",
                    "Chat Completions or Responses · custom gateways",
                    m.source == Source::Manual
                        && m.provider()
                            .is_some_and(|p| p.protocol() == Protocol::OpenAi),
                ),
                Item::Configure(Protocol::Anthropic) => (
                    "chat",
                    "Anthropic Claude",
                    "Messages API · custom host, path and key",
                    m.source == Source::Manual
                        && m.provider()
                            .is_some_and(|p| p.protocol() == Protocol::Anthropic),
                ),
                Item::ChooseModel => (
                    "models",
                    "Select a model",
                    "Enter an identifier or choose a discovered model",
                    false,
                ),
                Item::Refresh if m.discovering() => {
                    ("close", "Cancel refresh", "Stop model discovery", false)
                }
                Item::Refresh => (
                    "refresh",
                    "Discover models",
                    "Contact the selected provider’s models endpoint",
                    false,
                ),
                Item::Restore => (
                    "lock",
                    "Use saved connection",
                    "Load host, model and key from the system keychain",
                    false,
                ),
                Item::Forget if self.ui.chats.confirm_forget => (
                    "delete",
                    "Confirm removal",
                    "Shift Enter removes the saved profile and key. Esc cancels.",
                    false,
                ),
                Item::Forget => (
                    "delete",
                    "Forget saved connection",
                    "Remove the saved profile and keep this window open",
                    false,
                ),
                Item::Subscription(false) => (
                    "log",
                    "Codex with ChatGPT",
                    "Launch the official CLI in Terminal and sign in there",
                    false,
                ),
                Item::Subscription(true) => (
                    "log",
                    "Claude Code",
                    "Launch the official CLI in Terminal and sign in there",
                    false,
                ),
                Item::Cockpit => (
                    "diagonal",
                    if cockpit {
                        "Open Assistant"
                    } else {
                        "Model Cockpit"
                    },
                    if cockpit {
                        "Return to your conversation"
                    } else {
                        "Open Models as a full workbench view"
                    },
                    false,
                ),
                _ => continue,
            };
            let (group, last) = match item {
                Item::ChooseModel => (Some("Model selection"), false),
                Item::Refresh
                | Item::Source(Source::Launch)
                | Item::Forget
                | Item::Subscription(true) => (None, true),
                Item::Source(Source::Offline) => (Some("Providers"), false),
                Item::Restore => (Some("Saved connection"), false),
                Item::Subscription(false) => (Some("Official subscription tools"), false),
                Item::Cockpit => (None, true),
                _ => (None, false),
            };
            let tint = match item {
                Item::Configure(Protocol::Anthropic) => u.color(0xf1a682, 0xa14e30),
                Item::Configure(_) => u.status_success,
                Item::Subscription(_) => u.violet(),
                Item::Forget => u.status_error,
                _ => u.active(),
            };
            let focused = self.ui.chats.option == Some(i);
            let confirming = matches!(item, Item::Forget) && self.ui.chats.confirm_forget;
            let action = u
                .choice(
                    format!("provider-{i}"),
                    (selected || focused).then(|| tint.opacity(0.09)),
                    cx,
                    move |s, cx| s.activate_option(i, cx),
                )
                .flex_none()
                .min_w_0()
                .px(u.p(if tiny { 7. } else { 10. }))
                .py(u.p(if compact { 8. } else { 10. }))
                .gap(u.p(if tiny { 7. } else { 11. }))
                .border_1()
                .border_color(if focused {
                    u.border_focus
                } else {
                    gpui::transparent_black()
                })
                .aria_label(title)
                .role(gpui::Role::Button)
                .when(focused, |d| d.aria_active_descendant())
                .aria_selected(selected)
                .child(studio::glyph(
                    u,
                    icon,
                    if compact { 29. } else { 34. },
                    tint,
                ))
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(3.))
                        .child(
                            u.label(
                                title,
                                14.,
                                if confirming {
                                    u.status_error
                                } else {
                                    u.text_primary
                                },
                            )
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(detail(u, description)),
                )
                .when(!confirming, |d| {
                    d.child(u.mark(
                        if selected { "checked" } else { "right" },
                        14.,
                        if selected { tint } else { u.text_muted },
                    ))
                })
                .when(confirming, |d| {
                    d.child(
                        u.hit("remove-keychain-connection", cx, |s, cx| {
                            s.keychain_action(Vault::Forget, cx);
                        })
                        .role(gpui::Role::Button)
                        .aria_label("Remove saved connection and key")
                        .flex_none()
                        .px(u.p(9.))
                        .h(u.p(30.))
                        .bg(u.status_error.opacity(0.12))
                        .child(
                            u.label("Remove", 12., u.status_error)
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                    )
                });
            let separate = group.is_some() || matches!(item, Item::Cockpit);
            body = body.child(
                col()
                    .flex_none()
                    .when(separate && i > 0, |d| d.mt(u.p(15.)))
                    .when_some(group, |d, text| d.child(studio::caption(u, text)))
                    .when(matches!(item, Item::Subscription(false)), |d| {
                        d.child(
                            detail(u, "These CLIs use their own accounts and approvals. Wrenna never reads their sign-in tokens.")
                                .mb(u.p(8.)),
                        )
                    })
                    .child(studio::frame(u, action, separate, last)),
            );
        }
        studio::panel(u, body, scroll).track_focus(&self.options_focus)
    }
}

pub(super) enum Vault {
    Save(Connection),
    Load,
    Forget,
}
impl Vault {
    fn execute(
        self,
        store: &dyn KeychainStore,
    ) -> Result<(Option<Configured>, &'static str), String> {
        let failure = "Could not access the system keychain. Check that it is unlocked.";
        match self {
            Self::Save(value) => {
                let encoded = serde_json::to_string(&value).map_err(|_| "Invalid configuration")?;
                store
                    .set_secret(ACCOUNT, &SecretValue::new(encoded))
                    .map_err(|_| failure)?;
                Ok((None, "Connection saved in keychain"))
            }
            Self::Load => {
                let secret = store
                    .get_secret(ACCOUNT)
                    .map_err(|_| failure)?
                    .ok_or("No saved connection")?;
                let value: Connection = serde_json::from_str(secret.expose())
                    .map_err(|_| "Invalid saved connection")?;
                Ok((Some(value.connect()?), "Loaded from keychain"))
            }
            Self::Forget => {
                store.delete_secret(ACCOUNT).map_err(|_| failure)?;
                Ok((None, "Saved connection removed"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_focus_visits_only_rendered_controls_in_both_directions() {
        for (protocol, order) in [
            (
                Protocol::OpenAi,
                &[0, 1, CHAT, RESPONSES, 2, 3, REMEMBER, CANCEL, CONNECT][..],
            ),
            (
                Protocol::Anthropic,
                &[0, 1, 2, 3, REMEMBER, CANCEL, CONNECT][..],
            ),
        ] {
            assert_eq!(next_control(protocol, None, true), CONNECT);
            assert_eq!(next_control(protocol, None, false), 0);
            for (i, &current) in order.iter().enumerate() {
                let next = next_control(protocol, Some(current), false);
                assert_eq!(next, order[(i + 1) % order.len()]);
                assert_eq!(next_control(protocol, Some(next), true), current);
            }
        }
    }
}
