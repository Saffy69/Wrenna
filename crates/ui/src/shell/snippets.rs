//! Built-in templates, and the fields of suggestions from language servers.
//! Extension snippets remain literal, including shell variables.
mod html;
mod syntax;

use super::*;
use gpui_component::input::{EditorState, Enter, InputEditsEvent, Rope, RopeExt};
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
            (
                "button",
                "Button",
                r#"<button type="«button»">«Label»</button>"#,
            ),
            (
                "label",
                "Input label",
                r#"<label for="«field»">«Label»</label>"#,
            ),
            (
                "input",
                "Input control",
                r#"<input type="«text»" name="«name»" id="«id»">"#,
            ),
            ("ul", "Unordered list", "<ul>\n  <li>«Item»</li>\n</ul>"),
            ("ol", "Ordered list", "<ol>\n  <li>«Item»</li>\n</ol>"),
            ("li", "List item", "<li>«»</li>"),
            ("nav", "Navigation", r#"<nav aria-label="«Main»">«»</nav>"#),
            ("main", "Main content", "<main>\n  «»\n</main>"),
            (
                "section",
                "Section",
                "<section>\n  <h2>«Heading»</h2>\n  «»\n</section>",
            ),
            ("span", "Inline text", "<span>«»</span>"),
            ("header", "Page header", "<header>\n  «»\n</header>"),
            ("article", "Article", "<article>\n  «»\n</article>"),
            ("aside", "Sidebar", "<aside>\n  «»\n</aside>"),
            ("footer", "Page footer", "<footer>\n  «»\n</footer>"),
            (
                "details",
                "Disclosure",
                "<details>\n  <summary>«Summary»</summary>\n  «»\n</details>",
            ),
            (
                "figure",
                "Figure with caption",
                r#"<figure>
  <img src="«image.png»" alt="«description»">
  <figcaption>«Caption»</figcaption>
</figure>"#,
            ),
            (
                "textarea",
                "Multiline input",
                r#"<textarea name="«name»" rows="«4»">«»</textarea>"#,
            ),
            (
                "select",
                "Selection list",
                r#"<select name="«name»">
  <option value="«value»">«Label»</option>
</select>"#,
            ),
            (
                "option",
                "List option",
                r#"<option value="«value»">«Label»</option>"#,
            ),
            (
                "table",
                "Table with column heading",
                r#"<table>
  <thead>
    <tr><th scope="col">«Heading»</th></tr>
  </thead>
  <tbody>
    <tr><td>«Value»</td></tr>
  </tbody>
</table>"#,
            ),
            ("tr", "Table row", "<tr>\n  <td>«»</td>\n</tr>"),
            ("th", "Table heading", "<th>«»</th>"),
            ("td", "Table cell", "<td>«»</td>"),
            ("style", "Embedded stylesheet", "<style>\n  «»\n</style>"),
            ("title", "Document title", "<title>«»</title>"),
            ("h1", "Page heading", "<h1>«»</h1>"),
            ("h2", "Section heading", "<h2>«»</h2>"),
            ("h3", "Subsection heading", "<h3>«»</h3>"),
            ("h4", "Level four heading", "<h4>«»</h4>"),
            ("h5", "Level five heading", "<h5>«»</h5>"),
            ("h6", "Level six heading", "<h6>«»</h6>"),
            ("p", "Paragraph", "<p>«»</p>"),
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

pub(super) use syntax::parse;

/// Text with fields to fill in, in the order that Tab visits them.
pub(super) struct Expansion {
    pub text: String,
    /// Everything here is an offset in the whole document.
    pub start: usize,
    pub fields: Vec<Range<usize>>,
    pub finish: usize,
    /// Which of the server's suggestions this is.
    pub source: Option<usize>,
}

/// What an edit means for the suggestions.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Edited {
    Other,
    /// One character, and whether local suggestions are worth showing.
    Typed(char, bool),
    /// This suggestion from the server.
    Accepted(usize),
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
        finish: start + text.len(),
        text,
        start,
        fields,
        source: None,
    }
}

#[derive(Default)]
pub(super) struct Session {
    offered: Vec<Expansion>,
    active: Option<Fields>,
    menu_navigated: bool,
}

struct Fields {
    ranges: Vec<Range<usize>>,
    current: usize,
    finish: usize,
}

impl Fields {
    fn adjust(&mut self, old: Range<usize>, inserted_end: usize, selection: Range<usize>) -> bool {
        let field = &mut self.ranges[self.current];
        let before = field.end;
        // A paste can end inside a placeholder even though it started in
        // surrounding syntax. Such an edit must cancel the field session.
        if old.start < field.start || old.end > field.end {
            return false;
        }
        let delta = inserted_end as isize - old.end as isize;
        let end = field.end.saturating_add_signed(delta);
        if selection.start < field.start || selection.end > end {
            return false;
        }
        field.end = end;
        // A server's fields don't have to be in the order of the text.
        if self.finish >= before {
            self.finish = self.finish.saturating_add_signed(delta);
        }
        for (i, other) in self.ranges.iter_mut().enumerate() {
            if i != self.current && other.start >= before {
                other.start = other.start.saturating_add_signed(delta);
                other.end = other.end.saturating_add_signed(delta);
            }
        }
        true
    }

    /// An import that was added above.
    fn shift(&mut self, delta: isize) {
        self.finish = self.finish.saturating_add_signed(delta);
        for range in &mut self.ranges {
            range.start = range.start.saturating_add_signed(delta);
            range.end = range.end.saturating_add_signed(delta);
        }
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

/// Replacing a selection with one typed character (including Ctrl+A,
/// ! in an existing HTML file) should offer the same templates.
fn typed(
    v: &EditorState,
    lang: &str,
    edit: &gpui_component::input::InputEdit,
    snapshot: &Rope,
) -> Edited {
    if edit.new_end_byte != v.cursor()
        || edit.new_end_byte - edit.start_byte > 4
        || !v.selected_range().is_empty()
        || v.text().len() > 1024 * 1024
    {
        return Edited::Other;
    }
    let inserted = snapshot.slice(edit.start_byte..edit.new_end_byte);
    let mut inserted = inserted.chars();
    let (Some(c), None) = (inserted.next(), inserted.next()) else {
        return Edited::Other;
    };
    let query = prefix(v.text(), v.cursor(), lang);
    let local = query.len() >= 2
        || templates(lang).iter().any(|item| item.0 == query)
        || (lang == "HTML" && html::is_closing(v.text(), v.cursor() - query.len()));
    Edited::Typed(c, local)
}

fn blank_around(text: &Rope, start: usize, cursor: usize) -> bool {
    let row = text.offset_to_point(start).row;
    let line_start = text.line_start_offset(row);
    let line_end = text.line_end_offset(row);
    start - line_start <= 128
        && line_end - cursor <= 128
        && text
            .slice(line_start..start)
            .chars()
            .all(|c| c == ' ' || c == '\t')
        && text
            .slice(cursor..line_end)
            .chars()
            .all(|c| matches!(c, ' ' | '\t' | '\r'))
}

pub(super) fn prefix(text: &Rope, cursor: usize, lang: &str) -> String {
    if lang == "HTML"
        && text.chars_at(cursor).reversed().next() == Some('!')
        && blank_around(text, cursor - 1, cursor)
    {
        return "!".into();
    }
    let len: usize = text
        .chars_at(cursor)
        .reversed()
        .take(96)
        .take_while(|c| {
            c.is_alphanumeric()
                || *c == '_'
                || (*c == '-' && matches!(lang, "CSS" | "HTML"))
                || (*c == ':' && lang == "HTML")
                || (*c == '$' && matches!(lang, "JavaScript" | "TypeScript" | "TSX" | "Java"))
        })
        .map(char::len_utf8)
        .sum();
    text.slice(cursor - len..cursor).to_string()
}

pub(super) fn closing_context(text: &Rope, start: usize) -> bool {
    html::is_closing(text, start)
}

fn available_templates(
    lang: &str,
    text: &Rope,
    start: usize,
    cursor: usize,
) -> &'static [Template] {
    if lang == "HTML" {
        html::templates_at(text, start, cursor)
    } else {
        templates(lang)
    }
}

impl Session {
    /// Shown together with what [`Session::items`] returned.
    pub fn offer(&mut self, expansions: Vec<Expansion>) {
        self.offered.splice(0..0, expansions);
    }

    /// The user moved the highlight in the menu.
    pub fn navigated(&self) -> bool {
        self.menu_navigated
    }

    /// The menu starts with the server's suggestions.
    fn offers_from_server(&self) -> bool {
        self.offered
            .first()
            .is_some_and(|item| item.source.is_some())
    }

    pub fn items(
        &mut self,
        lang: &str,
        text: &Rope,
        cursor: usize,
        query: &str,
    ) -> Vec<CompletionItem> {
        self.offered.clear();
        self.menu_navigated = false;
        let start = cursor - query.len();
        let previous = text.chars_at(start).reversed().next();
        if lang == "HTML" && html::is_closing(text, start) {
            return html::closing_items(text, cursor, query);
        }
        let available = available_templates(lang, text, start, cursor);
        // Accept both Emmet-style "div" and "<div" in an opening tag.
        // An editor-inserted right bracket is part of the replacement too.
        let opener = lang == "HTML" && previous == Some('<');
        let end = cursor + usize::from(opener && text.char_at(cursor) == Some('>'));
        let start = start - usize::from(opener);
        let row = text.offset_to_point(start).row;
        let indent: String = text
            .chars_at(text.line_start_offset(row))
            .take(128)
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let mut matches = available
            .iter()
            .filter(|t| {
                t.0.starts_with(query)
                    && (t.0 != "!" || (!opener && blank_around(text, start, cursor)))
            })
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
                            text.offset_to_position(end),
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
        event: &InputEditsEvent,
        cx: &mut Context<EditorState>,
    ) -> Edited {
        let offered = std::mem::take(&mut self.offered);
        if let Some(fields) = &mut self.active {
            let first = fields.ranges.iter().map(|range| range.start).min();
            let edits = event.edits().iter().map(|(edit, _)| edit);
            let above = edits
                .clone()
                .all(|edit| Some(edit.old_end_byte.max(edit.new_end_byte)) <= first);
            let delta: isize = edits
                .map(|edit| edit.new_end_byte as isize - edit.old_end_byte as isize)
                .sum();
            let cursor = v.selected_range().start.checked_add_signed(-delta);
            // Typing above instead of adding an import moves the cursor there.
            if above && cursor >= first {
                fields.shift(delta);
                return Edited::Other;
            }
        }
        let [(edit, snapshot)] = event.edits() else {
            self.active = None;
            return Edited::Other;
        };
        if v.selections().len() != 1 || snapshot.len() != v.text().len() {
            self.active = None;
            return Edited::Other;
        }
        if let Some(item) = offered.into_iter().find(|item| {
            edit.start_byte == item.start
                && edit.new_end_byte == v.cursor()
                && item.start + item.text.len() == v.cursor()
                && v.text().is_char_boundary(item.start)
                && v.text().slice(item.start..v.cursor()) == item.text
        }) {
            v.dismiss_completion_overlay(cx);
            self.active = None;
            if let Some(first) = item.fields.first() {
                v.set_selected_range(first.clone(), cx);
                self.active = Some(Fields {
                    ranges: item.fields,
                    current: 0,
                    finish: item.finish,
                });
            } else if item.finish != v.cursor() {
                v.set_selected_range(item.finish..item.finish, cx);
            }
            return item.source.map_or(Edited::Other, Edited::Accepted);
        }
        if let Some(fields) = &mut self.active {
            if fields.adjust(
                edit.start_byte..edit.old_end_byte,
                edit.new_end_byte,
                v.selected_range(),
            ) {
                // Suggestions help with what belongs into a field.
                return typed(v, lang, edit, snapshot);
            }
            self.active = None;
        }
        typed(v, lang, edit, snapshot)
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
        let target = fields
            .step(key.modifiers.shift)
            .unwrap_or(fields.finish..fields.finish);
        if fields.current == fields.ranges.len() {
            self.active = None;
        }
        state.update(cx, |v, cx| v.set_selected_range(target, cx));
        true
    }
}

impl ForgeShell {
    /// Only expose a scratch editor to the packaged-window smoke check.
    #[doc(hidden)]
    pub fn scratch_selection(&self, cx: &App) -> Option<(&'static str, String, Range<usize>)> {
        let tab = self.workspace.current().filter(|tab| tab.scratch)?;
        let editor = tab.state.as_ref()?.read(cx);
        Some((
            tab.language(),
            editor.text().to_string(),
            editor.selected_range(),
        ))
    }

    pub(super) fn snippet_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.alt
            || key.modifiers.control
            || key.modifiers.platform
            || !matches!(key.key.as_str(), "tab" | "escape" | "up" | "down")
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
        if matches!(key.key.as_str(), "up" | "down") {
            // GPUI owns the highlight. Remember an explicit choice so that
            // "a" followed by Down, Tab can accept a different suggestion.
            tab.snippets.menu_navigated = state.read(cx).completion_menu_state().open;
            return false;
        }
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
        let start = v.cursor() - query.len();
        let closing = lang == "HTML" && html::is_closing(v.text(), start);
        let exact = !query.is_empty()
            && !closing
            && available_templates(lang, v.text(), start, v.cursor())
                .iter()
                .any(|item| item.0 == query);
        let menu = v.completion_menu_state();
        // A fast typist can press Tab before GPUI paints the menu. Expand
        // exact triggers directly unless the user moved the highlight.
        if menu.open
            && menu.trigger_start_offset == Some(start)
            && menu.query == query
            && (tab.snippets.menu_navigated
                || tab.snippets.offers_from_server()
                || (!exact && !closing))
        {
            return state.update(cx, |v, cx| {
                v.route_overlay_action(
                    Box::new(Enter {
                        secondary: false,
                        shift: false,
                    }),
                    window,
                    cx,
                )
            });
        }
        if !exact && !closing {
            return false;
        }
        let Some(item) = tab
            .snippets
            .items(lang, v.text(), v.cursor(), &query)
            .into_iter()
            .find(|item| closing || item.label == query)
        else {
            return false;
        };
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
        let inline = Rope::from("  Welcome!");
        assert_eq!(prefix(&inline, inline.len(), "HTML"), "");
        let in_front = Rope::from("!<body>Welcome</body>\n");
        assert_eq!(prefix(&in_front, 1, "HTML"), "");
    }

    #[test]
    fn html_attribute_expansion_selects_the_value_and_preserves_the_tag() {
        let mut session = Session::default();
        let text = Rope::from("<div class>");
        let cursor = text.len() - 1;
        let start = cursor - "class".len();
        assert!(
            available_templates("HTML", &text, start, cursor)
                .iter()
                .any(|item| item.0 == "class")
        );
        let items = session.items("HTML", &text, cursor, "class");
        let Some(CompletionTextEdit::Edit(edit)) = &items[0].text_edit else {
            panic!("Missing attribute edit");
        };
        assert_eq!(text.position_to_offset(&edit.range.start), start);
        assert_eq!(text.position_to_offset(&edit.range.end), cursor);
        assert_eq!(edit.new_text, r#"class="""#);
        assert_eq!(session.offered[0].fields[0], 12..12);
    }

    #[test]
    fn html_snippets_reuse_tag_delimiters_and_ignore_closing_tags() {
        let mut session = Session::default();
        for source in ["    <div", "    <div>"] {
            let text = Rope::from(source);
            let items = session.items("HTML", &text, 8, "div");
            let Some(CompletionTextEdit::Edit(edit)) = &items[0].text_edit else {
                panic!("Missing snippet edit");
            };
            assert_eq!(text.position_to_offset(&edit.range.start), 4);
            assert_eq!(text.position_to_offset(&edit.range.end), text.len());
            assert_eq!(edit.new_text, r#"<div class="container"></div>"#);
            assert_eq!(session.offered[0].fields[0], 16..25);
        }
        let closing = Rope::from("</div");
        assert!(
            session
                .items("HTML", &closing, closing.len(), "div")
                .is_empty()
        );
        let inline = Rope::from("Welcome!");
        assert!(
            session
                .items("HTML", &inline, inline.len(), "")
                .iter()
                .all(|i| i.label != "!")
        );
    }

    #[test]
    fn stops_follow_unicode_edits_in_both_directions() {
        let expanded = expand("«a»\n«b» «»", "  ", 2);
        let mut stops = Fields {
            ranges: expanded.fields,
            current: 0,
            finish: 2 + expanded.text.len(),
        };
        assert!(!stops.adjust(1..2, 4, 4..4));
        assert!(stops.adjust(2..3, 6, 6..6));
        assert_eq!(stops.step(false), Some(9..10));
        assert!(stops.adjust(9..10, 9, 9..9));
        assert_eq!(stops.step(false), Some(10..10));
        assert_eq!(stops.finish, 10);
        assert_eq!(stops.step(true), Some(9..9));
        assert!(!stops.adjust(0..1, 0, 0..0));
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
