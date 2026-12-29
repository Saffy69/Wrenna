use super::*;
use gpui::{PathBuilder, canvas, point};
use gpui_component::input::Input;

impl ProjectMap {
    fn start_drag(&mut self, node: Option<Uuid>, last: gpui::Point<Pixels>) {
        self.finish_drag();
        if let (Some(from), Some(to)) = (self.linking, node) {
            let previous = self.graph.clone();
            self.linking = None;
            match self.graph.link(from, to) {
                Ok(()) => {
                    let _ = self.commit(previous);
                }
                Err(error) => self.message = Some(error),
            }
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
        let zoom = (self.zoom * factor).clamp(0.25, 2.);
        let ratio = zoom / self.zoom;
        self.pan = (x - (x - self.pan.0) * ratio, y - (y - self.pan.1) * ratio);
        self.zoom = zoom;
    }

    fn grid(&self, u: &Ui) -> impl IntoElement + Styled + use<> {
        let z = self.zoom;
        let (ox, oy) = self.pan;
        let scale = u.scale;
        let grid = u.hairline();
        let line = u.accent_primary.opacity(0.78);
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
        let links = self.graph.links.clone();
        canvas(
            |_, _, _| (),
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
                let mut arcs = PathBuilder::stroke(px(1.8 * scale));
                for (a, b) in links {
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
                    let d = (((tx - sx) * dx + (ty - sy) * dy) * 0.5).max(12.);
                    arcs.move_to(p(sx, sy));
                    arcs.cubic_bezier_to(
                        p(tx, ty),
                        p(sx + dx * d, sy + dy * d),
                        p(tx - dx * d, ty - dy * d),
                    );
                    for side in [-4., 4.] {
                        arcs.move_to(p(tx - 8. * dx + dy * side, ty - 8. * dy - dx * side));
                        arcs.line_to(p(tx, ty));
                    }
                }
                if let Ok(path) = arcs.build() {
                    window.paint_path(path, line);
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
                    .child(u.sub("Add a node below or import symbols from the active file.")),
            );
        }
        for node in &map.graph.nodes {
            let id = node.id;
            let selected = map.selection == Some(id);
            let color = [
                u.active(),
                u.violet(),
                u.accent_secondary,
                u.status_success,
                u.accent_primary,
            ][node.kind];
            let x = map.pan.0 + node.x * z;
            let y = map.pan.1 + node.y * z;
            if x + NODE_W * z < 0. || y + NODE_H * z < 0. || x > u.width || y > u.height {
                continue;
            }
            let info = format!("{}  ·  {}  {}", KINDS[node.kind], node.label, node.value);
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
                .border_color(if selected { color } else { u.border_subtle })
                .bg(if selected {
                    u.bg_elevated.blend(color.opacity(0.12))
                } else {
                    u.bg_elevated
                })
                .shadow_sm()
                .justify_center()
                .px(u.p(11. * z))
                .cursor_pointer()
                .aria_label(info.clone())
                .aria_selected(selected)
                .tooltip(u.hint(info))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        s.focus_handle.focus(window, cx);
                        s.ui.map.start_drag(Some(id), e.position);
                        cx.notify();
                    }),
                )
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
        let (w, h) = (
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
                    Ok(()) => s.ui.map.fit(w, h),
                    Err(msg) => s.ui.map.message = Some(msg),
                })
                .gap(u.p(6.))
                .px(u.p(9.))
                .h(u.p(29.))
                .child(u.icon("editor", 15.))
                .child(u.text("Import symbols")),
            )
            .child(button("New", |m| m.select(None), cx))
            .when(map.selection.is_some(), |r| {
                r.child(button(
                    if map.linking.is_some() {
                        "Cancel link"
                    } else {
                        "Link"
                    },
                    |m| {
                        m.linking = if m.linking.is_some() {
                            None
                        } else {
                            m.selection
                        };
                    },
                    cx,
                ))
                .child(button("Delete", ProjectMap::delete, cx))
            })
            .when(!map.undo.is_empty(), |r| {
                r.child(button("Undo", ProjectMap::undo, cx))
            });
        if let Some(source) = map
            .selection
            .and_then(|id| map.graph.node(id))
            .and_then(|n| n.source.clone())
        {
            let hint = format!(
                "{}:{}",
                source.path.display(),
                source.line.saturating_add(1)
            );
            tools = tools.child(
                u.hit("map-open", cx, move |s, cx| {
                    s.workspace.select(&source.path, false);
                    s.ui.jump = Some((source.line, source.column));
                    s.run_command("env.editor", cx);
                })
                .px(u.p(9.))
                .h(u.p(29.))
                .tooltip(u.hint(hint))
                .child(u.text("Go to code")),
            );
        }
        tools = tools
            .child(space())
            .child(
                u.hit("map-arrange", cx, move |s, _| {
                    let map = &mut s.ui.map;
                    if !map.graph.nodes.is_empty() {
                        let before = map.graph.clone();
                        map.graph.arrange(0);
                        if map.commit(before).is_ok() {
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
                u.hit("map-fit", cx, move |s, _| s.ui.map.fit(w, h))
                    .px(u.p(8.))
                    .h(u.p(28.))
                    .child(u.text("Fit")),
            );
        for (name, factor) in [("−", 0.8), ("+", 1.25)] {
            if factor > 1. {
                tools = tools.child(u.sub(format!("{:.0}%", map.zoom * 100.)));
            }
            tools = tools.child(
                u.hit(format!("map-zoom-{name}"), cx, move |s, _| {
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
            "Select a destination to add or remove a link."
        } else {
            "Drag a node to move it or the grid to pan."
        };
        col()
            .flex_1()
            .px(u.p(20.))
            .pb(u.p(18.))
            .gap(u.p(9.))
            .child(tools)
            .child(self.map_canvas(u, cx))
            .child(
                row()
                    .gap(u.p(12.))
                    .child(u.sub(map.message.clone().unwrap_or_else(|| hint.into())))
                    .child(space())
                    .child(u.sub(format!(
                        "{} nodes  ·  {} links  ·  Local",
                        map.graph.nodes.len(),
                        map.graph.links.len()
                    ))),
            )
            .child(kinds)
            .child(fields)
    }
}
