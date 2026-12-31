use super::*;
use gpui::{HighlightStyle, StyledText};
use gpui_component::input::Input as TextInput;
use std::{cell::Cell, rc::Rc};

const BAR: f32 = 29.;
const INSET: f32 = 8.;
const FAMILY: &str = "JetBrains Mono";

fn font(u: &Ui) -> f32 {
    (13. * u.type_scale).clamp(11., 15.)
}

fn line_height(u: &Ui) -> Pixels {
    u.p(font(u) + 5.)
}

fn monospace() -> gpui::FontFeatures {
    static FEATURES: std::sync::OnceLock<gpui::FontFeatures> = std::sync::OnceLock::new();
    FEATURES
        .get_or_init(gpui::FontFeatures::disable_ligatures)
        .clone()
}

pub(super) fn cell_advance(u: &Ui, cx: &App) -> Pixels {
    let text = cx.text_system();
    let mut font_spec = gpui::font(FAMILY);
    font_spec.features = monospace();
    let id = text.resolve_font(&font_spec);
    text.advance(id, u.p(font(u)), '0')
        .map(|size| size.width)
        .ok()
        .filter(|width| *width > px(0.))
        .unwrap_or_else(|| u.p(font(u) * 0.6))
}

pub(super) fn dimensions(u: &Ui, width: f32, height: f32, advance: Pixels) -> (u16, u16) {
    let width = u.p(width);
    let height = u.p(height - BAR - if height < 150. { 33. } else { 38. });
    let rows = height / line_height(u);
    let cols = (width - u.p(INSET) - px(1.)) / advance;
    (
        rows.floor().clamp(2., 80.) as u16,
        cols.floor().clamp(8., 320.) as u16,
    )
}

fn indexed(i: u8, light: bool) -> u32 {
    const DARK: [u32; 16] = [
        0x20242c, 0xee6969, 0x8bd68a, 0xf1c66d, 0x79aaf5, 0xc999f3, 0x78d3e3, 0xdce2e7, 0x828c98,
        0xff8c83, 0xa9ed9c, 0xffdf85, 0x9bc4ff, 0xe8acfc, 0x93ebea, 0xffffff,
    ];
    const LIGHT: [u32; 16] = [
        0x171b23, 0xb52134, 0x1b713a, 0x8e5800, 0x154caf, 0x7f369f, 0x006473, 0x646971, 0x737780,
        0xcb3548, 0x287d3e, 0x99650d, 0x2565c3, 0x9834af, 0x007483, 0xeeeef0,
    ];
    match i {
        0..=15 => {
            if light {
                LIGHT[i as usize]
            } else {
                DARK[i as usize]
            }
        }
        16..=231 => {
            let n = i - 16;
            let component = |n: u8| if n == 0 { 0 } else { 55 + 40 * u32::from(n) };
            component(n / 36) << 16 | component((n / 6) % 6) << 8 | component(n % 6)
        }
        _ => (8 + 10 * u32::from(i - 232)) * 0x010101,
    }
}
fn color(c: vt100::Color, light: bool) -> Option<Hsla> {
    match c {
        vt100::Color::Default => None,
        vt100::Color::Idx(n) => Some(rgb(indexed(n, light)).into()),
        vt100::Color::Rgb(r, g, b) => Some(rgb(u32::from_be_bytes([0, r, g, b])).into()),
    }
}

fn line(tab: &Tab, row: u16, u: &Ui, active: bool) -> StyledText {
    let screen = tab.parser.screen();
    let mut text = String::new();
    let mut spans: Vec<(std::ops::Range<usize>, HighlightStyle)> = vec![];
    for col in 0..screen.size().1 {
        let Some(cell) = screen.cell(row, col) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let pos = (row, col);
        let cursor = active
            && !screen.hide_cursor()
            && screen.scrollback() == 0
            && screen.cursor_position() == pos
            && tab.status.is_none();
        let selected = tab
            .selection
            .is_some_and(|(a, b)| pos >= a.min(b) && pos < a.max(b));
        let mut fg = color(cell.fgcolor(), u.light()).unwrap_or(u.text_primary);
        let mut bg = color(cell.bgcolor(), u.light());
        if cell.inverse() {
            let old = fg;
            fg = bg.unwrap_or(u.bg_canvas);
            bg = Some(old);
        }
        if selected {
            bg = Some(u.accent_primary.opacity(0.36));
        }
        if cursor {
            bg = Some(u.accent_primary);
            fg = u.bg_canvas;
        }
        let style = HighlightStyle {
            color: Some(if cell.dim() { fg.opacity(0.62) } else { fg }),
            background_color: bg,
            font_weight: cell.bold().then_some(FontWeight::BOLD),
            font_style: cell.italic().then_some(gpui::FontStyle::Italic),
            underline: cell.underline().then_some(gpui::UnderlineStyle {
                thickness: px(1.),
                color: Some(fg),
                wavy: false,
            }),
            ..Default::default()
        };
        let start = text.len();
        if cell.has_contents() {
            text.push_str(cell.contents());
        } else {
            text.push(' ');
        }
        if let Some((range, previous)) = spans.last_mut()
            && *previous == style
        {
            range.end = text.len();
        } else {
            spans.push((start..text.len(), style));
        }
    }
    StyledText::new(text).with_highlights(spans)
}

impl ForgeShell {
    fn terminal_pane(&self, u: &Ui, index: usize, cx: &mut Context<Self>) -> Div {
        let t = &self.project.terminals;
        let tab = &t.tabs[index];
        let id = tab.id;
        let active = index == t.index;
        let (rows, cols) = tab.parser.screen().size();
        let origin = Rc::new(Cell::new(gpui::point(px(0.), px(0.))));
        let painted = origin.clone();
        let line_h = line_height(u);
        let advance = cell_advance(u, cx);
        let inset = u.p(INSET) + px(1.);
        let to_cell = move |position: gpui::Point<Pixels>, boundary: bool| {
            let delta = position - origin.get();
            let r = (delta.y / line_h).floor() as u16;
            let x = (delta.x - inset) / advance;
            let c = if boundary { x.round() } else { x.floor() } as u16;
            (r.min(rows - 1), c.min(cols))
        };
        let down = to_cell.clone();
        let up = to_cell.clone();
        let wheel = to_cell.clone();
        let mut pane = col()
            .relative()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .border_l_1()
            .border_color(if active {
                u.accent_primary
            } else {
                u.hairline()
            })
            .pl(u.p(INSET))
            .cursor_text()
            .font_family(FAMILY)
            .font_features(monospace())
            .text_size(u.p(font(u)))
            .line_height(line_h)
            .child(
                gpui::canvas(
                    move |bounds, _, _| painted.set(bounds.origin),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &gpui::MouseDownEvent, w, cx| {
                    let t = &mut s.project.terminals;
                    if let Some(i) = t.tabs.iter().position(|tab| tab.id == id) {
                        t.select(i);
                        if let Some(f) = &t.focus {
                            f.focus(w, cx);
                        }
                        let tab = &mut t.tabs[i];
                        let pos = down(e.position, false);
                        tab.mouse_pressed =
                            !e.modifiers.shift && tab.mouse(pointer::Action::Press, pos);
                        tab.last_motion = Some(pos);
                        tab.selection = (!tab.mouse_pressed).then(|| {
                            pointer::select(
                                tab.parser.screen(),
                                down(e.position, e.click_count == 1),
                                e.click_count,
                            )
                        });
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |s, e: &gpui::MouseUpEvent, _, _| {
                    if let Some(tab) = s.project.terminals.current().filter(|tab| tab.id == id) {
                        tab.release(up(e.position, false));
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |s, _: &gpui::MouseUpEvent, _, _| {
                    if let Some(tab) = s.project.terminals.current().filter(|tab| tab.id == id) {
                        tab.release(tab.last_motion.unwrap_or_default());
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |s, e: &gpui::MouseMoveEvent, _, cx| {
                let Some(tab) = s.project.terminals.current().filter(|tab| tab.id == id) else {
                    return;
                };
                if e.dragging()
                    && let Some((_, end)) = &mut tab.selection
                {
                    *end = to_cell(e.position, true);
                    cx.notify();
                } else if !e.modifiers.shift && (tab.mouse_pressed || e.pressed_button.is_none()) {
                    let pos = to_cell(e.position, false);
                    if tab.last_motion != Some(pos) {
                        let action = if tab.mouse_pressed {
                            pointer::Action::Drag
                        } else {
                            pointer::Action::Motion
                        };
                        tab.mouse(action, pos);
                        tab.last_motion = Some(pos);
                    }
                }
            }))
            .on_scroll(cx.listener(move |s, e: &gpui::ScrollEvent, _, cx| {
                if let Some(tab) = s.project.terminals.tabs.iter_mut().find(|tab| tab.id == id) {
                    let delta = e.delta.pixel_delta(line_h).y / line_h;
                    tab.wheel(delta, wheel(e.position, false), e.modifiers.shift);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        for r in 0..rows {
            pane = pane.child(
                div()
                    .h(line_h)
                    .flex_none()
                    .whitespace_nowrap()
                    .child(line(tab, r, u, active)),
            );
        }
        if let Some(status) = &tab.status {
            pane = pane.child(
                u.sub(status.clone())
                    .id(format!("terminal-status-{id}"))
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .text_ellipsis()
                    .bg(u.bg_surface)
                    .px(u.p(10.))
                    .tooltip(u.hint(status.clone())),
            );
        }
        if tab.parser.screen().scrollback() != 0 {
            let offset = tab.parser.screen().scrollback();
            pane = pane.child(
                u.hit(format!("term-latest-{id}"), cx, move |s, _| {
                    let t = &mut s.project.terminals;
                    if let Some(i) = t.tabs.iter().position(|tab| tab.id == id) {
                        t.select(i);
                        t.tabs[i].scroll(-(SCROLLBACK as isize));
                    }
                })
                .role(gpui::Role::Button)
                .aria_label("Jump to latest output")
                .tooltip(u.hint("Jump to latest output"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .absolute()
                .right(u.p(8.))
                .bottom(u.p(if tab.status.is_some() { 21. } else { 4. }))
                .gap(u.p(4.))
                .px(u.p(8.))
                .py(u.p(3.))
                .bg(u.bg_elevated)
                .border_1()
                .border_color(u.hairline())
                .child(u.mark("down", 13., u.active()))
                .child(u.label(format!("{offset} below"), 12., u.active())),
            );
        }
        pane
    }

    pub(in crate::shell::project_tools) fn terminal_view(
        &self,
        u: &Ui,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = &self.project.terminals;
        let mut body = col()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when_some(t.focus.as_ref(), |d, f| d.track_focus(f));
        if t.tabs.is_empty() {
            return body.child(
                col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap(u.p(8.))
                    .child(
                        u.hit("pty-launch", cx, |s, cx| s.start_terminal(false, cx))
                            .aria_label("Start interactive shell")
                            .tooltip(u.hint("Start interactive shell  ·  Ctrl `"))
                            .gap(u.p(7.))
                            .px(u.p(12.))
                            .h(u.p(34.))
                            .bg(u.select())
                            .child(u.mark("log", 16., u.active()))
                            .child(
                                u.label("Start interactive shell", 13., u.active())
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                u.sub("Ctrl `")
                                    .ml(u.p(4.))
                                    .px(u.p(5.))
                                    .py(u.p(2.))
                                    .rounded(u.p(4.))
                                    .bg(u.bg_surface),
                            ),
                    )
                    .when_some(t.message.as_ref(), |d, message| {
                        d.child(
                            u.sub(message.clone())
                                .text_color(u.status_warning)
                                .px(u.p(12.))
                                .text_ellipsis(),
                        )
                    }),
            );
        }
        let mut bar = row()
            .h(u.p(BAR))
            .w_full()
            .px(u.p(7.))
            .gap(u.p(3.))
            .flex_none();
        if let Some(field) = &t.search
            && t.searching
        {
            bar = bar
                .child(
                    div().flex_1().min_w_0().child(
                        TextInput::new(field)
                            .appearance(false)
                            .bordered(false)
                            .aria_label("Search terminal"),
                    ),
                )
                .child(u.sub(
                    if let Some(tab) = t.tabs.get(t.index)
                        && !tab.matches.is_empty()
                    {
                        format!(
                            "{} / {}{}",
                            tab.found + 1,
                            tab.matches.len().min(search::LIMIT),
                            if tab.matches.len() > search::LIMIT {
                                "+"
                            } else {
                                ""
                            }
                        )
                    } else {
                        "0 matches".to_owned()
                    },
                ));
            for (icon, step) in [("left", -1), ("right", 1)] {
                bar = bar.child(
                    u.button(format!("term-find-{icon}"), icon, cx, move |s, _| {
                        if let Some(tab) = s.project.terminals.current() {
                            tab.jump(step);
                        }
                    })
                    .size(u.p(24.))
                    .aria_label(if step < 0 {
                        "Previous match"
                    } else {
                        "Next match"
                    })
                    .tooltip(u.hint(if step < 0 {
                        "Previous match  ·  Shift Enter"
                    } else {
                        "Next match  ·  Enter"
                    })),
                );
            }
            bar = bar.child(
                u.button("term-find-end", "close", cx, |s, _| {
                    let t = &mut s.project.terminals;
                    t.searching = false;
                    t.request_focus = true;
                })
                .size(u.p(24.))
                .tooltip(u.hint("Close search")),
            );
        } else {
            let mut tabs = row()
                .id("shell-tabs")
                .role(gpui::Role::TabList)
                .aria_label("Interactive shells")
                .track_scroll(&t.tab_scroll)
                .min_w_0()
                .flex_1()
                .gap(u.p(4.))
                .overflow_x_scroll();
            for (i, tab) in t.tabs.iter().enumerate() {
                tabs = tabs.child(
                    u.choice(
                        format!("pty-{}", tab.id),
                        (t.index == i).then(|| u.select()),
                        cx,
                        move |s, _| s.project.terminals.select(i),
                    )
                    .h(u.p(24.))
                    .px(u.p(8.))
                    .gap(u.p(5.))
                    .flex_none()
                    .role(gpui::Role::Tab)
                    .aria_label(tab.title.clone())
                    .aria_selected(t.index == i)
                    .when(t.index != i, |d| {
                        d.tooltip(u.hint("Shift-click to view beside the current shell"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, event: &gpui::MouseDownEvent, _, cx| {
                                    let t = &mut s.project.terminals;
                                    if event.modifiers.shift && t.index != i && i < t.tabs.len() {
                                        t.split = Some(i);
                                        t.select(i);
                                        cx.notify();
                                    }
                                }),
                            )
                    })
                    .child(u.dot(
                        6.,
                        if tab.status.is_some() {
                            u.text_muted
                        } else if t.index == i {
                            u.status_success
                        } else {
                            u.accent_primary
                        },
                    ))
                    .child(u.label(tab.title.clone(), 12., u.ink())),
                );
            }
            bar = bar.child(tabs);
            let mac = cx.platform_info().os == gpui::OperatingSystem::Mac;
            for (id, icon, label) in [
                (
                    "split",
                    "split",
                    if t.split.is_some() {
                        "Collapse split  ·  Ctrl Shift D"
                    } else {
                        "Split terminal  ·  Ctrl Shift D"
                    },
                ),
                (
                    "search",
                    "search",
                    if mac {
                        "Find in scrollback  ·  ⌘ F"
                    } else {
                        "Find in scrollback  ·  Ctrl Shift F"
                    },
                ),
                (
                    "copy",
                    "copy",
                    if mac {
                        "Copy selection or screen  ·  ⌘ C"
                    } else {
                        "Copy selection or screen  ·  Ctrl Shift C"
                    },
                ),
                (
                    "paste",
                    "doc",
                    if mac {
                        "Paste  ·  ⌘ V"
                    } else {
                        "Paste  ·  Ctrl Shift V"
                    },
                ),
                ("signal", "stop", "Interrupt foreground process  ·  Ctrl C"),
                ("close", "delete", "Terminate active shell  ·  Ctrl Shift W"),
            ] {
                bar = bar.child(
                    u.button(format!("pty-{id}"), icon, cx, move |s, cx| {
                        let t = &mut s.project.terminals;
                        match id {
                            "split" => s.toggle_terminal_split(cx),
                            "search" => t.searching = true,
                            "copy" => t.copy(cx),
                            "paste" => t.paste(cx),
                            "signal" => {
                                t.send(vec![3]);
                            }
                            _ => t.close(),
                        }
                    })
                    .size(u.p(24.))
                    .aria_label(label)
                    .tooltip(u.hint(label)),
                );
            }
            bar = bar.child(
                u.button("pty-new", "plus", cx, |s, cx| s.start_terminal(false, cx))
                    .size(u.p(24.))
                    .aria_label("New shell")
                    .tooltip(u.hint("New shell  ·  Ctrl Shift T")),
            );
        }
        body = body.child(bar);
        let (left, right) = if let Some(i) = t.split {
            (t.index.min(i), Some(t.index.max(i)))
        } else {
            (t.index, None)
        };
        let mut panes = row().min_h_0().flex_1();
        if let Some(right) = right {
            let (area, ratio) = self.terminal_split();
            panes = panes
                .child(
                    row()
                        .flex_none()
                        .h_full()
                        .w(u.p(area.0 * ratio))
                        .child(self.terminal_pane(u, left, cx)),
                )
                .child(self.resize(u, Edge::Terminal(area), ratio, cx))
                .child(self.terminal_pane(u, right, cx));
        } else {
            panes = panes.child(self.terminal_pane(u, left, cx));
        }
        body.child(panes)
            .when_some(t.message.as_ref(), |d, message| {
                d.child(
                    u.sub(message.clone())
                        .absolute()
                        .right(u.p(8.))
                        .bottom(u.p(7.))
                        .rounded(u.p(6.))
                        .text_color(u.status_warning)
                        .bg(u.bg_elevated)
                        .px(u.p(8.))
                        .py(u.p(3.)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_terminals_keep_both_shells_visible() {
        assert_eq!(SplitArea(300.).terminal_ratio(0.9), 0.5);
        assert_eq!(SplitArea(640.).terminal_ratio(0.1), 0.25);
        assert_eq!(SplitArea(640.).terminal_ratio(0.9), 0.75);
        assert_eq!(SplitArea(1200.).terminal_ratio(0.4), 0.4);
    }
    #[test]
    fn xterm_cube_and_gray_ramp() {
        assert_eq!(indexed(16, false), 0);
        assert_eq!(indexed(196, true), 0xff0000);
        assert_eq!(indexed(231, false), 0xffffff);
        assert_eq!(indexed(232, false), 0x080808);
        assert_eq!(indexed(255, false), 0xeeeeee);
    }
}
