//! The inspector previews local content. It never evaluates workspace code.
use super::*;
use gpui::{Bounds, ObjectFit, PathBuilder, StyledImage, canvas, fill, point, size};
use gpui_component::input::RopeExt;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct Guide {
    region: String,
    state: String,
    routes: Vec<Route>,
}
#[derive(Deserialize)]
struct Route {
    name: String,
    distance: f32,
    ascent: u32,
    time: String,
    description: String,
    profile: Vec<f32>,
}

impl Guide {
    fn parse(text: &str) -> Result<Self, String> {
        if text.len() > 128 * 1024 {
            return Err("The guide exceeds 128 KiB.".into());
        }
        let data: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if !(1..=12).contains(&data.routes.len()) {
            return Err("Add between 1 and 12 routes.".into());
        }
        for route in &data.routes {
            if !(2..=1024).contains(&route.profile.len())
                || !route.profile.iter().all(|v| (0.0..=100.).contains(v))
            {
                return Err("Use 2 to 1,024 profile samples between 0 and 100.".into());
            }
            if !route.distance.is_finite() || route.distance < 0. {
                return Err("Distance must be a nonnegative number.".into());
            }
        }
        Ok(data)
    }
}

fn elevation(u: &Ui, values: Vec<f32>) -> impl IntoElement + Styled {
    let track = u.accent_secondary;
    let background = u.bg_canvas;
    let hairline = u.border_subtle;
    let scale = u.scale;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = bounds.size.width;
            let height = bounds.size.height;
            let x0 = bounds.left();
            let y0 = bounds.top();
            let p = |i: usize| {
                point(
                    x0 + width * (i as f32 / (values.len() - 1) as f32),
                    y0 + height * ((100. - values[i]) / 111.),
                )
            };
            let peak = values
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0;
            let mut lines = PathBuilder::stroke(px(1.));
            for row in [18., 57., 99.] {
                let y = y0 + height * (row / 111.);
                let mut x = x0;
                while x < bounds.right() {
                    lines.move_to(point(x, y));
                    lines.line_to(point((x + px(3.)).min(bounds.right()), y));
                    x += px(7.);
                }
            }
            if let Ok(grid) = lines.build() {
                window.paint_path(grid, hairline);
            }
            for solid in [true, false] {
                let mut path = if solid {
                    PathBuilder::fill()
                } else {
                    PathBuilder::stroke(px(1.85 * scale))
                };
                path.move_to(p(0));
                for i in 1..values.len() {
                    path.line_to(p(i));
                }
                if solid {
                    path.line_to(point(bounds.right(), y0 + height * (99. / 111.)));
                    path.line_to(point(x0, y0 + height * (99. / 111.)));
                    path.close();
                }
                if let Ok(profile) = path.build() {
                    window.paint_path(profile, if solid { track.opacity(0.12) } else { track });
                }
            }
            for (r, color) in [(5.6, background), (3.65, track)] {
                let r = px(r * scale);
                let start = p(peak) - point(r, r);
                window.paint_quad(
                    fill(Bounds::new(start, size(r * 2., r * 2.)), color).corner_radii(r),
                );
            }
        },
    )
    .w_full()
}

impl ForgeShell {
    pub(super) fn right_panel(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let small = width < 318.;
        if self.ui.show_assistant {
            return col()
                .flex_none()
                .h_full()
                .w(u.p(width))
                .bg(u.bg_surface)
                .overflow_hidden()
                .child(self.assistant(u, false, width, cx));
        }
        let mut header = row()
            .flex_none()
            .px(u.p(if small { 7. } else { 13. }))
            .gap(u.p(3.))
            .h(u.p(u.tab_h()))
            .bg(u.bg_surface)
            .border_b_1()
            .border_color(u.hairline());
        for (show, label, icon) in [(false, "Preview", "preview"), (true, "Assistant", "ai")] {
            let on = !show;
            let tint = if on { u.text_primary } else { u.text_secondary };
            header = header.child(
                u.hit(label, cx, move |s, _| {
                    s.ui.show_assistant = show;
                    s.ui.preview_expanded = false;
                    if show {
                        s.ui.prefer_right = true;
                        s.ui.assistant_mode(s.ui.assistant);
                    }
                })
                .px(u.p(if small { 7. } else { 10. }))
                .h(u.p(30.))
                .gap(u.p(6.))
                .aria_label(label)
                .aria_selected(on)
                .when(on, |d| d.bg(u.hover()))
                .child(u.mark(icon, 16., tint))
                .child(
                    u.label(label, if small { 12. } else { 13. }, tint)
                        .font_weight(if on {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                ),
            );
        }
        header = header.child(space()).child(
            u.button("close-right", "close", cx, |s, cx| {
                s.run_command("dock.toggle_right", cx)
            })
            .size(u.p(24.))
            .aria_label("Close inspector")
            .tooltip(u.hint("Close inspector  ·  Ctrl Shift B")),
        );
        let panel = col()
            .flex_none()
            .h_full()
            .w(u.p(width))
            .bg(u.bg_surface)
            .overflow_hidden()
            .child(header);

        let guide = self.workspace.guide.as_ref().map(|default| {
            let manifest = self
                .workspace
                .tabs
                .iter()
                .find(|t| !t.scratch && t.path == Path::new("sierra.json"));
            if let Some(tab) = manifest {
                if let Some(state) = &tab.state {
                    let text = state.read(cx).text();
                    if text.len() > 128 * 1024 {
                        return Err("The guide exceeds 128 KiB.".into());
                    }
                    return Guide::parse(&text.to_string());
                }
                return Guide::parse(&tab.body);
            }
            Guide::parse(default)
        });
        let markdown = self
            .workspace
            .current()
            .is_some_and(|t| t.language() == "Markdown");
        let image = self
            .workspace
            .current()
            .and_then(|tab| tab.image().map(|image| (image, tab)));
        let trail = guide.is_some() && !markdown && image.is_none();
        let expanded = self.ui.preview_expanded;
        let inset = if width < 338. { 13. } else { 19. };
        let inner = (width - 2. * inset).min(if trail { 480. } else { 780. });
        let title = if image.is_some() {
            "Image details"
        } else if trail {
            "Trail guide"
        } else if markdown {
            "Document"
        } else {
            "File overview"
        };
        let bar = row()
            .flex_none()
            .w_full()
            .h(u.p(if u.height < 815. { 41. } else { 52. }))
            .gap(u.p(6.))
            .pl(u.p(3.))
            .child(u.icon(
                if image.is_some() {
                    "image"
                } else if trail {
                    "web"
                } else {
                    "doc"
                },
                16.,
            ))
            .child(
                u.label(self.workspace.name(), 12., u.text_secondary)
                    .max_w(u.p(120.)),
            )
            .child(u.icon("right", 10.))
            .child(
                u.hit("preview-file", cx, move |s, cx| {
                    if trail {
                        s.workspace.select(Path::new("sierra.json"), false);
                        s.ui.preview_expanded = false;
                    } else {
                        s.open(Some(Sheet::Files));
                    }
                    cx.notify();
                })
                .h(u.p(24.))
                .tooltip(u.hint(if trail {
                    "Edit sierra.json"
                } else {
                    "Open file"
                }))
                .child(u.label(title, 12., u.text_secondary)),
            )
            .child(space())
            .child(
                u.button(
                    "preview-expand",
                    if expanded { "collapse" } else { "expand" },
                    cx,
                    |s, _| {
                        s.ui.preview_expanded = !s.ui.preview_expanded;
                        s.ui.last_editor = None;
                    },
                )
                .size(u.p(24.))
                .tooltip(u.hint(if expanded {
                    "Restore preview  ·  Esc"
                } else {
                    "Expand preview"
                })),
            );
        // Keep navigation and the restore control reachable even with a
        // long edited description, enlarged text or a very short window.
        let panel = panel.child(div().flex_none().px(u.p(inset)).child(bar));
        let mut content = col()
            .id("preview-scroll")
            .overflow_y_scroll()
            .items_center()
            .flex_1()
            .px(u.p(inset));
        if let Some((image, tab)) = image {
            content = content.child(image.inspector(u, inner.min(540.), tab, expanded, cx));
        } else if let Some(guide) = guide.filter(|_| trail) {
            match guide {
                Ok(guide) => {
                    let n = guide.routes.len();
                    let selected = self.ui.slide % n;
                    let card = col()
                        .id(("trail-card", selected))
                        .overflow_y_scroll()
                        .items_center()
                        .flex_initial()
                        .pb(u.p(5.))
                        .child(self.trail_card(u, inner, &guide, selected));
                    return panel
                        .child(card)
                        .when(n > 1, |d| d.child(self.trail_controls(u, n, selected, cx)));
                }
                Err(error) => {
                    content = content.child(
                        u.card()
                            .w_full()
                            .gap(u.p(12.))
                            .p(u.p(18.))
                            .child(u.icon("warning", 22.))
                            .child(u.title("Check sierra.json"))
                            .child(
                                div()
                                    .text_size(u.p(13.))
                                    .text_color(u.text_secondary)
                                    .child(error),
                            ),
                    );
                }
            }
        } else {
            content = content.child(self.file_overview(u, inner, cx));
        }
        panel.child(content)
    }

    fn trail_card(&self, u: &Ui, width: f32, guide: &Guide, index: usize) -> Div {
        let route = &guide.routes[index];
        let compact = width < 303. || u.height < 830.;
        let tiny = width < 272. || u.height < 735.;
        let short = u.height < 680.;
        let pad = if short {
            12.
        } else if tiny {
            14.
        } else if compact {
            18.
        } else {
            23.
        };
        let accent = u.accent_secondary;
        let chart_h = ((width - 2. * pad) * 0.37).min(if short {
            (u.height - 570.).clamp(39., 51.)
        } else if tiny {
            61.
        } else if compact {
            79.
        } else {
            110.
        });
        let photo_h = ((width - 2.) * 830. / 1200.).min(if tiny {
            (u.height - 502.).clamp(104., 164.)
        } else if compact {
            209.
        } else {
            270.
        });
        let serif = "Liberation Serif";
        let stats = row()
            .gap(u.p(if tiny { 5. } else { 9. }))
            .my(u.p(if short {
                6.
            } else if compact {
                8.
            } else {
                12.
            }))
            .children(
                [
                    format!("{} km", route.distance),
                    format!("{} m ascent", route.ascent),
                    route.time.clone(),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, t)| {
                    row()
                        .gap(u.p(if tiny { 5. } else { 9. }))
                        .when(i > 0, |d| d.child(u.dot(2.5, accent)))
                        .child(
                            u.label(t, if compact { 11.5 } else { 12. }, accent)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                }),
            );
        let byline = |s: &str| {
            div()
                .text_color(accent)
                .text_size(u.p(if compact { 9. } else { 10.2 }))
                .line_height(u.p(14.))
                .font_weight(FontWeight::BOLD)
                .truncate()
                .child(
                    s.to_uppercase()
                        .chars()
                        .map(|c| c.to_string())
                        .collect::<Vec<_>>()
                        .join(" "),
                )
        };
        u.card()
            .flex_none()
            .w(u.p(width))
            .bg(u.bg_canvas)
            .overflow_hidden()
            .border_color(u.border_subtle)
            .shadow_sm()
            .child(
                img(if u.light() {
                    "alpine.webp"
                } else {
                    "alpine-night.webp"
                })
                .flex_none()
                .object_fit(ObjectFit::Cover)
                .w_full()
                .h(u.p(photo_h))
                .rounded_t(u.p(11.)),
            )
            .child(
                col()
                    .flex_none()
                    .p(u.p(pad))
                    .child(
                        row()
                            .gap(u.p(8.))
                            .child(byline(&guide.region))
                            .child(u.dot(2.5, accent))
                            .child(byline(&guide.state)),
                    )
                    .child(
                        div()
                            .font_family(serif)
                            .text_size(u.p(if tiny {
                                29.
                            } else if compact {
                                33.
                            } else {
                                39.5
                            }))
                            .line_height(u.p(if tiny {
                                33.
                            } else if compact {
                                39.
                            } else {
                                45.
                            }))
                            .mt(u.p(4.))
                            .child(route.name.clone()),
                    )
                    .child(stats)
                    .child(
                        div()
                            .font_family(serif)
                            .text_size(u.p(if compact { 15.7 } else { 17.1 }))
                            .text_color(u.ink())
                            .line_height(u.p(if compact { 20. } else { 23.5 }))
                            .child(route.description.clone()),
                    )
                    .child(u.line().mt(u.p(if short {
                        9.
                    } else if compact {
                        13.
                    } else {
                        20.
                    })))
                    .child(
                        row()
                            .mt(u.p(if short {
                                8.
                            } else if compact {
                                11.
                            } else {
                                17.
                            }))
                            .mb(u.p(6.))
                            .child(u.sub("Elevation gain").font_weight(FontWeight::MEDIUM))
                            .child(space())
                            .child(
                                u.label(format!("{} m", route.ascent), 12.5, accent)
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(elevation(u, route.profile.clone()).h(u.p(chart_h)))
                    .child(
                        row()
                            .child(u.label("0 km", 11., u.text_secondary))
                            .child(space())
                            .child(u.label(
                                format!("{} km", route.distance),
                                11.,
                                u.text_secondary,
                            )),
                    ),
            )
    }

    fn trail_controls(&self, u: &Ui, n: usize, index: usize, cx: &mut Context<Self>) -> Div {
        row()
            .flex_1()
            .min_h(u.p(if u.height < 680. { 39. } else { 48. }))
            .justify_center()
            .gap(u.p(12.))
            .child(
                u.button("previous-trail", "left", cx, move |s, _| {
                    s.ui.slide = (index + n - 1) % n
                })
                .aria_label("Previous trail")
                .tooltip(u.hint("Previous trail")),
            )
            .child(row().children((0..n).map(|i| {
                u.hit(format!("trail-{i}"), cx, move |s, _| s.ui.slide = i)
                    .aria_label(format!("Trail {}", i + 1))
                    .aria_selected(i == index)
                    .justify_center()
                    .w(u.p(if n > 8 { 11. } else { 16. }))
                    .h(u.p(26.))
                    .child(u.dot(
                        6.,
                        u.text_primary.opacity(if i == index { 0.95 } else { 0.21 }),
                    ))
            })))
            .child(
                u.button("next-trail", "right", cx, move |s, _| {
                    s.ui.slide = (index + 1) % n
                })
                .aria_label("Next trail")
                .tooltip(u.hint("Next trail")),
            )
    }
    fn file_overview(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let mut list = col().w(u.p(width)).flex_none().pb(u.p(20.));
        let Some(tab) = self.workspace.current() else {
            return list.child(u.sub("Choose a file to preview."));
        };
        let Some(state) = tab.state.as_ref() else {
            return list
                .child(u.sub(tab.name()))
                .child(u.sub("No text preview available."));
        };
        let text = state.read(cx).text();
        if tab.language() == "Markdown" && text.len() <= 128 * 1024 {
            use gpui_component::text::TextView;
            // Document input cannot trigger filesystem or network requests.
            return list.child(
                u.card()
                    .p(u.p(18.))
                    .text_size(u.p(14.))
                    .line_height(u.p(21.))
                    .child(
                        TextView::markdown(
                            ("document", self.workspace.current_index()),
                            text.to_string(),
                        )
                        .selectable(true)
                        .link(|_, _| None)
                        .image_source(|_| "file-image-large.svg".into()),
                    ),
            );
        }
        let info = format!(
            "{}   ·   {} lines   ·   {:.1} KB",
            tab.language(),
            text.lines_len(),
            text.len() as f32 / 1024.
        );
        list = list
            .child(
                row()
                    .flex_none()
                    .gap(u.p(12.))
                    .pb(u.p(18.))
                    .child(u.document(&tab.path, 52.))
                    .child(
                        col()
                            .flex_1()
                            .gap(u.p(4.))
                            .child(u.title(tab.name()))
                            .child(u.sub(info)),
                    ),
            )
            .child(u.line());
        let outline = &self.ui.outline;
        let count = outline.entries.iter().filter(|e| !e.problem).count();
        let on = outline.enclosing(state.read(cx).cursor_position().line);
        list = list.child(
            row()
                .flex_none()
                .h(u.p(50.))
                .child(u.text("Outline").font_weight(FontWeight::SEMIBOLD))
                .child(space())
                .child(u.sub(count.to_string()))
                .child(
                    u.button("search-symbols", "search", cx, |s, _| {
                        s.open(Some(Sheet::Symbols))
                    })
                    .tooltip(u.hint("Find a symbol  ·  Ctrl Shift O")),
                ),
        );
        for (i, e) in outline.entries.iter().take(150).enumerate() {
            let navigation::Destination::Code(pos) = e.target else {
                continue;
            };
            let selected = on.is_some_and(|entry| std::ptr::eq(entry, e));
            let symbol = e.detail.split_whitespace().next().unwrap_or("");
            let color = if e.problem {
                u.status_error
            } else if selected {
                u.active()
            } else {
                u.text_primary
            };
            list = list.child(
                u.choice(
                    format!("outline-{i}"),
                    selected.then(|| u.select()),
                    cx,
                    move |s, _| {
                        s.ui.jump = Some((pos.line, pos.character));
                        s.ui.preview_expanded = false;
                        s.ui.last_editor = None;
                    },
                )
                .h(u.p(32.))
                .flex_none()
                .gap(u.p(9.))
                .px(u.p(8.))
                .child(row().justify_center().w(u.p(16.)).child(if e.problem {
                    u.mark("error", 15., u.status_error)
                } else if matches!(symbol, "Function" | "Method") {
                    u.label("ƒ", 16., u.color(0xc4adf4, 0x7353a2))
                } else {
                    u.mark("package", 15., u.accent_secondary)
                }))
                .child(
                    u.label(e.label.clone(), 13., color)
                        .flex_1()
                        .font_family("JetBrains Mono"),
                )
                .child(u.label((pos.line + 1).to_string(), 12., u.text_muted)),
            );
        }
        if outline.entries.is_empty() {
            let note = outline.message.as_deref().unwrap_or(if outline.pending {
                "Reading syntax…"
            } else {
                "No symbols in this file."
            });
            list = list.child(u.sub(note.to_owned()).mb(u.p(12.)));
        }
        if outline.entries.len() > 150 {
            list = list.child(
                u.hit("more-symbols", cx, |s, _| s.open(Some(Sheet::Symbols)))
                    .p(u.p(8.))
                    .child(u.label("Show all symbols", 13., u.accent_primary)),
            );
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_uses_the_editable_manifest() {
        let text = include_str!("../../../../examples/Sierra/sierra.json");
        let guide = Guide::parse(text).unwrap();
        assert_eq!(guide.routes.len(), 3);
        assert_eq!(guide.routes[0].name, "Alpine Loop");
        assert_eq!(
            Guide::parse(&text.replace("Loop", "Pass")).unwrap().routes[0].name,
            "Alpine Pass"
        );
        assert!(Guide::parse(&text.replace("12, 18", "125, 18")).is_err());
        assert!(Guide::parse(r#"{"region":"A","state":"B","routes":[]}"#).is_err());
    }
}
