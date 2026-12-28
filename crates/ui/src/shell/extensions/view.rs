use super::*;
use forge_extensions::CatalogSource;
use gpui::{ObjectFit, StyledImage, linear_color_stop, linear_gradient};
use gpui_component::{VirtualListScrollHandle, v_virtual_list};
use std::rc::Rc;

/// Measure only when groups or typography change. GPUI materializes just the
/// visible rows, even for a full 256-package catalog plus retired pins.
pub(super) struct List {
    pub handle: VirtualListScrollHandle,
    sizes: Rc<Vec<gpui::Size<Pixels>>>,
    measured: (u64, Pixels, Pixels),
}

impl Default for List {
    fn default() -> Self {
        Self {
            handle: VirtualListScrollHandle::new(),
            sizes: Default::default(),
            measured: Default::default(),
        }
    }
}

impl List {
    pub fn prepare(&mut self, u: &Ui, catalog: &Catalog) {
        let heading = heading_height(u);
        let item = u.p(item_height(u));
        let key = (catalog.revision, heading, item);
        if key != self.measured {
            self.measured = key;
            self.sizes = Rc::new(
                catalog
                    .rows
                    .iter()
                    .map(|row| {
                        let height = if matches!(row, Row::Heading(..)) {
                            heading
                        } else {
                            item
                        };
                        gpui::size(px(0.), height)
                    })
                    .collect(),
            );
        }
    }
}

fn heading_height(u: &Ui) -> Pixels {
    u.p(34. * u.type_scale)
}

fn item_height(u: &Ui) -> f32 {
    64. * u.type_scale.max(1.)
}

/// Only compiled artwork is supported. Names and categories in a catalog are
/// display data, and new entries use the neutral icon until one ships in Wrenna.
pub(super) fn identity(id: &str) -> (&'static str, u32, u32) {
    match id {
        "forge.css-layout" => ("forge.css-layout.png", 0xaf9ef2, 0x633eaa),
        "forge.go-services" => ("forge.go-services.png", 0x75d1e5, 0x176a81),
        "forge.javascript-collections" => ("forge.javascript-collections.png", 0xf0c85e, 0x8c5f13),
        "forge.markdown-team" => ("forge.markdown-team.png", 0x9bd2a4, 0x286540),
        "forge.python-data" => ("forge.python-data.png", 0x80c3ff, 0x255e93),
        "forge.review-lab" => ("forge.review-lab.png", 0xe997d5, 0x883968),
        "forge.rust-tools" => ("forge.rust-tools.png", 0xffb38a, 0x9b441d),
        "forge.typescript-models" => ("forge.typescript-models.png", 0x86b4fa, 0x235eac),
        _ => ("fallback.png", 0xb0bacd, 0x4e5e78),
    }
}

pub(super) fn artwork(u: &Ui, id: &str, size: f32) -> gpui::Img {
    gpui::img(identity(id).0)
        .size(u.p(size).round())
        .object_fit(ObjectFit::Contain)
        .flex_none()
}

pub(super) fn material(u: &Ui, tint: Hsla, amount: f32) -> gpui::Background {
    linear_gradient(
        145.,
        linear_color_stop(u.bg_elevated.blend(tint.opacity(amount)), 0.),
        linear_color_stop(u.bg_canvas.blend(tint.opacity(amount * 0.075)), 1.),
    )
}

/// The thumb moves using the same reversible spring as Wrenna's settings.
fn segment_thumb(
    u: &Ui,
    id: &'static str,
    index: usize,
    w: f32,
    h: f32,
) -> impl IntoElement + use<> {
    div()
        .absolute()
        .top(u.p(3.))
        .w(u.p(w))
        .h(u.p(h))
        .rounded(u.p(7.))
        .bg(u.bg_elevated)
        .border_1()
        .border_color(u.hairline())
        .shadow(vec![gpui::BoxShadow {
            color: gpui::black().opacity(if u.light() { 0.13 } else { 0.27 }),
            offset: gpui::point(px(0.), px(1.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: false,
        }])
        .with_spring(id, u.spring(u.p(3. + w * index as f32)), |d, x| d.left(x))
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
            (width * 0.268).clamp(271., 354.)
        };
        Self {
            rail,
            catalog,
            details: width - rail - catalog,
        }
    }
}

/// Use the same track geometry for navigation and filtering. Keep the hit targets
/// stationary while the selection moves, including during rapid keyboard input.
pub(super) fn segments<T: Copy + Eq + 'static>(
    u: &Ui,
    id: &'static str,
    width: f32,
    options: [(T, &'static str); 3],
    selected: T,
    cx: &mut Context<ForgeShell>,
    on_select: impl Fn(&mut Extensions, T) + Copy + 'static,
) -> gpui::Stateful<Div> {
    let filters = id == "extension-filters";
    let w = (width - 6.) / 3.;
    let h = (if filters { 25. } else { 29. }) * u.type_scale;
    let mut track = row()
        .id(id)
        .relative()
        .flex_none()
        .w(u.p(width))
        .h(u.p(h + 6.))
        .p(u.p(3.))
        .rounded(u.p(10.))
        .bg(u
            .text_primary
            .opacity(if u.light() { 0.068 } else { 0.078 }))
        .role(gpui::Role::TabList)
        .aria_label(if filters {
            "Browse extensions"
        } else {
            "Extension details"
        });
    if let Some(index) = options.iter().position(|(option, _)| *option == selected) {
        track = track.child(segment_thumb(u, id, index, w, h));
    }
    for (option, name) in options {
        let active = option == selected;
        let font = if filters {
            (w / (6.2 * u.type_scale)).min(12.5)
        } else {
            13.
        };
        let tip = if filters {
            name.into()
        } else {
            format!("{name}  ·  Ctrl Tab to cycle sections")
        };
        track = track.child(
            u.choice(
                format!("{id}-{name}"),
                active.then(gpui::transparent_black),
                cx,
                move |s, _| on_select(&mut s.ui.extensions, option),
            )
            .w(u.p(w))
            .h(u.p(h))
            .justify_center()
            .rounded(u.p(7.))
            .role(gpui::Role::Tab)
            .aria_label(name)
            .aria_selected(active)
            .tooltip(u.hint(tip))
            .child(
                u.label(name, font, if active { u.text_primary } else { u.ink() })
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }),
            ),
        );
    }
    track
}

const BROWSE: [(Filter, &str); 3] = [
    (Filter::All, "All"),
    (Filter::Group(Group::Installed), "Installed"),
    (Filter::Group(Group::Updates), "Updates"),
];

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
        .rounded_full()
        .border_1()
        .border_color(u.hairline())
        .bg(u.bg_elevated)
        .child(
            u.label(label, if small { 12. } else { 13. }, u.text_primary)
                .font_weight(FontWeight::MEDIUM),
        )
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
                    .child(u.icon("wrenna", 30.)),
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
            .mb(u.p(11.))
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
        let mut area = div().relative().flex_1().min_h_0().overflow_hidden();
        if model.rows.is_empty() {
            area = area.child(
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
        } else {
            let style = u.clone();
            let list = v_virtual_list(
                cx.entity(),
                "extension-list",
                ext.list.sizes.clone(),
                move |shell, range, _, cx| {
                    range
                        .filter_map(|i| {
                            Some(match *shell.ui.extensions.catalog.rows.get(i)? {
                                Row::Heading(group, n) => div()
                                    .w_full()
                                    .child(shell.extension_heading(&style, group, n, cx)),
                                Row::Item(group, i) => {
                                    shell.extension_item(&style, width, group, i, cx)
                                }
                            })
                        })
                        .collect()
                },
            )
            .track_scroll(&ext.list.handle)
            .size_full();
            area = area
                .child(list)
                .child(Scrollbar::vertical(&ext.list.handle));
        }
        let source = match ext.registry() {
            Some(r) => {
                let label = match r.source() {
                    CatalogSource::Bundled => "Bundled",
                    CatalogSource::Cached => "GitHub cache",
                    CatalogSource::InvalidCache => "Invalid cache",
                };
                format!("{label}  ·  r{}", r.revision())
            }
            None if ext.worker.idle() => "Bundled · read only".into(),
            None => "Loading profile…".into(),
        };
        let (button, tip) = if ext.registry().is_some() {
            (Action::Refresh, "Refresh from GitHub  ·  Ctrl R")
        } else {
            (Action::Reload, "Reload local profile  ·  Ctrl R")
        };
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
                    .h(u.p(58.))
                    .pl(u.p(23.))
                    .pr(u.p(14.))
                    .gap(u.p(3.))
                    .child(
                        chrome::drag_region().flex().min_w_0().items_center().child(
                            u.label("Extensions", 18., u.text_primary)
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                    )
                    .when(ext.worker.idle(), |d| {
                        d.child(
                            u.button("extension-refresh", "refresh", cx, move |s, cx| {
                                s.extension_action(button, cx)
                            })
                            .aria_label(tip)
                            .tooltip(u.hint(tip)),
                        )
                    })
                    .child(
                        u.button("extension-options", "more", cx, |s, _| {
                            s.ui.extensions.show_menu(Menu::Catalog)
                        })
                        .aria_label("Catalog actions")
                        .tooltip(u.hint("Catalog actions  ·  Alt M")),
                    )
                    .child(self.sidebar_toggle(u, cx)),
            )
            .child(self.extension_search(u, cx))
            .when(
                BROWSE.iter().any(|(filter, _)| *filter == model.filter),
                |d| {
                    d.child(
                        segments(
                            u,
                            "extension-filters",
                            width - 39.,
                            BROWSE,
                            model.filter,
                            cx,
                            |ext, filter| {
                                ext.refine(filter, ext.catalog.query.clone());
                                ext.focus = Some(false);
                            },
                        )
                        .mx(u.p(19.))
                        .mb(u.p(11.)),
                    )
                },
            )
            .when(
                !BROWSE.iter().any(|(filter, _)| *filter == model.filter),
                |d| {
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
                },
            )
            .child(area)
            .child(
                row()
                    .flex_none()
                    .h(u.p(48. * u.type_scale))
                    .gap(u.p(8.))
                    .border_t_1()
                    .border_color(u.border_subtle)
                    .px(u.p(19.))
                    .child(u.mark("package", 16., u.text_muted))
                    .child(
                        u.sub(source.clone())
                            .id("catalog-source")
                            .tooltip(u.hint(source)),
                    )
                    .child(space())
                    .child(
                        u.hit("extension-contribute", cx, |s, cx| {
                            s.extension_action(Action::Contribute, cx)
                        })
                        .aria_label("Contribute an extension")
                        .tooltip(u.hint("Read the contribution guide on GitHub"))
                        .gap(u.p(4.))
                        .py(u.p(6.))
                        .flex_none()
                        .child(
                            u.label("Contribute", 12.5, u.active())
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(u.mark("arrow-out", 13., u.active())),
                    ),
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
        .w_full()
        .h(heading_height(u))
        .tooltip(u.hint(if open {
            "Collapse group"
        } else {
            "Expand group"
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
        let ext = &self.ui.extensions;
        let model = &ext.catalog;
        let item = &model.snapshot.items[i];
        let active = model.group == group && model.selected() == i;
        let compact = width < 322. * u.type_scale;
        let id = format!("extension-{}-{}", group.label(), item.id);
        let foreground = u.active();
        let fill = if active {
            u.bg_elevated
        } else {
            u.active().opacity(0.10)
        };
        let info = if compact && item.installed {
            item.status().into()
        } else if item.installed {
            format!("{}  ·  {}", item.category, item.status())
        } else if let Some(listing) = model.snapshot.listing(i) {
            format!("{}  ·  v{}", item.category, listing.metadata.version)
        } else {
            item.category.clone()
        };
        let tip = format!("{}  ·  {}\n{}", item.name, item.id, item.summary);
        let metadata = row()
            .min_w_0()
            .w_full()
            .gap(u.p(6.))
            .when(item.installed, |d| {
                d.child(u.dot(
                    6.,
                    if item.damaged {
                        u.status_error
                    } else if item.enabled {
                        u.status_success
                    } else {
                        u.text_muted
                    },
                ))
            })
            .child(u.label(info, 12.5, u.text_secondary));
        let action = if ext.worker.idle()
            && let Some(change) = item.download()
        {
            let tip = format!("{} {} from GitHub", change.label(), item.name);
            Some(
                u.hit(format!("{id}-action"), cx, move |s, cx| {
                    s.ui.extensions.select(group, i);
                    s.extension_action(Action::Change(change), cx);
                })
                .flex_none()
                .justify_center()
                .h(u.p(24. * u.type_scale))
                .px(u.p(10.))
                .rounded_full()
                .bg(fill)
                .child(
                    u.label(change.label(), 12., foreground)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .role(gpui::Role::Button)
                .aria_label(tip.clone())
                .tooltip(u.hint(tip))
                .min_w(u.p(60.)),
            )
        } else if item.installed {
            let tip = format!("Manage {}", item.name);
            Some(
                u.hit(format!("{id}-manage"), cx, move |s, _| {
                    s.ui.extensions.select(group, i);
                    s.ui.extensions.show_menu(Menu::Manage);
                })
                .aria_label(tip.clone())
                .tooltip(u.hint(tip))
                .h(u.p(26.))
                .w(u.p(60.))
                .justify_center()
                .flex_none()
                .child(u.mark("settings", 16., u.text_secondary)),
            )
        } else {
            None
        };
        // Keep titles on a full line in narrow layouts and at larger text sizes.
        // The action stays in the same trailing column for every row.
        let (inline_action, trailing_action) = if compact {
            (action, None)
        } else {
            (None, action)
        };
        let metadata = if compact {
            metadata
                .h(u.p(26. * u.type_scale))
                .child(space())
                .when_some(inline_action, |d, button| d.child(button))
        } else {
            metadata
        };
        let height = item_height(u);
        let pad = if compact { 8. } else { 11. };
        row().w_full().px(u.p(9.)).h(u.p(height)).child(
            u.choice(id, active.then(|| u.select()), cx, move |s, _| {
                s.ui.extensions.select(group, i)
            })
            .flex_1()
            .min_w_0()
            .h(u.p(height - 4.))
            .px(u.p(pad))
            .gap(u.p(pad))
            .rounded(u.p(11.))
            .aria_label(item.name.clone())
            .aria_selected(active)
            .tooltip(u.hint(tip))
            .child(artwork(u, &item.id, if compact { 44. } else { 49. }))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(u.p(if compact { 1. } else { 3. }))
                    .child(
                        u.label(item.name.clone(), 14., u.text_primary)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(metadata),
            )
            .when_some(trailing_action, |d, button| d.child(button)),
        )
    }
}
