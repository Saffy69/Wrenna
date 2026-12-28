//! Marketplace details display only catalog metadata and enabled local bodies.
use super::*;
use forge_extensions::Listing;
use view::{artwork, chip, identity, material, segments};

pub(super) fn paragraph(u: &Ui, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .flex_none()
        .overflow_hidden()
        .text_size(u.p(14. * u.type_scale))
        .line_height(u.p(22. * u.type_scale))
        .text_color(u.text_secondary)
        .child(text.into())
}

fn heading(u: &Ui, text: impl Into<SharedString>) -> Div {
    u.label(text, 18., u.text_primary)
        .font_weight(FontWeight::SEMIBOLD)
}

const INSPECTOR_WIDTH: f32 = 264.;
const DETAIL_COLUMN_GAP: f32 = 26.;

fn detail_group(u: &Ui, label: &'static str, content: Div) -> Div {
    col()
        .gap(u.p(9.))
        .child(u.title(label).ml(u.p(2.)))
        .child(content)
}

fn detail_group_surface(u: &Ui) -> Div {
    col()
        .rounded(u.p(12.))
        .border_1()
        .border_color(u.hairline())
        .bg(u.bg_surface)
}

fn detail_row_divider(u: &Ui, leading: f32) -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .ml(u.p(leading))
        .mr(u.p(14.))
        .bg(u.hairline())
}

impl ForgeShell {
    fn extension_toolbar(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let mut bar = row()
            .flex_none()
            .h(u.p(57.))
            .gap(u.p(3.))
            .bg(u.bg_surface)
            .border_b_1()
            .border_color(u.border_subtle)
            .rounded_tr(u.corners.top_right)
            .pl(u.p(14.))
            .pr(u.p(16.))
            .when(ext.hidden, |d| d.child(self.sidebar_toggle(u, cx)));
        for (back, icon, title) in [
            (true, "left", "Back  ·  Alt ←"),
            (false, "right", "Forward  ·  Alt →"),
        ] {
            if ext.catalog.can_navigate(back) {
                bar = bar.child(
                    u.button(format!("extension-{icon}"), icon, cx, move |s, _| {
                        s.ui.extensions.navigate(back)
                    })
                    .aria_label(title)
                    .tooltip(u.hint(title)),
                );
            } else {
                bar = bar.child(
                    row()
                        .size(u.p(32.))
                        .justify_center()
                        .child(u.icon(icon, 18.).opacity(0.35)),
                );
            }
        }
        let empty = ext.catalog.rows.is_empty();
        bar.child(
            chrome::drag_region()
                .flex()
                .items_center()
                .min_w_0()
                .pl(u.p(14.))
                .gap(u.p(8.))
                .child(
                    u.label(
                        if empty {
                            "Extensions".into()
                        } else {
                            ext.catalog.item().id.clone()
                        },
                        13.,
                        u.text_secondary,
                    )
                    .font_weight(FontWeight::MEDIUM),
                )
                .child(space())
                .when(ext.copied, |d| {
                    d.child(
                        u.label("Copied", 12.5, u.status_success)
                            .flex_none()
                            .mr(u.p(8.)),
                    )
                }),
        )
        .when(!empty, |d| {
            d.child(
                u.button("extension-share", "copy", cx, |s, cx| {
                    s.extension_action(Action::CopyId, cx)
                })
                .aria_label("Copy extension ID")
                .tooltip(u.hint("Copy extension ID")),
            )
            .child(
                u.button("extension-detail-actions", "more", cx, |s, _| {
                    s.ui.extensions.show_menu(Menu::Manage)
                })
                .aria_label("Manage extension")
                .tooltip(u.hint("Manage extension  ·  Enter")),
            )
        })
    }

    pub(super) fn detail_button(
        &self,
        u: &Ui,
        action: Action,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let ext = &self.ui.extensions;
        let focused = ext.action == Some(action);
        let fixed = matches!(action, Action::Cancel | Action::Retry | Action::Dismiss);
        let primary = matches!(action, Action::Change(c) if ext.catalog.item().primary(c));
        u.choice(
            format!("detail-{}-{action:?}", ext.catalog.item().id),
            primary.then(|| u.select()),
            cx,
            move |s, cx| s.extension_action(action, cx),
        )
        .aria_label(label)
        .role(gpui::Role::Button)
        .when(focused && !fixed, |d| d.anchor_scroll(ext.anchor.clone()))
        .when(focused, |d| {
            d.bg(u.select()).shadow(vec![gpui::BoxShadow {
                color: u.border_focus,
                offset: gpui::point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: false,
            }])
        })
    }

    fn extension_actions(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let mut actions = row().flex_none().gap(u.p(10.)).flex_wrap();
        if !ext.worker.idle() {
            return actions;
        }
        for &change in &ext.catalog.item().changes {
            let label = change.label();
            let tip = format!("{label} {} for all projects", ext.catalog.item().name);
            let button = self
                .detail_button(u, Action::Change(change), label, cx)
                .tooltip(u.hint(tip))
                .aria_label(format!("{label} {}", ext.catalog.item().name));
            if ext.catalog.item().primary(change) {
                let fill = u.color(0x1169d3, 0x0865d1);
                actions = actions.child(
                    button
                        .flex_none()
                        .justify_center()
                        .rounded_full()
                        .bg(fill)
                        .h(u.p(34. * u.type_scale))
                        .px(u.p(19.))
                        .gap(u.p(7.))
                        .when(change.downloads(), |d| {
                            d.child(u.mark("downloads", 15., gpui::white()))
                        })
                        .child(
                            u.label(label, 13.5, gpui::white())
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                );
            } else {
                actions = actions.child(chip(u, button, label, false).h(u.p(32. * u.type_scale)));
            }
        }
        actions
    }

    fn extension_hero(&self, u: &Ui, width: f32, pad: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let model = &ext.catalog;
        let item = model.item();
        let compact = width < 687. * u.type_scale;
        let (_, dark, light) = identity(&item.id);
        let tint = u.color(dark, light);
        let inline = !compact
            && item.name.chars().count() <= 23
            && item.changes.len() <= 2
            && (!item.installed || width >= 830. * u.type_scale);
        let mut copy = col().flex_1().gap(u.p(5.)).child(
            paragraph(u, item.name.clone())
                .text_size(u.p(if compact { 22. } else { 28. } * u.type_scale))
                .line_height(u.p(if compact { 29. } else { 35. } * u.type_scale))
                .font_weight(FontWeight::BOLD)
                .text_color(u.text_primary),
        );
        if let Some(l) = model.listing() {
            let byline = format!(
                "{}  ·  {}  ·  v{}",
                l.metadata.author, l.metadata.category, l.metadata.version
            );
            copy = copy.child(paragraph(u, byline).text_size(u.p(13.5 * u.type_scale)));
        }
        let mut hero = col()
            .flex_none()
            .bg(material(u, tint, if u.light() { 0.095 } else { 0.155 }))
            .pt(u.p(if compact { 18. } else { 25. }))
            .pb(u.p(if compact { 16. } else { 20. }))
            .px(u.p(pad))
            .child(
                row()
                    .gap(u.p(if compact { 11. } else { 17. }))
                    .child(artwork(u, &item.id, if compact { 76. } else { 114. }))
                    .child(copy)
                    .when(inline, |d| d.child(self.extension_actions(u, cx))),
            );
        if let Some(l) = model.listing() {
            hero = hero.child(
                paragraph(u, l.metadata.description.clone())
                    .mt(u.p(13.))
                    .text_size(u.p(15. * u.type_scale))
                    .line_height(u.p(23. * u.type_scale))
                    .text_color(u.ink()),
            );
        }
        if item.installed {
            let reason = if item.damaged && item.download().is_none() {
                "The local package is damaged. Uninstall to remove it.".into()
            } else if item.damaged && item.download() == Some(Change::Update) {
                "The local package is damaged. Update or remove it before use.".into()
            } else if item.damaged {
                "The local package is damaged. Repair or remove it before use.".into()
            } else if let Some(l) = model.listing().filter(|l| !l.compatible()) {
                format!(
                    "Installed version requires FORGE {} or newer.",
                    l.metadata.min_forge
                )
            } else if item.retired {
                format!(
                    "{} locally. This extension has left the catalog.",
                    item.status()
                )
            } else {
                format!("{} for all projects", item.status())
            };
            let color = if item.damaged {
                u.status_warning
            } else if item.enabled {
                u.status_success
            } else {
                u.text_secondary
            };
            hero = hero.child(
                row()
                    .mt(u.p(11.))
                    .gap(u.p(8.))
                    .child(u.dot(7., color))
                    .child(
                        paragraph(u, reason)
                            .flex_1()
                            .text_size(u.p(13. * u.type_scale))
                            .text_color(color),
                    ),
            );
        }
        if let Some(next) = model.entry().and_then(|e| e.latest()) {
            if item.download() == Some(Change::Update) {
                hero = hero.child(
                    paragraph(u, format!("Update available · v{}", next.metadata.version))
                        .text_color(u.active())
                        .mt(u.p(6.)),
                );
            } else if !next.compatible() && (!item.installed || model.listing() != Some(next)) {
                hero = hero.child(
                    paragraph(
                        u,
                        format!(
                            "v{} requires FORGE {} or newer.",
                            next.metadata.version, next.metadata.min_forge
                        ),
                    )
                    .text_color(u.status_warning)
                    .mt(u.p(6.)),
                );
            }
        }
        if !inline && !item.changes.is_empty() && ext.worker.idle() {
            hero = hero.child(self.extension_actions(u, cx).mt(u.p(15.)));
        }
        hero
    }

    fn extension_tabs(
        &self,
        u: &Ui,
        width: f32,
        pad: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let span = (width - 2. * pad).min(356. * u.type_scale);
        segments(
            u,
            "extension-tabs",
            span,
            Section::ALL.map(|s| (s, s.name())),
            self.ui.extensions.section,
            cx,
            Extensions::section,
        )
        .ml(u.p(pad))
        .mt(u.p(16.))
        .mb(u.p(20.))
    }

    fn extension_aside(&self, u: &Ui, wide: bool, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let scale = u.type_scale;
        let mut side = col()
            .flex_none()
            .gap(u.p(21.))
            .when(wide, |d| d.w(u.p(INSPECTOR_WIDTH * scale)).self_start());
        if let Some(l) = ext.catalog.listing() {
            let mut package = detail_group_surface(u).py(u.p(3.));
            for (index, (name, value)) in [
                ("Version", l.metadata.version.to_string()),
                ("Requires", format!("FORGE {}+", l.metadata.min_forge)),
                ("Download", format!("{:.1} KiB", l.bytes as f64 / 1024.)),
                ("License", l.metadata.license.clone()),
            ]
            .into_iter()
            .enumerate()
            {
                if index != 0 {
                    package = package.child(detail_row_divider(u, 14.));
                }
                package = package.child(
                    row()
                        .h(u.p(32. * scale))
                        .px(u.p(14.))
                        .gap(u.p(10.))
                        .child(u.label(name, 13., u.text_secondary).flex_none())
                        .child(space())
                        .child(
                            u.label(value.clone(), 13., u.text_primary)
                                .font_weight(FontWeight::MEDIUM)
                                .text_right()
                                .id(format!("extension-info-{name}"))
                                .tooltip(u.hint(value)),
                        ),
                );
            }
            package = package.child(detail_row_divider(u, 14.)).child(
                self.detail_button(u, Action::CopyDigest, "Copy SHA-256", cx)
                    .h(u.p(34. * scale))
                    .mx(u.p(4.))
                    .px(u.p(10.))
                    .gap(u.p(8.))
                    .tooltip(u.hint("Copy the package’s SHA-256 digest"))
                    .child(u.label("SHA-256", 13., u.text_secondary).flex_none())
                    .child(space())
                    .child(
                        u.label(format!("{}…", &l.sha256[..10]), 12., u.ink())
                            .font_family("JetBrains Mono")
                            .text_right(),
                    )
                    .child(u.mark("copy", 14., u.active())),
            );
            side = side.child(detail_group(u, "Package", package));
        }
        let mut links = detail_group_surface(u).py(u.p(3.));
        for (index, (link, icon)) in [
            (Action::Source, "code"),
            (Action::Contribute, "book"),
            (Action::Suggest, "chat-text"),
        ]
        .into_iter()
        .enumerate()
        {
            if index != 0 {
                links = links.child(detail_row_divider(u, 40.));
            }
            let name = link.resource();
            let url = link.url(ext.catalog.listing());
            links = links.child(
                self.detail_button(u, link, name, cx)
                    .role(gpui::Role::Link)
                    .aria_description(url.clone())
                    .tooltip(u.hint(url))
                    .h(u.p(39. * scale))
                    .mx(u.p(4.))
                    .px(u.p(10.))
                    .gap(u.p(10.))
                    .child(u.mark(icon, 16., u.active()))
                    .child(
                        u.label(name, 13.5, u.text_primary)
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(space())
                    .child(u.mark("arrow-out", 14., u.text_secondary)),
            );
        }
        side.child(detail_group(u, "GitHub", links))
    }

    fn extension_overview(&self, u: &Ui, l: &Listing, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let title = if ext.active().is_some() {
            "Explore contents"
        } else {
            "View contents"
        };
        let mut guide = detail_group_surface(u);
        let mut prose = col().px(u.p(16.)).py(u.p(15.)).gap(u.p(11.));
        for block in l.metadata.readme.split("\n\n").map(str::trim) {
            if !block.is_empty() {
                prose = prose.child(paragraph(u, block.to_owned()).text_color(u.ink()));
            }
        }
        guide = guide.child(prose).child(detail_row_divider(u, 14.)).child(
            self.detail_button(u, Action::Contents, title, cx)
                .mx(u.p(4.))
                .my(u.p(4.))
                .px(u.p(10.))
                .py(u.p(9.))
                .gap(u.p(11.))
                .tooltip(u.hint("See all snippets, file templates and Assistant prompts"))
                .child(
                    row()
                        .size(u.p(34.))
                        .flex_none()
                        .rounded(u.p(8.))
                        .justify_center()
                        .bg(u.active().opacity(if u.light() { 0.09 } else { 0.14 }))
                        .child(u.mark("package", 18., u.active())),
                )
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(2.))
                        .child(
                            u.label(title, 14., u.text_primary)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            paragraph(u, ext.catalog.item().summary.clone())
                                .text_size(u.p(13. * u.type_scale))
                                .line_height(u.p(18. * u.type_scale)),
                        ),
                )
                .child(u.mark("right", 15., u.text_secondary)),
        );
        let mut main = col()
            .gap(u.p(21.))
            .child(detail_group(u, "Getting started", guide));
        if let Some(content) = ext.example() {
            main = main.child(self.extension_example(u, width, content, cx));
        }
        main
    }

    pub(super) fn content_controls(&self, u: &Ui, content: Content, cx: &mut Context<Self>) -> Div {
        row()
            .gap(u.p(7.))
            .flex_none()
            .child(
                self.detail_button(u, Action::Copy(content), "Copy to clipboard", cx)
                    .tooltip(u.hint("Copy to clipboard"))
                    .size(u.p(28.))
                    .justify_center()
                    .child(u.mark("copy", 15., u.text_secondary)),
            )
            .child(
                chip(
                    u,
                    self.detail_button(u, Action::Open(content), content.hint(), cx),
                    content.label(),
                    true,
                )
                .tooltip(u.hint(content.hint())),
            )
    }

    fn extension_contents(&self, u: &Ui, l: &Listing, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let active = ext.active().is_some();
        let mut body = col().gap(u.p(10.));
        if !active {
            let note = match ext.catalog.item().download() {
                Some(Change::Install) => "Install this extension to use its contents.",
                Some(Change::Repair) => "Repair the damaged extension to restore its contents.",
                _ if ext.catalog.item().changes.contains(&Change::Enable) => {
                    "Enable this extension to use its contents."
                }
                _ => "Contents are unavailable in this profile.",
            };
            body = body.child(paragraph(u, note));
        }
        for content in Content::all(l) {
            let (title, detail, heading_text, help) = match content {
                Content::Snippet(i) => {
                    let s = &l.snippets[i];
                    (
                        &s.title,
                        format!("{}  ·  {}", s.prefix, s.language),
                        (i == 0).then_some("Code snippets"),
                        "Type a prefix in a matching file and press Ctrl Space. Press Enter to insert the snippet.",
                    )
                }
                Content::Template(i) => {
                    let t = &l.templates[i];
                    (
                        &t.title,
                        t.name.clone(),
                        (i == 0).then_some("File templates"),
                        if self.workspace.root.is_some() {
                            "Open a new scratch tab. Use Save As to create a file in your project."
                        } else {
                            "Scratch tabs stay in memory in the sample. Open a project first to save files."
                        },
                    )
                }
                Content::Prompt(i) => (
                    &l.prompts[i],
                    String::new(),
                    (i == 0).then_some("Assistant prompts"),
                    "Start an editable draft. Existing drafts stay in their chats. You choose when to send.",
                ),
            };
            if let Some(heading_text) = heading_text {
                body = body
                    .child(heading(u, heading_text).mt(u.p(6.)))
                    .child(paragraph(u, help).text_size(u.p(13. * u.type_scale)));
            }
            body = body
                .child(
                    row()
                        .flex_none()
                        .py(u.p(5.))
                        .gap(u.p(10.))
                        .child(
                            col()
                                .flex_1()
                                .child(
                                    paragraph(u, title.clone())
                                        .text_color(u.text_primary)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .when(!detail.is_empty(), |d| {
                                    d.child(
                                        paragraph(u, detail)
                                            .font_family("JetBrains Mono")
                                            .text_size(u.p(12.5 * u.type_scale))
                                            .text_color(u.active()),
                                    )
                                }),
                        )
                        .when(active, |d| d.child(self.content_controls(u, content, cx))),
                )
                .child(u.line());
        }
        body
    }

    fn extension_section(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let Some(l) = ext.catalog.listing() else {
            return col().child(heading(u, "Unreadable installation"))
                .child(paragraph(u, "The local manifest is damaged and no catalog entry is available. Uninstall to remove its saved data."));
        };
        match ext.section {
            Section::Overview => self.extension_overview(u, l, width, cx),
            Section::Contents => self.extension_contents(u, l, cx),
            Section::Changelog => {
                let mut body = col().gap(u.p(14.));
                if let Some(next) = ext.catalog.entry().and_then(|e| e.latest())
                    && next.metadata.version > l.metadata.version
                {
                    body = body
                        .child(heading(
                            u,
                            format!("v{}  ·  Available", next.metadata.version),
                        ))
                        .child(paragraph(u, next.metadata.changelog.clone()))
                        .child(u.line());
                }
                body.child(heading(u, format!("v{}", l.metadata.version)))
                    .child(paragraph(u, l.metadata.changelog.clone()))
            }
        }
    }

    fn extension_status(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let worker = &ext.worker;
        let mut bar = row()
            .flex_none()
            .gap(u.p(9.))
            .px(u.p(18.))
            .py(u.p(9.))
            .border_b_1()
            .border_color(u.hairline());
        let (icon, ink, text) = if let Some(progress) = &worker.busy {
            ("refresh", u.active(), progress.clone())
        } else if let Some(notice) = &worker.notice {
            if notice.warning {
                ("warning", u.status_warning, notice.text.clone())
            } else {
                ("success", u.status_success, notice.text.clone())
            }
        } else {
            return div();
        };
        bar = bar
            .bg(ink.opacity(0.07))
            .child(u.mark(icon, 17., ink))
            .child(
                paragraph(u, text)
                    .flex_1()
                    .text_size(u.p(13. * u.type_scale))
                    .text_color(u.text_primary),
            );
        if worker.cancel.is_some() {
            bar = bar.child(chip(
                u,
                self.detail_button(u, Action::Cancel, "Cancel download", cx),
                "Cancel",
                true,
            ));
        }
        if let Some(notice) = &worker.notice {
            if let Some(op) = &notice.retry {
                let label = match op {
                    Operation::Refresh => "Refresh",
                    Operation::Reload => "Reload",
                    _ => "Retry",
                };
                bar = bar.child(chip(
                    u,
                    self.detail_button(u, Action::Retry, label, cx),
                    label,
                    true,
                ));
            }
            bar = bar.child(
                self.detail_button(u, Action::Dismiss, "Dismiss", cx)
                    .size(u.p(24.))
                    .flex_none()
                    .justify_center()
                    .tooltip(u.hint("Dismiss"))
                    .child(u.icon("close", 14.)),
            );
        }
        bar
    }

    pub(super) fn extension_details(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let pad = if width < 690. * u.type_scale {
            23.
        } else {
            38.
        };
        let mut panel = col().flex_1().h_full().bg(u.bg_canvas)
            .rounded_br(u.corners.bottom_right).rounded_tr(u.corners.top_right)
            .child(self.extension_toolbar(u, cx))
            .when(ext.worker.busy.is_some() || ext.worker.notice.is_some(), |d| d.child(self.extension_status(u, cx)))
            .when(ext.preferences.failed, |d| d.child(
                paragraph(u, "Cannot save the view for this project. Your installed extensions are unaffected.")
                    .mx(u.p(pad)).my(u.p(10.)).text_color(u.status_warning)));
        if ext.catalog.rows.is_empty() {
            return panel.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(u.p(10.))
                    .child(u.mark("extensions", 38., u.text_muted))
                    .child(heading(u, "No matching extensions"))
                    .child(
                        u.hit("extension-clear", cx, |s, _| s.ui.extensions.clear())
                            .px(u.p(10.))
                            .py(u.p(7.))
                            .child(u.label("Clear search and filters", 14., u.active())),
                    ),
            );
        }
        let scroll = &ext.details;
        let inner = width - 2. * pad;
        let wide = inner >= 705. * u.type_scale;
        let has_tabs = ext.catalog.listing().is_some();
        let main_width = if wide {
            inner - DETAIL_COLUMN_GAP - INSPECTOR_WIDTH * u.type_scale
        } else {
            inner
        };
        let body = div()
            .flex()
            .flex_none()
            .gap(u.p(if wide { DETAIL_COLUMN_GAP } else { 22. }))
            .pb(u.p(30.))
            .px(u.p(pad))
            .when(!has_tabs, |d| d.pt(u.p(20.)))
            .when(!wide, |d| d.flex_col())
            .child(
                self.extension_section(u, main_width, cx)
                    .id("extension-panel")
                    .role(gpui::Role::TabPanel)
                    .aria_label(ext.section.name())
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
            .when(has_tabs, |d| {
                d.child(self.extension_tabs(u, width, pad, cx))
            })
            .child(body);
        panel = panel.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(content)
                .child(Scrollbar::vertical(scroll)),
        );
        panel
    }
}
