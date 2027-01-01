//! LSP columns count bytes, UTF-16 units or characters depending on what the
//! server picked. The editor always counts characters.
use lsp_types::{Position, PositionEncodingKind, Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Encoding {
    Utf8,
    Utf16,
    Characters,
}

impl Encoding {
    /// In order of preference. Characters need no conversion, and every
    /// server has to support UTF-16.
    pub fn offered() -> Vec<PositionEncodingKind> {
        vec![PositionEncodingKind::UTF32, PositionEncodingKind::UTF16]
    }

    pub fn chosen(kind: Option<&PositionEncodingKind>) -> Self {
        match kind.map(PositionEncodingKind::as_str) {
            Some("utf-8") => Self::Utf8,
            Some("utf-32") => Self::Characters,
            _ => Self::Utf16,
        }
    }

    fn column(self, line: &str, units: u32) -> u32 {
        let mut seen = 0;
        let mut column = 0;
        for c in line.chars() {
            if seen >= units {
                break;
            }
            seen += match self {
                Self::Utf8 => c.len_utf8() as u32,
                Self::Utf16 => c.len_utf16() as u32,
                Self::Characters => 1,
            };
            column += 1;
        }
        column
    }

    fn units(self, line: &str, column: u32) -> u32 {
        let chars = line.chars().take(column as usize);
        chars
            .map(|c| match self {
                Self::Utf8 => c.len_utf8() as u32,
                Self::Utf16 => c.len_utf16() as u32,
                Self::Characters => 1,
            })
            .sum()
    }
}

/// Splits a document once so a file with many diagnostics stays linear.
pub(crate) struct Columns<'a> {
    encoding: Encoding,
    lines: Vec<&'a str>,
}

impl<'a> Columns<'a> {
    pub fn new(encoding: Encoding, text: &'a str) -> Self {
        // An empty text still has a first line, which would move every
        // position there to its start when the text isn't needed or known.
        let lines = if encoding == Encoding::Characters || text.is_empty() {
            vec![]
        } else {
            text.split('\n').collect()
        };
        Self { encoding, lines }
    }

    pub fn range(&self, range: Range) -> Range {
        Range::new(self.decode(range.start), self.decode(range.end))
    }

    /// From the editor to the server.
    pub fn encode(&self, position: Position) -> Position {
        let Some(line) = self.lines.get(position.line as usize) else {
            return position;
        };
        Position::new(position.line, self.encoding.units(line, position.character))
    }

    /// From the server to the editor.
    pub fn decode(&self, position: Position) -> Position {
        // Without the text a raw column is the closest available answer.
        let Some(line) = self.lines.get(position.line as usize) else {
            return position;
        };
        Position::new(
            position.line,
            self.encoding.column(line, position.character),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_count_characters_for_every_encoding() {
        // é is 2 bytes and 1 unit. The crab is 4 bytes and 2 units.
        let line = "é🦀x = 1;";
        for (encoding, x) in [
            (Encoding::Utf8, 6),
            (Encoding::Utf16, 3),
            (Encoding::Characters, 2),
        ] {
            assert_eq!(encoding.column(line, x), 2, "{encoding:?}");
            assert_eq!(encoding.column(line, 0), 0);
            assert_eq!(encoding.units(line, 2), x, "{encoding:?}");
            // Past the end stays on this line.
            assert_eq!(encoding.column(line, 900), 8);
            assert_eq!(encoding.column(line, encoding.units(line, 900)), 8);
        }
        // The middle of a surrogate pair can't be a cursor position.
        assert_eq!(Encoding::Utf16.column(line, 2), 2);
    }

    #[test]
    fn utf16_is_the_default_and_missing_lines_are_kept() {
        assert_eq!(Encoding::chosen(None), Encoding::Utf16);
        let kind = PositionEncodingKind::UTF32;
        assert_eq!(Encoding::chosen(Some(&kind)), Encoding::Characters);
        let columns = Columns::new(Encoding::Utf16, "a\n🦀b");
        let range = Range::new(Position::new(1, 2), Position::new(7, 4));
        let expected = Range::new(Position::new(1, 1), Position::new(7, 4));
        assert_eq!(columns.range(range), expected);
    }

    #[test]
    fn the_first_line_keeps_its_columns_without_the_text() {
        let range = Range::new(Position::new(0, 25), Position::new(0, 29));
        for encoding in [Encoding::Utf8, Encoding::Utf16, Encoding::Characters] {
            assert_eq!(Columns::new(encoding, "").range(range), range);
        }
    }
}
