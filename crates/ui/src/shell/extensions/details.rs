//! The selected listing, its navigation history and preview actions.
use super::*;
use view::{chip, star};

fn metadata(u: &Ui, item: Listing, width: f32) -> Div {
    row()
        .min_w_0()
        .gap(u.p(8.))
        .child(
            u.label(item.publisher, 14., u.active())
                .font_weight(FontWeight::MEDIUM),
        )
        .when(item.verified, |d| {
            d.child(u.mark("success", 16., u.active()))
        })
        .when(width > 250. * u.type_scale, |d| {
            d.child(u.separator().mx(u.p(6.)))
                .child(u.mark("downloads", 16., u.text_muted))
                .child(
                    u.label(item.downloads, 13., u.text_secondary)
                        .font_weight(FontWeight::MEDIUM),
                )
        })
        .child(u.separator().mx(u.p(6.)))
        .child(
            row().gap(u.p(2.)).children(
                (0..if width > 368. * u.type_scale { 5 } else { 1 }).map(|_| star(u, 14.)),
            ),
        )
        .child(
            u.label(item.rating, 13., u.text_secondary)
                .font_weight(FontWeight::MEDIUM),
        )
}

impl ForgeShell {
    fn extension_toolbar(&self, u: &Ui, item: Listing, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let mut bar = row()
            .flex_none()
            .h(u.p(60.))
            .gap(u.p(2.))
            .bg(u.bg_surface)
            .border_b_1()
            .border_color(u.border_subtle)
            .rounded_tr(u.corners.top_right)
            .pl(u.p(12.))
            .pr(u.p(16.))
            .when(ext.hidden, |d| d.child(self.sidebar_toggle(u, cx)));
        for (back, icon, title) in [
            (true, "left", "Back  ·  Alt ←"),
            (false, "right", "Forward  ·  Alt →"),
        ] {
            let enabled = ext.catalog.can_navigate(back);
            bar = bar.child(
                u.button(format!("extension-{icon}"), icon, cx, move |s, _| {
                    s.ui.extensions.navigate(back)
                })
                .aria_label(title)
                .tooltip(u.hint(title))
                .when(!enabled, |d| d.opacity(0.44).cursor_default()),
            );
        }
        bar.child(
            chrome::drag_region()
                .flex()
                .items_center()
                .min_w_0()
                .pl(u.p(20.))
                .gap(u.p(6.))
                .child(
                    u.label(item.name, 14., u.text_primary)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(space())
                .child(
                    u.label(
                        ext.preview.copied.unwrap_or("Local preview"),
                        12.,
                        u.text_muted,
                    )
                    .mr(u.p(12.))
                    .flex_none()
                    .id("extension-mode")
                    .tooltip(u.hint("Local preview only. Nothing is downloaded or run.")),
                ),
        )
        .child(
            u.button("extension-share", "share", cx, |s, cx| s.copy_extension(cx))
                .aria_label("Copy extension details")
                .tooltip(u.hint("Copy extension details"))
                .mr(u.p(4.)),
        )
        .child(
            u.button("extension-detail-actions", "more", cx, |s, _| {
                s.ui.extensions.show_menu(Menu::Details)
            })
            .aria_label("More actions")
            .tooltip(u.hint("More actions")),
        )
    }

    fn extension_actions(&self, u: &Ui, i: usize, cx: &mut Context<Self>) -> Div {
        let compact =
            view::Layout::new(u.width, self.ui.extensions.hidden).details < 530. * u.type_scale;
        let mut actions = row().flex_none().gap(u.p(if compact { 6. } else { 12. }));
        let mut choices = vec![];
        if let Some(state) = self.ui.extensions.catalog.installed[i] {
            if !state.current {
                choices.push(("Update", Change::Update, 90.));
            }
            choices.push((
                if state.enabled { "Disable" } else { "Enable" },
                Change::Toggle,
                90.,
            ));
            choices.push(("Uninstall", Change::Uninstall, 97.));
        } else {
            choices.push(("Install", Change::Install, 90.));
        }
        for (label, change, width) in choices {
            let tip = format!("{label} {} in the local preview", LISTINGS[i].name);
            actions = actions.child(
                chip(
                    u,
                    u.hit(format!("extension-detail-{label}"), cx, move |s, cx| {
                        s.change_extension(i, change, cx)
                    }),
                    label,
                    false,
                )
                .when(!compact, |d| d.min_w(u.p(width * u.type_scale)))
                .when(compact, |d| d.px(u.p(9.)))
                .aria_label(tip.clone())
                .tooltip(u.hint(tip)),
            );
        }
        actions.child(
            u.button("extension-manage", "settings", cx, |s, _| {
                s.ui.extensions.workspace_settings()
            })
            .aria_label("Workspace settings")
            .tooltip(u.hint("Workspace settings")),
        )
    }

    fn extension_hero(&self, u: &Ui, width: f32, pad: f32, cx: &mut Context<Self>) -> Div {
        let model = &self.ui.extensions.catalog;
        let i = model.selected();
        let item = LISTINGS[i];
        let compact = width < 740. * u.type_scale;
        let stacked = compact
            || (item.name.len() > 15 && width < 845. * u.type_scale)
            || model.installed[i].is_some_and(|s| !s.current) && width < 886. * u.type_scale;
        let size = if compact { 67. } else { 92. };
        let gap = if compact { 16. } else { 24. };
        let mut title = row().h(u.p(38. * u.type_scale)).gap(u.p(8.)).child(
            u.label(item.name, if compact { 22. } else { 26. }, u.text_primary)
                .font_weight(FontWeight::BOLD),
        );
        if !stacked {
            title = title
                .child(space())
                .child(self.extension_actions(u, i, cx).mt(u.p(7.)));
        }
        let description = div()
            .min_w_0()
            .text_color(u.text_secondary)
            .text_size(u.p(15. * u.type_scale))
            .line_height(u.p(22. * u.type_scale))
            .child(item.description);
        let mut copy = col()
            .flex_1()
            .child(title)
            .child(metadata(u, item, width - 2. * pad - size - gap).h(u.p(38. * u.type_scale)));
        let mut hero = col()
            .flex_none()
            .pt(u.p(if compact { 22. } else { 36. }))
            .pl(u.p(pad))
            .pr(u.p(pad - 16.));
        if !compact {
            copy = copy.child(description.mt(u.p(5.)));
        } else {
            return hero
                .child(
                    row()
                        .gap(u.p(gap))
                        .child(self.ui.extensions.artwork.icon(item.icon, u.p(size), cx))
                        .child(copy),
                )
                .child(description.mt(u.p(13.)))
                .child(self.extension_actions(u, i, cx).mt(u.p(15.)));
        }
        hero = hero.child(
            row()
                .gap(u.p(gap))
                .child(
                    self.ui
                        .extensions
                        .artwork
                        .icon(item.icon, u.p(size), cx)
                        .mt(u.p(12.)),
                )
                .child(copy),
        );
        if stacked {
            hero = hero.child(self.extension_actions(u, i, cx).mt(u.p(15.)));
        }
        hero
    }

    pub(super) fn detail_button(
        &self,
        u: &Ui,
        action: Action,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let preview = &self.ui.extensions.preview;
        u.hit(format!("detail-{action:?}"), cx, move |s, cx| {
            s.ui.extensions.clear_action();
            s.extension_action(action, cx);
        })
        .aria_label(label)
        .role(gpui::Role::Button)
        .when(preview.action == Some(action), |d| {
            d.anchor_scroll(preview.anchor.clone()).bg(u.select())
        })
    }

    fn extension_tabs(
        &self,
        u: &Ui,
        width: f32,
        pad: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let scale = u.type_scale;
        let available = (width - pad * 2.) / scale;
        let compact = available < 470.;
        let gap = if compact { 9. } else { 44. };
        let mut tabs = row()
            .flex_none()
            .pl(u.p(pad))
            .mt(u.p(23.))
            .border_b_1()
            .border_color(u.border_subtle)
            .id("extension-tabs")
            .role(gpui::Role::TabList)
            .gap_x(u.p(gap * scale))
            .when(available < 350., |d| d.flex_wrap());
        for section in Section::ALL {
            let active = self.ui.extensions.preview.section == section;
            let name = section.name();
            tabs = tabs.child(
                u.hit(format!("extension-tab-{name}"), cx, move |s, _| {
                    s.ui.extensions.section(section)
                })
                .h(u.p(48. * scale))
                .pr(u.p(4.))
                .rounded_none()
                .flex_none()
                .aria_label(name)
                .role(gpui::Role::Tab)
                .aria_selected(active)
                .border_b_2()
                .border_color(if active {
                    u.active()
                } else {
                    gpui::transparent_black()
                })
                .child(
                    u.label(
                        name,
                        if compact { 12.5 } else { 14. },
                        if active {
                            u.text_primary
                        } else {
                            u.text_secondary
                        },
                    )
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }),
                ),
            );
        }
        tabs
    }

    fn extension_aside(&self, u: &Ui, wide: bool, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let guide = ext.listing().guide;
        let scale = u.type_scale;
        let mut side = col()
            .flex_none()
            .mt(u.p(8.))
            .when(wide, |d| {
                d.mb(u.p(18.))
                    .w(u.p(237. * scale))
                    .pl(u.p(26. * scale))
                    .border_l_1()
                    .border_color(u.border_subtle)
            })
            .when(!wide, |d| {
                d.pt(u.p(24.)).border_t_1().border_color(u.border_subtle)
            })
            .child(u.title("Details").mt(u.p(-5.)).mb(u.p(16.)));
        for (name, value) in [
            ("Version", ext.catalog.version(ext.catalog.selected())),
            ("Updated", guide.updated),
            ("Size", guide.size),
            ("License", guide.license),
        ] {
            side = side.child(
                row()
                    .h(u.p(35. * scale))
                    .child(u.label(name, 13., u.text_muted))
                    .child(space())
                    .child(
                        u.label(value, 13., u.text_primary)
                            .font_weight(FontWeight::MEDIUM),
                    ),
            );
        }
        side = side
            .child(u.line().mt(u.p(21.)).mb(u.p(23.)))
            .child(u.title("Resources").mb(u.p(18.)));
        for (index, (name, url)) in guide.resources.iter().copied().enumerate() {
            side = side.child(
                self.detail_button(u, Action::Resource(index), name, cx)
                    .role(gpui::Role::Link)
                    .aria_description(url)
                    .tooltip(u.hint(url))
                    .h(u.p(35. * scale))
                    .pr(u.p(3.))
                    .child(
                        u.label(name, 13.5, u.active())
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(space())
                    .child(u.mark("arrow-out", 14., u.active())),
            );
        }
        side
    }

    fn extension_overview(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let item = ext.listing();
        let settings = ext.settings();
        let mut main = col()
            .child(heading(u, item.subtitle))
            .child(
                paragraph(u, item.guide.overview)
                    .mt(u.p(16.))
                    .max_w(u.p(492. * u.type_scale)),
            )
            .child(self.example(u, width, cx))
            .child(
                u.label("Workspace settings", 17., u.text_primary)
                    .font_weight(FontWeight::SEMIBOLD)
                    .mt(u.p(35.))
                    .mb(u.p(8.)),
            );
        for (index, info) in item.guide.settings.iter().enumerate() {
            let on = settings[index];
            if index > 0 {
                main = main.child(u.line());
            }
            main = main.child(
                self.detail_button(u, Action::Setting(index), info.name, cx)
                    .role(gpui::Role::Switch)
                    .aria_description(info.detail)
                    .aria_toggled(on.into())
                    .tooltip(u.hint("Workspace preference for this preview only"))
                    .min_h(u.p(68. * u.type_scale))
                    .gap(u.p(10.))
                    .pr(u.p(7.))
                    .child(
                        col()
                            .flex_1()
                            .gap(u.p(2.))
                            .py(u.p(9.))
                            .child(
                                u.label(info.name, 14., u.text_primary)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                div()
                                    .text_size(u.p(13. * u.type_scale))
                                    .line_height(u.p(18. * u.type_scale))
                                    .text_color(u.text_muted)
                                    .child(info.detail),
                            ),
                    )
                    .child(
                        u.switch_track(info.key, on)
                            .when(on, |d| d.bg(u.color(0x1689ff, 0x007aff))),
                    ),
            );
        }
        main
    }

    fn extension_section(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let item = ext.listing();
        let guide = item.guide;
        let section = ext.preview.section;
        let mut body = col().gap(u.p(16.)).child(heading(u, section.name()));
        match section {
            Section::Overview => self.extension_overview(u, width, cx),
            Section::Commands => {
                body = body.child(paragraph(u, "Copy an example to the clipboard. FORGE won’t run commands or install software."));
                for (index, (name, text)) in guide.commands.iter().copied().enumerate() {
                    let copy = self
                        .detail_button(u, Action::Command(index), name, cx)
                        .aria_description("Copy to clipboard")
                        .tooltip(u.hint("Copy to clipboard"))
                        .px(u.p(14.))
                        .py(u.p(12.))
                        .gap(u.p(12.))
                        .border_1()
                        .border_color(u.border_subtle)
                        .child(
                            col()
                                .flex_1()
                                .gap(u.p(5.))
                                .child(u.text(name).font_weight(FontWeight::MEDIUM))
                                .child(
                                    div()
                                        .font_family("JetBrains Mono")
                                        .text_color(u.text_secondary)
                                        .text_size(u.p(13. * u.type_scale))
                                        .child(text),
                                ),
                        )
                        .child(u.mark("copy", 17., u.active()));
                    body = body.child(copy);
                    if guide.language == "rust" && index == 0 {
                        body = body.child(u.sub(if ext.settings()[1] {
                            "Check on save is enabled in the preview."
                        } else {
                            "Check on save is off in this workspace."
                        }));
                    }
                }
                body.child(
                    self.detail_button(u, Action::Sample, "Open example in a scratch tab", cx)
                        .gap(u.p(8.))
                        .py(u.p(10.))
                        .child(u.mark("editor", 17., u.active()))
                        .child(u.label("Open example in a scratch tab", 14., u.active())),
                )
            }
            Section::Changelog => {
                body = body
                    .child(u.title(format!("{}  ·  {}", item.version, guide.updated)))
                    .child(paragraph(u, guide.release));
                if let Some(previous) = item.previous {
                    body = body
                        .child(u.line())
                        .child(u.title(previous))
                        .child(paragraph(
                            u,
                            "Compare a file with its last committed revision.",
                        ));
                }
                body.child(u.sub("Sample release notes for the local preview."))
            }
            Section::Dependencies => {
                body = body.child(paragraph(u, "These tools or formats support the examples. FORGE doesn’t check or install them."));
                for (name, purpose) in guide.dependencies {
                    body = body
                        .child(u.line())
                        .child(u.title(name))
                        .child(paragraph(u, purpose));
                }
                body
            }
        }
    }

    pub(super) fn extension_details(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let pad = if width < 740. { 24. } else { 46. };
        let scroll = &ext.details;
        let inner = width - 2. * pad + 7.;
        let wide = inner >= 730. * u.type_scale;
        let main_width = if wide {
            inner - 28. - 237. * u.type_scale
        } else {
            inner
        };
        let body = div()
            .flex()
            .flex_none()
            .gap(u.p(28.))
            .pt(u.p(27.))
            .pl(u.p(pad))
            .pr(u.p(pad - 7.))
            .pb(u.p(24.))
            .when(!wide, |d| d.flex_col())
            .child(
                self.extension_section(u, main_width, cx)
                    .id("extension-panel")
                    .role(gpui::Role::TabPanel)
                    .aria_label(ext.preview.section.name())
                    .when(wide, |d| d.flex_1())
                    .when(!wide, |d| d.flex_none()),
            )
            .child(self.extension_aside(u, wide, cx));
        let content = col()
            .id("extension-details")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .child(self.extension_hero(u, width, pad, cx))
            .child(self.extension_tabs(u, width, pad, cx))
            .child(body);
        col()
            .flex_1()
            .h_full()
            .bg(u.bg_canvas)
            .rounded_br(u.corners.bottom_right)
            .rounded_tr(u.corners.top_right)
            .child(self.extension_toolbar(u, ext.listing(), cx))
            .when_some(ext.preview.error, |d, message| {
                d.child(
                    paragraph(u, message)
                        .mx(u.p(pad))
                        .my(u.p(10.))
                        .text_color(u.status_warning),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(content)
                    .child(Scrollbar::vertical(scroll)),
            )
    }
}

fn heading(u: &Ui, name: &'static str) -> Div {
    div()
        .text_size(u.p(20. * u.type_scale))
        .line_height(u.p(28. * u.type_scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(u.text_primary)
        .child(name)
}

fn paragraph(u: &Ui, text: &'static str) -> Div {
    div()
        .text_size(u.p(15. * u.type_scale))
        .line_height(u.p(23. * u.type_scale))
        .text_color(u.text_secondary)
        .child(text)
}
