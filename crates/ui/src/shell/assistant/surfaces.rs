//! Shared workbench surfaces for assistant configuration. The bird is the
//! Wrenna app artwork. System glyphs identify controls, never providers.
use super::*;
use gpui::{Background, linear_color_stop, linear_gradient};

pub(super) fn material(u: &Ui, tint: Hsla, strength: f32) -> Background {
    linear_gradient(
        138.,
        linear_color_stop(u.bg_elevated.blend(tint.opacity(strength)), 0.),
        linear_color_stop(u.bg_canvas.blend(tint.opacity(strength * 0.16)), 1.),
    )
}

pub(super) fn header(
    u: &Ui,
    title: &'static str,
    summary: &'static str,
    width: f32,
    standalone: bool,
    cx: &mut Context<ForgeShell>,
) -> Div {
    let narrow = width < 420. * u.type_scale;
    let back = u
        .hit("assistant-return", cx, move |s, cx| {
            s.ui.show_chat();
            if standalone {
                s.run_command("env.ai", cx);
            }
        })
        .flex_none()
        .gap(u.p(3.))
        .px(u.p(7.))
        .h(u.p(27.))
        .bg(u.hover())
        .aria_label("Back to Chat")
        .tooltip(u.hint("Back to Chat  ·  Esc"))
        .child(u.mark("left", 13., u.active()))
        .child(
            u.label("Chat", 12.5, u.active())
                .font_weight(FontWeight::MEDIUM),
        );
    col()
        .flex_none()
        .gap(u.p(if narrow { 8. } else { 11. }))
        .child(
            row()
                .gap(u.p(8.))
                .child(
                    u.label(title, if narrow { 24. } else { 32. }, u.text_primary)
                        .font_weight(FontWeight::BOLD),
                )
                .child(space())
                .when(!narrow || standalone, |r| r.child(back)),
        )
        .child(options::detail(u, summary))
}

/// The same vector masks take their color from the active theme.
pub(super) fn illustration(u: &Ui, name: &'static str, tone: Hsla) -> gpui::Svg {
    gpui::svg()
        .path(name)
        .w(u.p(144.))
        .h(u.p(76.))
        .flex_none()
        .text_color(tone.opacity(if u.light() { 0.88 } else { 0.93 }))
}

/// The flight path is decoration. Use the same light and dark artwork as
/// the dock and the rest of the workbench for the agent itself.
pub(super) fn agent_art(u: &Ui, tone: Hsla) -> Div {
    row()
        .relative()
        .flex_none()
        .child(illustration(u, "assistant-flight.svg", tone))
        .child(
            div()
                .absolute()
                .right(u.p(14.))
                .top(u.p(3.))
                .child(u.brand(70.)),
        )
}

pub(super) fn caption(u: &Ui, text: &'static str) -> Div {
    u.label(text, 12.5, u.text_secondary)
        .font_weight(FontWeight::SEMIBOLD)
        .mb(u.p(7.))
        .ml(u.p(2.))
}

pub(super) fn chip(u: &Ui, label: impl Into<SharedString>, tone: Hsla) -> Div {
    u.label(label, 11.75, tone)
        .flex_none()
        .px(u.p(8.))
        .py(u.p(3.))
        .rounded_full()
        .bg(tone.opacity(if u.light() { 0.10 } else { 0.13 }))
        .font_weight(FontWeight::SEMIBOLD)
}

pub(super) fn glyph(u: &Ui, icon: &str, size: f32, tone: Hsla) -> Div {
    row()
        .flex_none()
        .justify_center()
        .size(u.p(size))
        .rounded(u.p(size * 0.28))
        .border_1()
        .border_color(tone.opacity(0.19))
        .bg(material(u, tone, 0.13))
        .child(u.mark(icon, size * 0.52, tone))
}

pub(super) fn frame(u: &Ui, item: impl IntoElement, first: bool, last: bool) -> Div {
    col()
        .flex_none()
        .px(u.p(4.))
        .bg(u.bg_elevated)
        .border_x_1()
        .border_color(u.hairline())
        .when(first, |d| d.rounded_t(u.p(13.)).border_t_1().pt(u.p(4.)))
        .when(!first, |d| {
            d.child(div().mx(u.p(9.)).h(px(1.)).bg(u.hairline()))
        })
        .when(last, |d| d.rounded_b(u.p(13.)).border_b_1().pb(u.p(4.)))
        .child(item)
}

pub(super) fn panel(u: &Ui, body: impl IntoElement, scroll: &gpui::ScrollHandle) -> Div {
    row()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .justify_center()
        .items_stretch()
        .child(
            div()
                .relative()
                .flex_1()
                .max_w(u.p(750. * u.type_scale.max(1.)))
                .overflow_hidden()
                .child(body)
                .child(gpui_component::scroll::Scrollbar::vertical(scroll)),
        )
}
