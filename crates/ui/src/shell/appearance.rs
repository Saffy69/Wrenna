//! Synchronize the embedded editor, find bar, text fields and scrollbars with the shell.
use super::*;
use gpui_component::{Theme, ThemeMode, highlighter::ThemeStyle};

impl Ui {
    pub fn apply_appearance(&self, window: &mut Window, cx: &mut App) {
        let theme = Theme::global(cx);
        if theme.highlight_theme.name == self.id && theme.colors.background == self.bg_canvas {
            return;
        }
        // Keep the native material in sync with the panel alpha even when
        // Glass is toggled after launch. Compositors may fall back to alpha.
        window.set_background_appearance(if self.glass_mode {
            gpui::WindowBackgroundAppearance::Blurred
        } else {
            gpui::WindowBackgroundAppearance::Transparent
        });
        if theme.is_dark() == self.light() {
            Theme::change(
                if self.light() {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                },
                Some(window),
                cx,
            );
        }
        Theme::update(cx, |theme| {
            theme.window_radius = px(15.);
            theme.font_family = "Inter".into();
            theme.mono_font_family = "JetBrains Mono".into();
            let colors = &mut theme.colors;
            colors.background = self.bg_canvas;
            colors.foreground = self.text_primary;
            colors.border = self.border_subtle;
            colors.window_border = self.border_subtle;
            colors.muted = self.bg_surface;
            colors.muted_foreground = self.text_secondary;
            colors.popover = self.bg_surface;
            colors.popover_foreground = self.text_primary;
            colors.caret = self.accent_primary;
            colors.primary = self.accent_primary;
            colors.selection = self.accent_primary.opacity(0.26);
            colors.scrollbar = self.bg_canvas.opacity(0.);
            colors.scrollbar_thumb = self.text_secondary.opacity(0.26);
            colors.scrollbar_thumb_hover = self.text_secondary.opacity(0.48);
            let scheme = Arc::make_mut(&mut theme.highlight_theme);
            scheme.name.clone_from(&self.id);
            let editor = &mut scheme.style;
            editor.editor_background = Some(self.bg_canvas);
            editor.editor_gutter_background = Some(self.bg_canvas);
            editor.editor_foreground = Some(self.text_primary);
            editor.editor_active_line = Some(self.bg_canvas.blend(self.hover()));
            editor.editor_line_number = Some(self.text_muted);
            editor.editor_active_line_number = Some(self.text_primary);
            editor.editor_invisible = Some(self.text_secondary.opacity(0.2));
            // ThemeStyle's wire representation is the public constructor in gpui-component.
            let token = |dark, light| {
                serde_json::from_value::<ThemeStyle>(serde_json::json!({
                    "color": self.color(dark, light)
                }))
                .ok()
            };
            let syntax = &mut editor.syntax;
            syntax.keyword = token(0xe797b4, 0x963969);
            syntax.preproc = syntax.keyword;
            syntax.tag = syntax.keyword;
            syntax.function = token(0x93c2e8, 0x206298);
            syntax.type_ = token(0x83c6bb, 0x326c71);
            syntax.enum_ = syntax.type_;
            syntax.constructor = syntax.type_;
            syntax.variant = syntax.type_;
            syntax.string = token(0xeeb27e, 0xa94928);
            syntax.string_escape = syntax.string;
            syntax.number = token(0xc4adf4, 0x7353a2);
            syntax.boolean = syntax.number;
            syntax.constant = syntax.number;
            syntax.comment = token(0x9faea4, 0x68766a);
            syntax.comment_doc = syntax.comment;
            syntax.operator = token(0xa6a6a6, 0x6a6f74);
            syntax.punctuation = syntax.operator;
            syntax.punctuation_bracket = syntax.operator;
            syntax.punctuation_delimiter = syntax.operator;
            syntax.variable = token(0xe8e5df, 0x292e32);
            syntax.property = syntax.variable;
        });
    }
}
