use super::*;
use gpui::{AssetSource, ObjectFit, StyledImage};
use std::borrow::Cow;

const IMAGES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/images.rs"));
/// Static faces keep the weights distinct on backends without variable font axes.
pub fn register_fonts(cx: &App) -> anyhow::Result<()> {
    const FACES: &[&[u8]] = &[
        include_bytes!("../../../../assets/fonts/Inter-Regular.ttf"),
        include_bytes!("../../../../assets/fonts/Inter-Medium.ttf"),
        include_bytes!("../../../../assets/fonts/Inter-SemiBold.ttf"),
        include_bytes!("../../../../assets/fonts/Inter-Bold.ttf"),
        include_bytes!("../../../../assets/fonts/JetBrainsMono-Regular.ttf"),
    ];
    cx.text_system()
        .add_fonts(FACES.iter().copied().map(Cow::Borrowed).collect())
}

/// GPUI renders the same alpha masks at the device scale in both appearances.
pub struct Artwork;
impl AssetSource for Artwork {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path.starts_with("icons/") {
            return gpui_kit_assets::Assets.load(path);
        }
        Ok(IMAGES
            .binary_search_by_key(&path, |entry| entry.0)
            .ok()
            .map(|i| Cow::Borrowed(IMAGES[i].1)))
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(IMAGES
            .iter()
            .filter(|a| a.0.starts_with(path))
            .map(|a| a.0.into())
            .collect())
    }
}
#[derive(Clone)]
pub(super) struct Ui {
    pub theme: ForgeTheme,
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    pub type_scale: f32,
    pub reduced_motion: bool,
    pub corners: gpui::Corners<Pixels>,
}
impl std::ops::Deref for Ui {
    type Target = ForgeTheme;
    fn deref(&self) -> &ForgeTheme {
        &self.theme
    }
}
pub(super) fn row() -> Div {
    div().flex().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
pub(super) fn space() -> Div {
    div().flex_1()
}
impl Ui {
    pub fn new(theme: ForgeTheme, w: f32, h: f32) -> Self {
        // Let small windows reflow. Only step down the controls on compact displays.
        let scale = (w / 1180.).min(h / 795.).clamp(0.92, 1.0);
        Self {
            theme,
            scale,
            width: w / scale,
            height: h / scale,
            type_scale: 1.,
            reduced_motion: false,
            corners: Default::default(),
        }
    }
    pub fn p(&self, v: f32) -> Pixels {
        px(v * self.scale)
    }
    pub fn color(&self, dark: u32, light: u32) -> Hsla {
        rgb(if self.light() { light } else { dark }).into()
    }
    pub fn light(&self) -> bool {
        self.appearance == crate::ThemeAppearance::Light
    }
    pub fn select(&self) -> Hsla {
        if self.standard() {
            self.color(0x214468, 0xd5e7fb)
        } else {
            self.bg_surface.blend(self.accent_primary.opacity(0.18))
        }
    }
    fn standard(&self) -> bool {
        matches!(self.id.as_str(), "forge-obsidian" | "forge-daylight")
    }
    pub fn active(&self) -> Hsla {
        if self.standard() {
            self.color(0x85c3ff, 0x075fb9)
        } else {
            self.accent_primary
        }
    }
    pub fn selected_row(&self) -> Hsla {
        if self.standard() {
            self.color(0x414247, 0xdddbd4)
        } else {
            self.hover()
        }
    }
    pub fn hover(&self) -> Hsla {
        self.text_primary
            .opacity(if self.light() { 0.056 } else { 0.075 })
    }
    pub fn ink(&self) -> Hsla {
        self.text_primary.blend(self.text_secondary.opacity(0.52))
    }
    pub fn hairline(&self) -> Hsla {
        self.text_primary
            .opacity(if self.light() { 0.115 } else { 0.09 })
    }
    pub fn header_h(&self) -> f32 {
        if self.height < 790. {
            49.
        } else if self.height < 865. {
            53.
        } else {
            57.
        }
    }
    pub fn tab_h(&self) -> f32 {
        if self.height < 790. {
            38.
        } else if self.height < 865. {
            40.
        } else {
            42.
        }
    }
    pub fn status_h(&self) -> f32 {
        if self.height < 790. { 28. } else { 32. }
    }
    pub fn panel(&self) -> Div {
        col().bg(self.bg_surface).overflow_hidden()
    }
    pub fn separator(&self) -> Div {
        div()
            .flex_none()
            .w(px(1.))
            .h(self.p(16.))
            .bg(self.border_subtle)
    }
    pub fn line(&self) -> Div {
        div().h(px(1.)).flex_none().w_full().bg(self.border_subtle)
    }
    pub fn label(&self, label: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
        let size = self.p(size.max(11.75) * self.type_scale).max(px(11.));
        div()
            .min_w_0()
            .text_size(size)
            .line_height(size * 1.38)
            .text_color(color)
            .truncate()
            .child(label.into())
    }
    pub fn text(&self, label: impl Into<SharedString>) -> Div {
        self.label(label, 13.5, self.text_primary)
    }
    pub fn sub(&self, label: impl Into<SharedString>) -> Div {
        self.label(label, 12.5, self.text_secondary)
    }
    pub fn title(&self, label: impl Into<SharedString>) -> Div {
        self.label(label, 15.5, self.text_primary)
            .font_weight(FontWeight::SEMIBOLD)
    }
    pub fn icon(&self, name: &str, size: f32) -> gpui::Svg {
        let tint = match name {
            "forge" => self.text_primary,
            "success" => self.status_success,
            "warning" => self.status_warning,
            "error" => self.status_error,
            "checked" | "check" => self.accent_primary,
            _ => self.ink(),
        };
        let path = format!("{name}.svg");
        debug_assert!(
            IMAGES.binary_search_by_key(&path.as_str(), |a| a.0).is_ok(),
            "Missing icon {name}"
        );
        gpui::svg()
            .path(path)
            .size(self.p(size).round())
            .flex_none()
            .text_color(tint)
    }
    pub fn avatar(&self, index: usize, size: f32) -> gpui::Img {
        img(format!("person{index}.png"))
            .size(self.p(size))
            .rounded_full()
            .flex_none()
            .object_fit(ObjectFit::Cover)
    }
    pub fn violet(&self) -> Hsla {
        self.accent_secondary
    }
    pub fn mark(&self, name: &str, size: f32, color: Hsla) -> Div {
        div()
            .flex_none()
            .size(self.p(size).round())
            .child(self.icon(name, size).text_color(color))
    }
    pub fn tile(&self, icon: &str, size: f32, _color: Hsla) -> Div {
        row()
            .size(self.p(size))
            .flex_none()
            .justify_center()
            .rounded(self.p(size * 0.26))
            .bg(self.hover())
            .child(self.icon(icon, size * 0.58))
    }
    pub fn card(&self) -> Div {
        col()
            .flex_none()
            .rounded(self.p(12.))
            .border_1()
            .border_color(self.border_subtle)
            .bg(self.bg_canvas)
            .when(self.light(), |d| d.shadow_sm())
    }
    pub fn hint<T: Into<SharedString>>(
        &self,
        text: T,
    ) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + use<T> {
        let bg = self.bg_elevated;
        let fg = self.text_primary;
        let text = text.into();
        move |_, cx| {
            use gpui::AppContext;
            cx.new(|_| Hint(text.clone(), bg, fg)).into()
        }
    }
    pub fn spring(&self, target: Pixels) -> gpui::SpringAnimation<Pixels> {
        gpui::SpringAnimation::new(gpui::SpringConfig::new(680., 50., 1.))
            .to(target)
            .with_epsilon(0.2)
            .playback(if self.reduced_motion {
                gpui::SpringPlayback::Completed
            } else {
                gpui::SpringPlayback::Running
            })
    }
    pub fn dot(&self, size: f32, color: Hsla) -> Div {
        div()
            .flex_none()
            .size(self.p(size))
            .rounded_full()
            .bg(color)
    }
    pub fn hit(
        &self,
        id: impl Into<SharedString>,
        cx: &mut Context<ForgeShell>,
        action: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
    ) -> gpui::Stateful<Div> {
        self.choice(id, None, cx, action)
    }

    /// GPUI applies hover after the base style. A selected row keeps its
    /// selection fill even when the pointer stays there after a click.
    pub fn choice(
        &self,
        id: impl Into<SharedString>,
        selection: Option<Hsla>,
        cx: &mut Context<ForgeShell>,
        action: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
    ) -> gpui::Stateful<Div> {
        let id = id.into();
        let hover = match id.as_ref() {
            "commit" => self.status_success.opacity(0.18),
            "send" => self.accent_primary.blend(self.bg_surface.opacity(0.2)),
            _ => self.hover(),
        };
        row()
            .id(id)
            .group("forge-action")
            .cursor_pointer()
            .rounded(self.p(8.))
            .when_some(selection, |s, fill| s.bg(fill))
            .when(selection.is_none(), |s| s.hover(move |s| s.bg(hover)))
            .active(|s| s.opacity(0.72))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                action(this, cx);
                cx.notify()
            }))
    }
    pub fn button(
        &self,
        id: impl Into<SharedString>,
        icon: &str,
        cx: &mut Context<ForgeShell>,
        action: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
    ) -> gpui::Stateful<Div> {
        self.hit(id, cx, action)
            .size(self.p(32.))
            .flex_none()
            .justify_center()
            .child(self.icon(icon, 18.))
    }
    /// The input and attachment strip live inside one surface. Its focus
    /// ring is drawn outside the border so focusing never changes the layout.
    pub fn composer_frame(&self, focused: bool) -> Div {
        col()
            .flex_none()
            .min_w_0()
            .rounded(self.p(17.))
            .bg(self.bg_elevated)
            .border_1()
            .border_color(if focused {
                self.border_focus.opacity(0.78)
            } else {
                self.text_muted.opacity(0.32)
            })
            .shadow(vec![gpui::BoxShadow {
                inset: false,
                color: if focused {
                    self.accent_primary.opacity(0.09)
                } else {
                    Hsla::black().opacity(0.06)
                },
                offset: gpui::point(px(0.), if focused { px(0.) } else { self.p(2.) }),
                blur_radius: self.p(if focused { 0. } else { 8. }),
                spread_radius: self.p(if focused { 2. } else { 0. }),
            }])
            .p(self.p(11.))
            .gap(self.p(8.))
    }
    pub fn send_control(
        &self,
        id: &'static str,
        ready: bool,
        cx: &mut Context<ForgeShell>,
        action: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
    ) -> gpui::Stateful<Div> {
        let fill = if self.standard() {
            self.color(0x147ceb, 0x086ddd)
        } else {
            self.accent_primary
        };
        self.choice(
            id,
            Some(if ready { fill } else { self.hover() }),
            cx,
            move |s, cx| {
                if ready {
                    action(s, cx)
                }
            },
        )
        .size(self.p(29.))
        .rounded_full()
        .justify_center()
        .flex_none()
        .when(!ready, |d| d.cursor_default())
        .aria_label("Send message")
        .tooltip(self.hint("Send  ·  Enter"))
        .child(self.icon("send-up", 18.).text_color(if !ready {
            self.text_muted
        } else if self.standard() {
            gpui::white()
        } else {
            self.bg_canvas
        }))
    }

    pub fn tab(
        &self,
        id: impl Into<SharedString>,
        name: &str,
        selected: bool,
        cx: &mut Context<ForgeShell>,
        action: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
    ) -> gpui::Stateful<Div> {
        self.choice(id, selected.then(|| self.select()), cx, action)
            .h_full()
            .px(self.p(17.))
            .rounded_b_none()
            .when(selected, |s| {
                s.border_b_2().border_color(self.accent_primary)
            })
            .child(
                self.label(
                    name.to_string(),
                    13.,
                    if selected {
                        self.text_primary
                    } else {
                        self.text_secondary
                    },
                )
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                }),
            )
    }
}

struct Hint(SharedString, Hsla, Hsla);
impl Render for Hint {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w((window.viewport_size().width - px(48.)).min(px(600.)))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .shadow_md()
            .bg(self.1)
            .text_color(self.2)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .truncate()
            .text_ellipsis_middle()
            .child(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conversation_artwork_is_in_the_asset_index() {
        for name in [
            "hash",
            "heart",
            "heart-fill",
            "plus-circle",
            "pushpin",
            "send-up",
            "smile",
            "thread-pane",
            "threads",
            "thumb",
            "thumb-down",
            "arrow-out",
            "rating",
            "downloads",
        ] {
            assert!(
                Artwork.load(&format!("{name}.svg")).unwrap().is_some(),
                "{name}"
            );
        }
    }

    #[test]
    fn all_icons_are_embedded_and_renderable() {
        let renderer = gpui::SvgRenderer::new(Arc::new(Artwork));
        for (name, bytes) in IMAGES {
            assert!(Artwork.load(name).unwrap().is_some(), "{name}");
            if name.ends_with(".svg") {
                renderer
                    .render_single_frame(bytes, 1.)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
            } else {
                assert!(name.ends_with(".png") || name.ends_with(".webp"));
            }
        }
    }
}
