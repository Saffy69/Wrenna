use gpui::Keystroke;

/// Translate keys into the xterm sequences expected by shells and TUIs.
pub(super) fn encode(key: &Keystroke, application: bool) -> Option<Vec<u8>> {
    let m = key.modifiers;
    let k = key.key.as_str();
    if m.platform {
        return None;
    }
    // AltGr often arrives as Ctrl+Alt. When the keyboard layout produced
    // a distinct printable character, send it directly instead of encoding
    // a Meta+Control chord. Option on macOS can produce the same layout text.
    if m.alt
        && let Some(text) = key.key_char.as_deref()
        && !text.is_empty()
        && !text.chars().any(char::is_control)
        && !text.eq_ignore_ascii_case(k)
        && k != "space"
    {
        return Some(text.as_bytes().to_vec());
    }
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let navigation = match k {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    };
    if let Some(code) = navigation {
        return Some(
            if modifier != 1 {
                format!("\x1b[1;{modifier}{code}")
            } else if application || k.starts_with('f') {
                format!("\x1bO{code}")
            } else {
                format!("\x1b[{code}")
            }
            .into_bytes(),
        );
    }
    let tilde = match k {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => 0,
    };
    if tilde != 0 {
        return Some(
            if modifier == 1 {
                format!("\x1b[{tilde}~")
            } else {
                format!("\x1b[{tilde};{modifier}~")
            }
            .into_bytes(),
        );
    }
    let mut bytes = match k {
        "enter" => vec![b'\r'],
        "tab" if m.shift => b"\x1b[Z".to_vec(),
        "tab" => vec![b'\t'],
        "backspace" if m.control => vec![8],
        "backspace" => vec![127],
        "escape" => vec![27],
        "space" if m.control => vec![0],
        "space" => vec![b' '],
        _ if m.control && k.len() == 1 => {
            let byte = k.as_bytes()[0].to_ascii_uppercase();
            if !(b'@'..=b'_').contains(&byte) {
                return None;
            }
            vec![byte & 31]
        }
        _ if !m.control => {
            if let Some(text) = &key.key_char {
                text.as_bytes().to_vec()
            } else if k.chars().count() == 1 {
                if m.shift {
                    k.to_uppercase().into_bytes()
                } else {
                    k.as_bytes().to_vec()
                }
            } else {
                return None;
            }
        }
        _ => return None,
    };
    if m.alt {
        bytes.insert(0, 27);
    }
    Some(bytes)
}

pub(super) fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    // Strip control characters including ESC so pasted text cannot close a
    // bracketed paste prematurely. The shell decides how to handle newlines.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let filtered: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n'))
        .collect();
    if bracketed {
        format!("\x1b[200~{filtered}\x1b[201~").into_bytes()
    } else {
        filtered.replace('\n', "\r").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn international_layout_characters_survive_altgr_and_option() {
        for (chord, character) in [("ctrl-alt-q", "@"), ("alt-s", "ß"), ("ctrl-alt-e", "€")] {
            let mut key = Keystroke::parse(chord).unwrap();
            key.key_char = Some(character.into());
            assert_eq!(encode(&key, false).unwrap(), character.as_bytes());
        }
        let mut meta = Keystroke::parse("alt-b").unwrap();
        meta.key_char = Some("b".into());
        assert_eq!(encode(&meta, false).unwrap(), b"\x1bb");
    }
    #[test]
    fn shell_controls_and_history_survive_editor_keymaps() {
        for (k, expected) in [
            ("ctrl-c", "\x03"),
            ("ctrl-d", "\x04"),
            ("ctrl-z", "\x1a"),
            ("up", "\x1b[A"),
            ("ctrl-left", "\x1b[1;5D"),
            ("shift-tab", "\x1b[Z"),
            ("enter", "\r"),
        ] {
            assert_eq!(
                encode(&Keystroke::parse(k).unwrap(), false).unwrap(),
                expected.as_bytes()
            );
        }
        assert_eq!(
            encode(&Keystroke::parse("up").unwrap(), true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            paste("a\r\nb\x1b[201~", true),
            b"\x1b[200~a\nb[201~\x1b[201~"
        );
    }
}
