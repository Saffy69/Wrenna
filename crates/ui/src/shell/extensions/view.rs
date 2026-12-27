use super::*;
use gpui::{AssetSource, DevicePixels, RenderImage, SvgSize};
use std::{cell::RefCell, collections::HashMap};

/// GPUI's default path loader rasterizes at the intrinsic size. Use the
/// destination pixel grid for these small, full-color drawings instead.
#[derive(Default)]
pub(super) struct ArtworkCache {
    pub scale: f32,
    images: RefCell<HashMap<(&'static str, i32), Arc<RenderImage>>>,
}

impl ArtworkCache {
    pub(super) fn icon(&self, path: &'static str, size: Pixels, cx: &App) -> gpui::Img {
        let pixels = (f32::from(size) * self.scale).round() as i32;
        let mut images = self.images.borrow_mut();
        let image = images.entry((path, pixels)).or_insert_with(|| {
            let renderer = cx.svg_renderer();
            let bytes = Artwork.load(path).unwrap().expect("bundled extension icon");
            let svg = renderer.parse_svg(&bytes).expect("valid extension icon");
            let edge = DevicePixels(pixels);
            renderer
                .render_parsed(&svg, SvgSize::ExactSize(gpui::size(edge, edge)))
                .expect("valid extension icon size")
        });
        img(image.clone()).size(size.round()).flex_none()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub rail: f32,
    pub catalog: f32,
    pub details: f32,
}

impl Layout {
    pub(super) fn new(width: f32, hidden: bool) -> Self {
        let rail = if width < 1110. { 74. } else { 84. };
        let catalog = if hidden {
            0.
        } else {
            (width * 0.297).clamp(292., 380.)
        };
        Self {
            rail,
            catalog,
            details: width - rail - catalog,
        }
    }
}

pub(super) fn chip(
    u: &Ui,
    button: gpui::Stateful<Div>,
    label: &'static str,
    small: bool,
) -> gpui::Stateful<Div> {
    button
        .flex_none()
        .justify_center()
        .h(u.p(if small { 24. } else { 29. } * u.type_scale))
        .px(u.p(if small { 8. } else { 13. }))
        .rounded(u.p(7.))
        .border_1()
        .border_color(u.text_muted.opacity(if u.light() { 0.27 } else { 0.28 }))
        .bg(u.bg_elevated)
        .when(u.light(), |d| d.shadow_sm())
        .child(
            u.label(label, if small { 12. } else { 13. }, u.text_primary)
                .font_weight(FontWeight::MEDIUM),
        )
}

pub(super) fn star(u: &Ui, size: f32) -> gpui::Svg {
    u.icon("rating", size)
        .text_color(u.color(0xffba37, 0xe7980b))
}

impl ForgeShell {
    pub(in crate::shell) fn extensions_workspace(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let layout = Layout::new(u.width, ext.hidden);
        row()
            .relative()
            .size_full()
            .child(self.extension_rail(u, layout.rail, cx))
            .when(!ext.hidden, |d| {
                d.child(self.extension_catalog(u, layout.catalog, cx))
            })
            .child(self.extension_details(u, layout.details, cx))
            .when_some(ext.menu, |d, menu| {
                d.child(self.extension_menu(u, layout, menu, cx))
            })
    }

    fn extension_rail(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let compact = u.height < 700.;
        let mut rail = col()
            .flex_none()
            .w(u.p(width))
            .h_full()
            .items_center()
            .bg(u.bg_rail)
            .rounded_tl(u.corners.top_left)
            .rounded_bl(u.corners.bottom_left)
            .border_r_1()
            .border_color(u.border_subtle)
            .child(row().flex_none().h(u.p(52.)).child(self.traffic(u, cx)))
            .child(
                u.hit("extensions-brand", cx, |s, _| s.open(Some(Sheet::Palette)))
                    .mt(u.p(if compact { 0. } else { 10. }))
                    .size(u.p(42.))
                    .justify_center()
                    .aria_label("Command palette")
                    .tooltip(u.hint("Command palette  ·  Ctrl K"))
                    .child(u.icon("forge", 30.)),
            )
            .child(div().h(u.p(if compact { 9. } else { 29. })).flex_none());
        for (icon, label, view, command) in chrome::NAV {
            let active = view == View::Extensions;
            rail = rail.child(
                u.choice(command, active.then(|| u.select()), cx, move |s, cx| {
                    if active {
                        s.ui.extensions.find();
                    } else {
                        s.run_command(command, cx);
                    }
                })
                .aria_label(label)
                .aria_selected(active)
                .tooltip(u.hint(if active {
                    "Search extensions  ·  Ctrl F"
                } else {
                    label
                }))
                .flex_none()
                .justify_center()
                .w(u.p(46.))
                .h(u.p(42.))
                .rounded(u.p(12.))
                .mb(u.p(if compact { 5. } else { 11. }))
                .child(
                    u.icon(if active { "extensions-fill" } else { icon }, 24.)
                        .text_color(if active { u.active() } else { u.text_secondary }),
                ),
            );
        }
        rail.child(chrome::drag_region().w_full().h_auto())
            .child(
                u.button("extension-notes", "bell", cx, |s, _| {
                    s.open(Some(Sheet::Notifications))
                })
                .size(u.p(42.))
                .aria_label("Notifications")
                .tooltip(u.hint("Notifications")),
            )
            .child(
                u.button("extension-settings", "settings", cx, |s, cx| {
                    s.run_command("env.settings", cx)
                })
                .size(u.p(42.))
                .mt(u.p(8.))
                .aria_label("Settings")
                .tooltip(u.hint("Settings  ·  Ctrl ,")),
            )
            .child(
                u.hit("extension-profile", cx, |s, _| s.open(Some(Sheet::Profile)))
                    .size(u.p(42.))
                    .justify_center()
                    .mt(u.p(17.))
                    .mb(u.p(20.))
                    .aria_label("Profile")
                    .tooltip(u.hint("Profile"))
                    .child(self.profile_badge(u, 33.)),
            )
    }

    fn extension_search(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let filtered = ext.catalog.filter != Filter::All;
        let mut field = row()
            .flex_1()
            .min_w_0()
            .capture_action(cx.listener(|s, _: &MoveDown, _, cx| {
                s.ui.extensions.move_selection("down");
                cx.stop_propagation();
                cx.notify();
            }))
            .capture_action(cx.listener(|s, _: &MoveUp, _, cx| {
                s.ui.extensions.move_selection("up");
                cx.stop_propagation();
                cx.notify();
            }))
            .capture_action(cx.listener(|s, _: &Search, _, cx| {
                s.ui.extensions.find();
                cx.stop_propagation();
                cx.notify();
            }))
            .capture_action(cx.listener(|s, _: &Escape, _, cx| {
                s.ui.extensions.escape();
                cx.stop_propagation();
                cx.notify();
            }));
        if let Some(input) = &ext.input {
            field = field.child(
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .aria_label("Search extensions")
                    .text_size(u.p(13. * u.type_scale))
                    .h(u.p(30. * u.type_scale))
                    .px_0()
                    .py_0(),
            );
        }
        row()
            .flex_none()
            .mx(u.p(19.))
            .mb(u.p(19.))
            .h(u.p(35. * u.type_scale))
            .rounded(u.p(9.))
            .bg(u.bg_elevated)
            .border_1()
            .border_color(if ext.searching {
                u.border_focus
            } else {
                u.text_muted.opacity(0.31)
            })
            .pl(u.p(3.))
            .pr(u.p(6.))
            .gap(u.p(2.))
            .child(
                u.hit("extension-find", cx, |s, _| s.ui.extensions.find())
                    .aria_label("Search extensions")
                    .tooltip(u.hint("Search extensions  ·  Ctrl F"))
                    .size(u.p(28.))
                    .flex_none()
                    .justify_center()
                    .child(u.mark("search", 16., u.text_muted)),
            )
            .child(field)
            .when(!ext.catalog.query.is_empty(), |d| {
                d.child(
                    u.hit("clear-extension-query", cx, |s, _| {
                        let ext = &mut s.ui.extensions;
                        ext.refine(ext.catalog.filter, String::new());
                        ext.find();
                    })
                    .size(u.p(23.))
                    .justify_center()
                    .flex_none()
                    .aria_label("Clear search")
                    .tooltip(u.hint("Clear search"))
                    .child(u.icon("close", 14.)),
                )
            })
            .child(
                u.choice(
                    "extension-filter",
                    filtered.then(|| u.select()),
                    cx,
                    |s, _| s.ui.extensions.show_menu(Menu::Filters),
                )
                .size(u.p(27.))
                .flex_none()
                .justify_center()
                .aria_label("Filter extensions")
                .aria_selected(filtered)
                .tooltip(u.hint(format!(
                    "Filter extensions  ·  {}  ·  Alt F",
                    ext.catalog.filter.label()
                )))
                .child(u.mark(
                    "filter",
                    17.,
                    if filtered {
                        u.active()
                    } else {
                        u.text_secondary
                    },
                )),
            )
    }

    fn extension_catalog(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let model = &ext.catalog;
        let rows = model.rows();
        let mut list = col()
            .id("extension-list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&ext.list);
        for (index, &row) in rows.iter().enumerate() {
            list = match row {
                Row::Heading(g, count) => list.child(self.extension_heading(u, g, count, cx)),
                Row::Item(g, i) => {
                    let end = matches!(rows.get(index + 1), Some(Row::Heading(..)));
                    list.child(
                        self.extension_item(u, width, g, i, cx)
                            .when(end, |d| d.mb(u.p(-6.))),
                    )
                }
            };
        }
        if rows.is_empty() {
            list = list.child(
                col()
                    .items_center()
                    .mt(u.p(45.))
                    .gap(u.p(9.))
                    .child(u.mark("search", 27., u.text_muted))
                    .child(u.title(if model.query.trim().is_empty() {
                        "No extensions in this filter"
                    } else {
                        "No matching extensions"
                    }))
                    .child(
                        u.hit("reset-extensions", cx, |s, _| s.ui.extensions.clear())
                            .px(u.p(10.))
                            .h(u.p(32.))
                            .child(u.label("Show all extensions", 13., u.active())),
                    ),
            );
        }
        col()
            .flex_none()
            .w(u.p(width))
            .h_full()
            .bg(u.bg_surface)
            .border_r_1()
            .border_color(u.border_subtle)
            .child(
                row()
                    .flex_none()
                    .h(u.p(64.))
                    .pl(u.p(23.))
                    .pr(u.p(14.))
                    .gap(u.p(3.))
                    .child(
                        chrome::drag_region().flex().min_w_0().items_center().child(
                            u.label("Extensions", 18., u.text_primary)
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                    )
                    .child(
                        u.button("extension-reset", "refresh", cx, |s, _| {
                            s.ui.extensions.clear()
                        })
                        .aria_label("Reset catalog view")
                        .tooltip(u.hint("Show all extensions and reset groups")),
                    )
                    .child(
                        u.button("extension-options", "more", cx, |s, _| {
                            s.ui.extensions.show_menu(Menu::Catalog)
                        })
                        .aria_label("Catalog actions")
                        .tooltip(u.hint("Catalog actions")),
                    )
                    .child(self.sidebar_toggle(u, cx)),
            )
            .child(self.extension_search(u, cx))
            .when(model.filter != Filter::All, |d| {
                d.child(
                    row().px(u.p(19.)).pb(u.p(12.)).flex_none().child(
                        u.hit("clear-extension-filter", cx, |s, _| {
                            let ext = &mut s.ui.extensions;
                            ext.refine(Filter::All, ext.catalog.query.clone());
                        })
                        .aria_label("Clear filter")
                        .bg(u.select())
                        .gap(u.p(8.))
                        .px(u.p(10.))
                        .h(u.p(25.))
                        .child(u.label(model.filter.label(), 12.5, u.active()))
                        .child(u.mark("close", 12., u.active())),
                    ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(list)
                    .child(Scrollbar::vertical(&ext.list)),
            )
    }

    fn extension_heading(
        &self,
        u: &Ui,
        group: Group,
        count: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let ext = &self.ui.extensions;
        let open = ext.catalog.expanded[group as usize];
        let label = group.label();
        let focused = ext.heading == Some(group);
        u.hit(format!("extension-group-{label}"), cx, move |s, _| {
            s.ui.extensions.toggle_group(group)
        })
        .flex_none()
        .rounded_none()
        .h(u.p(if open && group == Group::Recommended {
            35.
        } else {
            40.
        }))
        .pl(u.p(20.))
        .pr(u.p(23.))
        .gap(u.p(11.))
        .border_t_1()
        .border_color(u.border_subtle)
        .aria_label(format!("{label}, {count}"))
        .aria_expanded(open)
        .when(focused, |d| d.bg(u.hover()))
        .child(u.mark(if open { "down" } else { "right" }, 13., u.text_muted))
        .child(
            u.label(
                label,
                13.,
                if focused {
                    u.active()
                } else {
                    u.text_secondary
                },
            )
            .font_weight(FontWeight::SEMIBOLD),
        )
        .child(space())
        .child(
            row()
                .w(u.p(34.))
                .h(u.p(20.))
                .justify_center()
                .rounded_full()
                .bg(u
                    .text_primary
                    .opacity(if u.light() { 0.045 } else { 0.065 }))
                .child(
                    u.label(count.to_string(), 12., u.text_secondary)
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        )
    }

    fn extension_item(
        &self,
        u: &Ui,
        width: f32,
        group: Group,
        i: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let model = &self.ui.extensions.catalog;
        let listing = LISTINGS[i];
        let active = model.group == group && model.selected() == i;
        let available = group != Group::Installed;
        let compact = width < 355. * u.type_scale;
        let disabled = model.installed[i].is_some_and(|s| !s.enabled);
        let id = format!("extension-{}-{i}", group.label());
        let action = if available {
            let (label, change) = if group == Group::Updates {
                ("Update", Change::Update)
            } else {
                ("Install", Change::Install)
            };
            let tip = format!("{label} {} in the local preview", listing.name);
            chip(
                u,
                u.hit(format!("{id}-action"), cx, move |s, cx| {
                    s.change_extension(i, change, cx)
                }),
                label,
                true,
            )
            .aria_label(tip.clone())
            .tooltip(u.hint(tip))
            .min_w(u.p(60.))
        } else {
            let tip = format!("Manage {}", listing.name);
            u.hit(format!("{id}-manage"), cx, move |s, _| {
                s.ui.extensions.select(group, i);
                s.ui.extensions.show_menu(Menu::Manage);
            })
            .aria_label(tip.clone())
            .tooltip(u.hint(tip))
            .flex_none()
            .size(u.p(26.))
            .justify_center()
            .child(u.mark("settings", 16., u.text_secondary))
        };
        let line = u.p(21. * u.type_scale);
        let content = col()
            .flex_1()
            .child(
                row()
                    .h(line)
                    .child(
                        u.label(listing.name, 14., u.text_primary)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(space())
                    .when(available && !compact, |d| {
                        d.child(
                            row()
                                .flex_none()
                                .gap(u.p(5.))
                                .mr(u.p(13.))
                                .child(star(u, 12.))
                                .child(
                                    u.label(listing.rating, 11.75, u.text_secondary)
                                        .font_weight(FontWeight::MEDIUM),
                                ),
                        )
                    }),
            )
            .child(
                row()
                    .h(line)
                    .child(u.label(listing.subtitle, 12.5, u.text_secondary)),
            )
            .child(
                row()
                    .h(line)
                    .gap(u.p(7.))
                    .child(
                        u.label(listing.publisher, 12., u.text_muted)
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .when(listing.verified, |d| {
                        d.child(u.mark("success", 13., u.active()))
                    })
                    .when(disabled, |d| {
                        d.child(u.label("Disabled", 12., u.text_secondary))
                    })
                    .child(space())
                    .child(action),
            );
        let h = (if available { 85. } else { 83. }) * u.type_scale.max(1.);
        let pad = if compact { 9. } else { 16. };
        row()
            .flex_none()
            .px(u.p(if compact { 8. } else { 11. }))
            .h(u.p(h))
            .child(
                u.choice(id, active.then(|| u.select()), cx, move |s, _| {
                    s.ui.extensions.select(group, i)
                })
                .flex_1()
                .min_w_0()
                .rounded(u.p(11.))
                .h(u.p(77. * u.type_scale.max(1.)))
                .pl(u.p(pad))
                .pr(u.p(if !available { pad - 3. } else { pad }))
                .gap(u.p(pad - 1.))
                .aria_label(listing.name)
                .aria_selected(active)
                .when(compact, |d| {
                    d.tooltip(u.hint(format!("{}  ·  {}", listing.name, listing.subtitle)))
                })
                .child(
                    self.ui
                        .extensions
                        .artwork
                        .icon(listing.icon, u.p(if compact { 39. } else { 44. }), cx)
                        .when(disabled, |d| d.opacity(0.55)),
                )
                .child(content),
            )
    }
}
