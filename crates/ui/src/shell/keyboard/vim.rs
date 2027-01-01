//! Modal key handling for focused code buffers. All edits go through the
//! native editor and its undo stack. Byte offsets always land on UTF-8 boundaries.
use super::*;
use gpui_component::input::{EditorState, Position, Rope, RopeExt};
use std::ops::Range;

#[derive(Default)]
enum Mode {
    #[default]
    Normal,
    Insert,
    Visual {
        anchor: usize,
        head: usize,
        lines: bool,
    },
    Command(String),
}

#[derive(Default)]
pub(in crate::shell) struct Vim {
    mode: Mode,
    editor: Option<gpui::EntityId>,
    count: usize,
    operator: Option<char>,
    register: Option<(String, bool)>,
}

fn previous(text: &Rope, at: usize) -> usize {
    at - text
        .chars_at(at)
        .reversed()
        .next()
        .map_or(0, char::len_utf8)
}

fn next(text: &Rope, at: usize) -> usize {
    at + text.char_at(at).map_or(0, char::len_utf8)
}

fn first_text(text: &Rope, row: usize) -> usize {
    let mut at = text.line_start_offset(row);
    while matches!(text.char_at(at), Some(' ' | '\t')) {
        at += 1;
    }
    at
}

fn normal_cursor(text: &Rope, at: usize) -> usize {
    let row = text.offset_to_point(at).row;
    let end = text.line_end_offset(row);
    if at == end && at > text.line_start_offset(row) {
        previous(text, at)
    } else {
        at
    }
}

fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

fn word(text: &Rope, mut at: usize, motion: char) -> usize {
    let mut category = text.char_at(at).map(class);
    if motion == 'b' {
        while at > 0
            && text
                .char_at(previous(text, at))
                .is_some_and(char::is_whitespace)
        {
            at = previous(text, at);
        }
        category = text.char_at(previous(text, at)).map(class);
        while at > 0 && text.char_at(previous(text, at)).map(class) == category {
            at = previous(text, at);
        }
        return at;
    }
    if motion == 'e' {
        at = next(text, at);
    } else {
        while at < text.len() && text.char_at(at).map(class) == category {
            at = next(text, at);
        }
    }
    while text.char_at(at).is_some_and(char::is_whitespace) {
        at = next(text, at);
    }
    if motion == 'e' && at < text.len() {
        category = text.char_at(at).map(class);
        while text.char_at(next(text, at)).map(class) == category {
            at = next(text, at);
        }
    }
    at
}

fn motion(text: &Rope, mut at: usize, key: char, count: usize) -> Option<usize> {
    let row = text.offset_to_point(at).row;
    let start = text.line_start_offset(row);
    let end = text.line_end_offset(row);
    let last = text.lines_len().saturating_sub(1);
    let n = count.max(1);
    Some(match key {
        'h' | 'l' => {
            for _ in 0..n {
                at = if key == 'h' {
                    previous(text, at).max(start)
                } else {
                    next(text, at).min(end)
                };
            }
            at
        }
        'j' | 'k' => {
            let target = if key == 'j' {
                (row + n).min(last)
            } else {
                row.saturating_sub(n)
            };
            text.position_to_offset(&Position::new(
                target as u32,
                text.offset_to_position(at).character,
            ))
        }
        'w' | 'e' | 'b' => {
            for _ in 0..n {
                at = word(text, at, key);
            }
            at
        }
        '0' => start,
        '^' => first_text(text, row),
        '$' => end,
        'g' | 'G' => first_text(
            text,
            if key == 'G' && count == 0 {
                last
            } else {
                (n - 1).min(last)
            },
        ),
        _ => return None,
    })
}

fn selection(text: &Rope, a: usize, b: usize, lines: bool) -> Range<usize> {
    let (start, end) = (a.min(b), a.max(b));
    if lines {
        let first = text.offset_to_point(start).row;
        let last = text.offset_to_point(end).row;
        text.line_start_offset(first)..next(text, text.line_end_offset(last))
    } else {
        start..next(text, end)
    }
}

fn symbol(key: &Keystroke) -> Option<char> {
    match key.key.as_str() {
        "left" | "backspace" => Some('h'),
        "right" | "space" => Some('l'),
        "down" | "enter" => Some('j'),
        "up" => Some('k'),
        "home" => Some('0'),
        "end" => Some('$'),
        "delete" => Some('x'),
        "4" if key.modifiers.shift => Some('$'),
        "6" if key.modifiers.shift => Some('^'),
        ";" if key.modifiers.shift => Some(':'),
        key_name if key_name.chars().count() == 1 => {
            let c = key_name.chars().next()?;
            Some(if key.modifiers.shift {
                c.to_ascii_uppercase()
            } else {
                c
            })
        }
        _ => None,
    }
}

impl Vim {
    pub(in crate::shell) fn bind(&mut self, editor: gpui::EntityId) {
        if self.editor != Some(editor) {
            self.editor = Some(editor);
            self.normal();
        }
    }

    fn normal(&mut self) {
        self.mode = Mode::Normal;
        self.count = 0;
        self.operator = None;
    }

    pub(in crate::shell) fn label(&self) -> String {
        match &self.mode {
            Mode::Normal => {
                let mut label = String::from("NORMAL");
                if self.count > 0 || self.operator.is_some() {
                    label.push(' ');
                }
                if self.count > 0 {
                    label.push_str(&self.count.to_string());
                }
                if let Some(operator) = self.operator {
                    label.push(operator);
                }
                label
            }
            Mode::Insert => "INSERT".into(),
            Mode::Visual { lines: true, .. } => "VISUAL LINE".into(),
            Mode::Visual { .. } => "VISUAL".into(),
            Mode::Command(cmd) => format!(":{cmd}"),
        }
    }

    fn apply(
        &mut self,
        op: char,
        mut range: Range<usize>,
        lines: bool,
        editor: &mut EditorState,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        let text = editor.text();
        let mut value = text.slice(range.clone()).to_string();
        if lines {
            if !value.ends_with('\n') {
                value.push('\n');
                if op == 'd' && range.start > 0 {
                    range.start -= 1;
                }
            } else if op == 'c' {
                range.end -= 1;
            }
        }
        if !value.is_empty() {
            self.register = Some((value, lines));
        }
        self.normal();
        if op != 'y' && !range.is_empty() {
            editor.set_selected_range(range.clone(), cx);
            editor.replace("", window, cx);
        }
        let mut target = range.start;
        if op == 'c' {
            self.mode = Mode::Insert;
        } else {
            target = normal_cursor(editor.text(), target);
        }
        editor.set_selected_range(target..target, cx);
    }

    fn edit(
        &mut self,
        key: char,
        editor: &mut EditorState,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        let text = editor.text();
        let mut at = normal_cursor(text, editor.cursor());
        let visual = if let Mode::Visual {
            anchor,
            head,
            lines,
        } = self.mode
            && anchor <= text.len()
            && head <= text.len()
            && text.is_char_boundary(anchor)
            && text.is_char_boundary(head)
            && selection(text, anchor, head, lines) == editor.selected_range()
        {
            at = head;
            Some((anchor, lines))
        } else {
            self.mode = Mode::Normal;
            None
        };
        if key.is_ascii_digit() && (key != '0' || self.count > 0) {
            self.count = (self.count * 10 + key.to_digit(10).unwrap() as usize).min(9999);
            return;
        }
        let row = text.offset_to_point(at).row;
        let end = text.line_end_offset(row);
        let op = self.operator.take();
        if op.is_none() && (key == 'g' || (matches!(key, 'y' | 'd' | 'c') && visual.is_none())) {
            self.operator = Some(key);
            return;
        }
        let count = std::mem::take(&mut self.count);
        let n = count.max(1);
        if op == Some('g') && key != 'g' {
            return;
        }
        if let Some(op @ ('d' | 'c' | 'y')) = op {
            let lines = op == key || matches!(key, 'j' | 'k' | 'G');
            let target = if op == key {
                text.line_start_offset((row + n - 1).min(text.lines_len().saturating_sub(1)))
            } else if let Some(target) = motion(text, at, key, count) {
                target
            } else {
                return;
            };
            let range = if lines || key == 'e' {
                selection(text, at, target, lines)
            } else {
                at.min(target)..at.max(target)
            };
            self.apply(op, range, lines, editor, window, cx);
            return;
        }
        if let Some(target) = motion(text, at, key, count) {
            let head = normal_cursor(text, target);
            if let Some((anchor, lines)) = visual {
                self.mode = Mode::Visual {
                    anchor,
                    head,
                    lines,
                };
                editor.set_selected_range_with_direction(
                    selection(text, anchor, head, lines),
                    head < anchor,
                    cx,
                );
            } else {
                editor.set_selected_range(head..head, cx);
            }
            return;
        }
        match key {
            'v' | 'V' => {
                let lines = key == 'V';
                if visual.is_some_and(|(_, old)| old == lines) {
                    self.normal();
                    editor.set_selected_range(at..at, cx);
                } else {
                    let anchor = visual.map_or(at, |v| v.0);
                    self.mode = Mode::Visual {
                        anchor,
                        head: at,
                        lines,
                    };
                    editor.set_selected_range(selection(text, anchor, at, lines), cx);
                }
            }
            'x' | 'd' | 'y' | 'c' if visual.is_some() => {
                self.apply(
                    if key == 'x' { 'd' } else { key },
                    editor.selected_range(),
                    visual.unwrap().1,
                    editor,
                    window,
                    cx,
                );
            }
            'x' | 'C' | 'D' => {
                let target = if key == 'x' {
                    motion(text, at, 'l', n).unwrap()
                } else {
                    end
                };
                self.apply(
                    if key == 'C' { 'c' } else { 'd' },
                    at..target,
                    false,
                    editor,
                    window,
                    cx,
                );
            }
            'i' | 'I' | 'a' | 'A' | 'o' | 'O' => {
                let start = text.line_start_offset(row);
                let pos = match key {
                    'I' => first_text(text, row),
                    'a' => next(text, at).min(end),
                    'A' | 'o' => end,
                    'O' => start,
                    _ => at,
                };
                self.mode = Mode::Insert;
                editor.set_selected_range(pos..pos, cx);
                if matches!(key, 'o' | 'O') {
                    editor.replace("\n", window, cx);
                    if key == 'O' {
                        editor.set_selected_range(pos..pos, cx);
                    }
                }
            }
            'p' | 'P' => {
                if let Some((value, lines)) = &self.register {
                    let mut value = value.clone();
                    let pos = match (key, *lines) {
                        ('P', true) => text.line_start_offset(row),
                        (_, true) if end == text.len() => {
                            value.pop();
                            value.insert(0, '\n');
                            end
                        }
                        (_, true) => next(text, end),
                        ('P', false) => at,
                        _ => next(text, at).min(end),
                    };
                    if visual.is_none() {
                        editor.set_selected_range(pos..pos, cx);
                    }
                    editor.replace(value, window, cx);
                    let pos = if *lines && visual.is_none() {
                        first_text(editor.text(), row + usize::from(key == 'p'))
                    } else {
                        previous(editor.text(), editor.cursor())
                    };
                    editor.set_selected_range(pos..pos, cx);
                    self.normal();
                }
            }
            'u' => {
                self.normal();
                window.dispatch_action(Box::new(Undo), cx);
            }
            '/' => {
                self.normal();
                window.dispatch_action(Box::new(Search), cx);
            }
            ':' => {
                self.mode = Mode::Command(String::new());
            }
            _ => {}
        }
    }
}

impl ForgeShell {
    pub(in crate::shell) fn vim_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(state) = self.workspace.current().and_then(|t| t.state.as_ref()) else {
            return false;
        };
        let vim = &mut self.ui.keyboard.vim;
        vim.bind(state.entity_id());
        if key.modifiers.control || key.modifiers.alt || key.modifiers.platform {
            if key.modifiers.control
                && !key.modifiers.alt
                && !key.modifiers.shift
                && key.key == "r"
                && matches!(vim.mode, Mode::Normal)
            {
                vim.normal();
                window.dispatch_action(Box::new(Redo), cx);
                return true;
            }
            vim.count = 0;
            vim.operator = None;
            return false;
        }
        if key.key == "escape" {
            let insert = matches!(vim.mode, Mode::Insert);
            state.update(cx, |v, cx| {
                let at = match vim.mode {
                    Mode::Visual { head, .. } => head.min(v.text().len()),
                    _ => v.cursor(),
                };
                let start = v.text().line_start_offset(v.text().offset_to_point(at).row);
                let at = if insert && at > start {
                    previous(v.text(), at)
                } else {
                    at
                };
                v.set_selected_range(at..at, cx);
            });
            vim.normal();
            // Also dismiss an active native completion popup.
            window.dispatch_action(Box::new(gpui_component::input::Escape), cx);
            return true;
        }
        if matches!(vim.mode, Mode::Insert) {
            return false;
        }
        if let Mode::Command(command) = &mut vim.mode {
            if key.key == "enter" {
                let command = std::mem::take(command);
                vim.normal();
                match command.as_str() {
                    "w" => self.save_file(None, cx),
                    "q" => self.close_tab(self.workspace.current_index()),
                    "wq" => self.save_and_close(None, cx),
                    _ => {
                        if let Ok(line) = command.parse::<u32>() {
                            self.ui.jump = Some((line.saturating_sub(1), 0));
                        }
                    }
                }
            } else if key.key == "backspace" {
                if command.pop().is_none() {
                    vim.normal();
                }
            } else if let Some(c) = symbol(key)
                && command.len() < 10
                && c.is_ascii_alphanumeric()
            {
                command.push(c);
            }
            return true;
        }
        if let Some(c) = symbol(key) {
            let command = match (vim.operator, c) {
                (Some('g'), 'd') => Some("editor.definition"),
                (Some('g'), 'r') => Some("editor.references"),
                (None, 'K') => Some("editor.hover"),
                _ => None,
            };
            if let Some(id) = command {
                vim.normal();
                self.language_command(id, window, cx);
                return true;
            }
            state.update(cx, |v, cx| vim.edit(c, v, window, cx));
            return true;
        }
        // Tab could indent a line and unnamed printable keys could insert text.
        key.key == "tab" || key.key_char.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn motions_and_visual_ranges_respect_unicode_and_empty_lines() {
        let text = Rope::from("λ漢字🦀\n\n  test_2 end");
        let end = "λ漢字🦀".len();
        assert_eq!(motion(&text, 0, 'l', 2), Some("λ漢".len()));
        assert_eq!(motion(&text, 0, '$', 0), Some(end));
        assert_eq!(motion(&text, end, 'h', 1), Some("λ漢字".len()));
        assert_eq!(motion(&text, 0, 'G', 0), Some(end + 4));
        assert_eq!(motion(&text, end, 'g', 2), Some(end + 1));
        assert_eq!(motion(&text, 0, 'j', 1), Some(end + 1));
        assert_eq!(motion(&text, end + 4, 'w', 0), Some(end + 11));
        assert_eq!(motion(&text, end + 4, 'e', 0), Some(end + 9));
        assert_eq!(motion(&text, end + 11, 'b', 0), Some(end + 4));
        assert_eq!(selection(&text, "λ漢".len(), 0, false), 0.."λ漢字".len());
        assert_eq!(selection(&text, 0, end + 1, true), 0..end + 2);
    }

    #[test]
    fn all_motions_stay_inside_every_buffer() {
        for value in ["", "\n", "abc", "  \n  ", "🦀\nΩ"] {
            let text = Rope::from(value);
            for at in (0..=value.len()).filter(|&at| value.is_char_boundary(at)) {
                for key in "hljk0^$wbeGg".chars() {
                    let target = motion(&text, at, key, 4).unwrap();
                    assert!(value.is_char_boundary(target));
                    assert!(value.is_char_boundary(normal_cursor(&text, target)));
                }
            }
        }
    }
}
