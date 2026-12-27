use super::*;
use gpui_component::input::{EditorState, RopeExt};
use lsp_types::{CompletionItem, CompletionItemKind};
use std::collections::BTreeSet;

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
        _ => "",
    }
}
fn complete(v: &mut EditorState, lang: &str, cx: &mut Context<EditorState>) {
    let cursor = v.cursor();
    let text = v.text();
    let len: usize = text
        .chars_at(cursor)
        .reversed()
        .take(96)
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .map(char::len_utf8)
        .sum();
    let prefix = text.slice(cursor - len..cursor).to_string();
    // Search a bounded neighborhood even when editing a multi-megabyte file.
    let nearby: String = text
        .chars_at(cursor)
        .reversed()
        .take(32768)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .chain(text.chars_at(cursor).take(32768))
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
    let items = words
        .into_iter()
        .take(100)
        .map(|w| CompletionItem {
            label: w.into(),
            kind: Some(if terms.split_whitespace().any(|k| k == w) {
                CompletionItemKind::KEYWORD
            } else {
                CompletionItemKind::TEXT
            }),
            ..Default::default()
        })
        .collect();
    v.present_completion_items(cursor - len, prefix, items, cx);
}
fn line_edit(text: &str, marker: &str) -> String {
    let remove = text
        .split('\n')
        .filter(|s| !s.trim().is_empty())
        .all(|s| s.trim_start().starts_with(marker))
        && !text.trim().is_empty();
    text.split('\n')
        .map(|line| {
            let content = line.trim_start();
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

impl ForgeShell {
    pub(super) fn edit_action(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.workspace.current() else {
            return;
        };
        let Some(state) = &tab.state else { return };
        let lang = tab.language();
        state.update(cx, |v, cx| match key {
            "space" => complete(v, lang, cx),
            "fold" => v.fold_all(cx),
            "unfold" => v.unfold_all(cx),
            "d" => {
                let range = v.selected_range();
                let text = v.value();
                if range.is_empty() {
                    let left = text[..range.start]
                        .rfind(|c: char| !c.is_alphanumeric() && c != '_')
                        .map_or(0, |i| i + text[i..].chars().next().unwrap().len_utf8());
                    let right = range.end
                        + text[range.end..]
                            .find(|c: char| !c.is_alphanumeric() && c != '_')
                            .unwrap_or(text.len() - range.end);
                    v.set_selected_range(left..right, cx);
                } else if let Some(pos) = text[range.end..].find(&text[range.clone()]) {
                    let start = range.end + pos;
                    v.add_selection(start..start + range.len(), cx);
                }
            }
            _ => {
                let text = v.text();
                let range = v.selected_range();
                let start = text.line_start_offset(text.offset_to_point(range.start).row);
                let last = text.offset_to_point(range.end);
                let end = if !range.is_empty() && last.column == 0 {
                    range.end - 1
                } else {
                    text.line_end_offset(last.row)
                };
                if key == "delete_line" {
                    let delete = if end < text.len() {
                        start..end + 1
                    } else {
                        start.saturating_sub(1)..end
                    };
                    v.set_selected_range(delete, cx);
                    v.replace("", window, cx);
                    return;
                }
                let chunk = text.slice(start..end).to_string();
                let replacement = if matches!(key, "duplicate" | "duplicate_up") {
                    format!("{chunk}\n{chunk}")
                } else {
                    comment(&chunk, lang)
                };
                v.set_selected_range(start..end, cx);
                v.replace(replacement.clone(), window, cx);
                if matches!(key, "duplicate" | "duplicate_up") {
                    let delta = if key == "duplicate" {
                        chunk.len() + 1
                    } else {
                        0
                    };
                    // A whole-line selection can include the trailing newline.
                    let last = (range.end + delta).min(v.text().len());
                    v.set_selected_range(range.start + delta..last, cx);
                } else if !range.is_empty() {
                    v.set_selected_range(start..start + replacement.len(), cx)
                }
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
