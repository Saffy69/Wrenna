//! Render the same source used by Copy and Open, with display-only type hints.
use super::*;
use gpui::StyledText;
use gpui_component::{Rope, Theme, highlighter::SyntaxHighlighter};
use std::{cell::RefCell, path::Path};

#[derive(Default)]
pub(super) struct Sample {
    parser: RefCell<Option<(String, SyntaxHighlighter)>>,
}

impl Sample {
    fn code(&self, ext: &Extensions, u: &Ui, width: f32, cx: &App) -> Div {
        let source = ext.sample();
        let guide = ext.listing().guide;
        let mut cache = self.parser.borrow_mut();
        if cache.as_ref().is_none_or(|(text, _)| text != &source) {
            let mut parser = SyntaxHighlighter::new(guide.language);
            parser.update(None, &Rope::from(source.as_str()), None);
            *cache = Some((source.clone(), parser));
        }
        let parser = &cache.as_ref().unwrap().1;
        let styles = parser.styles(
            &(0..source.len()),
            Theme::global(cx).highlight_theme.as_ref(),
        );
        let rust = guide.language == "rust";
        let hints = rust && ext.settings()[0];
        let small = width < 490. * u.type_scale;
        let font = if small { 12. } else { 14. } * u.type_scale;
        let mut start = 0;
        let mut body = col().flex_none().py(u.p(9. * u.type_scale));
        for (index, line) in source.lines().enumerate() {
            let span = |left: usize, right: usize| {
                let from = start + left;
                let to = start + right;
                let highlights = styles.iter().filter_map(|(range, style)| {
                    let a = range.start.max(from);
                    let b = range.end.min(to);
                    (a < b).then(|| (a - from..b - from, *style))
                });
                div()
                    .when(right == line.len(), |d| d.flex_1().min_w_0())
                    .when(right != line.len(), |d| d.flex_none().whitespace_nowrap())
                    .font_family("JetBrains Mono")
                    .text_size(u.p(font))
                    .line_height(u.p(font * 1.45))
                    .child(
                        StyledText::new(line[left..right].to_owned()).with_highlights(highlights),
                    )
            };
            let mut code = row()
                .flex_none()
                .min_h(u.p(27. * u.type_scale))
                .pr(u.p(12.))
                .child(
                    u.label(
                        (index + if rust { 15 } else { 1 }).to_string(),
                        12.5,
                        u.text_muted,
                    )
                    .w(u.p(if small { 24. } else { 33. }))
                    .flex_none()
                    .text_right()
                    .mr(u.p(if small { 12. } else { 21. })),
                );
            if hints
                && line.trim_start().starts_with("let ")
                && let Some(at) = line.find(" = ")
            {
                code = code
                    .child(span(0, at))
                    .child(
                        u.label(":f32", 11.75, u.active())
                            .font_family("JetBrains Mono")
                            .px(u.p(6.))
                            .mx(u.p(3.))
                            .flex_none()
                            .rounded(u.p(5.))
                            .bg(u.color(0x354657, 0xe3ecf9)),
                    )
                    .child(span(at, line.len()));
            } else {
                code = code.child(span(0, line.len()));
            }
            start += line.len() + 1;
            body = body.child(code);
        }
        body
    }
}

impl ForgeShell {
    pub(super) fn example(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let ext = &self.ui.extensions;
        let guide = ext.listing().guide;
        let tip = "Open example in a scratch tab";
        let header = self
            .detail_button(u, Action::Sample, tip, cx)
            .h(u.p(44. * u.type_scale))
            .flex_none()
            .gap(u.p(8.))
            .pl(u.p(14.))
            .pr(u.p(21.))
            .tooltip(u.hint(tip))
            .child(u.document(Path::new(guide.file), 18.))
            .child(
                u.label(guide.file, 13., u.text_primary)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(space())
            .child(u.label("Sierra", 12., u.text_muted));
        col()
            .mt(u.p(25.))
            .flex_none()
            .rounded(u.p(12.))
            .overflow_hidden()
            .border_1()
            .border_color(u.border_subtle)
            .bg(u.bg_surface)
            .child(header)
            .child(u.line())
            .child(ext.example.code(ext, u, width, cx))
    }
}
