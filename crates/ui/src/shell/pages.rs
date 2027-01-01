use super::*;
use std::{cell::Cell, rc::Rc};

// GPUI keeps the focus and activation semantics of a button, but a plain
// Div doesn't report its bounds to the surrounding scroll view.
#[derive(Default, Clone, PartialEq, gpui::Action)]
#[action(no_json, no_register)]
struct SettingBounds(Cell<Option<gpui::Bounds<Pixels>>>);

trait SettingControl {
    fn setting(self, u: &Ui) -> Self;
}

impl SettingControl for gpui::Stateful<Div> {
    fn setting(self, u: &Ui) -> Self {
        let bounds = Rc::new(Cell::default());
        self.tab_index(0)
            .role(gpui::Role::Button)
            .focus_visible(|d| {
                d.bg(u.select()).shadow(vec![gpui::BoxShadow {
                    color: u.border_focus,
                    offset: Default::default(),
                    blur_radius: px(0.),
                    spread_radius: u.p(2.),
                    inset: false,
                }])
            })
            .relative()
            .on_action({
                let bounds = bounds.clone();
                move |request: &SettingBounds, _, _| request.0.set(Some(bounds.get()))
            })
            .child(
                gpui::canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
    }
}

fn reveal_delta(viewport: gpui::Bounds<Pixels>, control: gpui::Bounds<Pixels>) -> Pixels {
    if control.size.height <= px(0.) {
        return px(0.);
    }
    let margin = px(6.);
    (viewport.top() - control.top() + margin).max(px(0.))
        + (viewport.bottom() - control.bottom() - margin).min(px(0.))
}

pub(super) fn reveal_control(scroll: &gpui::ScrollHandle, control: gpui::Bounds<Pixels>) {
    let delta = reveal_delta(scroll.bounds(), control);
    let mut offset = scroll.offset();
    offset.y = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
    scroll.set_offset(offset);
}

impl Ui {
    fn page(&self, icon: &str, title: &str, description: &str) -> Div {
        self.panel()
            .h_full()
            .flex_1()
            .child(
                row()
                    .flex_none()
                    .h(self.p(65.))
                    .px(self.p(24.))
                    .gap(self.p(14.))
                    .child(self.tile(icon, 36., self.accent_primary))
                    .child(self.title(title.to_owned()))
                    .child(space())
                    .child(self.sub(description.to_owned())),
            )
            .child(self.line())
    }
    fn group(&self, name: &str) -> Div {
        div().mt(self.p(18.)).mb(self.p(5.)).child(
            self.label(name.to_owned(), 14., self.text_primary)
                .font_weight(FontWeight::SEMIBOLD),
        )
    }

    fn option_text(&self, title: &str, detail: &str) -> Div {
        col()
            .flex_1()
            .gap(self.p(3.))
            .child(self.text(title.to_owned()).font_weight(FontWeight::MEDIUM))
            .child(self.sub(detail.to_owned()))
    }

    pub(super) fn switch_track(&self, name: &'static str, on: bool) -> Div {
        row()
            .relative()
            .flex_none()
            .h(self.p(23.))
            .w(self.p(40.))
            .rounded_full()
            .bg(if on {
                self.color(0x37b679, 0x238453)
            } else {
                self.text_muted.opacity(0.45)
            })
            .child(
                self.dot(19., gpui::white())
                    .shadow_sm()
                    .absolute()
                    .top(self.p(2.))
                    .with_spring(
                        format!("track-{name}"),
                        self.spring(self.p(if on { 19. } else { 2. })),
                        |d, x| d.left(x),
                    ),
            )
    }

    fn switch(
        &self,
        name: &'static str,
        description: &'static str,
        icon: &'static str,
        on: bool,
        cx: &mut Context<ForgeShell>,
        action: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
    ) -> gpui::Stateful<Div> {
        self.hit(name, cx, action)
            .setting(self)
            .flex_none()
            .px(self.p(13.))
            .py(self.p(12.))
            .gap(self.p(14.))
            .aria_label(name)
            .aria_selected(on)
            .aria_value(if on { "Enabled" } else { "Disabled" })
            .child(self.tile(icon, 34., self.ink()))
            .child(self.option_text(name, description))
            .child(self.switch_track(name, on))
    }

    fn layout_thumbnail(&self, preset: LayoutPreset, selected: bool) -> Div {
        let color = if selected { self.active() } else { self.ink() };
        let panel = || div().rounded(self.p(3.)).bg(color.opacity(0.28));
        let code = || {
            col()
                .rounded(self.p(3.))
                .flex_1()
                .bg(color.opacity(0.15))
                .gap(self.p(3.))
                .pt(self.p(5.))
                .pl(self.p(5.))
                .children([0.54, 0.74, 0.4].map(|w| {
                    div()
                        .h(self.p(2.))
                        .w(gpui::relative(w))
                        .rounded_full()
                        .bg(color.opacity(0.67))
                }))
        };
        let mut layout = LayoutState::default();
        layout.apply_preset(preset);
        let mid = col()
            .flex_1()
            .h_full()
            .gap(self.p(3.))
            .when(preset == LayoutPreset::MissionFocus, |d| {
                d.child(panel().flex_1()).child(
                    row()
                        .h(self.p(12.))
                        .gap(self.p(3.))
                        .children((0..3).map(|_| panel().h_full().flex_1())),
                )
            })
            .when(preset != LayoutPreset::MissionFocus, |d| {
                d.child(code())
                    .when(layout.bottom_dock_open, |c| c.child(panel().h(self.p(8.))))
            });
        row()
            .w(self.p(86.))
            .h(self.p(49.))
            .gap(self.p(3.))
            .p(self.p(4.))
            .rounded(self.p(7.))
            .border_1()
            .border_color(color.opacity(0.5))
            .when(layout.left_dock_open, |d| {
                d.child(panel().h_full().w(self.p(14.)))
            })
            .child(mid)
            .when(layout.split_active, |d| d.child(code().h_full()))
            .when(preset == LayoutPreset::EditorPreview, |d| {
                d.child(panel().h_full().w(self.p(19.)))
            })
    }
}

fn is_current_layout(layout: &LayoutState, preset: LayoutPreset) -> bool {
    let mut expected = LayoutState::default();
    expected.apply_preset(preset);
    layout.preset == preset
        && layout.left_dock_open == expected.left_dock_open
        && layout.right_dock_open == expected.right_dock_open
        && layout.bottom_dock_open == expected.bottom_dock_open
        && layout.split_active == expected.split_active
}

impl ForgeShell {
    pub(super) fn settings_key(
        &self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = key.key.as_str();
        if key.modifiers.shift && k != "tab" {
            return false;
        }
        let scroll = &self.ui.preferences_scroll;
        match k {
            "tab" | "up" | "down" | "home" | "end" => {
                if matches!(k, "home" | "end") {
                    self.focus_handle.focus(window, cx);
                }
                if key.modifiers.shift || matches!(k, "up" | "end") {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                if let Some(focus) = window.focused(cx) {
                    let request = SettingBounds::default();
                    focus.dispatch_action(&request, window, cx);
                    if let Some(bounds) = request.0.get() {
                        reveal_control(scroll, bounds);
                    }
                }
            }
            "pageup" | "pagedown" => {
                self.focus_handle.focus(window, cx);
                let mut offset = scroll.offset();
                let page = scroll.bounds().size.height * 0.88;
                offset.y = (offset.y + if k == "pageup" { page } else { -page })
                    .clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(offset);
            }
            _ => return false,
        }
        true
    }

    fn store_preferences(&mut self, size: f32, wrap: bool, reduce_motion: bool) {
        let result = self
            .core
            .lock()
            .set_editor_preferences(size, wrap, reduce_motion);
        match result {
            Ok(()) => {
                self.ui.wrap = wrap;
                self.ui.no_motion = reduce_motion;
            }
            Err(e) => {
                self.core.lock().push_notification(
                    NotificationLevel::Error,
                    "Could not save preferences",
                    Some(e.to_string()),
                );
                self.open(Some(Sheet::Notifications));
            }
        }
    }

    fn font_size(&self) -> f32 {
        self.core
            .lock()
            .config()
            .typography
            .editor_font_size_px
            .clamp(11., 25.)
    }

    pub(super) fn adjust_font(&mut self, step: f32) {
        let current = self.font_size();
        let size = if step == 0. {
            forge_storage::TypographyConfig::default().editor_font_size_px
        } else {
            (current + step).clamp(11., 25.)
        };
        if size != current {
            self.store_preferences(size, self.ui.wrap, self.ui.no_motion);
        }
    }
    pub(super) fn toggle_wrap(&mut self) {
        self.store_preferences(self.font_size(), !self.ui.wrap, self.ui.no_motion);
    }

    fn theme_picker(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        // Draw these with the same appearance tokens as the editor. Custom
        // themes get the same preview and selection behavior as built-ins.
        let mut options = col().gap(u.p(12.)).flex_none();
        let mut ids = self.themes.available_ids();
        ids.sort_by_key(|id| match id.as_str() {
            "forge-daylight" => 0,
            "forge-obsidian" => 1,
            _ => 2,
        });
        for chunk in ids.chunks(2) {
            let mut line = row().gap(u.p(14.)).flex_none();
            for id in chunk {
                let theme = self.themes.resolve(id, false);
                let selected = &u.id == id;
                let light = theme.appearance == crate::ThemeAppearance::Light;
                let mut files = col()
                    .w(gpui::relative(0.26))
                    .h_full()
                    .gap(u.p(5.))
                    .p(u.p(9.))
                    .bg(theme.bg_rail)
                    .child(row().gap(u.p(3.)).mb(u.p(4.)).children(
                        [0xff6059, 0xfebc2e, 0x28c941].map(|v| u.dot(5., rgb(v).into())),
                    ));
                for i in 0..4 {
                    files = files.child(
                        row()
                            .gap(u.p(4.))
                            .rounded(u.p(3.))
                            .h(u.p(11.))
                            .px(u.p(4.))
                            .when(i == 1, |d| d.bg(theme.accent_primary.opacity(0.24)))
                            .child(u.dot(4., theme.text_secondary))
                            .child(
                                div()
                                    .w(gpui::relative([0.64, 0.4, 0.72, 0.5][i]))
                                    .rounded_full()
                                    .h(u.p(3.))
                                    .bg(theme.text_muted.opacity(0.65)),
                            ),
                    );
                }
                let source = col()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .bg(theme.bg_canvas)
                    .child(
                        row()
                            .h(u.p(23.))
                            .gap(u.p(6.))
                            .bg(theme.bg_surface)
                            .px(u.p(10.))
                            .child(u.document(std::path::Path::new("main.rs"), 13.))
                            .child(u.label("main.rs", 11.5, theme.text_secondary)),
                    )
                    .child(
                        col()
                            .py(u.p(6.))
                            .px(u.p(12.))
                            .gap(u.p(1.))
                            .font_family("JetBrains Mono")
                            .child(
                                row()
                                    .child(u.label("fn ", 12., theme.accent_secondary))
                                    .child(u.label("main", 12., theme.accent_primary))
                                    .child(u.label("() {", 12., theme.text_primary)),
                            )
                            .child(
                                row()
                                    .pl(u.p(12.))
                                    .child(u.label("launch", 12., theme.accent_primary))
                                    .child(u.label("();", 12., theme.text_primary)),
                            )
                            .child(u.label("}", 12., theme.text_primary)),
                    );
                let key = id.clone();
                let caption = row()
                    .w_full()
                    .px(u.p(11.))
                    .h(u.p(38.))
                    .gap(u.p(7.))
                    .child(u.icon(if light { "sun" } else { "moon" }, 16.))
                    .child(u.text(theme.name.clone()).font_weight(FontWeight::SEMIBOLD))
                    .child(space())
                    .when(selected, |d| {
                        d.child(u.mark("checked-fill", 17., u.accent_primary))
                    });
                let button = u
                    .choice(
                        format!("theme-{id}"),
                        selected.then_some(u.bg_canvas),
                        cx,
                        move |s, _| {
                            if selected {
                                return;
                            }
                            let result = s.core.lock().set_theme(key.clone());
                            if let Err(e) = result {
                                s.core.lock().push_notification(
                                    NotificationLevel::Error,
                                    "Cannot change theme",
                                    Some(e.to_string()),
                                );
                                s.open(Some(Sheet::Notifications));
                            }
                        },
                    )
                    .setting(u)
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .rounded(u.p(12.))
                    .aria_selected(selected)
                    .aria_label(theme.name)
                    .bg(u.bg_canvas)
                    .border_2()
                    .border_color(if selected {
                        u.accent_primary
                    } else {
                        u.border_subtle
                    })
                    .child(
                        row()
                            .w_full()
                            .h(u.p(95.))
                            .overflow_hidden()
                            .child(files)
                            .child(source),
                    )
                    .child(u.line())
                    .child(caption);
                line = line.child(button);
            }
            if chunk.len() == 1 && ids.len() > 1 {
                line = line.child(space());
            }
            options = options.child(line);
        }
        options
    }

    fn layout_picker(&self, u: &Ui, layout: &LayoutState, cx: &mut Context<Self>) -> Div {
        let small = self.ui.docks.available < 770. || u.type_scale > 1.12;
        let mut presets = row().flex_none().gap(u.p(if small { 6. } else { 10. }));
        for preset in LayoutPreset::ALL {
            let (label, detail, cmd) = match preset {
                LayoutPreset::EditorPreview => (
                    "Preview",
                    "Editor with preview and terminal",
                    "layout.preset.editor",
                ),
                LayoutPreset::MissionFocus => (
                    "Mission",
                    "Project overview and drafts",
                    "layout.preset.mission",
                ),
                LayoutPreset::CodeFocus => (
                    "Code",
                    "Editor with sidebar and terminal",
                    "layout.preset.code",
                ),
                LayoutPreset::SplitReview => {
                    ("Split", "Two editors side by side", "layout.preset.split")
                }
                LayoutPreset::Zen => ("Zen", "Editor without docks", "layout.preset.zen"),
            };
            let selected = is_current_layout(layout, preset);
            presets = presets.child(
                u.choice(
                    format!("apply-{cmd}"),
                    selected.then(|| u.select()),
                    cx,
                    move |s, cx| s.run_command(cmd, cx),
                )
                .setting(u)
                .flex_1()
                .min_w_0()
                .flex_col()
                .justify_center()
                .gap(u.p(9.))
                .py(u.p(13.))
                .rounded(u.p(11.))
                .border_1()
                .border_color(if selected {
                    u.accent_primary
                } else {
                    u.border_subtle
                })
                .when(!selected, |d| d.bg(u.bg_canvas))
                .aria_label(preset.label())
                .aria_selected(selected)
                .tooltip(u.hint(format!("{}  ·  {detail}", preset.label())))
                .child(u.layout_thumbnail(preset, selected))
                .child(
                    u.label(
                        if small { label } else { preset.label() },
                        12.5,
                        if selected { u.active() } else { u.text_primary },
                    )
                    .font_weight(FontWeight::MEDIUM),
                ),
            );
        }
        presets
    }

    fn keyboard_preferences(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        use forge_storage::Keymap;
        let prefs = &self.ui.keyboard.prefs;
        let compact = self.ui.docks.available < 700. || u.type_scale > 1.15;
        let mut choices = row().flex_none().p(u.p(3.)).rounded(u.p(9.)).bg(u.hover());
        for (preset, name) in [(Keymap::VsCode, "VS Code"), (Keymap::Vim, "Vim / Neovim")] {
            let active = prefs.preset == preset;
            choices = choices.child(
                u.choice(name, active.then_some(u.bg_elevated), cx, move |s, _| {
                    if active {
                        return;
                    }
                    let mut next = s.ui.keyboard.prefs.clone();
                    next.preset = preset;
                    s.save_keyboard(next);
                })
                .setting(u)
                .aria_label(name)
                .aria_selected(active)
                .h(u.p(28.))
                .px(u.p(if compact { 11. } else { 17. }))
                .justify_center()
                .rounded(u.p(7.))
                .when(active, |d| {
                    d.shadow_sm().border_1().border_color(u.hairline())
                })
                .child(
                    u.label(
                        name,
                        12.8,
                        if active {
                            u.text_primary
                        } else {
                            u.text_secondary
                        },
                    )
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }),
                ),
            );
        }
        let summary = match prefs.custom.len() {
            0 => "Add shortcuts that work with either preset".to_owned(),
            1 => "1 shortcut shared by both presets".to_owned(),
            n => format!("{n} shortcuts shared by both presets"),
        };
        let description = match (prefs.preset, compact) {
            (Keymap::VsCode, _) => "VS Code is the default",
            (Keymap::Vim, true) => "i to insert · Esc to exit",
            (Keymap::Vim, _) => "Start in Normal mode · i to insert · Esc to exit",
        };
        u.card()
            .p(u.p(4.))
            .child(
                row()
                    .flex_none()
                    .px(u.p(13.))
                    .py(u.p(12.))
                    .gap(u.p(14.))
                    .child(u.tile("keyboard", 34., u.ink()))
                    .child(u.option_text("Editor keymap", description))
                    .child(choices),
            )
            .child(u.line())
            .child(
                u.hit("custom-shortcuts", cx, |s, _| s.customize_shortcuts(true))
                    .setting(u)
                    .flex_none()
                    .px(u.p(13.))
                    .py(u.p(12.))
                    .gap(u.p(14.))
                    .aria_label("Edit custom shortcuts")
                    .child(u.tile("command", 34., u.ink()))
                    .child(u.option_text("Custom shortcuts", &summary))
                    .child(u.sub("Edit"))
                    .child(u.icon("right", 14.)),
            )
    }

    fn settings(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let (layout, family) = {
            let core = self.core.lock();
            (
                core.layout().clone(),
                core.config().typography.mono_font_family.clone(),
            )
        };
        let appearance = u
            .card()
            .p(u.p(4.))
            .child(u.switch(
                "Glass mode",
                "Translucent panels where supported",
                "appearance",
                u.glass_mode,
                cx,
                |s, cx| s.run_command("theme.toggle_glass", cx),
            ))
            .child(u.line())
            .child(u.switch(
                "Animations",
                if cx.reduce_motion() {
                    "Paused by your system’s Reduce Motion setting"
                } else {
                    "Animate dialogs, switches and activity graphs"
                },
                "pulse",
                !self.ui.no_motion,
                cx,
                |s, _| s.store_preferences(s.font_size(), s.ui.wrap, !s.ui.no_motion),
            ));
        let mut font = row()
            .px(u.p(13.))
            .py(u.p(12.))
            .gap(u.p(14.))
            .child(u.tile("code", 34., u.ink()))
            .child(u.option_text("Editor font", &family))
            .child(
                div()
                    .font_family(family)
                    .text_size(u.p(self.font_size()))
                    .child("Aa 01"),
            );
        for (id, icon, name, step) in [
            ("smaller", "minus", "Smaller text  ·  Ctrl −", -1.),
            ("larger", "plus", "Larger text  ·  Ctrl +", 1.),
        ] {
            if step > 0. {
                font = font.child(
                    u.hit("reset-font", cx, |s, _| s.adjust_font(0.))
                        .setting(u)
                        .w(u.p(68.))
                        .h(u.p(32.))
                        .justify_center()
                        .aria_label("Reset editor font size")
                        .tooltip(u.hint("Reset font size  ·  Ctrl 0"))
                        .child(u.sub(format!("{} px", self.font_size()))),
                );
            }
            font = font.child(
                u.button(id, icon, cx, move |s, _| s.adjust_font(step))
                    .setting(u)
                    .aria_label(name)
                    .tooltip(u.hint(name))
                    .bg(u.hover())
                    .when(
                        (self.font_size() + step).clamp(11., 25.) == self.font_size(),
                        |d| d.opacity(0.4).cursor_default().tab_stop(false),
                    ),
            );
        }
        let editor = u
            .card()
            .p(u.p(4.))
            .child(font)
            .child(u.line())
            .child(u.switch(
                "Word wrap",
                "Wrap long lines at the edge of each pane",
                "return",
                self.ui.wrap,
                cx,
                |s, _| s.toggle_wrap(),
            ))
            .child(u.line())
            .child(u.switch(
                "Inlay hints",
                "Show types and parameter names from the language server",
                "editor",
                self.core.lock().config().inlay_hints,
                cx,
                |s, cx| s.toggle_hints(cx),
            ));
        col()
            .flex_none()
            .gap(u.p(8.))
            .child(
                row().child(u.group("Appearance")).child(space()).child(
                    u.hit("shortcuts", cx, |s, _| s.open(Some(Sheet::Shortcuts)))
                        .setting(u)
                        .aria_label("Keyboard shortcuts")
                        .mt(u.p(10.))
                        .h(u.p(31.))
                        .gap(u.p(7.))
                        .px(u.p(9.))
                        .tooltip(u.hint("Keyboard shortcuts  ·  F1"))
                        .child(u.icon("command", 16.))
                        .child(u.sub("Keyboard shortcuts"))
                        .child(
                            u.label("F1", 11.5, u.ink())
                                .px(u.p(5.))
                                .bg(u.hover())
                                .rounded(u.p(4.)),
                        ),
                ),
            )
            .child(self.theme_picker(u, cx).mb(u.p(5.)))
            .child(appearance)
            .child(u.group("Keyboard shortcuts"))
            .child(self.keyboard_preferences(u, cx))
            .child(u.group("Editor"))
            .child(editor)
            .child(u.group("Layout"))
            .child(self.layout_picker(u, &layout, cx))
    }

    pub(super) fn preferences(&self, u: &Ui, view: View, cx: &mut Context<Self>) -> Div {
        if view == View::ModelCockpit {
            return u.panel().h_full().flex_1().child(self.model_options(
                u,
                self.ui.docks.available,
                true,
                cx,
            ));
        }
        let page = u.page("settings", "Settings", "Saved on this device");
        let content = self.settings(u, cx);
        let scroll = &self.ui.preferences_scroll;
        let list = col()
            .flex_none()
            .w(u.p(self.ui.docks.available.min(850.)))
            .px(u.p(27.))
            .pb(u.p(36.))
            .child(content);
        page.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    col()
                        .id(format!("preferences-{}", view.label()))
                        .items_center()
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .child(list),
                )
                .child(gpui_component::scroll::Scrollbar::vertical(scroll)),
        )
    }
    pub(super) fn inspector(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let mut files = u.card().p(u.p(4.)).gap(u.p(3.));
        for (i, t) in self.workspace.tabs.iter().enumerate() {
            let selected = self.workspace.current_index() == i;
            files = files.child(
                row()
                    .rounded(u.p(8.))
                    .h(u.p(37.))
                    .flex_none()
                    .when(selected, |r| r.bg(u.select()))
                    .child(
                        u.hit(format!("context-{i}"), cx, move |s, _| {
                            s.workspace.select_tab(i)
                        })
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px(u.p(7.))
                        .gap(u.p(8.))
                        .child(u.document(&t.path, 18.))
                        .tooltip(u.hint(t.description()))
                        .child(
                            u.sub(t.name())
                                .text_ellipsis_middle()
                                .text_color(if selected {
                                    u.accent_primary
                                } else {
                                    u.text_primary
                                }),
                        ),
                    )
                    .child(
                        u.button(format!("attach-tab-{i}"), "plus", cx, move |s, _| {
                            s.attach_tab(i)
                        })
                        .aria_label(format!("Attach {}", t.name()))
                        .tooltip(u.hint("Attach to chat")),
                    ),
            );
        }
        if self.workspace.tabs.is_empty() {
            files = files.child(u.sub("No open tabs").p(u.p(8.)));
        }
        let mut settings = u.card().p(u.p(4.));
        for (index, icon, title, value, tint) in [
            (
                3,
                "models",
                "Model",
                self.ui.models.label().to_owned(),
                u.violet(),
            ),
            (
                2,
                "config",
                "Tools",
                self.ui.permission_count_label(),
                u.accent_secondary,
            ),
        ] {
            settings = settings.child(
                u.hit(title, cx, move |s, _| {
                    s.ui.assistant_mode(index);
                })
                .px(u.p(7.))
                .h(u.p(58.))
                .gap(u.p(10.))
                .when(index == 3, |d| d.child(u.brand(30.)))
                .when(index != 3, |d| d.child(u.tile(icon, 30., tint)))
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(3.))
                        .child(u.text(title).font_weight(FontWeight::MEDIUM))
                        .child(u.sub(value)),
                )
                .child(u.icon("right", 13.)),
            );
        }
        u.panel()
            .w(u.p(254.))
            .flex_none()
            .h_full()
            .child(
                row()
                    .flex_none()
                    .h(u.p(62.))
                    .px(u.p(16.))
                    .gap(u.p(8.))
                    .child(u.title("Context"))
                    .child(space())
                    .child(
                        u.button("hide-context", "dock", cx, |s, cx| {
                            s.run_command("dock.toggle_right", cx)
                        })
                        .tooltip(u.hint("Hide context  ·  Ctrl Shift B")),
                    ),
            )
            .child(u.line())
            .child(
                col()
                    .id("context-scroll")
                    .overflow_y_scroll()
                    .flex_1()
                    .px(u.p(13.))
                    .pb(u.p(15.))
                    .child(
                        row()
                            .gap(u.p(8.))
                            .pt(u.p(18.))
                            .child(u.icon("project", 18.))
                            .child(
                                u.text(self.workspace.name())
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(u.group("Open tabs"))
                    .child(files)
                    .child(u.group("Assistant"))
                    .child(settings)
                    .child(
                        u.hit("cockpit", cx, |s, cx| {
                            s.run_command("env.model_cockpit", cx)
                        })
                        .mt(u.p(10.))
                        .px(u.p(6.))
                        .h(u.p(28.))
                        .gap(u.p(5.))
                        .child(u.sub("Model Cockpit"))
                        .child(u.icon("diagonal", 14.)),
                    ),
            )
            .child(u.line())
            .child(
                row()
                    .px(u.p(16.))
                    .py(u.p(15.))
                    .gap(u.p(9.))
                    .child(u.dot(7., u.text_muted))
                    .child(u.sub(self.ui.models.summary())),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_reveals_clipped_controls_and_leaves_fixed_controls_alone() {
        let bounds = |y, height| {
            gpui::Bounds::new(gpui::point(px(0.), px(y)), gpui::size(px(300.), px(height)))
        };
        let viewport = bounds(50., 200.);
        assert_eq!(reveal_delta(viewport, bounds(100., 40.)), px(0.));
        assert_eq!(reveal_delta(viewport, bounds(36., 40.)), px(20.));
        assert_eq!(reveal_delta(viewport, bounds(232., 40.)), px(-28.));
        assert_eq!(reveal_delta(viewport, Default::default()), px(0.));
    }

    #[test]
    fn layout_selection_matches_the_visible_docks() {
        for preset in LayoutPreset::ALL {
            let mut layout = LayoutState::default();
            layout.apply_preset(preset);
            assert!(is_current_layout(&layout, preset));
            layout.left_dock_open = !layout.left_dock_open;
            assert!(!is_current_layout(&layout, preset));
        }
    }
}
