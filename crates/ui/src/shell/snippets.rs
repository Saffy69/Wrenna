//! Built-in templates. Only these trusted templates interpret placeholder
//! delimiters. Extension snippets remain literal, including shell variables.
use super::*;
use gpui_component::input::{EditorState, Rope, RopeExt};
use lsp_types::{CompletionItem, CompletionItemKind, CompletionTextEdit, TextEdit};
use std::ops::Range;

type Template = (&'static str, &'static str, &'static str);

fn templates(language: &str) -> &'static [Template] {
    match language {
        "HTML" => &[
            (
                "!",
                "HTML5 document",
                r#"<!doctype html>
<html lang="«en»">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>«Document»</title>
</head>
<body>
  «»
</body>
</html>"#,
            ),
            ("a", "Link", r#"<a href="«url»">«text»</a>"#),
            (
                "img",
                "Image",
                r#"<img src="«image.png»" alt="«description»">"#,
            ),
            ("div", "Container", r#"<div class="«container»">«»</div>"#),
            (
                "script",
                "Module script",
                r#"<script type="module" src="«main.js»"></script>"#,
            ),
            (
                "link",
                "Stylesheet",
                r#"<link rel="stylesheet" href="«style.css»">"#,
            ),
            (
                "form",
                "Form",
                "<form action=\"«/»\" method=\"«post»\">\n  «»\n</form>",
            ),
        ],
        "CSS" => &[
            (
                "rule",
                "Rule set",
                "«selector» {\n  «property»: «value»;\n}",
            ),
            (
                "flex",
                "Flex layout",
                "display: flex;\njustify-content: «center»;\nalign-items: «center»;",
            ),
            (
                "media",
                "Media query",
                "@media (min-width: «768px») {\n  «»\n}",
            ),
            (
                "grid",
                "Grid layout",
                "display: grid;\ngrid-template-columns: repeat(«3», 1fr);\ngap: «1rem»;",
            ),
        ],
        "JavaScript" | "TypeScript" | "TSX" => &[
            ("fn", "Function", "function «name»(«args») {\n  «»\n}"),
            (
                "afn",
                "Arrow function",
                "const «name» = («args») => {\n  «»\n};",
            ),
            ("log", "Log value", "console.log(«value»);"),
            ("imp", "Named import", "import { «name» } from '«module»';"),
            (
                "foreach",
                "Iterate over collection",
                "for (const «item» of «items») {\n  «»\n}",
            ),
        ],
        "Python" => &[
            ("def", "Function", "def «name»(«args»):\n    «pass»"),
            (
                "class",
                "Class",
                "class «Name»:\n    def __init__(self):\n        «pass»",
            ),
            (
                "main",
                "Script entry point",
                "def main():\n    «pass»\n\n\nif __name__ == \"__main__\":\n    main()",
            ),
            ("for", "For loop", "for «item» in «items»:\n    «pass»"),
        ],
        "Rust" => &[
            ("fn", "Function", "fn «name»(«args») {\n    «»\n}"),
            ("main", "Executable", "fn main() {\n    «»\n}"),
            (
                "test",
                "Unit test",
                "#[test]\nfn «test_name»() {\n    «»\n}",
            ),
            ("impl", "Implementation", "impl «Type» {\n    «»\n}"),
            (
                "match",
                "Match expression",
                "match «value» {\n    «pattern» => «result»,\n    _ => «todo!()»,\n}",
            ),
        ],
        "C" => &[
            (
                "main",
                "C program",
                "#include <stdio.h>\n\nint main(void) {\n    «»\n    return 0;\n}",
            ),
            ("inc", "Include", "#include <«stdio.h»>"),
            (
                "for",
                "For loop",
                "for (int i = 0; i < «count»; ++i) {\n    «»\n}",
            ),
        ],
        "CPP" => &[
            (
                "main",
                "C++ program",
                "#include <iostream>\n\nint main() {\n    «»\n    return 0;\n}",
            ),
            ("inc", "Include", "#include <«vector»>"),
            (
                "for",
                "Range for loop",
                "for (const auto& «item» : «items») {\n    «»\n}",
            ),
            ("class", "Class", "class «Name» {\npublic:\n    «»\n};"),
        ],
        "Java" => &[
            ("class", "Java class", "public class «Main» {\n    «»\n}"),
            (
                "main",
                "Main method",
                "public static void main(String[] args) {\n    «»\n}",
            ),
            ("sout", "Print line", "System.out.println(«value»);"),
            (
                "for",
                "Enhanced for loop",
                "for («Type» «item» : «items») {\n    «»\n}",
            ),
        ],
        "Go" => &[
            (
                "main",
                "Go program",
                "package main\n\nfunc main() {\n\t«»\n}",
            ),
            ("func", "Function", "func «name»(«args») {\n\t«»\n}"),
            ("iferr", "Check error", "if err != nil {\n\t«return err»\n}"),
        ],
        "JSON" => &[
            ("obj", "Object", "{\n  \"«key»\": «null»\n}"),
            ("arr", "Array", "[«»]"),
        ],
        "TOML" => &[("table", "Table", "[«name»]\n«key» = \"«value»\"")],
        "Bash" => &[
            (
                "sh",
                "Script",
                "#!/usr/bin/env bash\nset -euo pipefail\n\n«»",
            ),
            ("if", "Conditional", "if [[ «condition» ]]; then\n  «»\nfi"),
        ],
        "Markdown" => &[
            ("code", "Code block", "```«language»\n«»\n```"),
            ("link", "Link", "[«title»](«url»)"),
        ],
        _ => &[],
    }
}

struct Expansion {
    text: String,
    start: usize,
    fields: Vec<Range<usize>>,
}

fn expand(template: &str, indent: &str, start: usize) -> Expansion {
    let mut text = String::new();
    let mut fields = vec![];
    let mut field = None;
    for c in template.chars() {
        match c {
            '«' => field = Some(text.len() + start),
            '»' => fields.push(field.take().expect("paired field")..start + text.len()),
            '\n' => {
                text.push(c);
                text.push_str(indent);
            }
            _ => text.push(c),
        }
    }
    Expansion {
        text,
        start,
        fields,
    }
}

#[derive(Default)]
pub(super) struct Session {
    offered: Vec<Expansion>,
    active: Option<Fields>,
    previous_size: usize,
}

struct Fields {
    ranges: Vec<Range<usize>>,
    current: usize,
}

impl Fields {
    fn adjust(&mut self, delta: isize, selection: Range<usize>) -> bool {
        let field = &mut self.ranges[self.current];
        let Some(end) = field.end.checked_add_signed(delta) else {
            return false;
        };
        if selection.start < field.start || selection.end > end {
            return false;
        }
        field.end = end;
        for following in &mut self.ranges[self.current + 1..] {
            following.start = following.start.saturating_add_signed(delta);
            following.end = following.end.saturating_add_signed(delta);
        }
        true
    }

    fn step(&mut self, previous: bool) -> Option<Range<usize>> {
        self.current = if previous {
            self.current.saturating_sub(1)
        } else {
            self.current + 1
        };
        self.ranges.get(self.current).cloned()
    }
}

pub(super) fn prefix(text: &Rope, cursor: usize, lang: &str) -> String {
    if lang == "HTML" && text.chars_at(cursor).reversed().next() == Some('!') {
        return "!".into();
    }
    let len: usize = text
        .chars_at(cursor)
        .reversed()
        .take(96)
        .take_while(|c| c.is_alphanumeric() || *c == '_' || (*c == '-' && lang == "CSS"))
        .map(char::len_utf8)
        .sum();
    text.slice(cursor - len..cursor).to_string()
}

impl Session {
    pub fn reset(&mut self, size: usize) {
        *self = Self {
            previous_size: size,
            ..Default::default()
        };
    }

    pub fn items(
        &mut self,
        lang: &str,
        text: &Rope,
        cursor: usize,
        query: &str,
    ) -> Vec<CompletionItem> {
        self.offered.clear();
        let start = cursor - query.len();
        let row = text.offset_to_point(start).row;
        let indent: String = text
            .chars_at(text.line_start_offset(row))
            .take(128)
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let mut matches = templates(lang)
            .iter()
            .filter(|t| t.0.starts_with(query))
            .collect::<Vec<_>>();
        matches.sort_by_key(|t| t.0 != query);
        matches
            .into_iter()
            .map(|&(label, title, template)| {
                let expansion = expand(template, &indent, start);
                let item = CompletionItem {
                    label: label.into(),
                    detail: Some(title.into()),
                    kind: Some(CompletionItemKind::SNIPPET),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                        range: lsp_types::Range::new(
                            text.offset_to_position(start),
                            text.offset_to_position(cursor),
                        ),
                        new_text: expansion.text.clone(),
                    })),
                    ..Default::default()
                };
                self.offered.push(expansion);
                item
            })
            .collect()
    }

    // GPUI inserts literal text for both mouse and keyboard accept. Associate
    // fields only when the inserted text and byte bounds match our own offer.
    pub fn changed(
        &mut self,
        v: &mut EditorState,
        lang: &str,
        cx: &mut Context<EditorState>,
    ) -> bool {
        let delta = v.text().len() as isize - self.previous_size as isize;
        self.previous_size = v.text().len();
        let offered = std::mem::take(&mut self.offered);
        if v.selections().len() != 1 {
            self.active = None;
            return false;
        }
        if let Some(item) = offered.into_iter().find(|item| {
            item.start + item.text.len() == v.cursor()
                && v.text().is_char_boundary(item.start)
                && v.text().slice(item.start..v.cursor()) == item.text
        }) {
            v.dismiss_completion_overlay(cx);
            v.set_selected_range(item.fields[0].clone(), cx);
            self.active = Some(Fields {
                ranges: item.fields,
                current: 0,
            });
            return false;
        }
        if let Some(fields) = &mut self.active {
            if fields.adjust(delta, v.selected_range()) {
                return false;
            }
            self.active = None;
        }
        if delta != 1 || !v.selected_range().is_empty() || v.text().len() > 1024 * 1024 {
            return false;
        }
        let query = prefix(v.text(), v.cursor(), lang);
        query.len() >= 2 || templates(lang).iter().any(|item| item.0 == query)
    }

    fn navigate(
        &mut self,
        key: &gpui::Keystroke,
        state: &gpui::Entity<EditorState>,
        cx: &mut Context<ForgeShell>,
    ) -> bool {
        let Some(fields) = &mut self.active else {
            return false;
        };
        let selection = state.read(cx).selected_range();
        let field = &fields.ranges[fields.current];
        let inside = selection.start >= field.start && selection.end <= field.end;
        if !inside || key.key == "escape" {
            self.active = None;
            return inside;
        }
        let target = fields.step(key.modifiers.shift);
        if let Some(target) = target {
            state.update(cx, |v, cx| v.set_selected_range(target, cx));
        } else {
            self.active = None;
        }
        true
    }
}

impl ForgeShell {
    pub(super) fn snippet_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.alt
            || key.modifiers.control
            || key.modifiers.platform
            || !matches!(key.key.as_str(), "tab" | "escape")
        {
            return false;
        }
        let index = self.workspace.current_index();
        let Some(tab) = self.workspace.tabs.get_mut(index) else {
            return false;
        };
        let Some(state) = tab.state.clone() else {
            return false;
        };
        if tab.snippets.navigate(key, &state, cx) {
            return true;
        }
        if key.modifiers.shift
            || key.key != "tab"
            || !state.read(cx).selected_range().is_empty()
            || state.read(cx).selections().len() != 1
        {
            return false;
        }
        let lang = tab.language();
        let v = state.read(cx);
        let query = prefix(v.text(), v.cursor(), lang);
        if query.is_empty() || !templates(lang).iter().any(|item| item.0 == query) {
            return false;
        }
        let item = tab
            .snippets
            .items(lang, v.text(), v.cursor(), &query)
            .remove(0);
        state.update(cx, |v, cx| {
            v.dismiss_completion_overlay(cx);
            v.insert_completion(&item, v.cursor() - query.len()..v.cursor(), window, cx);
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn html_bang_replaces_only_the_trigger_and_indents_each_line() {
        let source = Rope::from("🌱\n  !");
        let query = prefix(&source, source.len(), "HTML");
        assert_eq!(query, "!");
        let mut session = Session::default();
        let items = session.items("HTML", &source, source.len(), &query);
        assert_eq!(items.len(), 1);
        let document = &session.offered[0];
        assert_eq!(document.start, source.len() - 1);
        assert!(
            document
                .text
                .starts_with("<!doctype html>\n  <html lang=\"en\">")
        );
        assert!(document.text.contains("    <title>Document</title>"));
        assert_eq!(document.fields.len(), 3);
        assert_eq!(prefix(&source, source.len(), "Rust"), "");
    }

    #[test]
    fn stops_follow_unicode_edits_in_both_directions() {
        let expanded = expand("«a»\n«b» «»", "  ", 2);
        let mut stops = Fields {
            ranges: expanded.fields,
            current: 0,
        };
        assert!(stops.adjust(3, 6..6));
        assert_eq!(stops.step(false), Some(9..10));
        assert!(stops.adjust(-1, 9..9));
        assert_eq!(stops.step(false), Some(10..10));
        assert_eq!(stops.step(true), Some(9..9));
        assert!(!stops.adjust(-1, 0..0));
    }

    #[test]
    fn every_template_has_valid_fields_and_unique_triggers() {
        for lang in [
            "HTML",
            "CSS",
            "Python",
            "JavaScript",
            "TypeScript",
            "TSX",
            "Rust",
            "C",
            "CPP",
            "Java",
            "Go",
            "JSON",
            "TOML",
            "Bash",
            "Markdown",
        ] {
            let mut triggers = std::collections::HashSet::new();
            for &(trigger, _, body) in templates(lang) {
                assert!(triggers.insert(trigger));
                let expanded = expand(body, "", 0);
                assert!(!expanded.fields.is_empty());
                for range in expanded.fields {
                    assert!(expanded.text.get(range).is_some());
                }
            }
        }
    }
}
