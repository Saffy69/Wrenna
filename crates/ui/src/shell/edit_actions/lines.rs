//! Plan edits on the original rope so an earlier cursor can never move a
//! later cursor onto the wrong line. The active selection stays first.
use super::*;

type Selection = (Range<usize>, bool);
type Edit = (Range<usize>, String);

pub(super) fn apply(
    editor: &mut EditorState,
    command: &str,
    lang: &str,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let (edits, selections) = plan(editor.text(), editor.selections(), command, lang);
    if edits.is_empty() {
        editor.set_selections(selections, cx);
        return;
    }
    editor.begin_undo_group();
    for (range, replacement) in edits.into_iter().rev() {
        editor.set_selected_range(range, cx);
        editor.replace(replacement, window, cx);
    }
    editor.set_selections(selections, cx);
    editor.end_undo_group();
}

fn whole_line(text: &Rope, selection: &Range<usize>) -> Range<usize> {
    let (bounds, separator) = line_bounds(text, selection);
    let mut end = (bounds.end + separator.len()).min(text.len());
    if selection.start == bounds.start && selection.end == end && end < text.len() {
        let row = text.offset_to_point(end).row;
        end = text.line_start_offset(row + 1);
    }
    bounds.start..end
}

fn comment_column(old: &str, new: &str, column: usize, lang: &str, first_body_row: bool) -> usize {
    let indent = old.len() - old.trim_start().len();
    if column < indent || old.len() == new.len() {
        return column;
    }
    // A closing delimiter does not shift the preceding text, even if the
    // last line of the block also happens to contain an existing comment.
    let marker = match lang {
        "HTML" | "Markdown" | "CSS" if !first_body_row => 0,
        "HTML" | "Markdown" => "<!-- ".len(),
        "CSS" => "/* ".len(),
        _ => old.len().abs_diff(new.len()),
    };
    let closing = old.len().abs_diff(new.len()).saturating_sub(marker);
    let end = old.trim_end().len();
    let position = if closing != 0 && column > end {
        // Keep a caret in trailing whitespace at the same distance from EOL.
        new.len().saturating_sub(old.len() - column)
    } else if new.len() > old.len() {
        column + marker
    } else {
        // Collapse a caret inside a removed delimiter onto the body edge.
        let body_end = if closing == 0 {
            old.len()
        } else {
            end.saturating_sub(closing)
        };
        column.min(body_end).saturating_sub(marker).max(indent)
    };
    new.floor_char_boundary(position)
}

fn plan(
    text: &Rope,
    mut selections: Vec<Selection>,
    command: &str,
    lang: &str,
) -> (Vec<Edit>, Vec<Selection>) {
    if command == "select_line" {
        for (selection, _) in &mut selections {
            *selection = whole_line(text, selection);
        }
        return (vec![], selections);
    }

    // Adjacent selections move as a single block. Two cursors on the same
    // line should never duplicate, comment or delete that line twice.
    let mut order: Vec<_> = (0..selections.len()).collect();
    order.sort_unstable_by_key(|&i| selections[i].0.start);
    let mut remaining = order.as_slice();
    let mut edits = vec![];
    let mut delta = 0isize;
    while let Some(&first) = remaining.first() {
        let (mut chunk, mut sep) = line_bounds(text, &selections[first].0);
        let mut n = 1;
        while let Some(&next) = remaining.get(n) {
            let (bounds, ending) = line_bounds(text, &selections[next].0);
            if bounds.start > chunk.end + sep.len() {
                break;
            }
            if bounds.end > chunk.end {
                chunk.end = bounds.end;
                sep = ending;
            }
            n += 1;
        }
        let (members, rest) = remaining.split_at(n);
        remaining = rest;
        let mut target = chunk.clone();
        let mut destination = chunk.start;
        let mut new_sep = sep.len();
        let mut first_body_row = 0;
        let replacement = match command {
            "move_up" if chunk.start > 0 => {
                let before = chunk.start - 1;
                let (previous, ending) = line_bounds(text, &(before..before));
                target.start = previous.start;
                destination = previous.start;
                new_sep = ending.len();
                format!(
                    "{}{ending}{}",
                    text.slice(chunk.clone()),
                    text.slice(previous)
                )
            }
            "move_down" if chunk.end < text.len() => {
                let after = chunk.end + sep.len();
                let (next, ending) = line_bounds(text, &(after..after));
                target.end = next.end;
                destination += next.len() + sep.len();
                new_sep = if next.end == text.len() {
                    0
                } else {
                    ending.len()
                };
                format!("{}{sep}{}", text.slice(next), text.slice(chunk.clone()))
            }
            "move_up" | "move_down" => continue,
            "delete_line" => {
                if chunk.end < text.len() {
                    target.end += sep.len();
                } else {
                    // In a mixed file the separator before the block can
                    // differ from the one before the last selected line.
                    let crlf = chunk.start >= 2 && text.char_at(chunk.start - 2) == Some('\r');
                    target.start = target.start.saturating_sub(if crlf { 2 } else { 1 });
                }
                destination = target.start;
                String::new()
            }
            "duplicate" | "duplicate_up" => {
                let body = text.slice(chunk.clone());
                if command == "duplicate" {
                    destination += body.len() + sep.len();
                }
                format!("{body}{sep}{body}")
            }
            "/" => {
                let original = text.slice(chunk.clone()).to_string();
                let indent = &original[..original.len() - original.trim_start().len()];
                first_body_row = indent.matches('\n').count();
                comment(&original, lang)
            }
            _ => unreachable!("unknown line command {command}"),
        };
        let base = destination.saturating_add_signed(delta);
        let mut row_starts = Vec::new();
        if command == "/" {
            row_starts.push(0);
            row_starts.extend(replacement.match_indices('\n').map(|(i, _)| i + 1));
        }
        for &i in members {
            let (selection, reversed) = &mut selections[i];
            *selection = match command {
                "delete_line" => {
                    *reversed = false;
                    base..base
                }
                "/" if selection.start != selection.end => base..base + replacement.len(),
                "/" => {
                    // Keep a caret on its original line, even when several
                    // consecutive lines receive different indentation.
                    let row = text.offset_to_point(selection.start).row;
                    let first_row = text.offset_to_point(chunk.start).row;
                    let at = row_starts[row - first_row];
                    let line = replacement[at..]
                        .split('\n')
                        .next()
                        .unwrap_or_default()
                        .trim_end_matches('\r');
                    let (old, _) = line_bounds(text, selection);
                    let column = selection.start - old.start;
                    let pos = base
                        + at
                        + comment_column(
                            &text.slice(old).to_string(),
                            line,
                            column,
                            lang,
                            row - first_row == first_body_row,
                        );
                    pos..pos
                }
                _ => {
                    let end = if selection.end > chunk.end {
                        chunk.len() + new_sep
                    } else {
                        selection.end - chunk.start
                    };
                    base + (selection.start - chunk.start)..base + end
                }
            };
        }
        delta += replacement.len() as isize - target.len() as isize;
        edits.push((target, replacement));
    }
    (edits, selections)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, cursors: Vec<Selection>, command: &str) -> (String, Vec<Selection>) {
        let (edits, cursors) = plan(&Rope::from(source), cursors, command, "Rust");
        let mut result = source.to_owned();
        for (range, replacement) in edits.into_iter().rev() {
            result.replace_range(range, &replacement);
        }
        for (range, _) in &cursors {
            assert!(
                result.get(range.clone()).is_some(),
                "{result:?} at {range:?}"
            );
        }
        (result, cursors)
    }

    #[test]
    fn moves_whole_lines_across_mixed_endings_and_keeps_selection_direction() {
        let text = "α\r\nβ\nγ";
        let (down, cursors) = run(text, vec![(0..4, true)], "move_down");
        assert_eq!(down, "β\r\nα\nγ");
        assert_eq!(cursors, [(4..7, true)]);
        assert_eq!(
            run(&down, cursors, "move_up"),
            (text.into(), vec![(0..4, true)])
        );
        let (last, cursors) = run(text, vec![(4..7, false)], "move_down");
        assert_eq!(last, "α\r\nγ\nβ");
        assert_eq!(cursors, [(7..9, false)]);
    }

    #[test]
    fn adjacent_cursors_move_together_and_disjoint_lines_edit_once() {
        let text = "a\nb\nc\nd\ne";
        let (moved, cursors) = run(text, vec![(4..4, false), (2..2, false)], "move_up");
        assert_eq!(moved, "b\nc\na\nd\ne");
        assert_eq!(cursors, [(2..2, false), (0..0, false)]);
        let positions = vec![(8..8, false), (2..2, false), (3..3, false)];
        let (duplicated, cursors) = run(text, positions.clone(), "duplicate");
        assert_eq!(duplicated, "a\nb\nb\nc\nd\ne\ne");
        assert_eq!(cursors, [(12..12, false), (4..4, false), (5..5, false)]);
        let (deleted, cursors) = run(text, positions, "delete_line");
        assert_eq!(deleted, "a\nc\nd");
        assert_eq!(cursors, [(5..5, false), (2..2, false), (2..2, false)]);
    }

    #[test]
    fn repeated_select_line_grows_without_cutting_multibyte_text() {
        let text = "α\r\nβ\nγ";
        let mut cursor = vec![(2..2, false)];
        for end in [4, 7, 9, 9] {
            (_, cursor) = run(text, cursor, "select_line");
            assert_eq!(cursor, [(0..end, false)]);
        }
    }

    #[test]
    fn final_multicursor_delete_consumes_the_separator_before_the_block() {
        for source in ["ok\r\na\nb", "ok\na\r\nb"] {
            let a = source.find('a').unwrap();
            let b = source.find('b').unwrap();
            let (text, cursors) = run(source, vec![(a..a, false), (b..b, false)], "delete_line");
            assert_eq!(text, "ok");
            assert_eq!(cursors, [(2..2, false), (2..2, false)]);
        }
    }

    #[test]
    fn comments_do_not_move_carets_into_a_multibyte_character() {
        for lang in ["Rust", "HTML", "CSS", "Python"] {
            let old = "  α🦀β";
            let new = comment(old, lang);
            let caret = old.find('🦀').unwrap();
            let moved = comment_column(old, &new, caret, lang, true);
            assert_eq!(moved, new.find('🦀').unwrap());
            assert_eq!(comment_column(&new, old, moved, lang, true), caret);
        }
    }

    #[test]
    fn closing_block_marker_preserves_caret_in_a_prior_comment() {
        let source = Rope::from("é\r\n<!-- 🌱 -->\n");
        let (_, cursors) = plan(&source, vec![(0..0, false), (5..5, true)], "/", "HTML");
        assert_eq!(cursors, [(5..5, false), (10..10, true)]);
        let source = Rope::from("<!-- é -->\u{3000}");
        let (_, cursors) = plan(&source, vec![(8..8, false), (14..14, false)], "/", "HTML");
        assert_eq!(cursors, [(2..2, false), (5..5, false)]);
    }
}
