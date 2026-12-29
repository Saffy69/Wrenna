use super::*;

pub(super) const ACTIONS: [(&str, &str); 5] = [
    ("play", "Create New Mission"),
    ("open", "Open Project"),
    ("sun", "Toggle Theme"),
    ("package", "Manage Extensions"),
    ("log", "View Logs"),
];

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
