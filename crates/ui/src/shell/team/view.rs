use super::*;
mod activity;
mod calls;
mod composer;
mod history;
use history::PAGE;
mod sessions;
use crate::shell::chrome::drag_region;
use gpui::{Keystroke, ObjectFit, StyledImage};
use gpui_component::input::{Escape, MoveDown, MoveUp, Search};

fn face(name: &str) -> Option<usize> {
    const FACES: [&str; 5] = ["Aarushi", "Priya", "Maya", "Olivia", "Sahil"];
    FACES.iter().position(|p| *p == name)
}
fn avatar(u: &Ui, name: &str, size: f32, sample: bool) -> Div {
    let base = row()
        .size(u.p(size))
        .flex_none()
        .rounded_full()
        .justify_center();
    if sample && let Some(i) = face(name) {
        return base.child(u.avatar(i, size));
    }
    let initial = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    let hues = [0x507cae, 0x946586, 0x34786e, 0x695da0];
    let hue = if sample && name == "You" {
        0
    } else {
        name.bytes().map(usize::from).sum::<usize>() % hues.len()
    };
    base.bg(rgb(hues[hue])).child(
        u.label(initial, size * 0.47, gpui::white())
            .font_weight(FontWeight::SEMIBOLD),
    )
}
fn cluster<'a>(
    u: &Ui,
    names: impl Iterator<Item = &'a str>,
    size: f32,
    sample: bool,
    bg: Hsla,
) -> Div {
    let mut group = row().flex_none().pl(u.p(6.));
    for name in names.take(3) {
        group = group.child(
            row()
                .flex_none()
                .p(u.p(1.5))
                .bg(bg)
                .rounded_full()
                .ml(u.p(-6.))
                .child(avatar(u, name, size, sample)),
        )
    }
    group
}
fn section(u: &Ui, label: &'static str) -> Div {
    u.label(label, 12., u.text_muted)
        .font_weight(FontWeight::SEMIBOLD)
        .flex_none()
        .ml(u.p(10.))
        .mt(u.p(if u.height < 825. { 11. } else { 19. }))
        .mb(u.p(4.))
}
fn action(
    u: &Ui,
    id: impl Into<SharedString>,
    icon: &str,
    tip: &'static str,
    cx: &mut Context<ForgeShell>,
    cb: impl Fn(&mut ForgeShell, &mut Context<ForgeShell>) + 'static,
) -> gpui::Stateful<Div> {
    u.button(id, icon, cx, cb)
        .size(u.p(30.))
        .aria_label(tip)
        .tooltip(u.hint(tip))
}
fn scroll(u: &Ui, name: &'static str, handle: &ScrollHandle, body: Div) -> Div {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(
            body.id(name)
                .absolute()
                .inset_0()
                .track_scroll(handle)
                .overflow_y_scroll()
                .size_full()
                .pb(u.p(12.)),
        )
        .child(gpui_component::scroll::Scrollbar::vertical(handle))
}
fn split(width: f32) -> Option<f32> {
    (width >= 796.).then(|| (width * 0.308).clamp(302., 372.))
}
fn message_body(u: &Ui, text: &str) -> Div {
    let body = col()
        .gap(u.p(7.))
        .text_size(u.p(15. * u.type_scale))
        .line_height(u.p(22. * u.type_scale));
    let Some((prefix, rest)) = text.split_once("```") else {
        return body.child(text.to_owned());
    };
    let Some((file, rest)) = rest.split_once('\n') else {
        return body.child(text.to_owned());
    };
    let Some((code, suffix)) = rest.split_once("\n```") else {
        return body.child(text.to_owned());
    };
    body.when(!prefix.trim().is_empty(), |d| {
        d.child(prefix.trim().to_owned())
    })
    .child(
        col()
            .bg(u.bg_surface)
            .rounded(u.p(10.))
            .p(u.p(11.))
            .gap(u.p(5.))
            .child(
                row()
                    .gap(u.p(8.))
                    .child(u.mark("editor", 16., u.status_success))
                    .child(u.label(file.to_owned(), 12., u.status_success)),
            )
            .child(
                div()
                    .font_family("JetBrains Mono")
                    .text_size(u.p(13. * u.type_scale))
                    .child(code.to_owned()),
            ),
    )
    .when(!suffix.trim().is_empty(), |d| {
        d.child(suffix.trim().to_owned())
    })
}

impl Team {
    pub(in crate::shell) fn session_shortcut(&self, key: &Keystroke) -> bool {
        let m = key.modifiers;
        self.location.session.is_some()
            && (m.control || m.platform)
            && !m.alt
            && match key.key.as_str() {
                "m" => self.loaded,
                "u" => self.meeting.is_none(),
                _ => false,
            }
    }

    fn cycle_reply(&mut self) -> bool {
        let main = self.target(None);
        if self.focused != Some(main)
            || self.location.archive
            || self.meeting.is_some()
            || self.searching
            || self.filter != Filter::All
            || self.person.is_some()
        {
            return false;
        }
        let current = self.drafts.get(&main).and_then(|d| d.reply_to);
        let mut ids = self
            .posts
            .iter()
            .rev()
            .filter(|p| p.room == self.room && p.timeline())
            .map(|p| p.id);
        let latest = ids.clone().next();
        let previous = current.and_then(|id| {
            ids.find(|item| *item == id)?;
            ids.next()
        });
        if let Some(id) = previous.or(latest) {
            self.set_reply(Some(id));
        }
        true
    }
    fn follow_quote(&mut self, id: Uuid, available: f32) {
        // A narrow thread replaces the timeline. Reveal the original in the
        // main panel while keeping an adjacent thread and both drafts intact.
        if self.thread.is_some() && split(available).is_none() {
            self.show_thread(None);
        }
        self.reveal_original(id);
    }
    fn reveal_original(&mut self, id: Uuid) {
        let c = Conversation::new(&self.posts, self.room);
        let Some(index) = c.messages.iter().position(|p| p.id == id && p.timeline()) else {
            return;
        };
        // Each post and its optional day label occupy one scroll item.
        let end = (index + PAGE).min(c.messages.len());
        let last = c.messages[end - 1].id;
        self.close_search();
        self.timeline_end = Some(last);
        self.person = None;
        self.filter = Filter::All;
        self.timeline_highlight = Some(id);
        self.scroll = ScrollHandle::new();
        self.scroll
            .scroll_to_top_of_item(index - end.saturating_sub(PAGE));
        self.focus = Some(self.target(None));
    }
    fn query(&self, cx: &App) -> String {
        self.search
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_lowercase())
            .unwrap_or_default()
    }
    fn reveal(&mut self, (root, id): (Uuid, Uuid)) {
        self.show_thread(Some(root));
        self.highlighted = Some(id);
        self.replies = ScrollHandle::new();
        let c = Conversation::new(&self.posts, self.room);
        let replies = c.replies(root);
        if let Some(i) = replies.iter().position(|p| p.id == id) {
            let end = (i + PAGE).min(replies.len());
            self.replies
                .scroll_to_top_of_item(i - end.saturating_sub(PAGE) + 2);
        } else {
            self.thread_end = replies.iter().take(PAGE).next_back().map(|p| p.id);
        }
    }
    fn toggle_thread(&mut self) {
        if self.thread.is_some() {
            self.show_thread(None);
        } else {
            let c = Conversation::new(&self.posts, self.room);
            // Prefer the most recently active thread, then the latest post.
            let root = c
                .messages
                .iter()
                .copied()
                .filter(|p| p.parent.is_none())
                .max_by_key(|p| {
                    let last = c.replies(p.id).last();
                    (last.is_some(), last.map_or(p.at, |r| r.at))
                })
                .map(|p| p.id);
            if let Some(id) = root {
                self.show_thread(Some(id));
            } else {
                self.filter = if self.filter == Filter::Threads {
                    Filter::All
                } else {
                    Filter::Threads
                };
            }
        }
    }
    fn message_text(&self, post: &Post) -> String {
        let mut text = post.copy_text();
        if let Some(files) = self.session.files.get(&post.id) {
            for file in files.iter() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&file.name);
            }
        }
        if let Some(call) = self.session.calls.get(&post.id) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(calls::title(*call));
        }
        text
    }

    fn dismiss(&mut self) -> bool {
        if self.meeting.take().is_some()
            || self.picker.take().is_some()
            || self.reacting.take().is_some()
        {
            return true;
        }
        if self.thread_menu {
            self.thread_menu = false;
        } else if self.more {
            self.more = false
        } else if self.focused == Some(self.target(None))
            && self
                .drafts
                .get(&self.target(None))
                .is_some_and(|d| d.reply_to.is_some())
        {
            self.set_reply(None);
        } else if self.focused == Some(self.target(None)) && self.timeline_highlight.is_some() {
            self.timeline_highlight = None;
        } else if self.thread.is_some() {
            self.show_thread(None)
        } else if self.searching {
            self.close_search();
            self.focus = Some(self.target(None));
            self.scroll.scroll_to_bottom();
        } else if self.filter != Filter::All || self.person.is_some() {
            self.switch(self.room)
        } else {
            return false;
        }
        true
    }
}

impl ForgeShell {
    pub(in crate::shell) fn team_key(&mut self, key: &Keystroke) -> bool {
        let t = &mut self.team;
        let ctrl = (key.modifiers.control || key.modifiers.platform) && !key.modifiers.alt;
        if t.session_shortcut(key) {
            if key.key == "m" {
                t.preview_call(!key.modifiers.shift);
            } else {
                let target = t.preferred_composer();
                if key.modifiers.shift {
                    t.remove_attachment(target, None);
                } else {
                    self.attach_file(target);
                }
            }
        } else if ctrl && key.key == "f" && !key.modifiers.shift && t.meeting.is_none() {
            t.open_search();
        } else if ctrl && key.key == "tab" {
            let rooms = CHANNELS
                .into_iter()
                .chain(DIRECT..if t.sample { ROOMS.len() } else { DIRECT })
                .collect::<Vec<_>>();
            let here = rooms.iter().position(|r| *r == t.room).unwrap_or_default();
            let step = if key.modifiers.shift {
                rooms.len() - 1
            } else {
                1
            };
            t.switch(rooms[(here + step) % rooms.len()]);
        } else if ctrl && key.key == "n" && !key.modifiers.shift {
            t.switch(t.room);
        } else if ctrl && key.key == "r" && key.modifiers.shift {
            return t.cycle_reply();
        } else if ctrl && key.key == "r" && t.meeting.is_none() {
            t.toggle_thread();
        } else if key.key == "escape" {
            return t.dismiss();
        } else {
            return false;
        }
        true
    }
    fn team_keys(frame: Div, cx: &mut Context<Self>) -> Div {
        frame
            .capture_action(cx.listener(|s, _: &Search, _, cx| {
                s.team.open_search();
                cx.stop_propagation();
                cx.notify();
            }))
            .capture_action(cx.listener(|s, _: &Escape, _, cx| {
                if s.team.dismiss() {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }
    fn move_team_match(&mut self, down: bool, cx: &mut Context<Self>) {
        let t = &mut self.team;
        let c = Conversation::new(&t.posts, t.room);
        let count = c.results(t, &t.query(cx)).len();
        if count != 0 {
            t.selection = (t.selection + if down { 1 } else { count - 1 }) % count;
            t.scroll.scroll_to_item(t.selection % PAGE);
        }
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn open_team_match(&mut self, cx: &App) {
        let t = &mut self.team;
        let c = Conversation::new(&t.posts, t.room);
        if let Some((root, post)) = c.results(t, &t.query(cx)).get(t.selection) {
            let selected = (root.id, post.id);
            t.reveal(selected);
        }
    }
    pub(in crate::shell) fn team_sidebar(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let h = if u.height < 810. { 30. } else { 33. };
        let threads = Conversation::new(&t.posts, t.room).replies.len();
        let pinned = t
            .posts
            .iter()
            .filter(|p| p.room == t.room && t.pins.contains(&p.id))
            .count();
        let mut nav = col()
            .gap(u.p(1.))
            .child(
                row()
                    .flex_none()
                    .h(u.p(48.))
                    .pl(u.p(9.))
                    .gap(u.p(6.))
                    .child(self.project_image(u, 27.))
                    .child(
                        u.hit("chat-workspace", cx, |s, _| s.team.more = !s.team.more)
                            .gap(u.p(6.))
                            .min_w_0()
                            .flex_1()
                            .h(u.p(30.))
                            .tooltip(u.hint("Chat location and sharing"))
                            .child(u.title(self.workspace.name()))
                            .child(u.icon("down", 13.)),
                    )
                    .child(action(
                        u,
                        "compose-post",
                        "compose",
                        "New message",
                        cx,
                        |s, _| s.team.switch(s.team.room),
                    )),
            )
            .when(t.more, |d| d.child(self.chat_location(u, cx)))
            .child(self.sessions_link(u, cx));
        for (label, icon, filter) in [
            ("Threads", "threads", Filter::Threads),
            ("Pinned", "pushpin", Filter::Pinned),
        ] {
            let on = t.filter == filter;
            let count = if filter == Filter::Threads {
                threads
            } else {
                pinned
            };
            nav = nav.child(
                u.choice(
                    format!("show-{icon}"),
                    on.then(|| u.selected_row()),
                    cx,
                    move |s, _| {
                        s.team.switch(s.team.room);
                        if !on {
                            s.team.filter = filter
                        }
                    },
                )
                .aria_selected(on)
                .h(u.p(h))
                .flex_none()
                .px(u.p(10.))
                .gap(u.p(11.))
                .child(u.icon(icon, 17.))
                .child(u.text(label))
                .tooltip(u.hint(format!("{label} in {}", ROOMS[t.room])))
                .when(count != 0, |d| {
                    d.child(space()).child(
                        row()
                            .flex_none()
                            .min_w(u.p(22.))
                            .h(u.p(19.))
                            .justify_center()
                            .rounded_full()
                            .px(u.p(6.))
                            .bg(u.select())
                            .child(
                                u.label(count.to_string(), 12., u.active())
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                }),
            )
        }
        nav = nav.child(section(u, "Channels"));
        for room in CHANNELS {
            nav = nav.child(self.room_row(u, room, h, cx));
        }
        if t.sample {
            nav = nav.child(section(u, "Direct Messages · Local"));
            for room in DIRECT..ROOMS.len() {
                nav = nav.child(self.room_row(u, room, h, cx))
            }
        } else {
            let members = if t.location.session.is_some() {
                t.message_authors(Vec::new())
            } else {
                t.members()
            };
            if !members.is_empty() {
                nav = nav.child(section(
                    u,
                    if t.location.session.is_some() {
                        "Message authors"
                    } else {
                        "People"
                    },
                ))
            }
            for person in members {
                let name = person.to_owned();
                let on = t.person.as_ref() == Some(&name);
                nav = nav.child(
                    u.choice(
                        format!("posts-{name}"),
                        on.then(|| u.selected_row()),
                        cx,
                        move |s, _| {
                            s.team.switch(s.team.room);
                            if !on {
                                s.team.person = Some(name.clone());
                            }
                        },
                    )
                    .tooltip(u.hint(format!("Show messages from {person} in this channel")))
                    .flex_none()
                    .gap(u.p(10.))
                    .px(u.p(10.))
                    .h(u.p(h))
                    .child(avatar(u, person, 22., false))
                    .child(u.text(person.to_string())),
                )
            }
        }
        col()
            .flex_1()
            .mx(u.p(11.))
            .mt(u.p(if u.height < 810. { 9. } else { 14. }))
            .border_t_1()
            .border_color(u.hairline())
            .child(nav.id("channels").flex_1().overflow_y_scroll().pb(u.p(8.)))
    }
    fn chat_location(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        if self.team.location.session.is_some() {
            return self.active_session_menu(u, cx);
        }
        let shared = self.team.location.shared;
        let archive = self.team.location.archive;
        col()
            .flex_none()
            .gap(u.p(6.))
            .p(u.p(9.))
            .rounded(u.p(10.))
            .bg(u.bg_surface)
            .child(
                div()
                    .text_size(u.p(12.5 * u.type_scale))
                    .line_height(u.p(18. * u.type_scale))
                    .text_color(u.text_secondary)
                    .child(if shared {
                        "Anyone with folder access can read posts and usernames. Names are unverified."
                    } else if archive {
                        "Older local history · Read only"
                    } else {
                        "Messages stay on this device. Sharing uses a folder you already sync."
                    }),
            )
            .child(
                u.hit("connect-chat", cx, Self::pick_team)
                    .px(u.p(7.))
                    .py(u.p(6.))
                    .child(u.label(
                        if shared || archive {
                            "Use local chat"
                        } else {
                            "Choose shared folder…"
                        },
                        13.,
                        u.active(),
                    )),
            )
            .when(self.team.has_archive, |d| d.child(u.hit("old-history", cx, |s,_| s.open_chat_archive())
                .py(u.p(5.)).child(u.label("Older local history",13.,u.active()))))
    }
    fn room_row(&self, u: &Ui, room: usize, h: f32, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let t = &self.team;
        let on = t.room == room && t.filter == Filter::All && t.person.is_none();
        let name = ROOMS[room];
        let direct = room >= DIRECT;
        let activity = t.session.activity.keys().any(|target| target.room == room);
        u.choice(
            format!("room-{room}"),
            on.then(|| u.selected_row()),
            cx,
            move |s, _| s.team.switch(room),
        )
        .flex_none()
        .h(u.p(h))
        .gap(u.p(10.))
        .px(u.p(10.))
        .aria_selected(on)
        .aria_label(if activity {
            format!("{name}, new messages")
        } else {
            name.to_string()
        })
        .when(direct, |d| {
            d.tooltip(u.hint("Sample conversation · Only saved on this device"))
                .child(avatar(u, name, 23., true))
        })
        .when(!direct, |d| d.child(u.icon("hash", 16.)))
        .child(u.text(name).font_weight(if on {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        }))
        .when(activity, |d| d.child(space()).child(u.dot(7., u.active())))
        .when(
            !on && t
                .drafts
                .iter()
                .any(|(k, d)| k.room == room && d.has_content(cx)),
            |d| {
                d.when(!activity, |d| d.child(space()))
                    .child(u.icon("pencil", 14.).text_color(u.active()))
            },
        )
    }
    fn team_header(&self, u: &Ui, w: f32, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let members = if t.location.session.is_some() {
            t.session.members.iter().map(|m| m.name.as_str()).collect()
        } else {
            t.members()
        };
        let wide = w >= 590. || self.ui.docks.sidebar.is_some();
        let session = t.location.session.is_some();
        let can_call = !t.location.archive && (!session || t.loaded);
        let label = match t.filter {
            Filter::All => ROOMS[t.room].into(),
            Filter::Threads => format!("{} threads", ROOMS[t.room]),
            Filter::Pinned => format!("{} pins", ROOMS[t.room]),
        };
        let desc = if session && t.session.title.is_empty() {
            t.session.label()
        } else if session {
            format!("{} · {}", t.session.label(), t.session.title)
        } else if let Some(p) = &t.person {
            format!("From {p}")
        } else if t.location.archive {
            "Older local history · Read only".into()
        } else if t.location.shared {
            "Shared  /  Visible to folder members".into()
        } else if t.room >= DIRECT {
            "Sample  /  Only on this device".into()
        } else if t.sample {
            format!("Sierra  /  {} sample members", members.len())
        } else {
            "Local chat  /  On this device".into()
        };
        let header = self
            .page_toolbar(u, if u.height < 780. { 55. } else { 66. }, cx)
            .when(w < self.ui.docks.available, |d| d.rounded_tr_none())
            .when(t.room < DIRECT, |d| d.child(u.icon("hash", 22.)))
            .when(t.room >= DIRECT, |d| {
                d.child(avatar(u, ROOMS[t.room], 32., true))
            })
            .child(
                col()
                    .min_w_0()
                    .ml(u.p(5.))
                    .child(
                        u.label(label, 16., u.text_primary)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(u.sub(desc)),
            )
            .child(drag_region().min_w(u.p(12.)));
        if t.meeting.is_some() {
            return header.child(action(
                u,
                "close-meeting",
                "close",
                "Back to messages  ·  Esc",
                cx,
                |s, _| s.team.meeting = None,
            ));
        }
        header
            .when(
                t.location.session.is_some() || self.ui.docks.sidebar.is_none(),
                |d| {
                    d.child(action(
                        u,
                        "manage-live",
                        "team",
                        "Live sessions",
                        cx,
                        Self::show_sessions,
                    ))
                },
            )
            .when(
                w > 655. && !t.location.archive && t.room < DIRECT && !members.is_empty(),
                |d| {
                    let names = members.join(", ");
                    d.child(
                        u.hit("mention-member", cx, |s, _| {
                            let target = s.team.target(None);
                            s.team.toggle_picker(target, Picker::Mention)
                        })
                        .mr(u.p(9.))
                        .tooltip(u.hint(format!("Mention · {names}")))
                        .child(cluster(
                            u,
                            members.into_iter(),
                            24.,
                            t.sample,
                            u.bg_surface,
                        )),
                    )
                },
            )
            .when(can_call && if session { w >= 465. } else { wide }, |d| {
                let tip = if session {
                    "Audio meeting  ·  Ctrl M"
                } else {
                    "Audio meeting"
                };
                d.child(
                    action(u, "voice", "phone", tip, cx, |s, _| {
                        s.team.preview_call(true)
                    })
                    .tab_index(0)
                    .role(gpui::Role::Button)
                    .focus_visible(|d| d.bg(u.select())),
                )
            })
            .when(can_call, |d| {
                let tip = if session {
                    "Video meeting  ·  Ctrl Shift M"
                } else {
                    "Video meeting"
                };
                d.child(
                    action(u, "video", "video", tip, cx, |s, _| {
                        s.team.preview_call(false)
                    })
                    .tab_index(0)
                    .role(gpui::Role::Button)
                    .focus_visible(|d| d.bg(u.select())),
                )
            })
            .child(
                action(u, "pins", "pushpin", "Show pinned messages", cx, |s, _| {
                    let was_pinned = s.team.filter == Filter::Pinned;
                    s.team.switch(s.team.room);
                    if !was_pinned {
                        s.team.filter = Filter::Pinned;
                    }
                })
                .when(t.filter == Filter::Pinned, |d| d.bg(u.select())),
            )
            .child(
                action(
                    u,
                    "find-message",
                    "search",
                    "Search messages  ·  Ctrl F",
                    cx,
                    |s, _| {
                        if s.team.searching {
                            s.team.close_search();
                            s.team.focus = Some(s.team.target(None));
                        } else {
                            s.team.open_search()
                        }
                    },
                )
                .when(t.searching, |d| d.bg(u.select())),
            )
            .child(
                action(
                    u,
                    "show-thread",
                    "thread-pane",
                    "Show or hide thread  ·  Ctrl R",
                    cx,
                    |s, _| s.team.toggle_thread(),
                )
                .when(t.thread.is_some(), |d| d.bg(u.select())),
            )
    }
}

/// Group once per render. A late reply can arrive before its root on a synced
/// folder. Keep it visible until that root arrives.
#[derive(PartialEq, Eq, Hash)]
enum Actor<'a> {
    Participant(Uuid),
    Author(&'a str),
}

#[derive(Default)]
struct Conversation<'a> {
    messages: Vec<&'a Post>,
    roots: HashMap<Uuid, &'a Post>,
    replies: HashMap<Uuid, Vec<&'a Post>>,
    reactions: HashMap<(Uuid, Reaction), HashMap<Actor<'a>, &'a str>>,
}
impl<'a> Conversation<'a> {
    fn new(posts: &'a [Post], room: usize) -> Self {
        let mut result = Self::default();
        let posts = posts.iter().filter(|p| p.room == room);
        result.roots = posts
            .clone()
            .filter(|p| p.timeline())
            .map(|p| (p.id, p))
            .collect();
        for p in posts {
            if let (Some(id), Some(kind)) = (p.parent, p.reaction) {
                let people = result.reactions.entry((id, kind)).or_default();
                let actor = p
                    .participant
                    .map_or(Actor::Author(&p.author), Actor::Participant);
                if people.remove(&actor).is_none() {
                    people.insert(actor, &p.author);
                }
            } else if let Some(parent) = p.parent.filter(|id| result.roots.contains_key(id)) {
                result.replies.entry(parent).or_default().push(p);
            } else {
                result.messages.push(p)
            }
        }
        result
    }
    fn replies(&self, id: Uuid) -> &[&'a Post] {
        self.replies.get(&id).map_or(&[], Vec::as_slice)
    }
    fn matches(&self, post: &Post, team: &Team) -> bool {
        team.filter != Filter::Threads || !self.replies(post.id).is_empty()
    }
    fn results(&self, t: &Team, query: &str) -> Vec<(&'a Post, &'a Post)> {
        let mut hits = self
            .messages
            .iter()
            .copied()
            .filter(|root| self.matches(root, t))
            .flat_map(|root| {
                std::iter::once(root)
                    .chain(self.replies(root.id).iter().copied())
                    .map(move |p| (root, p))
            })
            .filter(|(_, p)| {
                (t.filter != Filter::Pinned || t.pins.contains(&p.id))
                    && t.person.as_ref().is_none_or(|name| *name == p.author)
                    && (query.is_empty()
                        || p.author.to_lowercase().contains(query)
                        || p.text.to_lowercase().contains(query)
                        || p.quote
                            .as_ref()
                            .is_some_and(|text| text.to_lowercase().contains(query))
                        || t.session.files.get(&p.id).is_some_and(|files| {
                            files.iter().any(|f| f.name.to_lowercase().contains(query))
                        })
                        || p.files
                            .iter()
                            .any(|p| p.to_string_lossy().to_lowercase().contains(query)))
            })
            .collect::<Vec<_>>();
        hits.sort_by_key(|(_, p)| std::cmp::Reverse((p.at, p.id)));
        hits
    }
}

impl ForgeShell {
    fn team_file(
        &self,
        u: &Ui,
        file: &std::path::Path,
        width: f32,
        thread: bool,
        id: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let path = file.to_owned();
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let open = u
            .hit(id, cx, move |s, cx| {
                if s.team.location.session.is_some() {
                    return;
                }
                if s.team.location.archive {
                    s.team.error = "Older references have no project associated with them.".into();
                } else if s
                    .workspace
                    .root
                    .as_ref()
                    .is_some_and(|root| editor::checked_file(root, &path).is_ok())
                {
                    s.workspace.select(&path, false);
                    s.run_command("env.editor", cx)
                } else {
                    s.team.error = "File unavailable in this project.".into()
                }
            })
            .aria_label(format!("Open {name}"))
            .tooltip(u.hint(file.display().to_string()));
        if let Some(Some(picture)) = self.team.thumbnails.get(file) {
            open.flex_col()
                .items_start()
                .gap(u.p(6.))
                .w(u.p(width))
                .flex_none()
                .child(
                    img(picture.clone())
                        .w(u.p(width))
                        .h(u.p((width * 0.57).min(if width < 232. { 103. } else { 162. })))
                        .rounded(u.p(11.))
                        .object_fit(ObjectFit::Cover),
                )
                .when(!thread, |d| d.child(u.sub(name)))
        } else {
            open.h(u.p(43.))
                .w(u.p(width.min(270.)))
                .gap(u.p(8.))
                .px(u.p(11.))
                .bg(u.bg_surface)
                .border_1()
                .border_color(u.hairline())
                .child(u.document(file, 21.))
                .child(
                    u.label(name, 13.5, u.active())
                        .font_weight(FontWeight::MEDIUM),
                )
                .when(width > 217., |d| {
                    d.child(
                        u.sub(
                            file.parent()
                                .unwrap_or_else(|| std::path::Path::new(""))
                                .display()
                                .to_string(),
                        ),
                    )
                })
                .child(space())
                .child(u.icon("arrow-out", 14.))
        }
    }
    fn team_post(
        &self,
        u: &Ui,
        c: &Conversation,
        post: &Post,
        layout: (f32, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        let (w, thread) = layout;
        let id = post.id;
        let t = &self.team;
        let face_size = if thread { 30. } else { 36. };
        let prefix = if thread { "thread" } else { "feed" };
        let text = post.text.clone();
        let pending = post.parent.is_some() && !thread;
        let readonly = t.location.archive;
        let replies = c.replies(id);
        let mut head = row()
            .h(u.p(21. * u.type_scale))
            .gap(u.p(9.))
            .min_w_0()
            .child(
                u.label(post.author.clone(), 14.5, u.text_primary)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(u.label(post.time(), 12., u.text_muted).flex_none())
            .child(space());
        if t.pins.contains(&id) {
            head = head.child(u.icon("pushpin", 14.).text_color(u.active()))
        }
        let pin = t.pins.contains(&id);
        let clone = t.message_text(post);
        let controls = row()
            .absolute()
            .right_0()
            .top(u.p(-5.))
            .rounded(u.p(9.))
            .bg(u.bg_elevated)
            .border_1()
            .border_color(u.hairline())
            .shadow_sm()
            .invisible()
            .group_hover("post", |s| s.visible())
            .when(!thread && !pending && !readonly, |d| {
                d.child(action(
                    u,
                    format!("reply-{id}"),
                    "reply",
                    "Reply in main chat",
                    cx,
                    move |s, _| s.team.set_reply(Some(id)),
                ))
            })
            .when(!thread && !pending, |d| {
                d.child(action(
                    u,
                    format!("open-thread-{id}"),
                    "threads",
                    if replies.is_empty() && !readonly {
                        "Start thread"
                    } else {
                        "Open thread"
                    },
                    cx,
                    move |s, _| s.team.show_thread(Some(id)),
                ))
            })
            .child(action(
                u,
                format!("{prefix}-copy-{id}"),
                "copy",
                "Copy message",
                cx,
                move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(clone.clone())),
            ))
            .child(action(
                u,
                format!("{prefix}-pin-{id}"),
                "pushpin",
                if pin {
                    "Unpin message"
                } else {
                    "Pin for this session"
                },
                cx,
                move |s, _| {
                    s.team.toggle_pin(id);
                },
            ))
            .when(!readonly, |d| {
                d.child(action(
                    u,
                    format!("{prefix}-heart-{id}"),
                    "heart",
                    "React with a heart",
                    cx,
                    move |s, cx| s.send_team(s.team.target(Some(id)), Some(Reaction::Heart), cx),
                ))
                .child(action(
                    u,
                    format!("{prefix}-like-{id}"),
                    "thumb",
                    "Like",
                    cx,
                    move |s, cx| s.send_team(s.team.target(Some(id)), Some(Reaction::Like), cx),
                ))
            });
        let mut content = col()
            .flex_1()
            .min_w_0()
            .gap(u.p(if thread { 4. } else { 6. }))
            .child(head)
            .when(pending, |d| d.child(u.sub("Waiting for original message…")))
            .when_some(post.reply_to, |d, target| {
                d.child(self.reply_preview(
                    u,
                    c.roots.get(&target).copied(),
                    Some(format!("{prefix}-original-{id}")),
                    cx,
                ))
            })
            .when_some(post.quote.as_ref(), |d, q| {
                d.child(
                    u.sub(q.clone())
                        .pl(u.p(8.))
                        .border_l_2()
                        .border_color(u.active()),
                )
            })
            .when(!text.is_empty(), |d| {
                d.child(
                    message_body(u, &text)
                        .when(!thread, |d| d.max_w(u.p(558. * u.type_scale)))
                        .text_size(u.p(if thread { 14. } else { 15. } * u.type_scale)),
                )
            });
        if let Some(files) = t.session.files.get(&id) {
            for (index, file) in files.iter().enumerate() {
                let size = file_size(file);
                let label = format!("Save {} · {size} as…", file.name);
                content = content.child(
                    u.hit(format!("{prefix}-save-{id}-{index}"), cx, move |s, _| {
                        s.save_attachment(id, index)
                    })
                    .tab_index(0)
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .tooltip(u.hint(label))
                    .focus_visible(|d| d.border_color(u.border_focus))
                    .max_w(u.p(365. * u.type_scale))
                    .min_w_0()
                    .gap(u.p(9.))
                    .px(u.p(10.))
                    .py(u.p(7.))
                    .border_1()
                    .border_color(u.hairline())
                    .bg(u.hover())
                    .when(w > 285. * u.type_scale, |d| {
                        d.child(u.mark("file", 21., u.ink()))
                    })
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(u.text(file.name.clone()).font_weight(FontWeight::MEDIUM))
                            .child(u.sub(size)),
                    )
                    .child(
                        u.label("Save as…", 13., u.active())
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM),
                    ),
                );
            }
        }
        if let Some(call) = t.session.calls.get(&id) {
            content = content.child(self.call_card(u, *call, format!("{prefix}-call-{id}"), cx));
        }
        if t.location.session.is_none() && !post.files.is_empty() {
            let inner = w - face_size - 15.;
            let width = if post.files.len() > 1 {
                ((inner - 12.) * 0.5).min(if thread { 105. } else { 278. })
            } else {
                inner.min(if thread { 214. } else { 320. })
            };
            let mut files = row()
                .flex_wrap()
                .mt(u.p(if thread { 3. } else { 6. }))
                .gap(u.p(10.));
            for (i, file) in post.files.iter().enumerate() {
                files = files.child(self.team_file(
                    u,
                    file,
                    width,
                    thread,
                    format!("{prefix}-file-{id}-{i}"),
                    cx,
                ))
            }
            content = content.child(files);
        }
        let mut badges = row().gap(u.p(6.)).mt(u.p(5.));
        let mut any = false;
        for (reaction, icon) in [(Reaction::Heart, "heart-fill"), (Reaction::Like, "thumb")] {
            let Some(people) = c.reactions.get(&(id, reaction)).filter(|r| !r.is_empty()) else {
                continue;
            };
            let mine = match t.session.participant {
                Some(id) => people.contains_key(&Actor::Participant(id)),
                None => people.contains_key(&Actor::Author(&t.author())),
            };
            let mut entries = people.values().copied().collect::<Vec<_>>();
            entries.sort_unstable();
            let entries = entries.join(", ");
            badges = badges.child(
                u.choice(
                    format!("{prefix}-{icon}-{id}"),
                    Some(if mine { u.select() } else { u.hover() }),
                    cx,
                    move |s, cx| s.send_team(s.team.target(Some(id)), Some(reaction), cx),
                )
                .gap(u.p(7.))
                .h(u.p(26.))
                .rounded_full()
                .px(u.p(10.))
                .aria_selected(mine)
                .tooltip(u.hint(entries))
                .child(
                    u.icon(icon, 15.)
                        .text_color(if reaction == Reaction::Heart {
                            rgb(0xf44e66).into()
                        } else {
                            u.status_warning
                        }),
                )
                .child(
                    u.sub(people.len().to_string())
                        .font_weight(FontWeight::MEDIUM),
                ),
            );
            any = true;
        }
        if any {
            if !thread && !readonly {
                let on = t.reacting == Some(id);
                badges = badges.child(
                    action(
                        u,
                        format!("react-{id}"),
                        "smile",
                        "Choose a reaction",
                        cx,
                        move |s, _| {
                            s.team.reacting = (!on).then_some(id);
                            s.team.picker = None;
                        },
                    )
                    .size(u.p(26.))
                    .when(on, |d| d.bg(u.select())),
                );
                if on {
                    for (kind, icon, tip) in [
                        (Reaction::Heart, "heart-fill", "Toggle heart"),
                        (Reaction::Like, "thumb", "Toggle like"),
                    ] {
                        badges = badges.child(
                            action(
                                u,
                                format!("choose-{icon}-{id}"),
                                icon,
                                tip,
                                cx,
                                move |s, cx| s.send_team(s.team.target(Some(id)), Some(kind), cx),
                            )
                            .size(u.p(26.))
                            .bg(u.hover()),
                        );
                    }
                }
            }
            content = content.child(badges)
        }
        let drafted = t
            .drafts
            .get(&t.target(Some(id)))
            .is_some_and(|d| d.ready(cx));
        if !thread && let Some(last) = replies.last() {
            let n = replies.len();
            let activity = t.session.activity.contains_key(&t.target(Some(id)));
            content = content.child(
                u.hit(format!("thread-{id}"), cx, move |s, _| {
                    s.team.show_thread(Some(id))
                })
                .gap(u.p(10.))
                .mt(u.p(3.))
                .h(u.p(30.))
                .child(cluster(
                    u,
                    replies.iter().map(|p| p.author.as_str()),
                    21.,
                    t.sample,
                    u.bg_canvas,
                ))
                .child(
                    u.label(
                        if n == 1 {
                            "1 reply".into()
                        } else {
                            format!("{n} replies")
                        },
                        13.5,
                        u.active(),
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .when(activity, |d| d.child(u.dot(7., u.active())))
                .child(u.sub(if drafted {
                    "Thread draft".into()
                } else {
                    format!("Last reply at {}", last.time())
                }))
                .child(u.icon("right", 12.)),
            )
        } else if !thread && drafted {
            content = content.child(
                u.hit(format!("resume-{id}"), cx, move |s, _| {
                    s.team.show_thread(Some(id))
                })
                .gap(u.p(6.))
                .child(u.icon("pencil", 14.))
                .child(u.label("Resume thread", 13.5, u.active())),
            );
        }
        row()
            .relative()
            .flex_none()
            .items_start()
            .when(
                (if thread {
                    t.highlighted
                } else {
                    t.timeline_highlight
                }) == Some(id),
                |d| {
                    d.rounded(u.p(9.))
                        .bg(u.select())
                        .mx(u.p(-7.))
                        .px(u.p(7.))
                        .py(u.p(6.))
                },
            )
            .group("post")
            .gap(u.p(12.))
            .child(avatar(u, &post.author, face_size, t.sample))
            .child(content)
            .child(controls)
    }
}
impl ForgeShell {
    fn thread_panel(
        &self,
        u: &Ui,
        c: &Conversation,
        post: &Post,
        w: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = &self.team;
        let replies = c.replies(post.id);
        let id = post.id;
        let pinned = t.pins.contains(&id);
        let mut main = col()
            .px(u.p(19.))
            .pt(u.p(22.))
            .gap(u.p(22.))
            .child(self.team_post(u, c, post, (w - 38., true), cx))
            .child(
                row()
                    .gap(u.p(10.))
                    .flex_none()
                    .child(u.sub(if replies.len() == 1 {
                        "1 reply".into()
                    } else {
                        format!("{} replies", replies.len())
                    }))
                    .child(div().flex_1().child(u.line())),
            );
        let range = history::page(replies, t.thread_end, t.highlighted);
        for reply in &replies[range.clone()] {
            main = main.child(self.team_post(u, c, reply, (w - 38., true), cx))
        }
        col()
            .flex_none()
            .h_full()
            .w(u.p(w))
            .bg(u.bg_surface)
            .rounded_tr(u.corners.top_right)
            .rounded_br(u.corners.bottom_right)
            .child(
                self.pane_toolbar(
                    u,
                    if u.height < 780. { 55. } else { 66. },
                    w >= self.ui.docks.available,
                    cx,
                )
                .child(u.icon("threads", 20.))
                .child(u.title("Thread").ml(u.p(5.)))
                .when(w >= self.ui.docks.available, |d| {
                    d.child(u.sub(format!(" / {}", ROOMS[t.room])))
                })
                .child(drag_region())
                .child(
                    action(u, "thread-actions", "more", "Thread actions", cx, |s, _| {
                        s.team.thread_menu = !s.team.thread_menu;
                        s.team.picker = None;
                    })
                    .when(t.thread_menu, |d| d.bg(u.select())),
                )
                .child(action(
                    u,
                    "close-thread",
                    "close",
                    "Close thread  ·  Esc",
                    cx,
                    |s, _| s.team.show_thread(None),
                )),
            )
            .when(t.thread_menu, |d| {
                d.child(
                    row()
                        .flex_none()
                        .gap(u.p(7.))
                        .px(u.p(12.))
                        .py(u.p(7.))
                        .flex_wrap()
                        .child(
                            u.hit("pin-thread", cx, move |s, _| s.team.toggle_pin(id))
                                .p(u.p(6.))
                                .gap(u.p(5.))
                                .child(u.icon("pushpin", 16.))
                                .child(u.text(if pinned { "Unpin" } else { "Pin" }))
                                .tooltip(u.hint("Pin original message for this session")),
                        )
                        .child(
                            u.hit("copy-thread", cx, move |s, cx| {
                                let t = &s.team;
                                let c = Conversation::new(&t.posts, t.room);
                                let text = c
                                    .roots
                                    .get(&id)
                                    .copied()
                                    .into_iter()
                                    .chain(c.replies(id).iter().copied())
                                    .map(|p| {
                                        format!(
                                            "{} · {}\n{}",
                                            p.author,
                                            p.time(),
                                            t.message_text(p)
                                        )
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n\n");
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                s.team.thread_menu = false;
                            })
                            .gap(u.p(5.))
                            .p(u.p(6.))
                            .child(u.icon("copy", 16.))
                            .child(u.text("Copy thread")),
                        )
                        .child(action(
                            u,
                            "last-reply",
                            "down",
                            "Jump to latest reply",
                            cx,
                            |s, _| {
                                s.team.latest(true);
                                s.team.thread_menu = false;
                            },
                        )),
                )
            })
            .when(replies.len() > PAGE, |d| {
                d.child(history::controls(u, true, replies, range, cx))
            })
            .child(scroll(u, "thread-messages", &t.replies, main))
            .child(self.team_composer(u, t.target(Some(post.id)), cx))
    }
    fn channel(&self, u: &Ui, c: &Conversation, w: f32, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let mut panel = col()
            .flex_1()
            .h_full()
            .min_w_0()
            .bg(u.bg_canvas)
            .child(self.team_header(u, w, cx));
        if let Some(call) = t.meeting {
            return panel.child(if t.location.session.is_some() {
                self.session_lobby(u, call, cx)
            } else {
                self.meeting(u, call, cx)
            });
        }
        let query = t.query(cx);
        let filtered = t.searching || t.filter == Filter::Pinned || t.person.is_some();
        let results = if filtered {
            c.results(t, &query)
        } else {
            Vec::new()
        };
        if t.searching
            && let Some(search) = &t.search
        {
            let field = Self::team_keys(div().flex_1().min_w_0(), cx)
                .capture_action(cx.listener(|s, _: &MoveDown, _, cx| s.move_team_match(true, cx)))
                .capture_action(cx.listener(|s, _: &MoveUp, _, cx| s.move_team_match(false, cx)))
                .child(Input::new(search).cleanable(true));
            panel = panel.child(
                row()
                    .flex_none()
                    .gap(u.p(10.))
                    .px(u.p(22.))
                    .py(u.p(9.))
                    .child(u.icon("search", 16.))
                    .child(field)
                    .child(u.sub(format!("{} found", results.len())).flex_none())
                    .child(action(
                        u,
                        "close-search",
                        "close",
                        "Close search  ·  Esc",
                        cx,
                        |s, _| {
                            s.team.close_search();
                            s.team.focus = Some(s.team.target(s.team.thread))
                        },
                    )),
            )
        }
        if !results.is_empty() {
            let mut rows = col().gap(u.p(4.)).px(u.p(18.)).pt(u.p(10.));
            let start = t.selection.min(results.len() - 1) / PAGE * PAGE;
            for (i, (root, p)) in results.iter().enumerate().skip(start).take(PAGE) {
                let dest = (root.id, p.id);
                let active = if t.thread.is_some() {
                    t.highlighted == Some(p.id)
                } else {
                    t.searching && t.selection == i
                };
                let text = t.message_text(p).replace('\n', "  ");
                rows = rows.child(
                    u.choice(
                        format!("hit-{}", p.id),
                        active.then(|| u.select()),
                        cx,
                        move |s, _| {
                            s.team.selection = i;
                            s.team.reveal(dest)
                        },
                    )
                    .p(u.p(12.))
                    .gap(u.p(11.))
                    .flex_none()
                    .aria_selected(active)
                    .child(avatar(u, &p.author, 31., t.sample))
                    .child(
                        col()
                            .flex_1()
                            .gap(u.p(3.))
                            .child(
                                row()
                                    .gap(u.p(8.))
                                    .child(
                                        u.text(p.author.clone()).font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(u.sub(format!("{} · {}", p.day(), p.time())))
                                    .when(p.id != root.id, |d| {
                                        d.child(u.icon("threads", 15.))
                                            .child(u.sub(format!("Reply to {}", root.author)))
                                    })
                                    .when(t.pins.contains(&p.id), |d| {
                                        d.child(u.icon("pushpin", 15.).text_color(u.active()))
                                    }),
                            )
                            .child(u.label(text, 14., u.text_primary)),
                    )
                    .child(u.icon("right", 15.)),
                );
            }
            if results.len() > PAGE {
                let end = (start + PAGE).min(results.len());
                let mut bar = row().flex_none().px(u.p(18.)).h(u.p(34.));
                if start > 0 {
                    bar = bar.child(
                        u.hit("previous-results", cx, move |s, _| {
                            s.team.selection = start - PAGE;
                            s.team.scroll.scroll_to_top_of_item(0);
                        })
                        .p(u.p(5.))
                        .child(u.label("Previous", 13., u.active())),
                    );
                }
                bar = bar
                    .child(space())
                    .child(u.sub(format!("{}–{} of {}", start + 1, end, results.len())))
                    .child(space());
                if end < results.len() {
                    bar = bar.child(
                        u.hit("next-results", cx, move |s, _| {
                            s.team.selection = end;
                            s.team.scroll.scroll_to_top_of_item(0);
                        })
                        .p(u.p(5.))
                        .child(u.label("Next", 13., u.active())),
                    );
                }
                panel = panel.child(bar);
            }
            return panel
                .child(scroll(u, "message-results", &t.scroll, rows))
                .child(self.team_composer(u, t.target(None), cx));
        }
        let gap = u.p(if u.height < 785. { 19. } else { 26. });
        let mut list = col().px(u.p(28.)).pt(u.p(21.)).gap(gap);
        let posts = c
            .messages
            .iter()
            .copied()
            .filter(|p| !filtered && c.matches(p, t))
            .collect::<Vec<_>>();
        let range = history::page(&posts, t.timeline_end, t.timeline_highlight);
        if posts.len() > PAGE {
            panel = panel.child(history::controls(u, false, &posts, range.clone(), cx));
        }
        let mut last = None;
        for post in &posts[range] {
            let day = post.day();
            let mut item = col().flex_none().gap(gap);
            if last.as_ref() != Some(&day) {
                item = item.child(
                    row()
                        .gap(u.p(14.))
                        .flex_none()
                        .child(div().flex_1().child(u.line()))
                        .child(u.sub(day.clone()))
                        .child(div().flex_1().child(u.line())),
                );
                last = Some(day);
            }
            list = list.child(item.child(self.team_post(u, c, post, (w - 56., false), cx)));
        }
        if posts.is_empty() {
            let filtered = filtered || t.filter == Filter::Threads;
            let unavailable =
                t.location.session.is_some() && !t.loaded && !t.pending && !t.session.connected();
            list = list.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(u.p(10.))
                    .child(
                        u.icon(if filtered { "search" } else { "threads" }, 35.)
                            .text_color(u.text_muted),
                    )
                    .child(u.title(if unavailable {
                        "Session unavailable".into()
                    } else if !t.loaded {
                        "Loading messages…".into()
                    } else if t.filter == Filter::Pinned && !t.searching {
                        "No pins in this room".into()
                    } else if t.filter == Filter::Threads && !t.searching {
                        "No threads in this room".into()
                    } else if filtered {
                        "No matching messages".into()
                    } else if t.location.archive {
                        "No older messages in this room".into()
                    } else if t.room >= DIRECT {
                        format!("Local notes · {}", ROOMS[t.room])
                    } else {
                        format!("Start a conversation in {}", ROOMS[t.room])
                    }))
                    .child(u.sub(if unavailable {
                        "Try a fresh invite or return to local chat."
                    } else if t.location.session.is_some() && !t.loaded {
                        "Open Live sessions to check connection status."
                    } else if t.location.archive {
                        "Archived messages are read only"
                    } else if t.filter == Filter::Pinned && !t.searching {
                        "Hover over a message to pin it for this session."
                    } else if t.filter == Filter::Threads && !t.searching {
                        "Hover over a message to start a thread."
                    } else if filtered {
                        "Press Esc to clear the filter"
                    } else if t.location.session.is_some() {
                        "Saved locally. Anyone who joins can read the entire session."
                    } else if t.location.shared {
                        "Everyone with access to this folder can read your messages."
                    } else if t.room >= DIRECT {
                        "Sample only. Notes stay here and are never delivered."
                    } else {
                        "Your messages stay on this device."
                    }))
                    .when(unavailable, |d| {
                        d.child(
                            u.hit("recover-session", cx, Self::show_sessions)
                                .p(u.p(6.))
                                .child(u.label("Live sessions", 13.5, u.active())),
                        )
                    })
                    .when(filtered && !unavailable, |d| {
                        d.child(
                            u.hit("all-messages", cx, |s, _| s.team.switch(s.team.room))
                                .p(u.p(6.))
                                .child(u.label("Show all messages", 13.5, u.active())),
                        )
                    })
                    .when(
                        !filtered
                            && t.room < DIRECT
                            && !t.location.archive
                            && t.location.session.is_none(),
                        |d| {
                            d.child(u.hit("folder-chat", cx, Self::pick_team).p(u.p(6.)).child(
                                u.label(
                                    if t.location.shared {
                                        "Use local chat"
                                    } else {
                                        "Choose shared folder…"
                                    },
                                    13.5,
                                    u.active(),
                                ),
                            ))
                        },
                    ),
            )
        }
        panel
            .child(scroll(u, "messages", &t.scroll, list))
            .child(self.team_composer(u, t.target(None), cx))
    }
    pub(in crate::shell) fn team_view(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let available = self.ui.docks.available;
        let c = Conversation::new(&t.posts, t.room);
        let parent = c
            .messages
            .iter()
            .copied()
            .find(|p| Some(p.id) == t.thread && t.meeting.is_none());
        let thread = parent.map(|_| split(available).unwrap_or(available));
        let width = available - thread.map_or(0., |w| w + 1.);
        let mut body = row()
            .items_start()
            .size_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden();
        if width > 0. {
            body = body.child(self.channel(u, &c, width, cx))
        }
        if let (Some(post), Some(w)) = (parent, thread) {
            if width > 0. {
                body = body.child(u.separator().h_full())
            }
            body = body.child(self.thread_panel(u, &c, post, w, cx));
        }
        col()
            .flex_1()
            .h_full()
            .bg(u.bg_canvas)
            .rounded_tr(u.corners.top_right)
            .rounded_br(u.corners.bottom_right)
            .when(self.ui.docks.sidebar.is_none(), |d| {
                d.rounded_tl(u.corners.top_left)
                    .rounded_bl(u.corners.bottom_left)
            })
            .child(body)
            .when_some(
                t.activity_link(u, self.ui.docks.sidebar.is_some(), cx),
                |d, link| d.child(link),
            )
            .when_some(t.session.review.as_ref(), |d, review| {
                d.child(self.review_bar(u, review, cx))
            })
            .when(!t.error.is_empty(), |d| {
                d.child(
                    row()
                        .flex_none()
                        .px(u.p(16.))
                        .child(u.label(t.error.clone(), 13., u.status_error))
                        .child(space())
                        .child(action(
                            u,
                            "clear-chat-error",
                            "close",
                            "Dismiss error",
                            cx,
                            |s, _| s.team.error.clear(),
                        )),
                )
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_shortcuts_follow_chat_and_preview_context() {
        let mut team = Team {
            loaded: true,
            ..Default::default()
        };
        let owns = |team: &Team, chord: &'static str| {
            team.session_shortcut(&Keystroke::parse(chord).unwrap())
        };
        for (attach, call) in [
            ("ctrl-u", "ctrl-m"),
            ("cmd-u", "cmd-m"),
            ("ctrl-shift-u", "ctrl-shift-m"),
            ("cmd-shift-u", "cmd-shift-m"),
        ] {
            team.location.session = None;
            assert!(!owns(&team, attach) && !owns(&team, call));
            team.location.session = Some(Uuid::new_v4());
            assert!(owns(&team, attach) && owns(&team, call));
            team.preview_call(false);
            assert!(!owns(&team, attach) && owns(&team, call));
            team.meeting = None;
        }
        for chord in ["u", "shift-m", "cmd-alt-u", "ctrl-alt-m", "ctrl-r"] {
            assert!(!owns(&team, chord), "{chord}");
        }
    }

    #[test]
    fn session_reactions_distinguish_identical_names_and_survive_a_rename() {
        let root = Uuid::new_v4();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let react = |id, name: &str| Post {
            id: Uuid::new_v4(),
            participant: Some(id),
            author: name.to_owned(),
            parent: Some(root),
            reaction: Some(Reaction::Like),
            ..Default::default()
        };
        let mut posts = vec![react(a, "Alex"), react(b, "Alex")];
        let key = (root, Reaction::Like);
        assert_eq!(Conversation::new(&posts, 0).reactions[&key].len(), 2);
        posts.push(react(a, "New name"));
        let c = Conversation::new(&posts, 0);
        assert_eq!(c.reactions[&key].len(), 1);
        assert_eq!(c.reactions[&key][&Actor::Participant(b)], "Alex");
    }

    #[test]
    fn quoted_messages_are_searchable_roots_with_independent_threads() {
        let mut team = Team {
            posts: sierra(0),
            ..Default::default()
        };
        team.switch(3);
        let quoted = Post {
            id: Uuid::new_v4(),
            room: 3,
            text: "New proposal".into(),
            reply_to: Some(SIERRA_ROOT),
            ..Default::default()
        };
        team.merge(vec![quoted.clone()]);
        let c = Conversation::new(&team.posts, 3);
        assert_eq!(c.messages.len(), 4);
        assert_eq!(c.replies(SIERRA_ROOT).len(), 3);
        assert_eq!(c.results(&team, "proposal"), vec![(&quoted, &quoted)]);
        team.filter = Filter::Threads;
        assert!(!c.matches(&quoted, &team));
        let discussion = Post {
            id: Uuid::new_v4(),
            room: 3,
            parent: Some(quoted.id),
            text: "A detail".into(),
            ..Default::default()
        };
        team.merge(vec![discussion.clone()]);
        let c = Conversation::new(&team.posts, 3);
        assert!(c.matches(&quoted, &team));
        assert_eq!(c.replies(quoted.id), &[&discussion]);
        assert_eq!(c.replies(SIERRA_ROOT).len(), 3);
        assert_eq!(c.results(&team, "detail"), vec![(&quoted, &discussion)]);
    }

    #[test]
    fn following_a_thread_quote_reveals_the_timeline_and_preserves_drafts() {
        for (available, keep_thread) in [(600., false), (980., true)] {
            let mut team = Team {
                posts: sierra(0),
                ..Default::default()
            };
            team.switch(3);
            let quoted = Post {
                id: Uuid::new_v4(),
                room: 3,
                reply_to: Some(SIERRA_ROOT),
                ..Default::default()
            };
            let id = quoted.id;
            team.merge(vec![quoted]);
            let main = team.target(None);
            let thread = team.target(Some(id));
            team.insert(main, "Main draft".into());
            team.insert(thread, "Thread draft".into());
            team.open_search();
            team.reveal((id, id));
            team.follow_quote(SIERRA_ROOT, available);
            assert!(!team.searching);
            assert_eq!(team.timeline_highlight, Some(SIERRA_ROOT));
            assert_eq!(team.focus, Some(main));
            assert_eq!(team.thread, keep_thread.then_some(id));
            assert_eq!(team.drafts[&main].insert.as_deref(), Some("Main draft"));
            assert_eq!(team.drafts[&thread].insert.as_deref(), Some("Thread draft"));
        }
    }

    #[test]
    fn reply_selection_and_escape_only_affect_the_focused_main_draft() {
        let mut t = Team {
            posts: sierra(0),
            ..Default::default()
        };
        t.switch(3);
        let main = t.target(None);
        let thread = t.target(Some(SIERRA_ROOT));
        t.insert(main, "main text".into());
        t.insert(thread, "thread text".into());
        t.show_thread(thread.parent);
        t.focused = Some(thread);
        assert!(!t.cycle_reply());
        assert!(t.drafts[&main].reply_to.is_none());
        t.set_reply(Some(SIERRA_ROOT));
        assert_eq!(t.focus, Some(main));
        t.focused = t.focus;
        assert!(t.cycle_reply());
        assert_eq!(t.drafts[&main].reply_to, Some(t.posts[5].id));
        assert!(t.cycle_reply());
        assert_eq!(t.drafts[&main].reply_to, Some(t.posts[4].id));
        assert!(t.dismiss());
        assert_eq!(t.thread, thread.parent);
        assert!(t.drafts[&main].reply_to.is_none());
        assert!(t.drafts[&thread].reply_to.is_none());
        assert_eq!(t.drafts[&main].insert.as_deref(), Some("main text"));
        assert_eq!(t.drafts[&thread].insert.as_deref(), Some("thread text"));
    }

    #[test]
    fn originals_resolve_only_to_available_main_messages_in_the_same_room() {
        let mut t = Team {
            posts: sierra(0),
            ..Default::default()
        };
        t.switch(3);
        let unknown = Uuid::new_v4();
        let other = Post {
            id: Uuid::new_v4(),
            room: 1,
            ..Default::default()
        };
        t.merge(vec![other.clone()]);
        for invalid in [unknown, t.posts[1].id, t.posts[6].id, other.id] {
            t.set_reply(Some(invalid));
            t.reveal_original(invalid);
            assert!(t.drafts.is_empty());
            assert!(t.timeline_highlight.is_none());
            assert!(!Conversation::new(&t.posts, 3).roots.contains_key(&invalid));
        }
        t.merge(vec![Post {
            id: unknown,
            room: 3,
            ..Default::default()
        }]);
        t.set_reply(Some(unknown));
        assert_eq!(t.drafts[&t.target(None)].reply_to, Some(unknown));
        t.switch(1);
        assert!(!t.drafts.contains_key(&t.target(None)));
        t.switch(3);
        t.open_search();
        t.reveal_original(SIERRA_ROOT);
        assert!(!t.searching);
        assert_eq!(t.timeline_highlight, Some(SIERRA_ROOT));
        assert!(t.timeline_end.is_some());
        assert_eq!(t.drafts[&t.target(None)].reply_to, Some(unknown));
        t.location.archive = true;
        t.set_reply(Some(SIERRA_ROOT));
        assert!(!t.cycle_reply());
        assert_eq!(t.drafts[&t.target(None)].reply_to, Some(unknown));
    }

    #[test]
    fn late_roots_are_linked_without_losing_search_or_reaction_counts() {
        let mut demo = sierra(0);
        let root = demo.remove(0);
        assert_eq!(Conversation::new(&demo, 3).messages.len(), 5);
        let mut team = Team::default();
        team.merge(demo);
        team.merge(vec![root.clone()]);
        let c = Conversation::new(&team.posts, 3);
        assert_eq!(c.messages.len(), 3);
        assert_eq!(c.replies(root.id).len(), 3);
        assert_eq!(c.results(&team, "tighter crop")[0].1.author, "Priya");
        assert_eq!(c.results(&team, "alpine-night.webp").len(), 2);
        assert_eq!(c.reactions[&(root.id, Reaction::Heart)].len(), 4);
        let mut toggle = sierra(0)[6].clone();
        toggle.id = Uuid::new_v4();
        team.merge(vec![toggle.clone(), toggle]);
        let c = Conversation::new(&team.posts, 3);
        assert_eq!(c.reactions[&(root.id, Reaction::Heart)].len(), 3);
        assert!(Conversation::new(&team.posts, 2).messages.is_empty());
    }
    #[test]
    fn pinned_replies_and_search_open_the_exact_message() {
        let mut team = Team {
            posts: sierra(0),
            ..Default::default()
        };
        team.switch(3);
        let id = team.posts[2].id;
        team.toggle_pin(id);
        team.filter = Filter::Pinned;
        let c = Conversation::new(&team.posts, 3);
        let hits = c.results(&team, "crop");
        assert_eq!(hits.len(), 1);
        let (root, reply) = hits[0];
        assert_eq!((root.id, reply.id), (SIERRA_ROOT, id));
        let selected = (root.id, reply.id);
        team.open_search();
        team.reveal(selected);
        assert_eq!(team.thread, Some(SIERRA_ROOT));
        assert_eq!(team.highlighted, Some(id));
        assert!(team.dismiss() && team.searching && team.focus_search);
        assert!(team.dismiss() && team.filter == Filter::Pinned);
        assert!(team.dismiss() && team.filter == Filter::All);
    }
    #[test]
    fn thread_drafts_are_isolated_across_room_and_folder_changes() {
        let mut t = Team::default();
        let root = Uuid::new_v4();
        let thread = t.target(Some(root));
        t.insert(thread, "Reply".into());
        t.switch(1);
        t.switch(0);
        assert_eq!(t.drafts[&thread].insert.as_deref(), Some("Reply"));
        assert!(!t.drafts.contains_key(&t.target(None)));
        t.connect(
            &mut Parked::new(),
            Location {
                path: "new".into(),
                shared: true,
                ..Default::default()
            },
            false,
        );
        assert!(t.drafts.is_empty());
        assert!(split(710.).is_none());
        assert!(split(1200.).is_some_and(|w| w > 300.));
    }
}
