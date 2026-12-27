//! Keep the visible part of long responses bounded. The clipboard and
//! transcript always retain the complete, unmodified provider text.
use super::*;
use std::ops::Range;

pub(super) fn pages(text: &str) -> Vec<Range<usize>> {
    const LEN: usize = 4096;
    const LINES: usize = 64;
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let limit = text.floor_char_boundary((start + LEN).min(text.len()));
        let part = &text[start..limit];
        let n = part
            .match_indices('\n')
            .nth(LINES - 1)
            .or_else(|| {
                (limit < text.len())
                    .then(|| part.rmatch_indices('\n').next())
                    .flatten()
            })
            .map_or(part.len(), |(index, _)| index + 1);
        ranges.push(start..start + n);
        start += n;
    }
    if ranges.is_empty() {
        ranges.push(0..0);
    }
    ranges
}

pub(super) fn pager(
    u: &Ui,
    id: &str,
    page: usize,
    count: usize,
    cx: &mut Context<ForgeShell>,
    select: impl Fn(&mut ForgeShell, usize) + Copy + 'static,
) -> Div {
    row()
        .flex_none()
        .gap(u.p(8.))
        .justify_center()
        .child(
            u.button(format!("previous-{id}"), "left", cx, move |s, _| {
                select(s, page.saturating_sub(1))
            })
            .aria_label("Previous page")
            .when(page == 0, |d| d.cursor_default().opacity(0.4)),
        )
        .child(u.sub(format!("{} / {count}", page + 1)))
        .child(
            u.button(format!("next-{id}"), "right", cx, move |s, _| {
                select(s, (page + 1).min(count - 1))
            })
            .aria_label("Next page")
            .when(page + 1 == count, |d| d.cursor_default().opacity(0.4)),
        )
}

impl Answer {
    pub(super) fn follow_response(&mut self) {
        let next = pages(&self.text).len() - 1;
        if next != self.page || self.scroll.max_offset().y + self.scroll.offset().y < px(24.) {
            self.scroll.scroll_to_bottom();
        }
        self.page = next;
    }

    pub(super) fn response(
        &self,
        u: &Ui,
        i: usize,
        full: bool,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        let ranges = pages(&self.text);
        let page = self.page.min(ranges.len() - 1);
        let range = ranges[page].clone();
        let max_h = (u.height * 0.42).clamp(170., 530.);
        let mut text = col()
            .id(format!("response-{i}"))
            .gap(u.p(9.))
            .track_scroll(&self.scroll)
            .flex_none()
            .max_h(u.p(max_h))
            .overflow_y_scroll()
            .pr(u.p(8.));
        let mut code = self.text[..range.start]
            .lines()
            .filter(|s| s.trim_start().starts_with("```"))
            .count()
            % 2
            == 1;
        let mut part = String::new();
        let block = |value: String, monospace| {
            if monospace {
                div()
                    .flex_none()
                    .min_w_0()
                    .p(u.p(10.))
                    .rounded(u.p(9.))
                    .font_family("JetBrains Mono")
                    .text_size(u.p(12.5 * u.type_scale))
                    .line_height(u.p(19. * u.type_scale))
                    .bg(u.bg_surface)
                    .border_1()
                    .border_color(u.hairline())
                    .child(value)
            } else {
                stream::paragraph(u, value, full)
            }
        };
        for line in self.text[range].split_inclusive('\n') {
            if line.trim_start().starts_with("```") {
                if !part.is_empty() {
                    text = text.child(block(std::mem::take(&mut part), code));
                }
                code = !code;
                if code
                    && let Some(language) = line.trim().strip_prefix("```")
                    && !language.is_empty()
                {
                    text = text.child(u.sub(language.to_owned()).flex_none());
                }
            } else {
                part.push_str(line);
            }
        }
        if !part.is_empty() {
            text = text.child(block(part, code));
        }
        let mut body = col().flex_none().gap(u.p(5.)).child(
            div()
                .relative()
                .child(text)
                .child(gpui_component::scroll::Scrollbar::vertical(&self.scroll)),
        );
        if ranges.len() > 1 {
            body = body.child(pager(
                u,
                &format!("answer-{i}"),
                page,
                ranges.len(),
                cx,
                move |s, p| {
                    let entry = &mut s.ui.chats.active_mut().turns[i].1;
                    entry.page = p;
                    entry.scroll.scroll_to_item(0);
                },
            ));
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_boundaries_are_lossless_for_long_lines_and_unicode() {
        for text in [
            "🔨".repeat(24576),
            "\n".repeat(98304),
            "a𐌰b\n".repeat(15000),
            String::new(),
        ] {
            let ranges = pages(&text);
            assert!(
                ranges
                    .iter()
                    .all(|r| r.len() <= 4096 && text[r.clone()].lines().count() <= 64)
            );
            assert_eq!(
                ranges.into_iter().map(|r| &text[r]).collect::<String>(),
                text
            );
        }
    }
}
