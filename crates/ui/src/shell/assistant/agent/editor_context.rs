//! Read only the editor state the user approved. The tabs view never reads
//! a document. The selection view never includes surrounding text.
use super::*;
use gpui_component::input::{Rope, RopeExt};
use std::ops::Range;

fn describe(tab: &editor::Tab) -> Option<String> {
    let path = tab.share_name().filter(|p| files::visible(p))?;
    let status = if tab.dirty { "modified" } else { "saved" };
    Some(format!("{path}  ·  {}  ·  {status}", tab.language()))
}

pub(super) fn tabs(workspace: &Workspace) -> String {
    // Keep the active path visible even if the full tab list would be truncated.
    let current = workspace.current_index();
    let mut result = match workspace.current().and_then(describe) {
        Some(active) => format!("Active  ·  {active}"),
        None => "No active shareable project text file.".to_owned(),
    };
    for (i, tab) in workspace.tabs.iter().enumerate() {
        if i == current {
            continue;
        }
        if let Some(label) = describe(tab) {
            if result.len() + label.len() > MAX_RESULT - 64 {
                result.push_str("\n[More open tabs omitted.]");
                break;
            }
            result.push_str(&format!("\nOpen  ·  {label}"));
        }
    }
    result
}

pub(super) fn selection(workspace: &Workspace, cx: &Context<ForgeShell>) -> Result<String, String> {
    let Some((tab, label)) = workspace
        .current()
        .and_then(|tab| describe(tab).map(|label| (tab, label)))
    else {
        return Err("Select a project text file in the editor first.".into());
    };
    let state = tab
        .state
        .as_ref()
        .ok_or("No editor selection available.")?
        .read(cx);
    Ok(selection_text(label, state.text(), &state.selections()))
}

fn selection_text(mut result: String, text: &Rope, selections: &[(Range<usize>, bool)]) -> String {
    let position = |offset| {
        let point = text.offset_to_point(offset);
        let column = text.slice(offset - point.column..offset).len_chars();
        format!("{}:{}", point.row + 1, column + 1)
    };
    for (i, (range, reversed)) in selections.iter().enumerate() {
        if i == 16 || result.len() > MAX_RESULT - 256 {
            result.push_str(&format!(
                "\n[{} more selections omitted.]",
                selections.len() - i
            ));
            break;
        }
        let start = position(range.start);
        if range.is_empty() {
            result.push_str(&format!("\nCursor {start}"));
            continue;
        }
        let end = position(range.end);
        let caret = if *reversed { "start" } else { "end" };
        result.push_str(&format!(
            "\nSelection {start}–{end} (end exclusive, cursor at {caret})\n"
        ));
        // Never materialize a multi-megabyte selection on the UI thread
        // or silently turn a partial selection into an edit target.
        if range.len() > MAX_RESULT - result.len() - 96 {
            result.push_str("[Text omitted. Use read_file at the selection's start line.]");
            continue;
        }
        result.push_str(&text.slice(range.clone()).to_string());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_include_only_eligible_names_and_never_buffer_text() {
        let mut ws = Workspace::new(None, None);
        for name in ["src/a.rs", "b.txt", "foo.key", "private/.env", "scratch.rs"] {
            ws.tabs
                .push(editor::Tab::file(name.into(), "private marker".into()));
        }
        ws.tabs[0].dirty = true;
        ws.tabs[4].scratch = true;
        assert_eq!(
            tabs(&ws),
            "Active  ·  src/a.rs  ·  Rust  ·  modified\nOpen  ·  b.txt  ·  Plain Text  ·  saved"
        );
        ws.tabs[0].scratch = true;
        assert_eq!(
            tabs(&ws),
            "No active shareable project text file.\nOpen  ·  b.txt  ·  Plain Text  ·  saved"
        );
    }

    #[test]
    fn selected_text_uses_one_based_unicode_positions_without_neighboring_code() {
        let source = "🌱secret\n🌲let item\n  = 2; // private";
        let from = source.find("let").unwrap();
        let to = source.find(';').unwrap() + 1;
        let result = selection_text(
            "a.rs".into(),
            &Rope::from(source),
            &[(from..to, true), (4..4, false)],
        );
        assert_eq!(
            result,
            "a.rs\nSelection 2:2–3:7 (end exclusive, cursor at start)\nlet item\n  = 2;\nCursor 1:2"
        );
    }

    #[test]
    fn large_selections_keep_positions_and_do_not_send_partial_text() {
        let source = "🌱".repeat(MAX_RESULT);
        let result = selection_text(
            "big.rs".into(),
            &Rope::from(source.as_str()),
            &[(0..source.len(), false)],
        );
        assert!(result.contains("Selection 1:1–1:32769"));
        assert!(result.contains("Text omitted"));
        assert!(!result.contains('🌱'));
        let positions: Vec<_> = (0..24).map(|i| (i..i, false)).collect();
        let result = selection_text(
            "many.rs".into(),
            &Rope::from("abcdefghijklmnopqrstuvwxyz"),
            &positions,
        );
        assert_eq!(result.matches("Cursor").count(), 16);
        assert!(result.ends_with("[8 more selections omitted.]"));
    }
}
