//! HTML completions only inspect a bounded prefix around the caret. The
//! document outline and diagnostics use the background syntax parser.
use super::*;

const ATTRIBUTES: &[Template] = &[
    ("class", "CSS classes", r#"class="«»""#),
    ("id", "Element identifier", r#"id="«»""#),
    ("title", "Advisory text", r#"title="«»""#),
    ("style", "Inline styles", r#"style="«»""#),
    ("aria-label", "Accessible name", r#"aria-label="«»""#),
    (
        "aria-describedby",
        "Description element",
        r#"aria-describedby="«»""#,
    ),
    ("role", "Accessibility role", r#"role="«»""#),
    ("href", "Link destination", r#"href="«»""#),
    ("src", "Resource URL", r#"src="«»""#),
    ("alt", "Image description", r#"alt="«»""#),
    ("for", "Label target", r#"for="«»""#),
    ("name", "Field name", r#"name="«»""#),
    ("type", "Control type", r#"type="«»""#),
    ("value", "Initial value", r#"value="«»""#),
    ("placeholder", "Input hint", r#"placeholder="«»""#),
    ("tabindex", "Tab order", r#"tabindex="«0»""#),
];

fn before(text: &Rope, end: usize, limit: usize) -> String {
    let mut start = end.saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text.slice(start..end).to_string()
}

#[derive(Clone, Copy, PartialEq)]
enum HtmlContext {
    Markup,
    Attribute,
    Literal,
    TextOnly,
    Style,
    Script,
}

pub(super) fn templates_at(text: &Rope, start: usize, cursor: usize) -> &'static [Template] {
    let source = before(text, start, 4096);
    let (_, context) = scan(&source);
    match context {
        HtmlContext::Markup => templates("HTML"),
        // Never add a second value to an existing name="value" pair.
        HtmlContext::Attribute if text.char_at(cursor) != Some('=') => ATTRIBUTES,
        HtmlContext::Style => templates("CSS"),
        HtmlContext::Script => templates("JavaScript"),
        _ => &[],
    }
}

enum Boundary {
    End(usize),
    Quoted,
    Open,
}

fn boundary(tag: &str) -> Boundary {
    let mut quote = None;
    for (i, c) in tag.char_indices() {
        if quote == Some(c) {
            quote = None;
        } else if quote.is_none() {
            match c {
                '"' | '\'' => quote = Some(c),
                '>' => return Boundary::End(i),
                _ => {}
            }
        }
    }
    if quote.is_some() {
        Boundary::Quoted
    } else {
        Boundary::Open
    }
}

fn scan(mut source: &str) -> (Vec<&str>, HtmlContext) {
    let mut stack = Vec::<&str>::new();
    while let Some((_, tail)) = source.split_once('<') {
        source = tail;
        let (closing, tag) = match tail.strip_prefix('/') {
            Some(tag) => (true, tag),
            None => (false, tail),
        };
        let end = tag
            .find(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | ':' | '_'))
            .unwrap_or(tag.len());
        let name = &tag[..end];
        // Ignore markup-shaped strings in script, style and text controls.
        if let Some(&parent) = stack.last()
            && ["script", "style", "textarea", "title"]
                .iter()
                .any(|n| parent.eq_ignore_ascii_case(n))
            && !(closing && parent.eq_ignore_ascii_case(name))
        {
            continue;
        }
        if let Some(comment) = tail.strip_prefix("!--") {
            let Some((_, rest)) = comment.split_once("-->") else {
                return (stack, HtmlContext::Literal);
            };
            source = rest;
            continue;
        }
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let end = match boundary(tag) {
            Boundary::End(end) => end,
            Boundary::Open
                if !closing
                    && tag.ends_with(char::is_whitespace)
                    && !tag.trim_end().ends_with('=') =>
            {
                return (stack, HtmlContext::Attribute);
            }
            _ => return (stack, HtmlContext::Literal),
        };
        source = &tag[end + 1..];
        if closing {
            if let Some(i) = stack
                .iter()
                .rposition(|open| open.eq_ignore_ascii_case(name))
            {
                stack.truncate(i);
            }
        } else if !tag[..end].trim_end().ends_with('/')
            && !matches!(
                name.to_ascii_lowercase().as_str(),
                "area"
                    | "base"
                    | "br"
                    | "col"
                    | "embed"
                    | "hr"
                    | "img"
                    | "input"
                    | "link"
                    | "meta"
                    | "param"
                    | "source"
                    | "track"
                    | "wbr"
            )
        {
            stack.push(name);
        }
    }
    let context = match stack.last().map(|tag| tag.to_ascii_lowercase()).as_deref() {
        Some("style") => HtmlContext::Style,
        Some("script") => HtmlContext::Script,
        Some("textarea" | "title") => HtmlContext::TextOnly,
        _ => HtmlContext::Markup,
    };
    (stack, context)
}

pub(super) fn is_closing(text: &Rope, start: usize) -> bool {
    let mut previous = text.chars_at(start).reversed();
    previous.next() == Some('/') && previous.next() == Some('<')
}

pub(super) fn closing_items(text: &Rope, cursor: usize, query: &str) -> Vec<CompletionItem> {
    let start = cursor - query.len();
    let source = before(text, start - 2, 16 * 1024);
    let end = cursor + usize::from(text.char_at(cursor) == Some('>'));
    let range = lsp_types::Range::new(text.offset_to_position(start), text.offset_to_position(end));
    let mut seen = std::collections::HashSet::new();
    let (stack, context) = scan(&source);
    let limit = match context {
        HtmlContext::Literal | HtmlContext::Attribute => return Vec::new(),
        HtmlContext::Script | HtmlContext::Style | HtmlContext::TextOnly => 1,
        HtmlContext::Markup => stack.len(),
    };
    stack
        .into_iter()
        .rev()
        .take(limit)
        .filter(|tag| {
            tag.get(..query.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(query))
        })
        .filter(|tag| seen.insert(tag.to_ascii_lowercase()))
        .take(12)
        .map(|tag| CompletionItem {
            label: tag.into(),
            detail: Some(format!("Close <{tag}>")),
            kind: Some(CompletionItemKind::KEYWORD),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range,
                new_text: format!("{tag}>"),
            })),
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_elements_are_nearest_first_and_reuse_the_bracket() {
        let text =
            Rope::from("🌱<MAIN><widget-card title='x > y'><div><br><input><span>Hi</span></>");
        let cursor = text.len() - 1;
        let items = closing_items(&text, cursor, "");
        assert_eq!(
            items.iter().map(|i| &*i.label).collect::<Vec<_>>(),
            ["div", "widget-card", "MAIN"]
        );
        let Some(CompletionTextEdit::Edit(edit)) = &items[0].text_edit else {
            panic!()
        };
        assert_eq!(edit.new_text, "div>");
        assert_eq!(text.position_to_offset(&edit.range.start), cursor);
        assert_eq!(text.position_to_offset(&edit.range.end), text.len());
    }

    #[test]
    fn ignores_comments_self_closing_tags_and_raw_text() {
        let source = r#"<main><!-- <span> --><script>if (x < y) s = "<div>";</script><img><icon/><style>.x::before{content:"<a>"}</style><p>"#;
        assert_eq!(scan(source).0, ["main", "p"]);
        let text = Rope::from("<List-Item><li><LI></list-");
        let items = closing_items(&text, text.len(), "list-");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "List-Item");
    }

    #[test]
    fn attribute_context_respects_quotes_and_nested_text() {
        for source in ["<a title='x > y' ", "<a title='x < y' ", "<my-input\n  "] {
            let options = templates_at(&Rope::from(source), source.len(), source.len());
            assert!(options.iter().any(|t| t.0 == "href"));
            assert!(!options.iter().any(|t| t.0 == "div"));
        }
        for source in [
            "<input placeholder='search ",
            "<input placeholder='",
            "<input placeholder= ",
            "<div data-target=",
            "<div data-target='x < ",
            "<!-- comment ",
            "<main><title>",
            "<textarea>",
        ] {
            assert!(
                templates_at(&Rope::from(source), source.len(), source.len()).is_empty(),
                "{source}"
            );
        }
        for (source, expected) in [
            ("<p>plain ", "div"),
            ("<style>.main { ", "grid"),
            ("<SCRIPT>const x = '<tag>'; ", "fn"),
            ("<script>let a=1;</script>", "div"),
        ] {
            assert!(
                templates_at(&Rope::from(source), source.len(), source.len())
                    .iter()
                    .any(|t| t.0 == expected),
                "{source}"
            );
        }
        let s = r#"<a href="link">"#;
        assert!(templates_at(&Rope::from(s), 3, 7).is_empty());
    }

    #[test]
    fn literal_text_blocks_closers_except_for_its_own_tag() {
        for source in ["<main><!-- </", "<main><p title='</"] {
            assert!(closing_items(&Rope::from(source), source.len(), "").is_empty());
        }
        let text = Rope::from("<main><textarea></");
        let items = closing_items(&text, text.len(), "");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "textarea");
    }
}
