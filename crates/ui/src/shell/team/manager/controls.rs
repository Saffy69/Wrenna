//! Native controls shared by the session manager and its file sheets.
use super::*;
use gpui::{BoxShadow, Role, Stateful, Toggled, linear_color_stop, linear_gradient, point};

type Button = Stateful<Div>;

pub(super) fn compact(u: &Ui) -> bool {
    u.height < 605. * u.type_scale.max(1.)
}

pub(super) fn symbol(u: &Ui, icon: &str) -> Div {
    let size = if compact(u) { 30. } else { 36. };
    row()
        .size(u.p(size))
        .flex_none()
        .rounded(u.p(size * 0.27))
        .justify_center()
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(0x58b8ff), 0.),
            linear_color_stop(rgb(0x086def), 1.),
        ))
        .child(u.mark(icon, size * 0.64, gpui::white()))
}

pub(super) fn group(u: &Ui) -> Div {
    col()
        .flex_none()
        .rounded(u.p(11.))
        .bg(group_fill(u))
        .border_1()
        .border_color(u.hairline())
}

pub(super) fn group_fill(u: &Ui) -> Hsla {
    if u.light() {
        u.bg_elevated
    } else {
        u.bg_surface.blend(u.text_primary.opacity(0.045))
    }
}

pub(super) fn rule(u: &Ui) -> Div {
    div().flex_none().h(px(1.)).mx(u.p(14.)).bg(u.hairline())
}

fn ring(u: &Ui) -> BoxShadow {
    BoxShadow {
        color: u.border_focus.opacity(0.58),
        offset: Default::default(),
        blur_radius: px(0.),
        spread_radius: u.p(2.),
        inset: false,
    }
}

fn lift(u: &Ui) -> BoxShadow {
    BoxShadow {
        color: gpui::black().opacity(if u.light() { 0.13 } else { 0.23 }),
        offset: point(px(0.), px(1.)),
        blur_radius: u.p(2.),
        spread_radius: px(0.),
        inset: false,
    }
}

impl Manager {
    // Only controls on the current page belong in the tab order. Row is the
    // index of the immediate child of the scroll container, when applicable.
    pub(super) fn control(
        &self,
        u: &Ui,
        action: Action,
        label: impl Into<SharedString>,
        row: Option<usize>,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        self.controls.borrow_mut().push((action, row));
        let focused = self.focus == Some(action);
        let fill = match action {
            Action::Mode(_) => group_fill(u),
            Action::Show(_) => u.bg_surface.blend(u.text_primary.opacity(0.08)),
            _ => u.bg_surface,
        };
        u.choice(
            format!("live-{action:?}"),
            Some(gpui::transparent_black()),
            cx,
            move |s, cx| s.session_action(action, cx),
        )
        .role(Role::Button)
        .aria_label(label.into())
        .flex_none()
        .justify_center()
        .when(
            matches!(action, Action::Mode(_) | Action::More | Action::Previous),
            |d| d.hover(|d| d.bg(fill.blend(u.hover()))),
        )
        .when(focused, |d| {
            d.aria_active_descendant()
                .when(!matches!(action, Action::Pick(_)), |d| {
                    // A transparent button would expose GPUI's entire shadow.
                    d.bg(fill).shadow(vec![ring(u)])
                })
        })
    }

    pub(super) fn button(
        &self,
        u: &Ui,
        action: Action,
        label: &'static str,
        primary: bool,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        let fill = if primary {
            u.color(0x0c70df, 0x066bd9)
        } else if u.light() {
            u.bg_elevated
        } else {
            u.bg_surface.blend(u.text_primary.opacity(0.13))
        };
        let ink = if primary {
            gpui::white()
        } else if action == Action::Stop {
            u.status_error
        } else {
            u.text_primary
        };
        let row = match action {
            Action::Browse | Action::Export | Action::Resume => Some(0),
            Action::Paste if self.invitation.is_some() => Some(0),
            _ => None,
        };
        self.control(u, action, label, row, cx)
            .when(primary, |d| d.role(Role::DefaultButton))
            .bg(fill)
            .hover(|d| d.bg(fill.blend(ink.opacity(0.065))))
            .border_1()
            .border_color(if primary {
                gpui::white().opacity(0.1)
            } else {
                u.hairline()
            })
            .when(self.focus != Some(action), |d| d.shadow(vec![lift(u)]))
            .min_w(u.p(76.))
            .h(u.p(30. * u.type_scale.max(1.)))
            .rounded(u.p(7.))
            .px(u.p(13.))
            .child(u.label(label, 13., ink).font_weight(FontWeight::MEDIUM))
    }

    pub(super) fn tabs(&self, u: &Ui, current: bool, cx: &mut Context<ForgeShell>) -> Button {
        let mut tabs = row()
            .id("session-pages")
            .role(Role::TabList)
            .aria_label("Live sessions")
            .flex_none()
            .mx(u.p(22.))
            .p(u.p(3.))
            .gap(u.p(3.))
            .rounded(u.p(9.))
            .bg(u.text_primary.opacity(0.08));
        let mut previous_selected = true;
        for (page, label) in [
            (Page::Current, "Current"),
            (Page::Saved, "Saved"),
            (Page::New, "New session"),
            (Page::Join, "Join"),
        ] {
            if page == Page::Current && !current {
                continue;
            }
            let selected = self.page == page;
            let action = Action::Show(page);
            let fill = if u.light() {
                u.bg_elevated
            } else {
                u.bg_surface.blend(u.text_primary.opacity(0.22))
            };
            let tab = self
                .control(u, action, label, None, cx)
                .role(Role::Tab)
                .aria_selected(selected)
                .flex_1()
                .min_w_0()
                .h(u.p(26. * u.type_scale.max(1.)))
                .rounded(u.p(6.))
                .when(!selected, |d| {
                    d.hover(|d| d.bg(u.bg_surface.blend(u.text_primary.opacity(0.14))))
                })
                .when(selected, |d| {
                    d.bg(fill)
                        .when(self.focus != Some(action), |d| d.shadow(vec![lift(u)]))
                })
                .when(!selected && !previous_selected, |d| {
                    d.child(
                        u.separator()
                            .absolute()
                            .left(u.p(-2.))
                            .h(u.p(14.))
                            .bg(u.text_primary.opacity(0.17)),
                    )
                })
                .child(
                    u.label(label, 13., if selected { u.text_primary } else { u.ink() })
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                );
            tabs = tabs.child(tab);
            previous_selected = selected;
        }
        tabs
    }

    pub(super) fn field_row(&self, u: &Ui, action: Action, label: &'static str) -> Div {
        row()
            .flex_none()
            .px(u.p(14.))
            .py(u.p(if compact(u) { 7. } else { 9. }))
            .child(u.text(label).w(u.p(122. * u.type_scale)).flex_none())
            .child(self.input(u, action, label))
    }

    pub(super) fn input(&self, u: &Ui, action: Action, label: &'static str) -> Div {
        let field = col().flex_1().min_w_0();
        let Some(input) = self.field(action) else {
            return field;
        };
        self.controls.borrow_mut().push((action, Some(0)));
        let focused = self.focus == Some(action);
        let height = u.p(30. * u.type_scale.max(1.));
        field.h(height).child(
            Input::new(input)
                .aria_label(label)
                .focus_bordered(false)
                .rounded(u.p(6.))
                .h(height)
                .text_size(u.p(13.5 * u.type_scale))
                .bg(u.bg_canvas)
                .border_color(if focused {
                    u.border_focus
                } else {
                    u.text_primary.opacity(0.18)
                })
                .when(focused, |d| d.shadow(vec![ring(u)])),
        )
    }

    pub(super) fn modes(&self, u: &Ui, cx: &mut Context<ForgeShell>) -> Button {
        let mut modes = row()
            .id("session-network")
            .role(Role::RadioGroup)
            .aria_label("Connection")
            .justify_between()
            .px(u.p(6.))
            .py(u.p(6.));
        for (mode, label) in [
            (None, "Offline"),
            (Some(Mode::Lan), "Host on LAN"),
            (Some(Mode::Internet), "Host on Internet"),
        ] {
            let selected = self.mode == mode;
            modes = modes.child(
                self.control(u, Action::Mode(mode), label, Some(1), cx)
                    .role(Role::RadioButton)
                    .aria_toggled(if selected {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .h(u.p(30. * u.type_scale.max(1.)))
                    .gap(u.p(7.))
                    .px(u.p(8.))
                    .child(
                        row()
                            .size(u.p(16.))
                            .flex_none()
                            .rounded_full()
                            .justify_center()
                            .border_1()
                            .border_color(u.text_primary.opacity(0.23))
                            .bg(u.bg_canvas)
                            .when(selected, |d| {
                                d.bg(u.color(0x1688ff, 0x0878e9))
                                    .border_color(gpui::transparent_black())
                                    .child(u.dot(7., gpui::white()))
                            }),
                    )
                    .child(u.label(label, 13., u.text_primary)),
            );
        }
        modes
    }
}
