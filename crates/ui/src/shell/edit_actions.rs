mod lines;

use super::*;
use forge_extensions::{Registry, Snippet};
use gpui_component::input::{EditorState, FoldRange, Rope, RopeExt};
use lsp_types::{CompletionItem, CompletionItemKind, CompletionTextEdit, TextEdit};
use std::{collections::BTreeSet, ops::Range};

fn keywords(lang: &str) -> &'static str {
    match lang {
        "Rust" => {
            "as async await break const continue crate dyn else enum false fn for if impl in let loop match mod move mut pub ref return self static struct super trait true type unsafe use where while Option Result Some None Ok Err String Vec"
        }
        "Python" => {
            "and as assert async await break class continue def elif else except False finally for from if import in is lambda None not or pass raise return True try while with yield"
        }
        "JavaScript" | "TypeScript" | "TSX" => {
            "async await break case catch class const continue default else export extends false for from function if import interface let new null return switch this throw true try type undefined var while"
        }
        "Go" => {
            "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var"
        }
        "Java" => {
            "abstract boolean break byte case catch char class continue default do double else enum extends final finally float for if implements import instanceof int interface long native new package private protected public record return short static strictfp super switch synchronized this throw throws transient try void volatile while String List Map System"
        }
        "C" | "CPP" => {
            "alignas auto bool break case catch char class const constexpr continue default delete do double else enum explicit extern false float for friend if inline int long namespace new nullptr operator private protected public register return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while include printf size_t"
        }
        "HTML" => {
            "html head body meta title style link script main header footer section article aside nav div span h1 h2 h3 h4 h5 h6 p a img source picture video ul ol li table tr th td form label input textarea button select option details summary canvas svg template slot class id href src alt name type role placeholder disabled required tabindex"
        }
        "CSS" => {
            "align-items animation background background-color border border-radius box-shadow box-sizing color cursor display flex flex-direction flex-wrap font-family font-size font-weight gap grid grid-template-columns height justify-content left line-height margin margin-top max-width min-height opacity overflow padding position right text-align text-decoration top transform transition width z-index"
        }
        "JSON" => "true false null",
        "Bash" => {
            "case do done echo elif else esac eval exit export fi for function if in local printf read return set then trap until while"
        }
        _ => "",
    }
}
fn snippet_items<'a>(
    text: &Rope,
    cursor: usize,
    prefix: &str,
    snippets: impl Iterator<Item = (&'a str, &'a Snippet)>,
) -> Vec<CompletionItem> {
    // GPUI's insert_text appends at the caret. An explicit text_edit
    // replaces the whole typed prefix, including on lines containing emoji.
    let mut range = None;
    // Exact entries win over longer prefixes, even with many installed
    // packs. Keep the menu bounded before cloning any body text.
    let mut exact = Vec::new();
    let mut partial = Vec::new();
    for (id, snippet) in snippets {
        if snippet.prefix == prefix {
            exact.push((id, snippet));
            if exact.len() == 100 {
                break;
            }
        } else if partial.len() < 100 && snippet.prefix.starts_with(prefix) {
            partial.push((id, snippet));
        }
    }
    exact
        .into_iter()
        .chain(partial)
        .take(100)
        .map(|(id, snippet)| CompletionItem {
            label: snippet.prefix.clone(),
            detail: Some(format!("Snippet · {id}")),
            kind: Some(CompletionItemKind::SNIPPET),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range: *range.get_or_insert_with(|| {
                    lsp_types::Range::new(
                        text.offset_to_position(cursor - prefix.len()),
                        text.offset_to_position(cursor),
                    )
                }),
                new_text: snippet.body.clone(),
            })),
            ..Default::default()
        })
        .collect()
}

pub(super) fn complete(
    v: &mut EditorState,
    lang: &str,
    registry: Option<&Registry>,
    project: Option<(&navigation::ProjectSymbols, &std::path::Path)>,
    snippets: &mut snippets::Session,
    automatic: bool,
    cx: &mut Context<EditorState>,
) {
    let cursor = v.cursor();
    let text = v.text();
    let prefix = snippets::prefix(text, cursor, lang);
    let len = prefix.len();
    let mut items = snippets.items(lang, text, cursor, &prefix);
    if lang == "HTML" && snippets::closing_context(text, cursor - len) {
        v.present_completion_items(cursor - len, prefix, items, cx);
        return;
    }
    let radius = if automatic { 4096 } else { 32768 };
    // Search a bounded neighborhood even when editing a multi-megabyte file.
    let nearby: String = text
        .chars_at(cursor)
        .reversed()
        .take(radius)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .chain(text.chars_at(cursor).take(radius))
        .collect();
    let terms = keywords(lang);
    let words: BTreeSet<_> = terms
        .split_whitespace()
        .chain(nearby.split(|c: char| !c.is_alphanumeric() && c != '_'))
        .filter(|w| {
            w.len() > prefix.len()
                && w.len() < 96
                && w.starts_with(&prefix)
                && !w.starts_with(char::is_numeric)
        })
        .collect();
    items.extend(snippet_items(
        text,
        cursor,
        &prefix,
        registry
            .into_iter()
            .flat_map(|registry| registry.snippets(lang)),
    ));
    if !prefix.is_empty()
        && let Some((index, current)) = project
    {
        items.extend(index.complete(lang, &prefix, current));
    }
    // A keyword or nearby word adds nothing when a richer suggestion
    // already has its spelling. Preserve distinct snippet and symbol edits.
    let labels: BTreeSet<_> = items.iter().map(|item| item.label.clone()).collect();
    items.extend(
        words
            .into_iter()
            .filter(|w| !labels.contains(*w))
            .take(100)
            .map(|w| CompletionItem {
                label: w.into(),
                kind: Some(if terms.split_whitespace().any(|k| k == w) {
                    CompletionItemKind::KEYWORD
                } else {
                    CompletionItemKind::TEXT
                }),
                ..Default::default()
            }),
    );
    v.present_completion_items(cursor - len, prefix, items, cx);
}
/// GPUI indexes lines by LF. Keep both bytes of a CRLF outside the edit
/// range, including in mixed files where the editor keeps the original text.
fn line_bounds(text: &Rope, selection: &Range<usize>) -> (Range<usize>, &'static str) {
    let start = text.line_start_offset(text.offset_to_point(selection.start).row);
    let last = text.offset_to_point(selection.end);
    let row = if !selection.is_empty() && last.column == 0 {
        last.row.saturating_sub(1)
    } else {
        last.row
    };
    let end = text.line_end_offset(row);
    if end < text.len() && end > start && text.char_at(end - 1) == Some('\r') {
        (start..end - 1, "\r\n")
    } else if end == text.len() && start >= 2 && text.char_at(start - 2) == Some('\r') {
        // The final line has no separator. Reuse the one directly before it.
        (start..end, "\r\n")
    } else {
        (start..end, "\n")
    }
}

fn line_edit(text: &str, marker: &str) -> String {
    let remove = text
        .split('\n')
        .filter(|s| !s.trim().is_empty())
        .all(|s| s.trim_start().starts_with(marker))
        && !text.trim().is_empty();
    text.split('\n')
        .map(|line| {
            // A blank CRLF line still has its CR after splitting at LF.
            let content = line.trim_start_matches(|c: char| c != '\r' && c.is_whitespace());
            let indent = &line[..line.len() - content.len()];
            if remove {
                let rest = content.strip_prefix(marker).unwrap_or(content);
                format!("{indent}{}", rest.strip_prefix(' ').unwrap_or(rest))
            } else {
                format!("{indent}{marker} {content}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn comment(text: &str, lang: &str) -> String {
    let (open, close) = match lang {
        "HTML" | "Markdown" => ("<!-- ", " -->"),
        "CSS" => ("/* ", " */"),
        "Python" | "Bash" | "TOML" => return line_edit(text, "#"),
        _ => return line_edit(text, "//"),
    };
    let rest = text.trim_start();
    let indent = &text[..text.len() - rest.len()];
    let body = rest.trim_end();
    let trailing = &rest[body.len()..];
    let edit = if let Some(inner) = body.strip_prefix(open).and_then(|v| v.strip_suffix(close)) {
        inner.to_owned()
    } else {
        format!("{open}{body}{close}")
    };
    format!("{indent}{edit}{trailing}")
}

fn identifier(c: char, lang: &str) -> bool {
    c.is_alphanumeric()
        || c == '_'
        || (c == '-' && matches!(lang, "CSS" | "HTML"))
        || (c == '$' && matches!(lang, "JavaScript" | "TypeScript" | "TSX" | "Java"))
}

fn word(text: &str, caret: usize, lang: &str) -> Range<usize> {
    let left = text[..caret]
        .trim_end_matches(|c: char| identifier(c, lang))
        .len();
    let right = text.len()
        - text[caret..]
            .trim_start_matches(|c: char| identifier(c, lang))
            .len();
    left..right
}

fn occurrences(
    text: &str,
    selection: Range<usize>,
    reversed: bool,
    lang: &str,
) -> Vec<(Range<usize>, bool)> {
    // With a caret, match complete identifiers. A hand-picked selection can
    // intentionally be a substring (for example a common variable prefix).
    let whole = selection.is_empty();
    let active = if whole {
        word(text, selection.start, lang)
    } else {
        selection
    };
    let needle = &text[active.clone()];
    if needle.is_empty() {
        return vec![];
    }
    let mut matches = vec![(active.clone(), reversed)];
    for region in [0..active.start, active.end..text.len()] {
        for (offset, _) in text[region.clone()].match_indices(needle) {
            let start = region.start + offset;
            let end = start + needle.len();
            if whole
                && (text[..start]
                    .chars()
                    .next_back()
                    .is_some_and(|c| identifier(c, lang))
                    || text[end..]
                        .chars()
                        .next()
                        .is_some_and(|c| identifier(c, lang)))
            {
                continue;
            }
            matches.push((start..end, false));
            if matches.len() == 2000 {
                return matches;
            }
        }
    }
    matches
}

// GPUI keeps the original selection active when another is added. Walk
// past every existing selection, wrapping to the start of the buffer once.
fn next_match(text: &str, selections: &[(Range<usize>, bool)]) -> Option<Range<usize>> {
    let ((active, _), others) = selections.split_first()?;
    let needle = &text[active.clone()];
    if needle.is_empty() {
        return None;
    }
    // EditorState::selections returns the remaining ranges in text order.
    for region in [active.end..text.len(), 0..active.start] {
        for (offset, _) in text[region.clone()].match_indices(needle) {
            let start = region.start + offset;
            let end = start + needle.len();
            let i = others.partition_point(|(range, _)| range.end <= start);
            if others.get(i).is_none_or(|(range, _)| range.start >= end) {
                return Some(start..end);
            }
        }
    }
    None
}

// Candidates are ordered by their first line. Prefer the innermost
// enclosing block, including its header and closing delimiter.
fn enclosing_fold(candidates: &[FoldRange], row: usize) -> Option<usize> {
    let end = candidates.partition_point(|fold| fold.start_line <= row);
    candidates[..end]
        .iter()
        .rev()
        .find(|fold| row <= fold.end_line)
        .map(|fold| fold.start_line)
}

impl ForgeShell {
    pub(super) fn edit_action(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if key == "space" {
            self.workspace.symbols.invalidate();
        }
        let index = self.workspace.current_index();
        let Some(tab) = self.workspace.tabs.get_mut(index) else {
            return;
        };
        let Some(state) = &tab.state else { return };
        let lang = tab.language();
        state.update(cx, |v, cx| match key {
            "space" => complete(
                v,
                lang,
                self.ui.extensions.registry(),
                (!tab.scratch).then_some((&self.workspace.symbols, tab.path.as_path())),
                &mut tab.snippets,
                false,
                cx,
            ),
            "all_matches" => {
                let matches = occurrences(
                    &v.value(),
                    v.selected_range(),
                    v.is_selection_reversed(),
                    lang,
                );
                v.set_selections(matches, cx);
            }
            "fold" => v.fold_all(cx),
            "unfold" => v.unfold_all(cx),
            "fold_region" | "unfold_region" => {
                let row = v.text().offset_to_point(v.cursor()).row;
                if let Some(first) = enclosing_fold(v.fold_candidates(), row) {
                    if key == "fold_region" && first != row {
                        let start = v.text().line_start_offset(first);
                        v.set_selected_range(start..start, cx);
                    }
                    v.set_folded(first, key == "fold_region", cx);
                }
            }
            "d" => {
                let range = v.selected_range();
                let text = v.value();
                if range.is_empty() {
                    v.set_selected_range(word(&text, range.start, lang), cx);
                } else if let Some(next) = next_match(&text, &v.selections()) {
                    v.add_selection(next, cx);
                }
            }
            _ => lines::apply(v, key, lang, window, cx),
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folding_prefers_the_innermost_block_and_skips_completed_siblings() {
        let candidates = [
            FoldRange::new(1, 15),
            FoldRange::new(2, 6),
            FoldRange::new(8, 13),
        ];
        for (row, expected) in [
            (0, None),
            (1, Some(1)),
            (2, Some(2)),
            (6, Some(2)),
            (7, Some(1)),
            (11, Some(8)),
            (15, Some(1)),
            (16, None),
        ] {
            assert_eq!(enclosing_fold(&candidates, row), expected);
        }
    }

    #[test]
    fn line_commands_never_split_a_crlf_or_edit_the_following_line() {
        let source = "α\r\n\r\nβ\nγ\r\nδ";
        let text = Rope::from(source);
        for (range, chunk, ending) in [
            (0..0, "α", "\r\n"),
            (0..4, "α", "\r\n"),
            (4..4, "", "\r\n"),
            (0..6, "α\r\n", "\r\n"),
            (6..9, "β", "\n"),
            (9..13, "γ", "\r\n"),
            (13..15, "δ", "\r\n"),
            (0..15, source, "\n"),
        ] {
            let (bounds, separator) = line_bounds(&text, &range);
            assert_eq!(&source[bounds], chunk);
            assert_eq!(separator, ending);
        }
        let edit = line_edit("α\r\n\r\nβ\nγ", "//");
        assert_eq!(edit, "// α\r\n// \r\n// β\n// γ");
        assert_eq!(line_edit(&edit, "//"), "α\r\n\r\nβ\nγ");
    }

    #[test]
    fn select_occurrences_uses_identifiers_at_the_caret_and_keeps_the_active_cursor() {
        let source = "α αβ α_1 α";
        let last = source.rfind('α').unwrap();
        assert_eq!(
            occurrences(source, last..last, false, "Rust"),
            [(last..source.len(), false), (0..2, false)]
        );
        let matches = occurrences(source, 0..2, true, "Rust");
        assert_eq!(matches.len(), 4);
        assert_eq!(matches[0], (0..2, true));
        assert_eq!(word("margin-left: auto", 7, "CSS"), 0..11);
        assert_eq!(word("let $count = 2", 5, "JavaScript"), 4..10);
        assert!(occurrences("foo  bar", 4..4, false, "Rust").is_empty());
    }

    #[test]
    fn next_match_skips_selected_occurrences_and_wraps_once() {
        let source = "α β α β α β α";
        let mut selections = vec![(6..8, true)];
        assert_eq!(next_match(source, &selections), Some(12..14));
        selections.push((12..14, false));
        assert_eq!(next_match(source, &selections), Some(18..20));
        selections.push((18..20, false));
        assert_eq!(next_match(source, &selections), Some(0..2));
        selections.insert(1, (0..2, false));
        assert_eq!(next_match(source, &selections), None);
        assert_eq!(next_match(source, &[(0..0, false)]), None);
    }

    #[test]
    fn snippet_text_edit_replaces_the_whole_prefix_at_unicode_boundaries() {
        let source = "line 1\n🦀 π  rsfreq+1";
        let text = Rope::from(source);
        let cursor = source.find('+').unwrap();
        let prefix = "rsfreq";
        let snippet = Snippet {
            title: "Frequency".into(),
            language: "Rust".into(),
            prefix: prefix.into(),
            body: "fn count() {\n    // $0 stays text\n}".into(),
        };
        let mut other = Snippet {
            title: "Another".into(),
            language: "Rust".into(),
            prefix: "rsfrequency".into(),
            body: "other".into(),
        };
        let suggestions = snippet_items(
            &text,
            cursor,
            prefix,
            [("x.long", &other), ("x.short", &snippet)].into_iter(),
        );
        assert_eq!(suggestions.len(), 2);
        let item = &suggestions[0];
        assert_eq!(item.label, "rsfreq");
        assert_eq!(item.kind, Some(CompletionItemKind::SNIPPET));
        assert!(item.insert_text.is_none());
        let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
            panic!()
        };
        let range =
            text.position_to_offset(&edit.range.start)..text.position_to_offset(&edit.range.end);
        assert_eq!(&source[range.clone()], prefix);
        let mut result = source.to_owned();
        result.replace_range(range, &edit.new_text);
        assert_eq!(result, format!("line 1\n🦀 π  {}+1", snippet.body));
        other.prefix = "pyfinite".into();
        assert!(snippet_items(&text, cursor, prefix, [("x.test", &other)].into_iter()).is_empty());
    }

    #[test]
    fn block_comments_preserve_internal_newlines() {
        for lang in ["HTML", "CSS", "Markdown"] {
            let src = "  hello\n    🦀   ";
            let edit = comment(src, lang);
            assert_ne!(src, edit);
            assert_eq!(comment(&edit, lang), src);
        }
    }
    #[test]
    fn comment_toggle_preserves_indentation_and_unicode() {
        let src = "    α = 3\n\tprint(α)";
        let commented = line_edit(src, "#");
        assert_eq!(commented, "    # α = 3\n\t# print(α)");
        assert_eq!(line_edit(&commented, "#"), src);
    }
}
