//! One set of model controls shared by Assistant and Model Cockpit.
use super::*;
use options::{Item, detail};

impl ForgeShell {
    pub(in crate::shell) fn model_options(
        &self,
        u: &Ui,
        width: f32,
        cockpit: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let small = width < 485. * u.type_scale;
        let tight = u.height < 740. || small;
        let tiny = width < 342. * u.type_scale;
        let pad = if tiny {
            10.
        } else if small {
            15.
        } else {
            27.
        };
        let models = &self.ui.models;
        let book = &self.ui.chats;
        let heading = row()
            .gap(u.p(8.))
            .flex_none()
            .child(
                u.label(
                    if cockpit { "Provider" } else { "Models" },
                    if small { 16. } else { 20. },
                    u.text_primary,
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(space())
            .child(
                u.hit("back-to-chat", cx, move |s, cx| {
                    s.ui.show_chat();
                    if cockpit {
                        s.run_command("env.ai", cx);
                    }
                })
                .h(u.p(29.))
                .px(u.p(7.))
                .gap(u.p(5.))
                .tooltip(u.hint("Back to Chat  ·  Esc"))
                .child(u.mark(if cockpit { "ai" } else { "left" }, 15., u.active()))
                .child(
                    u.label(
                        if cockpit {
                            "Assistant"
                        } else if tiny {
                            "Chat"
                        } else {
                            "Back to Chat"
                        },
                        13.,
                        u.active(),
                    )
                    .font_weight(FontWeight::MEDIUM),
                ),
            );
        let mut body = col().id("assistant-models").size_full().overflow_y_scroll()
            .track_scroll(&book.options_scroll)
            .px(u.p(pad)).pt(u.p(if tight { 14. } else { 25. })).pb(u.p(27.))
            .child(col().flex_none().gap(u.p(5.)).mb(u.p(if tight { 10. } else { 17. }))
                .child(heading)
                .child(detail(u, "Starts offline. Refresh contacts the selected server for model IDs. Every chat request needs your approval.")));
        let item_pad = if tiny { 7. } else { 12. };
        for (i, item) in self.ui.option_items().iter().copied().enumerate() {
            let selected = book.option == Some(i);
            let hit = u
                .hit(format!("model-option-{i}"), cx, move |s, cx| {
                    s.activate_option(i, cx)
                })
                .min_w_0()
                .flex_none()
                .px(u.p(item_pad))
                .gap(u.p(if tiny { 7. } else { 12. }))
                .py(u.p(if tight { 7. } else { 12. }))
                .border_1()
                .border_color(if selected {
                    u.border_focus
                } else {
                    gpui::transparent_black()
                });
            let (icon, title, description): (_, _, String) = match item {
                Item::Source(Source::Offline) => (
                    "lock",
                    "Offline",
                    "Keep notes and use local commands without a model.".into(),
                ),
                Item::Source(Source::Ollama) => (
                    "box",
                    "Ollama",
                    "http://127.0.0.1:11434/v1  ·  No API key".into(),
                ),
                Item::Source(Source::Launch) => (
                    "globe",
                    "Compatible API",
                    "Use the OpenAI-compatible endpoint from your launch environment.".into(),
                ),
                Item::ChooseModel => (
                    "models",
                    "Choose or enter a model",
                    models.model().unwrap_or("No model selected").into(),
                ),
                Item::Refresh if models.discovering() => (
                    "close",
                    "Cancel refresh",
                    "Waiting for the model list…".into(),
                ),
                Item::Refresh => (
                    "refresh",
                    if models.issue.is_some() {
                        "Retry refresh"
                    } else {
                        "Refresh models"
                    },
                    models
                        .status
                        .clone()
                        .unwrap_or_else(|| "Request model IDs only".to_string()),
                ),
                Item::Cockpit => {
                    let name = if cockpit {
                        "Open Assistant"
                    } else {
                        "Model Cockpit"
                    };
                    let mut info = col().flex_none().mt(u.p(12.)).gap(u.p(8.));
                    if let Some(issue) = &models.issue {
                        let retry = models.provider().is_none();
                        info =
                            info.child(
                                col()
                                    .flex_none()
                                    .gap(u.p(6.))
                                    .bg(u.status_warning.opacity(0.08))
                                    .p(u.p(11.))
                                    .rounded(u.p(10.))
                                    .child(detail(u, issue.clone()).text_color(u.text_primary))
                                    .when(retry, |r| {
                                        r.child(
                                            u.hit("retry-config", cx, |s, _| {
                                                s.ui.activate_provider(Source::Launch)
                                            })
                                            .h(u.p(28.))
                                            .px(u.p(6.))
                                            .child(
                                                u.label("Reload configuration", 13., u.active()),
                                            ),
                                        )
                                    }),
                            );
                    }
                    if models.provider().is_some() {
                        info =
                            info.child(detail(u, models.destination()).text_color(u.text_primary));
                    }
                    if models.source == Source::Launch || cockpit {
                        info = info.child(detail(u, "For a compatible API, launch Wrenna with FORGE_AI_BASE_URL, including the API version. FORGE_AI_MODEL and FORGE_AI_API_KEY are optional. Use HTTPS or loopback HTTP. Keep secrets out of the URL."));
                    }
                    info = info.child(detail(u, "Applies to this window across projects until you quit. Changing providers stops any active reply. Files and prior messages are shared only when you choose them."));
                    info = info.child(
                        hit.justify_center()
                            .gap(u.p(7.))
                            .aria_label(name)
                            .child(
                                u.label(name, 13.5, u.active())
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .when(!tiny && !cockpit, |d| d.child(u.sub("Ctrl 5")))
                            .child(u.mark("diagonal", 15., u.active())),
                    );
                    body = body.child(info);
                    continue;
                }
                _ => unreachable!(),
            };
            let on = matches!(item, Item::Source(source) if source == models.source);
            let color = if on { u.active() } else { u.ink() };
            let entry = hit
                .aria_selected(on)
                .aria_label(title)
                .when(!tiny, |d| {
                    d.child(u.tile(icon, if tight { 30. } else { 34. }, color))
                })
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(3.))
                        .child(
                            u.label(title, if tiny { 13. } else { 14. }, u.text_primary)
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(detail(u, description)),
                )
                .when(matches!(item, Item::Source(_)), |d| {
                    d.child(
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
                })
                .when(matches!(item, Item::ChooseModel), |d| {
                    d.child(u.icon("right", 14.))
                });
            let first = matches!(i, 0 | 3);
            let last = matches!(i, 2 | 4);
            body = body.child(
                col()
                    .flex_none()
                    .px(u.p(4.))
                    .bg(if cockpit { u.bg_canvas } else { u.bg_surface })
                    .border_x_1()
                    .border_color(u.hairline())
                    .when(i == 3, |d| d.mt(u.p(13.)))
                    .when(first, |d| d.rounded_t(u.p(13.)).border_t_1().pt(u.p(4.)))
                    .when(!first, |d| {
                        d.child(div().h(px(1.)).mx(u.p(10.)).bg(u.hairline()))
                    })
                    .when(last, |d| d.rounded_b(u.p(13.)).border_b_1().pb(u.p(4.)))
                    .child(entry),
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
                    .max_w(u.p(760.))
                    .relative()
                    .overflow_hidden()
                    .child(body)
                    .child(gpui_component::scroll::Scrollbar::vertical(
                        &book.options_scroll,
                    )),
            )
    }
}
