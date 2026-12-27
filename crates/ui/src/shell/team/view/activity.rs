//! Local, per-connection activity. One marker per conversation, with a
//! direct route to the latest arrival even if its root is on an older page.
use super::*;

impl Team {
    pub(in crate::shell::team) fn mark_viewed(&mut self, width: f32) {
        if !self.has_activity() {
            return;
        }
        if (self.thread.is_none() || split(width).is_some())
            && !self.searching
            && self.filter == Filter::All
            && self.person.is_none()
            && self.timeline_end.is_none()
            && self.timeline_highlight.is_none()
            && Self::near_bottom(&self.scroll)
        {
            self.session.activity.remove(&self.target(None));
        }
        if self.thread.is_some()
            && self.thread_end.is_none()
            && self.highlighted.is_none()
            && Self::near_bottom(&self.replies)
        {
            self.session.activity.remove(&self.target(self.thread));
        }
    }

    fn open_activity(&mut self, target: Target, id: Uuid) {
        if self.room != target.room {
            self.switch(target.room);
        }
        self.session.activity.remove(&target);
        if let Some(root) = target.parent {
            self.reveal((root, id));
        } else {
            self.show_thread(None);
            self.reveal_original(id);
        }
    }

    pub(super) fn activity_link(
        &self,
        u: &Ui,
        sidebar: bool,
        cx: &mut Context<ForgeShell>,
    ) -> Option<gpui::Stateful<Div>> {
        if self.meeting.is_some() {
            return None;
        }
        let (&target, &id) = self
            .session
            .activity
            .iter()
            .filter(|(target, _)| !sidebar || target.room == self.room)
            .min_by_key(|(target, _)| (target.room != self.room, target.room, target.parent))?;
        let room = ROOMS[target.room];
        let title = if target.parent.is_some() {
            "New thread reply"
        } else {
            "New messages"
        };
        let label = if target.room == self.room {
            title.to_string()
        } else {
            format!("{title} in {room}")
        };
        let snippet = self
            .posts
            .iter()
            .find(|p| p.id == target.parent.unwrap_or(id))
            .map(|p| {
                if let Some(file) = self
                    .session
                    .files
                    .get(&p.id)
                    .and_then(|files| files.first())
                    && p.text.is_empty()
                {
                    file.name.clone()
                } else {
                    p.excerpt()
                }
            })
            .unwrap_or_default();
        Some(
            u.hit("open-new-message", cx, move |s, _| {
                s.team.open_activity(target, id)
            })
            .flex_none()
            .mx(u.p(12.))
            .mb(u.p(6.))
            .h(u.p(32.))
            .px(u.p(10.))
            .gap(u.p(8.))
            .bg(u.select())
            .aria_label(format!("Open {label} · {snippet}"))
            .child(u.dot(7., u.active()))
            .child(
                u.label(label, 13., u.active())
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(u.sub(snippet).flex_1())
            .child(u.icon("right", 13.)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_links_reach_old_roots_and_do_not_clear_another_room() {
        let mut t = Team::default();
        let root = Uuid::new_v4();
        let id = Uuid::new_v4();
        t.posts.push(Post {
            id: root,
            ..Post::default()
        });
        t.posts.extend((0..PAGE).map(|_| Post {
            id: Uuid::new_v4(),
            ..Post::default()
        }));
        t.posts.push(Post {
            id,
            parent: Some(root),
            ..Post::default()
        });
        let thread = t.target(Some(root));
        let other = Target {
            room: 1,
            parent: None,
        };
        t.session.activity.insert(thread, id);
        t.session.activity.insert(other, Uuid::new_v4());
        t.mark_viewed(900.);
        assert_eq!(t.session.activity.len(), 2);
        t.open_activity(thread, id);
        assert_eq!(t.thread, Some(root));
        assert_eq!(t.highlighted, Some(id));
        assert!(!t.session.activity.contains_key(&thread));
        assert!(t.session.activity.contains_key(&other));
    }

    #[test]
    fn reading_older_posts_search_and_narrow_threads_keep_channel_activity() {
        let mut t = Team::default();
        let main = t.target(None);
        let root = Uuid::new_v4();
        t.session.activity.insert(main, root);
        t.timeline_end = Some(root);
        t.mark_viewed(900.);
        assert!(t.has_activity());
        t.open_search();
        t.mark_viewed(900.);
        assert!(t.has_activity());
        t.close_search();
        t.show_thread(Some(root));
        t.session
            .activity
            .insert(t.target(Some(root)), Uuid::new_v4());
        t.mark_viewed(550.);
        assert_eq!(t.session.activity.len(), 1);
        assert!(t.session.activity.contains_key(&main));
        t.mark_viewed(900.);
        assert!(!t.has_activity());
    }
}
