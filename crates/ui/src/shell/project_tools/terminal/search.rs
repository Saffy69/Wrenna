//! Find individual occurrences in the VT grid. Positions are measured from
//! the live bottom, so revealing a hit only changes the scrollback offset.
use super::Pos;
use std::collections::VecDeque;

pub(super) const LIMIT: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Hit {
    start: Pos,
    end: Pos,
}

impl Hit {
    pub(super) fn reveal(self, screen: &mut vt100::Screen) -> (Pos, Pos) {
        let (rows, cols) = screen.size();
        let span = self.start.0 - self.end.0 + 1;
        let padding = rows.saturating_sub(span) / 2;
        let offset = (self.start.0 + 1).saturating_sub(rows - padding);
        screen.set_scrollback(offset.into());
        let top = screen.scrollback() as u16 + rows - 1;
        let start = (top - self.start.0, self.start.1);
        let end = if top - self.end.0 < rows {
            (top - self.end.0, self.end.1)
        } else {
            (rows - 1, cols)
        };
        (start, end)
    }
}

/// Keep a map from lowercase UTF-8 bytes back to terminal cells. One glyph
/// can occupy two columns and a cell can contain several combining marks.
/// Only the tail of a soft-wrapped row needs to survive across rows.
#[derive(Default)]
struct Line {
    text: String,
    cells: Vec<(u16, u16, u16)>,
}

impl Line {
    fn append(&mut self, screen: &vt100::Screen, row: u16, distance: u16) {
        let mut visible = self.text.len();
        for col in 0..screen.size().1 {
            let Some(cell) = screen.cell(row, col) else {
                break;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            if cell.has_contents() {
                self.text
                    .extend(cell.contents().chars().flat_map(char::to_lowercase));
                visible = self.text.len();
            } else {
                self.text.push(' ');
            }
            self.cells.resize(
                self.text.len(),
                (distance, col, col + 1 + u16::from(cell.is_wide())),
            );
        }
        self.text.truncate(visible);
        self.cells.truncate(visible);
    }

    fn collect(&mut self, needle: &str, wrapped: bool, hits: &mut VecDeque<Hit>) {
        let mut consumed = 0;
        for (i, _) in self.text.match_indices(needle) {
            consumed = i + needle.len();
            let (first, left, _) = self.cells[i];
            let (last, _, right) = self.cells[consumed - 1];
            hits.push_front(Hit {
                start: (first, left),
                end: (last, right),
            });
            hits.truncate(LIMIT + 1);
        }
        if wrapped {
            let keep_from = self
                .text
                .len()
                .saturating_sub(needle.len() - 1)
                .max(consumed);
            let keep_from = self.text.ceil_char_boundary(keep_from);
            self.text.drain(..keep_from);
            self.cells.drain(..keep_from);
        } else {
            self.text.clear();
            self.cells.clear();
        }
    }
}

pub(super) fn find(screen: &mut vt100::Screen, query: &str) -> Vec<Hit> {
    if query.is_empty() {
        return vec![];
    }
    let needle: String = query.chars().flat_map(char::to_lowercase).collect();
    let saved = screen.scrollback();
    let (rows, cols) = screen.size();
    let mut skip = 0;
    let mut hits = VecDeque::new();
    let mut line = Line::default();
    screen.set_scrollback(usize::MAX);
    loop {
        let offset = screen.scrollback() as u16;
        for (row, mut text) in (0..rows).zip(screen.rows(0, cols)).skip(skip.into()) {
            let distance = offset + rows - 1 - row;
            let wrapped = screen.row_wrapped(row);
            // The common case needs no byte-to-cell map. This also avoids
            // revisiting all the blank padding in short command output.
            if line.text.is_empty() && !wrapped && text.is_ascii() {
                text.make_ascii_lowercase();
                for (i, _) in text.match_indices(&needle) {
                    hits.push_front(Hit {
                        start: (distance, i as u16),
                        end: (distance, (i + needle.len()) as u16),
                    });
                    hits.truncate(LIMIT + 1);
                }
                continue;
            }
            line.append(screen, row, distance);
            line.collect(&needle, wrapped, &mut hits);
        }
        if offset == 0 {
            break;
        }
        skip = rows.saturating_sub(offset);
        screen.set_scrollback(offset.saturating_sub(rows).into());
    }
    screen.set_scrollback(saved);
    hits.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(screen: &mut vt100::Screen, hit: Hit) -> String {
        let ((r, c), (end_row, end_col)) = hit.reveal(screen);
        screen.contents_between(r, c, end_row, end_col)
    }

    #[test]
    fn visits_repeated_occurrences_without_losing_wide_or_combining_cells() {
        let mut p = vt100::Parser::new(3, 35, 12);
        p.process("界 e\u{301} Écho … ÉCHO\r\nx\r\ny\r\nz".as_bytes());
        p.screen_mut().set_scrollback(1);
        let hits = find(p.screen_mut(), "écho");
        assert_eq!(p.screen().scrollback(), 1);
        assert_eq!(hits.len(), 2);
        assert_eq!(selected(p.screen_mut(), hits[0]), "ÉCHO");
        assert_eq!(selected(p.screen_mut(), hits[1]), "Écho");
        let hit = find(p.screen_mut(), "界 e\u{301}")[0];
        assert_eq!(selected(p.screen_mut(), hit), "界 e\u{301}");
    }

    #[test]
    fn crosses_soft_wraps_and_scrollback_pages_but_never_hard_breaks() {
        let mut p = vt100::Parser::new(3, 8, 12);
        p.process(b"one\r\ntwo\r\n123456needle\r\nnext\r\nnee\r\ndle\r\nlast");
        let hits = find(p.screen_mut(), "NEEDLE");
        assert_eq!(hits.len(), 1);
        assert_eq!(selected(p.screen_mut(), hits[0]), "needle");
        assert!(find(p.screen_mut(), "needlenext").is_empty());
        assert!(find(p.screen_mut(), "").is_empty());
    }
}
