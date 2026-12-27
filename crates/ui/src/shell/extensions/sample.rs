//! A bounded excerpt of the actual local body. Copy and Open use the complete,
//! unmodified contribution. Never interpret package text as a URL or markup.
use super::*;
use gpui::StyledText;
use gpui_component::{Rope, Theme, highlighter::SyntaxHighlighter};
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct Sample {
    parser: RefCell<Option<(String, SyntaxHighlighter)>>,
}

fn excerpt(source: &str) -> String {
    let mut lines: Vec<_> = source
        .lines()
        .take(8)
        .map(|line| {
            let mut chars = line.chars();
            let mut line: String = chars.by_ref().take(105).collect();
            if chars.next().is_some() {
                line.push('…');
            }
            line.replace('\t', "    ")
        })
        .collect();
    if lines.len() == 8 {
        lines[7] = "…".into();
    }
    lines.join("\n")
}

impl Sample {
    fn code(&self, u: &Ui, width: f32, body: &str, language: &'static str, cx: &App) -> Div {
        let mut cache = self.parser.borrow_mut();
        if cache.is_none() {
            let source = excerpt(body);
            let mut parser = SyntaxHighlighter::new(language);
            parser.update(None, &Rope::from(source.as_str()), None);
            *cache = Some((source, parser));
        }
        let (source, parser) = cache.as_ref().unwrap();
        let styles = parser.styles(
            &(0..source.len()),
            Theme::global(cx).highlight_theme.as_ref(),
        );
        let font = if width < 510. * u.type_scale {
            12.
        } else {
            13.5
        } * u.type_scale;
        let mut start = 0;
        let mut code = col().flex_none().py(u.p(11.)).px(u.p(13.));
        for (index, line) in source.lines().enumerate() {
            let highlights = styles.iter().filter_map(|(range, style)| {
                let a = range.start.max(start);
                let b = range.end.min(start + line.len());
                (a < b).then(|| (a - start..b - start, *style))
            });
            code = code.child(
                row()
                    .flex_none()
                    .gap(u.p(13.))
                    .items_start()
                    .min_h(u.p(font * 1.6))
                    .child(
                        u.label((index + 1).to_string(), 12., u.text_muted)
                            .w(u.p(18.))
                            .text_right()
                            .flex_none(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .font_family("JetBrains Mono")
                            .text_size(u.p(font))
                            .line_height(u.p(font * 1.6))
                            .child(StyledText::new(line.to_owned()).with_highlights(highlights)),
                    ),
            );
            start += line.len() + 1;
        }
        code
    }
}

// Parse only languages for which the desktop bundles a grammar.
fn language(extension: &str) -> &'static str {
    match extension {
        "rs" | "rust" => "rust",
        "py" | "python" => "python",
        "md" | "markdown" => "markdown",
        "go" => "go",
        "js" | "mjs" | "javascript" => "javascript",
        "ts" | "typescript" => "typescript",
        "tsx" => "tsx",
        "css" => "css",
        "toml" => "toml",
        "cpp" => "cpp",
        _ => "plaintext",
    }
}

impl ForgeShell {
    pub(super) fn extension_example(
        &self,
        u: &Ui,
        width: f32,
        content: Content,
        cx: &mut Context<Self>,
    ) -> Div {
        let ext = &self.ui.extensions;
        let Some(data) = ext.active() else {
            return col();
        };
        let Some(body) = content.body(data) else {
            return col();
        };
        let (label, lang) = match content {
            Content::Snippet(i) => (&data.snippets[i].prefix, data.snippets[i].language.as_str()),
            Content::Template(i) => {
                let name = &data.templates[i].name;
                (name, name.rsplit('.').next().unwrap_or_default())
            }
            Content::Prompt(i) => (&data.prompts[i].title, ""),
        };
        let header = row()
            .h(u.p(46. * u.type_scale))
            .flex_none()
            .gap(u.p(7.))
            .px(u.p(13.))
            .child(u.mark("code", 16., u.text_secondary))
            .child(
                u.label(label.clone(), 13., u.text_primary)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(space())
            .child(self.content_controls(u, content, cx));
        col()
            .flex_none()
            .mt(u.p(5.))
            .rounded(u.p(12.))
            .overflow_hidden()
            .border_1()
            .border_color(u.border_subtle)
            .bg(u.bg_surface)
            .child(header)
            .child(u.line())
            .child(
                ext.example
                    .code(u, width, body, language(&lang.to_ascii_lowercase()), cx),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn preview_is_bounded_without_splitting_a_codepoint() {
        let source = format!("{}\n{}", "🦀".repeat(300), "hello\n".repeat(100));
        let result = excerpt(&source);
        assert_eq!(result.lines().count(), 8);
        assert_eq!(result.lines().next().unwrap().chars().count(), 106);
        assert!(result.ends_with('…'));
        assert_eq!(excerpt("a\tb"), "a    b");
    }
}
