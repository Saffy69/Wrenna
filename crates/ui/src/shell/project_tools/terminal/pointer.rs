//! Pointer coordinates use terminal cells, not UTF-8 offsets. Holding Shift
//! keeps selection local even when a full-screen program requested mouse input.
use super::Pos;
use vt100::{MouseProtocolEncoding, MouseProtocolMode, Screen};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Press,
    Release,
    Drag,
    Motion,
    WheelUp,
    WheelDown,
}

pub(super) fn report(screen: &Screen, action: Action, (row, col): Pos) -> Option<Vec<u8>> {
    use MouseProtocolMode as Mode;
    let mode = screen.mouse_protocol_mode();
    if screen.scrollback() != 0 || mode == Mode::None {
        return None;
    }
    let encoding = screen.mouse_protocol_encoding();
    let button = match action {
        Action::Press => 0,
        Action::Release if mode != Mode::Press => {
            if encoding == MouseProtocolEncoding::Sgr {
                0
            } else {
                3
            }
        }
        Action::Drag if matches!(mode, Mode::ButtonMotion | Mode::AnyMotion) => 32,
        Action::Motion if mode == Mode::AnyMotion => 35,
        Action::WheelUp if mode != Mode::Press => 64,
        Action::WheelDown if mode != Mode::Press => 65,
        _ => return None,
    };
    let (rows, cols) = screen.size();
    let x = col.min(cols - 1) + 1;
    let y = row.min(rows - 1) + 1;
    match encoding {
        MouseProtocolEncoding::Sgr => {
            let suffix = if action == Action::Release { 'm' } else { 'M' };
            Some(format!("\x1b[<{button};{x};{y}{suffix}").into_bytes())
        }
        MouseProtocolEncoding::Default | MouseProtocolEncoding::Utf8 => {
            let mut bytes = b"\x1b[M".to_vec();
            bytes.push(button + 32);
            for n in [x, y] {
                if encoding == MouseProtocolEncoding::Default {
                    bytes.push(u8::try_from(n + 32).ok()?);
                } else {
                    let c = char::from_u32(u32::from(n) + 32)?;
                    bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
            }
            Some(bytes)
        }
    }
}

/// Double click selects one shell token, including file paths. Triple click
/// selects a logical line across soft wraps within the current viewport.
pub(super) fn select(screen: &Screen, pos: Pos, clicks: usize) -> (Pos, Pos) {
    let (row, col) = pos;
    let (rows, cols) = screen.size();
    if clicks >= 3 {
        let (mut first, mut last) = (row, row);
        while first > 0 && screen.row_wrapped(first - 1) {
            first -= 1;
        }
        while last + 1 < rows && screen.row_wrapped(last) {
            last += 1;
        }
        return ((first, 0), (last, cols));
    }
    if clicks != 2 {
        return (pos, pos);
    }
    let token = |col| {
        screen.cell(row, col).is_some_and(|cell| {
            cell.is_wide_continuation()
                || cell
                    .contents()
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || "_-./:@+~%\\".contains(c))
        })
    };
    let mut left = col.min(cols - 1);
    let mut right = left + 1;
    if token(left) {
        while left > 0 && token(left - 1) {
            left -= 1;
        }
        while right < cols && token(right) {
            right += 1;
        }
    }
    ((row, left), (row, right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_mouse_modes_emit_one_based_coordinates() {
        let mut parser = vt100::Parser::new(4, 300, 2);
        let pos = (2, 255);
        assert!(report(parser.screen(), Action::Press, pos).is_none());
        parser.process(b"\x1b[?1000h");
        assert_eq!(
            report(parser.screen(), Action::Press, (0, 0)).unwrap(),
            b"\x1b[M !!"
        );
        assert!(report(parser.screen(), Action::Press, pos).is_none());
        assert!(report(parser.screen(), Action::Drag, (1, 3)).is_none());
        parser.process(b"\x1b[?1002h\x1b[?1006h");
        for (event, expected) in [
            (Action::Press, "\x1b[<0;256;3M"),
            (Action::Drag, "\x1b[<32;256;3M"),
            (Action::Release, "\x1b[<0;256;3m"),
            (Action::WheelUp, "\x1b[<64;256;3M"),
            (Action::WheelDown, "\x1b[<65;256;3M"),
        ] {
            assert_eq!(
                report(parser.screen(), event, pos).unwrap(),
                expected.as_bytes()
            );
        }
        assert!(report(parser.screen(), Action::Motion, pos).is_none());
        parser.process(b"\x1b[?1003h");
        assert_eq!(
            report(parser.screen(), Action::Motion, pos).unwrap(),
            b"\x1b[<35;256;3M"
        );
    }

    #[test]
    fn selects_paths_and_logical_lines() {
        let mut parser = vt100::Parser::new(4, 18, 2);
        parser.process("ok src/界.rs!\r\na wrapped line with details\r\nend".as_bytes());
        let screen = parser.screen();
        for (pos, clicks, expected) in [
            ((0, 8), 2, "src/界.rs"),
            ((2, 3), 3, "a wrapped line with details"),
        ] {
            let ((r, c), (end_r, end_c)) = select(screen, pos, clicks);
            assert_eq!(screen.contents_between(r, c, end_r, end_c), expected);
        }
    }
}
