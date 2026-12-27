use super::*;
use gpui::{PathBuilder, canvas, point};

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
        // In-memory examples have no working directory. Offer actual actions
        // instead of a simulated shell, branch list or system monitor.
        let mut buttons = row().gap(u.p(9.)).w_full();
        for (i, (icon, title)) in ACTIONS.into_iter().enumerate() {
            buttons = buttons.child(
                u.hit(title, cx, move |s, cx| s.quick(i, cx))
                    .aria_label(title)
                    .tooltip(u.hint(title))
                    .min_w_0()
                    .flex_1()
                    .flex_col()
                    .justify_center()
                    .h(u.p((h - 36.).min(90.)))
                    .gap(u.p(8.))
                    .bg(u.bg_elevated)
                    .child(u.mark(icon, 20., u.accent_primary))
                    .child(
                        u.text(["New mission", "Open folder", "Theme", "Extensions", "Logs"][i]),
                    ),
            );
        }
        col()
            .flex_none()
            .px(u.p(14.))
            .h(u.p(h))
            .justify_center()
            .gap(u.p(9.))
            .bg(u.bg_canvas)
            .child(u.sub("Open a project folder to run commands and use source control."))
            .child(buttons)
    }
}
