//! Provider setup stays in the window. The optional keychain entry contains
//! the complete connection, so a key can never follow a changed URL.
use super::*;
use forge_assistant::{Configured, Protocol};
use forge_storage::{KeychainStore, OsKeychainStore, SecretValue};
use gpui_component::input::{Input, InputState};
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
    remember: bool,
    error: Option<String>,
}

impl ForgeShell {
    pub(super) fn configure_provider(&mut self, protocol: Protocol) {
        self.open(Some(Sheet::Connection));
        self.ui.connection = Some(Setup {
            protocol,
            fields: vec![],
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
            setup.fields.push(field);
        }
        let index = if values[2].is_empty() { 2 } else { 3 };
        setup.fields[index].update(cx, |v, cx| v.focus(window, cx));
    }

    pub(in crate::shell) fn connection_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.key == "escape" {
            self.open(None);
            return true;
        }
        if key.key == "enter" {
            self.connect_provider(cx);
            return true;
        }
        if key.key != "tab" {
            return false;
        }
        let Some(form) = &self.ui.connection else {
            return false;
        };
        if form.fields.is_empty() {
            return false;
        }
        let n = form.fields.len();
        let current = form
            .fields
            .iter()
            .position(|v| v.read(cx).focus_handle(cx).is_focused(window))
            .unwrap_or(0);
        form.fields[(current + if key.modifiers.shift { n - 1 } else { 1 }) % n]
            .update(cx, |v, cx| v.focus(window, cx));
        true
    }

    fn use_connection(&mut self, connection: Configured) {
        self.ui.activate_provider(Source::Manual);
        self.ui.models.connection = Some(connection);
        self.ui.chats.option = None;
    }

    fn connect_provider(&mut self, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.ui.connection else {
            return;
        };
        if setup.fields.len() != 4 {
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
        let name = if form.protocol == Protocol::OpenAi {
            "OpenAI Chat Completions"
        } else {
            "Anthropic Messages"
        };
        let introduction = format!(
            "{name}  ·  Use the provider or a compatible gateway. HTTPS is required outside loopback."
        );
        let mut list = col()
            .id("connection-fields")
            .overflow_y_scroll()
            .p(u.p(18.))
            .gap(u.p(12.))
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
                    ),
            );
        }
        let remember = u
            .hit("persist-model", cx, |s, _| {
                if let Some(form) = &mut s.ui.connection {
                    form.remember = !form.remember;
                }
            })
            .flex_none()
            .py(u.p(5.))
            .gap(u.p(10.))
            .aria_selected(form.remember)
            .child(u.switch_track("Remember connection", form.remember))
            .child(detail(u, "Replace saved connection in OS keychain"));
        list = list.child(remember).child(detail(
            u,
            "This saves one connection. A blank key means no key. The previous key is never reused.",
        ));
        if let Some(error) = &form.error {
            list = list.child(detail(u, error.clone()).text_color(u.status_error));
        }
        list = list.child(
            row()
                .flex_none()
                .justify_end()
                .gap(u.p(10.))
                .child(
                    u.hit("cancel-setup", cx, |s, _| s.open(None))
                        .px(u.p(12.))
                        .h(u.p(32.))
                        .child(u.sub("Cancel")),
                )
                .child(
                    u.hit("use-model", cx, Self::connect_provider)
                        .px(u.p(14.))
                        .h(u.p(34.))
                        .bg(u.accent_primary)
                        .child(
                            u.label("Use connection", 13., gpui::white())
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                ),
        );
        col().min_h_0().child(list)
    }

    pub(in crate::shell) fn model_options(
        &self,
        u: &Ui,
        width: f32,
        cockpit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = width < 470. * u.type_scale;
        let tiny = width < 340. * u.type_scale;
        let m = &self.ui.models;
        let scroll = &self.ui.chats.options_scroll;
        let mut body = col()
            .id("assistant-models")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .p(u.p(if compact { 12. } else { 24. }))
            .gap(u.p(6.))
            .child(
                col()
                    .flex_none()
                    .gap(u.p(11.))
                    .mb(u.p(6.))
                    .child(
                        row()
                            .gap(u.p(8.))
                            .child(
                                u.label("Models", if compact { 18. } else { 24. }, u.ink())
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(space())
                            .child(
                                u.hit("models-chat", cx, move |s, cx| {
                                    s.ui.show_chat();
                                    if cockpit {
                                        s.run_command("env.ai", cx);
                                    }
                                })
                                .gap(u.p(5.))
                                .h(u.p(28.))
                                .px(u.p(9.))
                                .bg(u.hover())
                                .child(u.mark("ai", 15., u.active()))
                                .child(u.label(
                                    "Chat",
                                    13.,
                                    u.active(),
                                )),
                            ),
                    )
                    .child(
                        col()
                            .flex_none()
                            .rounded(u.p(15.))
                            .bg(u.accent_primary.opacity(0.085))
                            .p(u.p(14.))
                            .gap(u.p(6.))
                            .child(
                                row()
                                    .gap(u.p(7.))
                                    .child(u.dot(
                                        7.,
                                        if m.model().is_some() {
                                            u.status_success
                                        } else {
                                            u.text_muted
                                        },
                                    ))
                                    .child(
                                        u.label(m.label().to_owned(), 15., u.text_primary)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_ellipsis_middle(),
                                    ),
                            )
                            .child(detail(u, m.destination()))
                            .when_some(m.status.clone(), |d, msg| d.child(detail(u, msg)))
                            .when_some(m.issue.clone(), |d, msg| {
                                d.child(detail(u, msg).text_color(u.status_warning))
                            }),
                    ),
            );
        for (i, &item) in self.ui.option_items().iter().enumerate() {
            let (icon, title, description, selected) = match item {
                Item::Source(Source::Offline) => (
                    "lock",
                    "Offline",
                    "Notes and local commands only",
                    m.source == Source::Offline,
                ),
                Item::Source(Source::Ollama) => (
                    "box",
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
                    "Chat Completions · custom host, path and key",
                    m.source == Source::Manual
                        && m.provider()
                            .is_some_and(|p| p.protocol() == Protocol::OpenAi),
                ),
                Item::Configure(Protocol::Anthropic) => (
                    "bot",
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
                    "Return to your draft or change settings",
                    false,
                ),
                _ => continue,
            };
            let group = match item {
                Item::Source(Source::Offline) => Some("Providers"),
                Item::ChooseModel => Some("Model"),
                Item::Restore => Some("Keychain"),
                Item::Subscription(false) => Some("Subscription sign-in"),
                _ => None,
            };
            let tint = match item {
                Item::Configure(Protocol::Anthropic) => u.color(0xf1a682, 0xb7512f),
                Item::Configure(_) => u.status_success,
                Item::Subscription(_) => u.violet(),
                _ => u.active(),
            };
            let action = u
                .hit(format!("provider-{i}"), cx, move |s, cx| {
                    s.activate_option(i, cx)
                })
                .flex_none()
                .min_w_0()
                .px(u.p(if tiny { 7. } else { 12. }))
                .py(u.p(if compact { 8. } else { 11. }))
                .gap(u.p(10.))
                .bg(if selected {
                    tint.opacity(0.10)
                } else {
                    u.bg_surface
                })
                .rounded(u.p(12.))
                .border_1()
                .border_color(if self.ui.chats.option == Some(i) {
                    u.border_focus
                } else if selected {
                    tint.opacity(0.4)
                } else {
                    u.hairline()
                })
                .aria_label(title)
                .aria_selected(selected)
                .when(!tiny, |d| {
                    d.child(u.tile(icon, if compact { 29. } else { 35. }, tint))
                })
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(u.p(3.))
                        .child(
                            u.label(title, 13.6, u.text_primary)
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(detail(u, description)),
                )
                .child(u.mark(
                    if selected { "checked" } else { "right" },
                    14.,
                    if selected { tint } else { u.text_muted },
                ));
            body=body.child(col().flex_none().gap(u.p(7.))
                .when_some(group,|d,g|d.child(u.label(g,12.,u.text_secondary).font_weight(FontWeight::SEMIBOLD).mt(u.p(8.))))
                .when(matches!(item,Item::Subscription(false)),|d|d.child(detail(u,"These installed tools run separately with their own access and approvals. Forge never reads a subscription token.")))
                .child(action));
        }
        row()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .justify_center()
            .items_stretch()
            .track_focus(&self.options_focus)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .max_w(u.p(720.))
                    .overflow_hidden()
                    .child(body)
                    .child(gpui_component::scroll::Scrollbar::vertical(scroll)),
            )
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
