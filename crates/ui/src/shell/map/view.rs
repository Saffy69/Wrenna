use super::*;
use gpui::{PathBuilder, canvas, point};
use gpui_component::input::Input;

impl ProjectMap {
    fn start_drag(&mut self, node: Option<Uuid>, last: gpui::Point<Pixels>) {
        self.finish_drag();
        if let (Some(from), Some(to)) = (self.linking, node) {
            self.connect(from, to);
            return;
        }
        if let Some(id) = node
            && self.zoom < OVERVIEW_ZOOM
        {
            self.browse(id);
            return;
        }
        if node.is_some() && self.selection != node {
            self.select(node);
        }
        self.drag = Some(DragState {
            node,
            last,
            checkpoint: None,
        });
    }

    fn move_drag(&mut self, pointer: gpui::Point<Pixels>, scale: f32) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let delta = (pointer - drag.last) / scale;
        drag.last = pointer;
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if let Some(id) = drag.node {
            drag.checkpoint.get_or_insert_with(|| self.graph.clone());
            if let Some(node) = self.graph.nodes.iter_mut().find(|n| n.id == id) {
                node.x = (node.x + dx / self.zoom).clamp(-1e5, 1e5);
                node.y = (node.y + dy / self.zoom).clamp(-1e5, 1e5);
            }
        } else {
            self.pan.0 += dx;
            self.pan.1 += dy;
        }
    }

    fn zoom_at(&mut self, factor: f32, x: f32, y: f32) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let zoom = (self.zoom * factor).clamp(self.zoom.min(0.1), 2.);
        let ratio = zoom / self.zoom;
        self.pan = (x - (x - self.pan.0) * ratio, y - (y - self.pan.1) * ratio);
        self.zoom = zoom;
    }

    fn zoom_at_pointer(&mut self, factor: f32, pointer: gpui::Point<Pixels>) {
        if let Some(Viewport { bounds, scale }) = self.viewport.get() {
            let local = (pointer - bounds.origin) / scale;
            self.zoom_at(factor, f32::from(local.x), f32::from(local.y));
        }
    }

    pub(super) fn viewport_size(&self) -> Option<(f32, f32)> {
        let Viewport { bounds, scale } = self.viewport.get()?;
        let size = bounds.size;
        Some((
            f32::from(size.width) / scale,
            f32::from(size.height) / scale,
        ))
    }

    pub(super) fn reveal_selection(&mut self) {
        let Some(node) = self.selection.and_then(|id| self.graph.node(id)) else {
            return;
        };
        let Some((width, height)) = self.viewport_size() else {
            return;
        };
        let x = self.pan.0 + node.x * self.zoom;
        let y = self.pan.1 + node.y * self.zoom;
        let w = NODE_W * self.zoom;
        let h = NODE_H * self.zoom;
        if x < 0. || y < 0. || x + w > width || y + h > height {
            self.pan.0 += (width - w) * 0.5 - x;
            self.pan.1 += (height - h) * 0.5 - y;
        }
    }

    fn grid(&self, u: &Ui) -> impl IntoElement + Styled + use<> {
        let z = self.zoom;
        let (ox, oy) = self.pan;
        let scale = u.scale;
        let grid = u.hairline();
        let source_line = u.text_secondary.opacity(0.68);
        let manual_line = u.accent_primary.opacity(0.9);
        let positions = self
            .graph
            .nodes
            .iter()
            .map(|n| {
                (
                    n.id,
                    (ox + z * (n.x + NODE_W * 0.5), oy + z * (n.y + NODE_H * 0.5)),
                )
            })
            .collect::<std::collections::HashMap<_, _>>();
        let links: Vec<_> = self
            .graph
            .links()
            .map(|link| (link, self.graph.links.contains(&link)))
            .collect();
        let viewport = self.viewport.clone();
        canvas(
            move |bounds, _, _| viewport.set(Some(Viewport { bounds, scale })),
            move |bounds, _, window, _| {
                let p = |x: f32, y: f32| {
                    point(bounds.left() + px(x * scale), bounds.top() + px(y * scale))
                };
                let w = f32::from(bounds.size.width) / scale;
                let h = f32::from(bounds.size.height) / scale;
                let step = (z * 26.).max(13.);
                let mut lines = PathBuilder::stroke(px(0.8));
                let mut x = ox.rem_euclid(step);
                while x < w {
                    lines.move_to(p(x, 0.));
                    lines.line_to(p(x, h));
                    x += step;
                }
                let mut y = oy.rem_euclid(step);
                while y < h {
                    lines.move_to(p(0., y));
                    lines.line_to(p(w, y));
                    y += step;
                }
                if let Ok(path) = lines.build() {
                    window.paint_path(path, grid);
                }
                let weight = (z / OVERVIEW_ZOOM).clamp(0.45, 1.);
                let mut source_arcs = PathBuilder::stroke(px(1.4 * scale * weight));
                let mut manual_arcs = PathBuilder::stroke(px(1.8 * scale * weight));
                for ((a, b), manual) in links {
                    let (Some(&(ax, ay)), Some(&(bx, by))) = (positions.get(&a), positions.get(&b))
                    else {
                        continue;
                    };
                    if ax.max(bx) < -NODE_W * z
                        || ax.min(bx) > w + NODE_W * z
                        || ay.max(by) < -NODE_H * z
                        || ay.min(by) > h + NODE_H * z
                    {
                        continue;
                    }
                    let (dx, dy, r) = if (bx - ax).abs() >= (NODE_W + 10.) * z
                        || (bx - ax).abs() * NODE_H > (by - ay).abs() * NODE_W
                    {
                        ((bx - ax).signum(), 0., NODE_W * z * 0.5)
                    } else {
                        (0., (by - ay).signum(), NODE_H * z * 0.5)
                    };
                    let (sx, sy, tx, ty) = (ax + dx * r, ay + dy * r, bx - dx * r, by - dy * r);
                    let d = (((tx - sx) * dx + (ty - sy) * dy) * 0.5).max(12. * z.min(1.));
                    let arcs = if manual {
                        &mut manual_arcs
                    } else {
                        &mut source_arcs
                    };
                    arcs.move_to(p(sx, sy));
                    arcs.cubic_bezier_to(
                        p(tx, ty),
                        p(sx + dx * d, sy + dy * d),
                        p(tx - dx * d, ty - dy * d),
                    );
                    if z < OVERVIEW_ZOOM {
                        continue;
                    }
                    for side in [-4., 4.] {
                        arcs.move_to(p(tx - 8. * dx + dy * side, ty - 8. * dy - dx * side));
                        arcs.line_to(p(tx, ty));
                    }
                }
                if let Ok(path) = source_arcs.build() {
                    window.paint_path(path, source_line);
                }
                if let Ok(path) = manual_arcs.build() {
                    window.paint_path(path, manual_line);
                }
            },
        )
    }
}

impl ForgeShell {
    fn map_canvas(&self, u: &Ui, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let map = &self.ui.map;
        let z = map.zoom;
        let scale = u.scale;
        let mut area = div()
            .id("map-canvas")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(u.bg_canvas)
            .border_1()
            .border_color(u.hairline())
            .rounded(u.p(12.))
            .when_else(
                map.drag.is_some(),
                |r| r.cursor_grabbing(),
                |r| r.cursor_grab(),
            )
            .on_scroll(cx.listener(move |s, e: &gpui::ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(26. * scale)) / scale;
                let dx = f32::from(delta.x);
                let dy = f32::from(delta.y);
                let map = &mut s.ui.map;
                if e.control || e.platform {
                    map.zoom_at_pointer((dy.clamp(-220., 220.) / 180.).exp(), e.position);
                } else {
                    let (x, y) = if e.shift && dx == 0. {
                        (dy, 0.)
                    } else {
                        (dx, dy)
                    };
                    map.pan.0 += x;
                    map.pan.1 += y;
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |s, e: &gpui::PinchEvent, _, cx| {
                s.ui.map.zoom_at_pointer(1. + e.delta, e.position);
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &gpui::MouseDownEvent, window, cx| {
                    s.focus_handle.focus(window, cx);
                    s.ui.map.start_drag(None, e.position);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |s, e: &gpui::MouseMoveEvent, _, cx| {
                if s.ui.map.drag.is_some() {
                    if e.dragging() {
                        s.ui.map.move_drag(e.position, scale);
                    } else {
                        s.ui.map.finish_drag();
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.ui.map.finish_drag();
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.ui.map.finish_drag();
                    cx.notify();
                }),
            )
            .child(map.grid(u).absolute().size_full());
        if map.graph.nodes.is_empty() {
            return area.child(
                col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap(u.p(7.))
                    .child(u.tile("plan", 42., u.accent_primary))
                    .child(u.title("Start a project map"))
                    .child(u.sub("Add a node below or refresh symbols from the active file.")),
            );
        }
        for node in &map.graph.nodes {
            let id = node.id;
            let selected = map.selection == Some(id);
            let highlighted = selected || map.linking == Some(id);
            let dragging = map.drag.as_ref().is_some_and(|drag| drag.node == Some(id));
            let color = [
                u.active(),
                u.violet(),
                u.accent_secondary,
                u.status_success,
                u.accent_primary,
            ][node.kind];
            let x = map.pan.0 + node.x * z;
            let y = map.pan.1 + node.y * z;
            let (width, height) = map.viewport_size().unwrap_or((u.width, u.height));
            if x + NODE_W * z < 0. || y + NODE_H * z < 0. || x > width || y > height {
                continue;
            }
            let info = format!("{}  ·  {}  {}", KINDS[node.kind], node.label, node.value);
            let overview = z < OVERVIEW_ZOOM;
            let can_jump = !overview && node.source.is_some() && map.linking.is_none();
            let card = col()
                .id(format!("map-node-{id}"))
                .absolute()
                .left(u.p(x))
                .top(u.p(y))
                .w(u.p(NODE_W * z))
                .h(u.p(NODE_H * z))
                .overflow_hidden()
                .rounded(u.p(10. * z))
                .border_1()
                .border_color(if highlighted { color } else { u.border_subtle })
                .bg(if overview {
                    u.bg_elevated
                        .blend(color.opacity(if highlighted { 0.95 } else { 0.55 }))
                } else if highlighted {
                    u.bg_elevated.blend(color.opacity(0.12))
                } else {
                    u.bg_elevated
                })
                .justify_center()
                .when_else(
                    dragging,
                    |r| r.cursor_grabbing(),
                    |r| {
                        if map.linking.is_some() || overview {
                            r.cursor_pointer()
                        } else {
                            r.cursor_grab()
                        }
                    },
                )
                .aria_label(info.clone())
                .aria_selected(selected)
                .tooltip(u.hint(info))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        s.focus_handle.focus(window, cx);
                        if can_jump && e.click_count == 2 {
                            s.go_to_map_source(id, cx);
                        } else {
                            s.ui.map.start_drag(Some(id), e.position);
                        }
                        cx.notify();
                    }),
                );
            if overview {
                area = area.child(card);
                continue;
            }
            let card = card
                .shadow_sm()
                .px(u.p(11. * z))
                .when(z >= 0.7, |r| {
                    r.child(
                        row()
                            .gap(u.p(6.))
                            .child(div().size(u.p(6. * z)).rounded_full().bg(color))
                            .child(u.label(KINDS[node.kind], 11.8 * z, color))
                            .when(node.source.is_some(), |r| {
                                r.child(space()).child(u.icon("editor", 12. * z))
                            }),
                    )
                })
                .child(
                    u.label(node.label.clone(), 14. * z, u.text_primary)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .when(z >= 0.7 && !node.value.is_empty(), |r| {
                    r.child(u.label(node.value.clone(), 12. * z, u.text_secondary))
                });
            area = area.child(card);
        }
        area
    }

    pub(in crate::shell) fn map_panel(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let map = &self.ui.map;
        let fallback = (
            (u.width - 48.).min(1120.) - 44.,
            (u.height - 100.).min(880.) - 235.,
        );
        let mut tools = row().w_full().gap(u.p(5.)).flex_none().flex_wrap();
        let button =
            |label: &'static str, action: fn(&mut ProjectMap), cx: &mut Context<ForgeShell>| {
                u.hit(format!("map-{label}"), cx, move |s, _| {
                    action(&mut s.ui.map)
                })
                .aria_label(label)
                .px(u.p(9.))
                .h(u.p(29.))
                .child(u.text(label))
            };
        tools = tools
            .child(
                u.hit("map-import", cx, move |s, _| match s.import_outline() {
                    Ok(true) => {
                        let (w, h) = s.ui.map.viewport_size().unwrap_or(fallback);
                        s.ui.map.fit(w, h);
                    }
                    Ok(false) => s.ui.map.reveal_selection(),
                    Err(msg) => s.ui.map.message = Some(msg),
                })
                .gap(u.p(6.))
                .px(u.p(9.))
                .h(u.p(29.))
                .child(u.icon("editor", 15.))
                .tooltip(u.hint("Import or refresh symbols from the active file"))
                .child(u.text("Refresh symbols")),
            )
            .child(button("New", ProjectMap::new_node, cx))
            .when(map.selection.is_some(), |r| {
                r.child(button(
                    if map.linking.is_some() {
                        "Cancel link"
                    } else {
                        "Link"
                    },
                    ProjectMap::toggle_link,
                    cx,
                ))
                .child(button("Delete", ProjectMap::delete, cx))
            })
            .when(!map.undo.is_empty(), |r| {
                r.child(button("Undo", ProjectMap::undo, cx))
            })
            .when(!map.redo.is_empty(), |r| {
                r.child(button("Redo", ProjectMap::redo, cx))
            });
        if let Some((id, source)) = map
            .selection
            .and_then(|id| map.graph.node(id))
            .and_then(|n| n.source.as_ref().map(|source| (n.id, source)))
        {
            let hint = format!(
                "{}:{}",
                source.path.display(),
                source.line.saturating_add(1)
            );
            tools = tools.child(
                u.hit("map-open", cx, move |s, cx| s.go_to_map_source(id, cx))
                    .px(u.p(9.))
                    .h(u.p(29.))
                    .tooltip(u.hint(hint))
                    .child(u.text("Go to code")),
            );
        }
        tools = tools
            .child(space())
            .child(
                u.button("map-find", "search", cx, |s, _| {
                    s.ui.map.find_requested = true
                })
                .aria_label("Find in map")
                .tooltip(u.hint("Find a node, value or type")),
            )
            .child(
                u.hit("map-arrange", cx, move |s, _| {
                    let map = &mut s.ui.map;
                    if !map.graph.nodes.is_empty() {
                        let before = map.graph.clone();
                        map.graph.arrange(0);
                        if map.commit(before).is_ok() {
                            let (w, h) = map.viewport_size().unwrap_or(fallback);
                            map.fit(w, h);
                        }
                    }
                })
                .px(u.p(8.))
                .h(u.p(28.))
                .tooltip(u.hint("Arrange all nodes by relationship"))
                .child(u.text("Arrange")),
            )
            .child(
                u.hit("map-fit", cx, move |s, _| {
                    let (w, h) = s.ui.map.viewport_size().unwrap_or(fallback);
                    s.ui.map.fit(w, h);
                })
                .px(u.p(8.))
                .h(u.p(28.))
                .child(u.text("Fit")),
            );
        for (name, factor) in [("−", 0.8), ("+", 1.25)] {
            if factor > 1. {
                tools = tools.child(u.sub(if map.zoom < 0.01 {
                    "<1%".to_owned()
                } else {
                    format!("{:.0}%", map.zoom * 100.)
                }));
            }
            tools = tools.child(
                u.hit(format!("map-zoom-{name}"), cx, move |s, _| {
                    let (w, h) = s.ui.map.viewport_size().unwrap_or(fallback);
                    s.ui.map.zoom_at(factor, w * 0.5, h * 0.5)
                })
                .aria_label(if factor > 1. { "Zoom in" } else { "Zoom out" })
                .size(u.p(26.))
                .justify_center()
                .child(u.title(name)),
            );
        }
        let mut kinds = row().flex_none().gap(u.p(3.)).flex_wrap();
        for (i, kind) in KINDS.iter().enumerate() {
            kinds = kinds.child(
                u.choice(
                    format!("map-kind-{i}"),
                    (map.kind == i).then(|| u.select()),
                    cx,
                    move |s, _| s.ui.map.kind = i,
                )
                .aria_selected(map.kind == i)
                .px(u.p(8.))
                .h(u.p(27.))
                .child(u.label(
                    *kind,
                    12.5,
                    if map.kind == i { u.active() } else { u.ink() },
                )),
            );
        }
        let mut fields = row().flex_none().w_full().gap(u.p(10.));
        for (i, input) in map.fields.iter().enumerate() {
            fields = fields.child(div().flex_1().min_w_0().child(Input::new(input).aria_label(
                if i == 0 {
                    "Node name"
                } else {
                    "Value, state or note"
                },
            )));
        }
        fields = fields.child(
            u.hit("map-apply", cx, |s, cx| {
                if let Err(msg) = s.ui.map.edit(cx) {
                    s.ui.map.message = Some(msg);
                }
            })
            .bg(u.select())
            .px(u.p(14.))
            .h(u.p(33.))
            .child(
                u.label(
                    if map.selection.is_some() {
                        "Update node"
                    } else {
                        "Add node"
                    },
                    13.,
                    u.active(),
                )
                .font_weight(FontWeight::SEMIBOLD),
            ),
        );
        let hint = if map.linking.is_some() {
            "Click a destination or use arrows and Enter to toggle a link."
        } else if map.zoom < OVERVIEW_ZOOM {
            "Click a node or use the arrow keys to zoom in."
        } else if cfg!(target_os = "macos") {
            "Drag to move · Scroll to pan · Pinch or ⌘-scroll to zoom"
        } else {
            "Drag to move · Scroll to pan · Ctrl-scroll to zoom"
        };
        col()
            .flex_1()
            .px(u.p(20.))
            .pb(u.p(18.))
            .gap(u.p(9.))
            .child(tools)
            .when_some(map.search.as_ref(), |panel, input| {
                let matches = map.matches(&input.read(cx).text().to_string());
                let count = match matches.iter().position(|&id| Some(id) == map.selection) {
                    Some(i) => format!("{} of {}", i + 1, matches.len()),
                    None => match matches.len() {
                        0 => "No matches".into(),
                        1 => "1 match".into(),
                        n => format!("{n} matches"),
                    },
                };
                let mut bar = row()
                    .w_full()
                    .flex_none()
                    .gap(u.p(5.))
                    .px(u.p(8.))
                    .bg(u.bg_surface)
                    .border_1()
                    .border_color(u.hairline())
                    .rounded(u.p(9.))
                    .child(u.icon("search", 15.).text_color(u.text_secondary))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(input)
                                .appearance(false)
                                .bordered(false)
                                .aria_label("Find in map"),
                        ),
                    )
                    .child(u.sub(count));
                for (icon, label, backwards) in [
                    ("up", "Previous match", true),
                    ("down", "Next match", false),
                ] {
                    bar = bar.child(
                        u.button(format!("map-find-{icon}"), icon, cx, move |s, cx| {
                            s.ui.map.find_next(backwards, cx);
                            s.ui.map.find_requested = true;
                        })
                        .aria_label(label)
                        .tooltip(u.hint(label)),
                    );
                }
                panel.child(
                    bar.child(
                        row()
                            .id("map-close-search")
                            .cursor_pointer()
                            .size(u.p(30.))
                            .justify_center()
                            .rounded(u.p(7.))
                            .hover({
                                let hover = u.hover();
                                move |r| r.bg(hover)
                            })
                            .aria_label("Close search")
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.ui.map.search = None;
                                s.focus_handle.focus(window, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }))
                            .child(u.icon("close", 14.)),
                    ),
                )
            })
            .child(self.map_canvas(u, cx))
            .child(
                row()
                    .gap(u.p(12.))
                    .child(u.sub(map.message.clone().unwrap_or_else(|| hint.into())))
                    .child(space())
                    .child(u.sub(format!(
                        "{} nodes  ·  {} links  ·  Local",
                        map.graph.nodes.len(),
                        map.graph.links().count()
                    ))),
            )
            .child(kinds)
            .child(fields)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_below_pointer_keeps_the_same_canvas_coordinates() {
        let mut map = ProjectMap {
            pan: (30., -22.),
            ..Default::default()
        };
        map.zoom_at(1.5, 140., 250.);
        assert!((map.pan.0 + 110. * map.zoom - 140.).abs() < 0.01);
        assert!((map.pan.1 + 272. * map.zoom - 250.).abs() < 0.01);
    }

    #[test]
    fn adding_a_node_reveals_it_only_when_out_of_view() {
        let mut map = ProjectMap::default();
        map.viewport.set(Some(Viewport {
            bounds: gpui::Bounds::new(point(px(30.), px(40.)), gpui::size(px(660.), px(330.))),
            scale: 0.8,
        }));
        let id = map.graph.add(0, "main".into(), "".into(), None).unwrap();
        map.select(Some(id));
        map.reveal_selection();
        assert_eq!(map.pan, (0., 0.));
        map.zoom = 2.;
        map.pan = (-900., 1320.);
        map.reveal_selection();
        let node = map.graph.node(id).unwrap();
        assert!((map.pan.0 + (node.x + NODE_W * 0.5) * map.zoom - 412.5).abs() < 0.01);
        assert!((map.pan.1 + (node.y + NODE_H * 0.5) * map.zoom - 206.25).abs() < 0.01);
    }
}
