//! The scroll view lays out every child. Build just one page of variable-height
//! messages, anchoring older pages by ID so later arrivals don't shift them.
use super::*;
use std::ops::Range;

pub(super) const PAGE: usize = 50;

pub(super) fn page(posts: &[&Post], last: Option<Uuid>, highlighted: Option<Uuid>) -> Range<usize> {
    if posts.len() <= PAGE {
        return 0..posts.len();
    }
    // Incoming history can include earlier timestamps. Keep a selected pin or
    // search hit in the page even if replies are inserted around it.
    let end = highlighted
        .and_then(|id| posts.iter().position(|p| p.id == id))
        .map(|i| (i + PAGE).min(posts.len()))
        .or_else(|| {
            last.and_then(|id| posts.iter().position(|p| p.id == id))
                .map(|i| i + 1)
        })
        .unwrap_or(posts.len());
    end.saturating_sub(PAGE)..end
}

impl Team {
    pub(in crate::shell::team) fn latest(&mut self, thread: bool) {
        if thread {
            self.thread_end = None;
            self.highlighted = None;
            self.replies = ScrollHandle::new();
            self.replies.scroll_to_bottom();
        } else {
            self.timeline_end = None;
            self.timeline_highlight = None;
            self.scroll = ScrollHandle::new();
            self.scroll.scroll_to_bottom();
        }
    }

    pub(in crate::shell::team) fn keep_reading_position(&mut self) {
        let timeline = self.timeline_end.is_none()
            && !self.searching
            && self.person.is_none()
            && self.filter != Filter::Pinned
            && !Self::near_bottom(&self.scroll);
        let thread = self
            .thread
            .filter(|_| self.thread_end.is_none() && !Self::near_bottom(&self.replies));
        if !timeline && thread.is_none() {
            return;
        }
        let c = Conversation::new(&self.posts, self.room);
        if timeline {
            self.timeline_end = c
                .messages
                .iter()
                .rev()
                .find(|p| c.matches(p, self))
                .map(|p| p.id);
        }
        if let Some(root) = thread {
            self.thread_end = c.replies(root).last().map(|p| p.id);
        }
    }

    fn turn_page(&mut self, thread: bool, last: Option<Uuid>, top: Option<usize>) {
        self.reacting = None;
        let handle = ScrollHandle::new();
        if let Some(index) = top {
            // The original and number of replies precede the thread page.
            handle.scroll_to_top_of_item(index + if thread { 2 } else { 0 });
        } else {
            handle.scroll_to_bottom();
        }
        if thread {
            self.thread_end = last;
            self.highlighted = None;
            self.replies = handle;
        } else {
            self.timeline_end = last;
            self.timeline_highlight = None;
            self.scroll = handle;
        }
    }
}

pub(super) fn controls(
    u: &Ui,
    thread: bool,
    posts: &[&Post],
    range: Range<usize>,
    cx: &mut Context<ForgeShell>,
) -> Div {
    let name = if thread { "thread" } else { "timeline" };
    let total = posts.len();
    let mut bar = row().flex_none().px(u.p(12.)).gap(u.p(6.)).h(u.p(34.));
    if range.start > 0 {
        let older = posts[range.start - 1].id;
        bar = bar.child(
            u.hit(format!("{name}-older"), cx, move |s, _| {
                s.team.turn_page(thread, Some(older), None)
            })
            .p(u.p(5.))
            .child(u.label("Older", 13., u.active())),
        );
    }
    bar = bar
        .child(space())
        .child(u.sub(format!("{}–{} of {total}", range.start + 1, range.end)))
        .child(space());
    if range.end < total {
        let end = (range.end + PAGE).min(total);
        let last = (end < total).then(|| posts[end - 1].id);
        let top = range.end - end.saturating_sub(PAGE);
        bar = bar.child(
            u.hit(format!("{name}-newer"), cx, move |s, _| {
                s.team.turn_page(thread, last, Some(top))
            })
            .p(u.p(5.))
            .child(u.label("Newer", 13., u.active())),
        );
    }
    bar.child(action(
        u,
        format!("{name}-latest"),
        "down",
        "Jump to latest",
        cx,
        move |s, _| s.team.latest(thread),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(i: usize, parent: Option<Uuid>) -> Post {
        Post {
            id: Uuid::from_u128(i as u128 + 1),
            at: i as i64,
            text: format!("item {i}"),
            parent,
            ..Default::default()
        }
    }

    #[test]
    fn pinned_and_searched_replies_stay_in_view_across_history_updates() {
        let root = post(0, None).id;
        let mut t = Team::default();
        t.posts.push(post(0, None));
        let limit = forge_sessions::MAX_POSTS;
        t.posts.extend((1..limit - 1).map(|i| post(i, Some(root))));
        let draft = t.target(Some(root));
        t.insert(draft, "Final".into());
        let id = t.posts[51].id;
        t.toggle_pin(id);
        t.filter = Filter::Pinned;
        let c = Conversation::new(&t.posts, 0);
        let hits = c.results(&t, "item 51");
        assert_eq!(hits.len(), 1);
        t.reveal((hits[0].0.id, hits[0].1.id));
        t.merge(vec![post(limit - 1, Some(root))]);
        let posts = t.posts.clone();
        let c = Conversation::new(&posts, 0);
        let replies = c.replies(root);
        let range = page(replies, t.thread_end, t.highlighted);
        assert_eq!(range, 50..100);
        assert_eq!(replies[range.start].id, id);
        t.turn_page(true, Some(replies[49].id), None);
        assert_eq!(page(replies, t.thread_end, t.highlighted), 0..50);
        t.latest(true);
        assert_eq!(
            page(replies, t.thread_end, t.highlighted),
            limit - 1 - PAGE..limit - 1
        );
        assert_eq!(t.drafts[&draft].insert.as_deref(), Some("Final"));
    }

    #[test]
    fn jumping_to_a_distant_original_never_builds_the_intervening_pages() {
        let mut t = Team {
            posts: (0..forge_sessions::MAX_POSTS)
                .map(|i| post(i, None))
                .collect(),
            ..Default::default()
        };
        for i in [0, 1, PAGE - 1, PAGE, t.posts.len() - 1] {
            t.reveal_original(t.posts[i].id);
            let c = Conversation::new(&t.posts, 0);
            let range = page(&c.messages, t.timeline_end, t.timeline_highlight);
            assert!(range.contains(&i));
            assert_eq!(range.len(), PAGE);
        }
    }
}
