use super::*;
use gpui::{PathBuilder, canvas, point};

pub(super) const BRANCHES: [&str; 3] = ["main", "feature/settings", "review/ui"];
pub(super) const FILES: [&str; 3] = ["src/ui.rs", "src/main.rs", "Cargo.toml"];
pub(super) const ACTIONS: [(&str, &str); 5] = [
    ("play", "Create New Mission"),
    ("open", "Open Project"),
    ("sun", "Toggle Theme"),
    ("package", "Manage Extensions"),
    ("log", "View Logs"),
];

const SERIES: [&[u8]; 6] = [
    &[
        2, 1, 4, 10, 7, 11, 10, 7, 3, 4, 7, 4, 5, 13, 14, 10, 6, 5, 7, 12, 7, 14, 8,
    ],
    &[
        4, 3, 7, 12, 10, 6, 5, 3, 4, 9, 4, 7, 15, 14, 6, 5, 4, 7, 8, 16, 9, 17, 11,
    ],
    &[
        6, 3, 7, 16, 14, 6, 2, 3, 8, 10, 4, 13, 6, 8, 14, 18, 8, 9, 14, 8,
    ],
    &[1, 1, 1, 4, 12, 12, 4, 2, 3, 6, 16, 17],
    &[1, 1, 1, 1, 3, 4, 9, 15, 18, 14, 17, 20],
    &[2, 2, 2, 2, 7, 16, 18, 16, 12, 14, 19, 18],
];
pub(super) fn spark(index: usize, tick: u32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let data = SERIES[index];
            let p = |i: usize| {
                let v = data[i] as f32
                    + if i == 0 || tick == 0 {
                        0.
                    } else {
                        ((tick % 30) as f32 * 0.83 + i as f32).sin() * 1.1
                    };
                point(
                    bounds.left() + bounds.size.width * (i as f32 / (data.len() - 1) as f32),
                    bounds.bottom() - bounds.size.height * (v.clamp(1., 20.) / 21.),
                )
            };
            for fill in [true, false] {
                let mut b = if fill {
                    PathBuilder::fill()
                } else {
                    PathBuilder::stroke(px(1.25))
                };
                b.move_to(p(0));
                for i in 1..data.len() - 1 {
                    b.curve_to(
                        point((p(i).x + p(i + 1).x) * 0.5, (p(i).y + p(i + 1).y) * 0.5),
                        p(i),
                    )
                }
                b.line_to(p(data.len() - 1));
                if fill {
                    b.line_to(bounds.bottom_right());
                    b.line_to(bounds.bottom_left());
                    b.close()
                }
                if let Ok(path) = b.build() {
                    window.paint_path(path, color.opacity(if fill { 0.105 } else { 0.87 }))
                }
            }
        },
    )
    .size_full()
}
impl ForgeShell {
    pub(super) fn quick(&mut self, i: usize, cx: &mut Context<Self>) {
        match i {
            0 => self.open(Some(Sheet::NewMission)),
            1 => self.open(Some(Sheet::Projects)),
            2 => self.run_command("theme.toggle", cx),
            3 => self.run_command("env.extensions", cx),
            _ => self.open(Some(Sheet::Logs)),
        }
    }
    pub(super) fn tools(&self, u: &Ui, h: f32, cx: &mut Context<Self>) -> Div {
        if self.workspace.root.is_some() {
            return row()
                .flex_none()
                .h(u.p(h))
                .w_full()
                .child(self.project_dock(u, h, cx));
        }
        let narrow = u.width < 1500.;
        let tiny = u.width < 1250.;
        let mut actions = u
            .panel()
            .w(u.p(if tiny { 206. } else { 241. }))
            .flex_none()
            .h_full()
            .p(u.p(10.));
        actions = actions.child(
            div().ml(u.p(2.)).mb(u.p(11.)).child(
                row()
                    .gap(u.p(8.))
                    .child(u.icon("forge", 16.))
                    .child(u.title("Quick Actions")),
            ),
        );
        // Keep every action reachable even at the minimum dock height.
        let compact = h < 214.;
        let mut buttons = col().gap(u.p(5.)).flex_1();
        let mut pair = row().gap(u.p(5.)).flex_none();
        for (i, (icon, title)) in ACTIONS.into_iter().enumerate() {
            let color = [
                u.accent_primary,
                u.accent_secondary,
                u.color(0xff937a, 0xc04721),
                u.violet(),
                u.status_success,
            ][i];
            let short = compact && i > 0;
            let label = if short {
                ["", "Open", "Theme", "Add-ons", "Logs"][i]
            } else {
                title
            };
            let button = u
                .hit(title, cx, move |s, cx| s.quick(i, cx))
                .aria_label(title)
                .tooltip(u.hint(title))
                .h(u.p(if compact {
                    ((h - 64.) / 3.).min(38.)
                } else {
                    ((h - 78.) / 5.).min(36.)
                }))
                .gap(u.p(if short { 6. } else { 11. }))
                .px(u.p(if short { 7. } else { 14. }))
                .bg(u.bg_elevated)
                .child(u.mark(icon, 18., color))
                .child(
                    u.label(label, 12.5, u.text_primary)
                        .font_weight(FontWeight::MEDIUM),
                );
            if short {
                pair = pair.child(button.flex_1().min_w_0());
                if i % 2 == 0 {
                    buttons = buttons.child(pair);
                    pair = row().gap(u.p(5.)).flex_none();
                }
            } else {
                buttons = buttons.child(button.flex_none());
            }
        }
        row()
            .h(u.p(h))
            .flex_none()
            .gap(u.p(9.))
            .when(self.workspace.root.is_none(), |r| {
                r.child(self.terminal(u, cx))
            })
            .when(!tiny && self.workspace.root.is_none(), |r| {
                r.child(self.git(u, cx))
            })
            .when(!narrow, |r| r.child(self.monitor(u, cx)))
            .child(actions.child(buttons))
    }
    fn terminal(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let mut tabs = row()
            .id("terminal-tabs")
            .overflow_x_scroll()
            .flex_1()
            .min_w_0()
            .h_full()
            .pt(u.p(4.));
        for (i, title) in ["Terminal", "Problems (2)", "Output", "Debug Console"]
            .into_iter()
            .enumerate()
        {
            tabs = tabs.child(
                u.tab(title, title, i == self.ui.console, cx, move |s, _| {
                    s.ui.console = i
                })
                .flex_none()
                .px(u.p(if u.width < 1570. { 11. } else { 18. })),
            )
        }
        let mut out = col()
            .flex_1()
            .id("output")
            .overflow_scroll()
            .px(u.p(16.))
            .pt(u.p(9.))
            .font_family(
                self.core
                    .lock()
                    .config()
                    .typography
                    .mono_font_family
                    .clone(),
            )
            .text_size(u.p(13.3))
            .line_height(u.p(22.))
            .text_color(u.text_primary);
        let green = u.color(0x85df69, 0x247638);
        let blue = u.color(0x82c6ff, 0x115d97);
        let prompt = || {
            row()
                .flex_none()
                .whitespace_nowrap()
                .child(div().text_color(green).child("dev@forge"))
                .child(":")
                .child(div().text_color(blue).child("~/projects/forge"))
                .child("$ ")
        };
        match self.ui.console {
            0 => {
                if !self.ui.cleared {
                    out = out.child(prompt().child("cargo run"));
                    for (prefix, text) in [
                        ("    Compiling", " forge v0.1.0 (~/projects/forge)"),
                        (
                            "     Finished",
                            " dev [unoptimized + debuginfo] target(s) in 1.24s",
                        ),
                        ("      Running", " `target/debug/forge`"),
                    ] {
                        out = out.child(
                            row()
                                .whitespace_nowrap()
                                .flex_none()
                                .child(div().text_color(green).child(prefix))
                                .child(text),
                        )
                    }
                    out = out.child(
                        row()
                            .flex_none()
                            .my(u.p(11.))
                            .whitespace_nowrap()
                            .child(div().text_color(green).child("✓ "))
                            .child("Forge is running on ")
                            .child(div().text_color(blue).child("http://localhost:8880")),
                    )
                }
                out = out
                    .child(prompt().child(div().size(u.p(8.)).h(u.p(17.)).bg(
                        u.text_secondary.opacity(if self.ui.tick.is_multiple_of(2) {
                            0.85
                        } else {
                            0.42
                        }),
                    )))
                    .when(self.ui.terminals > 1, |o| {
                        o.child(u.sub(format!("Session {} · Local preview", self.ui.terminals)))
                    })
            }
            1 => {
                for (i, text) in [
                    "main.rs:2    Unused import ‘Window’",
                    "ui.rs:1      Unused import ‘Theme’",
                ]
                .into_iter()
                .enumerate()
                {
                    out = out.child(
                        u.hit(text, cx, move |s, _| s.workspace.select_tab(i))
                            .gap(u.p(10.))
                            .h(u.p(34.))
                            .child(u.dot(8., u.status_warning))
                            .child(text),
                    )
                }
            }
            2 => {
                out = out
                    .child("Build • forge v0.1.0")
                    .child("Finished in 1.24s")
                    .child("Exit code 0")
            }
            _ => out = out.child(u.sub("No active debug session")),
        }
        u.panel()
            .bg(u.bg_canvas)
            .flex_1()
            .h_full()
            .child(
                row()
                    .flex_none()
                    .h(u.p(42.))
                    .pr(u.p(4.))
                    .border_b_1()
                    .border_color(u.border_subtle)
                    .child(tabs)
                    .child(u.button("terminal-add", "plus", cx, |s, _| {
                        s.ui.console = 0;
                        s.ui.terminals += 1;
                        s.ui.cleared = true
                    }))
                    .child(u.button("clear", "delete", cx, |s, _| {
                        s.ui.cleared = true;
                        s.ui.console = 0
                    }))
                    .child(u.button("hide", "close", cx, |s, cx| {
                        s.run_command("dock.toggle_bottom", cx)
                    })),
            )
            .child(out)
    }
    fn git(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let count = self.ui.changes.iter().filter(|v| **v).count();
        let mut list = col()
            .id("changes")
            .overflow_y_scroll()
            .flex_1()
            .px(u.p(16.));
        list = list.child(
            u.hit("stage-all", cx, |s, _| {
                s.ui.staged = if s.ui.staged == s.ui.changes {
                    [false; 3]
                } else {
                    s.ui.changes
                }
            })
            .flex_none()
            .gap(u.p(15.))
            .h(u.p(32.))
            .child(u.mark(
                if count > 0 && self.ui.staged == self.ui.changes {
                    "checked"
                } else {
                    "box"
                },
                17.,
                u.accent_primary,
            ))
            .child(u.text("Changes"))
            .child(
                u.label(count.to_string(), 12., u.accent_primary)
                    .bg(u.select())
                    .px(u.p(6.))
                    .rounded_full(),
            ),
        );
        for (i, file) in FILES
            .into_iter()
            .enumerate()
            .filter(|(i, _)| self.ui.changes[*i])
        {
            list = list.child(
                row()
                    .h(u.p(28.))
                    .flex_none()
                    .gap(u.p(14.))
                    .child(
                        u.hit(format!("staged-{i}"), cx, move |s, _| {
                            s.ui.staged[i] = !s.ui.staged[i]
                        })
                        .gap(u.p(16.))
                        .aria_label(format!("Stage {file}"))
                        .child(u.mark(
                            if self.ui.staged[i] { "checked" } else { "box" },
                            16.,
                            u.accent_primary,
                        )),
                    )
                    .child(
                        u.hit(file, cx, move |s, _| s.open(Some(Sheet::Changes(i))))
                            .flex_1()
                            .justify_between()
                            .pr(u.p(16.))
                            .child(u.sub(file))
                            .child(
                                u.label("M", 11.5, u.accent_primary)
                                    .px(u.p(5.))
                                    .bg(u.select())
                                    .rounded(u.p(4.)),
                            ),
                    ),
            )
        }
        u.panel()
            .flex_none()
            .w(u.p(if u.width < 1500. { 270. } else { 337. }))
            .h_full()
            .px(u.p(15.))
            .pb(u.p(13.))
            .child(
                row()
                    .flex_none()
                    .h(u.p(42.))
                    .gap(u.p(6.))
                    .child(u.mark("branch", 20., u.accent_primary))
                    .child(u.title("Git"))
                    .child(u.label("Preview", 11.5, u.text_muted))
                    .child(space())
                    .child(
                        u.hit("git-branch", cx, |s, _| s.open(Some(Sheet::Branch)))
                            .gap(u.p(6.))
                            .child(u.sub(BRANCHES[self.ui.branch]).max_w(u.p(82.)))
                            .child(u.icon("down", 11.)),
                    )
                    .child(
                        u.button("activity", "arrow", cx, |s, _| s.open(Some(Sheet::Logs)))
                            .size(u.p(22.))
                            .opacity(0.75),
                    ),
            )
            .child(u.line())
            .child(list.mx(u.p(-15.)))
            .child(
                row()
                    .gap(u.p(12.))
                    .flex_none()
                    .h(u.p(36.))
                    .child(
                        u.hit("commit", cx, |s, _| s.open(Some(Sheet::Commit)))
                            .flex_1()
                            .h_full()
                            .justify_center()
                            .bg(u.color(0xd7af70, 0xd7af70))
                            .child(
                                u.label("Commit", 13., rgb(0x17130f).into())
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(
                        u.hit("discard", cx, |s, _| s.open(Some(Sheet::Discard)))
                            .flex_1()
                            .h_full()
                            .justify_center()
                            .bg(u.bg_elevated)
                            .border_1()
                            .border_color(u.border_subtle)
                            .child(u.text("Discard")),
                    ),
            )
    }
    fn monitor(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let mut metrics = col().flex_1().justify_between().mt(u.p(15.));
        for (i, (title, value, c)) in [
            ("CPU", "12%", u.color(0xecb954, 0xa76100)),
            ("Memory", "42%", u.color(0x6196bc, 0x2a618b)),
            ("Disk", "18%", u.color(0x5aa661, 0x347d43)),
        ]
        .into_iter()
        .enumerate()
        {
            metrics = metrics.child(
                col()
                    .flex_1()
                    .child(
                        row().justify_between().child(u.text(title)).child(
                            u.sub(value)
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(u.bg_elevated)
                                .rounded_full()
                                .px(u.p(6.))
                                .py(u.p(2.)),
                        ),
                    )
                    .child(div().h(u.p(18.)).w_full().child(spark(i, self.ui.tick, c))),
            )
        }
        u.panel()
            .flex_none()
            .h_full()
            .w(u.p(244.))
            .px(u.p(14.))
            .pt(u.p(11.))
            .child(
                u.hit("monitor", cx, |s, _| s.open(Some(Sheet::Metrics)))
                    .gap(u.p(6.))
                    .child(u.title("System Monitor"))
                    .child(u.label("Preview", 11.5, u.text_muted)),
            )
            .child(metrics)
    }
}
