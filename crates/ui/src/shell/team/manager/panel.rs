//! Keep sheet navigation and the primary action visible on short displays.
//! Scroll only the content between them, including permission details.
use super::*;
use controls::{compact, group, group_fill, rule, symbol};
use gpui::Role;
use session::Status;

const ARCHIVE_NOTICE: &str = "Session history and attached files are stored in plaintext, both locally and in the archive. Anyone with the file can read and keep a copy.";

fn paragraph(u: &Ui, text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .text_size(u.p(13. * u.type_scale))
        .line_height(u.p(18. * u.type_scale))
        .text_color(u.text_secondary)
        .child(text.into())
}

fn network(mode: Mode) -> &'static str {
    match mode {
        Mode::Lan => {
            "LAN connections are encrypted and direct, without relays. Invites include local addresses. Peers can see each other’s network addresses."
        }
        Mode::Internet => {
            "Internet peers may see each other’s addresses. Public n0 relays help connect and may carry encrypted traffic. Operators can see IPs, endpoint IDs, timing and sizes. Availability varies."
        }
    }
}

fn date(row: &Summary) -> String {
    chrono::DateTime::from_timestamp_millis(row.updated_at)
        .map(|d| {
            let local = d.with_timezone(&chrono::Local);
            let today = chrono::Local::now().date_naive();
            let format = match (today - local.date_naive()).num_days() {
                0 => "Today at %H:%M",
                1 => "Yesterday at %H:%M",
                _ => "%b %-d, %Y at %H:%M",
            };
            local.format(format).to_string()
        })
        .unwrap_or_else(|| "Unknown date".into())
}

fn count(row: &Summary) -> String {
    format!(
        "{} {}",
        row.count,
        if row.count == 1 { "entry" } else { "entries" }
    )
}

fn session_label(u: &Ui, name: &str, detail: impl Into<SharedString>) -> Div {
    row()
        .min_w_0()
        .flex_1()
        .gap(u.p(11.))
        .child(
            row()
                .size(u.p(34.))
                .flex_none()
                .rounded_full()
                .justify_center()
                .bg(u.active().opacity(0.12))
                .child(u.mark("chat", 19., u.active())),
        )
        .child(
            col()
                .flex_1()
                .gap(u.p(2.))
                .child(
                    u.label(name.to_owned(), 14., u.text_primary)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(u.sub(detail)),
        )
}

fn note(u: &Ui, icon: &str, message: impl Into<SharedString>) -> Div {
    row()
        .flex_none()
        .items_start()
        .gap(u.p(8.))
        .child(u.mark(icon, 16., u.text_secondary).mt(u.p(1.)))
        .child(paragraph(u, message).flex_1().min_w_0())
}

impl Manager {
    fn file_panel(
        &self,
        u: &Ui,
        body: Div,
        op: FileOp,
        team: &Team,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        if !self.notice.is_empty() && matches!(op, FileOp::Transfer(..)) {
            return body
                .items_center()
                .justify_center()
                .child(u.mark("checked", 34., u.status_success))
                .child(u.title("File saved"));
        }
        let (label, detail, title, note) = match op {
            FileOp::Transfer(Transfer::Attach(..), _) => (
                "File to attach",
                "Choose a regular file up to 4 MiB. You can attach four files per message. Wrenna keeps a copy in this draft until you send or remove it.",
                "Before you send",
                "Everyone in this session can keep the file, even if you send it offline and host later. It will also be included in session exports.",
            ),
            FileOp::Transfer(Transfer::Save(..), _) => (
                "Save as",
                "Choose a new file name and location. Wrenna never replaces or opens a file.",
                "Check the source",
                "Names in this session are unverified. Only open files from people you trust.",
            ),
            FileOp::Archive(Archive::Import) => (
                "Open a .forge-session file",
                "Import a trusted archive into this project. Matching session IDs merge automatically, keeping offline additions and skipping duplicates. Nothing connects or runs.",
                "Keep this archive private",
                ARCHIVE_NOTICE,
            ),
            FileOp::Archive(Archive::Export(_)) => (
                "Save as",
                "Choose a new file name. Wrenna adds .forge-session if needed and never replaces an existing file. The session stays saved on this device.",
                "Keep this archive private",
                ARCHIVE_NOTICE,
            ),
        };
        body.child(
            group(u)
                .p(u.p(13.))
                .gap(u.p(8.))
                .child(u.text(label).font_weight(FontWeight::MEDIUM))
                .child(
                    row()
                        .gap(u.p(10.))
                        .child(self.input(u, Action::Path, label))
                        .child(self.button(u, Action::Browse, "Browse…", false, cx)),
                ),
        )
        .when_some(
            match op {
                FileOp::Transfer(Transfer::Save(id, i), _) => {
                    team.session.files.get(&id).and_then(|v| v.get(i))
                }
                _ => None,
            },
            |d, f| {
                d.child(
                    row()
                        .gap(u.p(9.))
                        .flex_none()
                        .child(u.mark("file", 18., u.active()))
                        .child(u.text(f.name.clone()))
                        .child(u.sub(file_size(f)).flex_none()),
                )
            },
        )
        .child(paragraph(u, detail))
        .child(
            group(u)
                .gap(u.p(5.))
                .p(u.p(14.))
                .child(
                    row()
                        .gap(u.p(7.))
                        .child(u.mark("lock", 16., u.text_secondary))
                        .child(u.text(title).font_weight(FontWeight::SEMIBOLD)),
                )
                .child(paragraph(u, note)),
        )
    }

    fn library(&self, u: &Ui, mut body: Div, cx: &mut Context<ForgeShell>) -> Div {
        if self.saved.is_empty() {
            if self.busy || !self.error.is_empty() {
                return body;
            }
            return body.child(
                group(u)
                    .items_center()
                    .py(u.p(20.))
                    .gap(u.p(5.))
                    .child(u.mark("chat", 34., u.text_muted).mb(u.p(3.)))
                    .child(u.title("No saved sessions"))
                    .child(
                        paragraph(u, "New sessions are saved automatically on this device.")
                            .text_center()
                            .px(u.p(12.)),
                    ),
            );
        }

        // Keep each row a direct child so keyboard selection can scroll it
        // into view, while drawing just one rounded group around the list.
        body = body.gap_0().child(
            row()
                .flex_none()
                .mb(u.p(8.))
                .mx(u.p(2.))
                .child(u.text("On this device").font_weight(FontWeight::SEMIBOLD))
                .child(space())
                .when(self.saved.len() > 1, |d| {
                    d.child(u.sub("Most recent first"))
                }),
        );
        for (i, r) in self.saved.iter().enumerate() {
            let when = date(r);
            let entries = count(r);
            let last = i + 1 == self.saved.len();
            let focused = self.focus == Some(Action::Pick(r.id));
            let fill = if focused { u.select() } else { group_fill(u) };
            body = body.child(
                self.control(u, Action::Pick(r.id), r.title.clone(), Some(i + 1), cx)
                    .aria_description(format!("{when}, {entries}"))
                    .aria_selected(focused)
                    .tooltip(u.hint(r.title.clone()))
                    .gap(u.p(12.))
                    .px(u.p(13.))
                    .py(u.p(11.))
                    .rounded_none()
                    .bg(fill)
                    .hover(|d| d.bg(fill.blend(u.active().opacity(0.08))))
                    .border_x_1()
                    .border_color(u.hairline())
                    .when(i == 0, |d| d.rounded_t(u.p(11.)).border_t_1())
                    .when(last, |d| d.rounded_b(u.p(11.)).border_b_1())
                    .when(!last, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(u.p(58.))
                                .right(u.p(13.))
                                .h(px(1.))
                                .bg(u.hairline()),
                        )
                    })
                    .child(session_label(u, &r.title, when))
                    .child(u.sub(entries).flex_none())
                    .child(u.mark("right", 15., u.text_muted)),
            );
        }
        if self.more {
            body = body.child(
                self.control(u, Action::More, "Show more", Some(self.saved.len() + 1), cx)
                    .mt(u.p(8.))
                    .py(u.p(6.))
                    .child(u.label("Show more", 13., u.active())),
            );
        }
        body
    }

    fn setup(&self, u: &Ui, body: Div, cx: &mut Context<ForgeShell>) -> Div {
        let identity = if let Some((id, title)) = &self.selected {
            let metadata = self
                .saved
                .iter()
                .find(|r| r.id == *id)
                .map(|r| format!("{}  ·  {}", date(r), count(r)))
                .unwrap_or_else(|| "Saved on this device".to_owned());
            row()
                .px(u.p(14.))
                .py(u.p(if compact(u) { 7. } else { 11. }))
                .gap(u.p(12.))
                .child(
                    session_label(u, title, metadata)
                        .id("selected-session")
                        .tooltip(u.hint(title.clone())),
                )
                .child(self.button(u, Action::Export, "Export…", false, cx))
        } else {
            self.field_row(u, Action::Title, "Session name")
        };
        let body = body
            .child(
                group(u)
                    .child(identity)
                    .child(rule(u))
                    .child(self.field_row(u, Action::Name, "Display name")),
            )
            .child(
                col()
                    .flex_none()
                    .gap(u.p(if compact(u) { 4. } else { 7. }))
                    .child(
                        u.text("Connection")
                            .font_weight(FontWeight::SEMIBOLD)
                            .ml(u.p(2.)),
                    )
                    .child(group(u).child(self.modes(u, cx))),
            );
        if let Some(mode) = self.mode {
            body.child(note(u, "globe", network(mode)))
                .child(note(u, "lock", "Anyone with the new invite can read and keep all history, including offline messages and files. Share privately. Names are unverified."))
        } else {
            body.child(note(u, "info", "Messages and files save on this device. You can host later to share the entire session."))
        }
    }

    fn joining(&self, u: &Ui, body: Div, cx: &mut Context<ForgeShell>) -> Div {
        let mut identity = group(u).child(self.field_row(u, Action::Name, "Display name"));
        let Some(review) = &self.invitation else {
            return body.child(identity)
                .child(note(u, "link", "Copy a private invite from a host you trust. Wrenna checks the invite offline so you can review it before connecting."));
        };
        let network_name = match review.invite.mode() {
            Mode::Lan => "LAN invite",
            Mode::Internet => "Internet invite",
        };
        identity = identity.child(rule(u)).child(
            row()
                .px(u.p(14.))
                .py(u.p(10.))
                .gap(u.p(10.))
                .child(u.mark("link", 17., u.active()))
                .child(u.text(network_name).font_weight(FontWeight::MEDIUM))
                .child(space())
                .child(self.button(u, Action::Paste, "Replace invite", false, cx)),
        );
        let body = body
            .child(identity)
            .child(note(u, "globe", network(review.invite.mode())));
        if let Some(title) = &review.saved {
            body.child(paragraph(u,format!("Saved here · {title}")).text_color(u.text_primary).font_weight(FontWeight::SEMIBOLD))
                .child(note(u, "lock", "Joining merges this history and shares all local messages and files, including offline additions, with the host and participants. They can keep copies. Names are unverified."))
        } else {
            body.child(note(u, "lock", "Joining saves the group’s history and files here. Everyone in the session can keep your messages, files and display name. Names are unverified."))
        }
    }
}

impl ForgeShell {
    fn current_session(&self, u: &Ui, mut body: Div, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let s = &t.session;
        let live = !s.members.is_empty();
        let title = if s.title.is_empty() {
            "Session".to_owned()
        } else {
            s.title.clone()
        };
        body = body.child(
            group(u)
                .child(
                    row()
                        .gap(u.p(12.))
                        .px(u.p(14.))
                        .py(u.p(11.))
                        .child(
                            session_label(u, &title, format!("{}  ·  As {}", s.label(), s.name))
                                .id("current-session-title")
                                .tooltip(u.hint(format!("{} · {}", title, s.name))),
                        )
                        .when(t.loaded && !s.connected(), |d| {
                            d.child(self.manager.button(u, Action::Export, "Export…", false, cx))
                        }),
                )
                .when(t.loaded && !s.connected(), |d| {
                    d.child(rule(u)).child(
                        row()
                            .px(u.p(14.))
                            .py(u.p(9.))
                            .gap(u.p(10.))
                            .child(u.text("Invite others to this session"))
                            .child(space())
                            .child(self.manager.button(
                                u,
                                Action::Resume,
                                "Host session…",
                                false,
                                cx,
                            )),
                    )
                }),
        );
        if !t.error.is_empty() {
            body = body.child(paragraph(u, t.error.clone()).text_color(u.status_error));
        }
        if s.invite.is_some() {
            body = body.child(note(u, "lock", "Keep the invite private, including in clipboard history. It grants full history and file access until you end hosting. Everyone keeps their local copy."));
        }
        if !live {
            return body.child(paragraph(u, if s.connected() {
                "Waiting for the encrypted connection and history sync."
            } else if t.loaded {
                "Changes save on this device. To rejoin a group, ask the host for a fresh invite."
            } else {
                "No history open. Try a fresh invite or return to local chat."
            }));
        }
        body = body.child(u.sub("Online now  ·  Names are unverified").flex_none());
        for (i, member) in s.members.iter().enumerate() {
            let me = Some(member.id) == s.participant;
            body = body.child(
                row()
                    .flex_none()
                    .gap(u.p(10.))
                    .child(u.dot(7., u.status_success))
                    .child(
                        u.text(member.name.clone())
                            .flex_1()
                            .id(("session-member", i))
                            .tooltip(u.hint(member.name.clone())),
                    )
                    .when(me, |d| d.child(u.sub("You").flex_none()))
                    .when(i == 0, |d| d.child(u.sub("Host").flex_none())),
            );
        }
        body
    }

    pub(in crate::shell) fn session_panel(
        &self,
        u: &Ui,
        panel: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let m = &self.manager;
        let t = &self.team;
        let s = &t.session;
        m.controls.borrow_mut().clear();
        let title = match m.file.as_ref().map(|f| f.op) {
            Some(FileOp::Transfer(Transfer::Attach(..), _)) => "Attach File",
            Some(FileOp::Transfer(Transfer::Save(..), _)) => "Save Attachment",
            Some(FileOp::Archive(Archive::Import)) => "Import Session",
            Some(FileOp::Archive(Archive::Export(_))) => "Export Session",
            None if m.selected.is_some() => "Session Settings",
            None => "Live Sessions",
        };
        let short = compact(u);
        let mut header = row()
            .flex_none()
            .mx(u.p(22.))
            .mt(u.p(if short { 12. } else { 19. }))
            .gap(u.p(11.));
        let title = u
            .label(title, 18., u.text_primary)
            .font_weight(FontWeight::SEMIBOLD);
        if m.file.is_none() && m.selected.is_some() {
            let back = if m.origin == Page::Current {
                "Current"
            } else {
                "Saved"
            };
            header = header
                .child(
                    m.control(u, Action::Previous, format!("Back to {back}"), None, cx)
                        .w(u.p(86. * u.type_scale))
                        .justify_start()
                        .h(u.p(32.))
                        .gap(u.p(3.))
                        .tooltip(u.hint("Back  ·  Esc"))
                        .child(u.mark("left", 18., u.active()))
                        .child(
                            u.label(back, 14., u.active())
                                .font_weight(FontWeight::MEDIUM),
                        ),
                )
                .child(space())
                .child(title)
                .child(space())
                .child(div().w(u.p(86. * u.type_scale)));
        } else {
            let icon = match m.file.as_ref().map(|f| f.op) {
                Some(FileOp::Archive(Archive::Export(_))) => "share",
                Some(FileOp::Archive(Archive::Import)) => "save",
                Some(FileOp::Transfer(..)) => "file",
                None => "team-fill",
            };
            header = header.child(symbol(u, icon)).child(title);
        }
        // Shrink-wrap short pages. Only the middle child may shrink, so both
        // navigation and actions survive a short window or larger type.
        let mut panel = panel
            .w(u.p((u.width - 32.).min(500. * u.type_scale.max(1.))))
            .max_h(u.p((u.height - 44.).min(590. * u.type_scale.max(1.))))
            .rounded(u.p(18.))
            .child(header);
        if !s.connected() && m.file.is_none() && m.selected.is_none() {
            panel = panel.child(
                m.tabs(u, t.location.session.is_some(), cx)
                    .mt(u.p(if short { 10. } else { 16. })),
            );
        }
        let body = col()
            .px(u.p(22.))
            .pt(u.p(if short { 10. } else { 17. }))
            .pb(u.p(if short { 9. } else { 18. }))
            .gap(u.p(if short { 8. } else { 14. }));
        let body = if let Some(file) = &m.file {
            m.file_panel(u, body, file.op, t, cx)
        } else {
            match m.page {
                Page::Saved if m.selected.is_none() => m.library(u, body, cx),
                Page::Saved | Page::New => m.setup(u, body, cx),
                Page::Join => m.joining(u, body, cx),
                Page::Current => self.current_session(u, body, cx),
            }
        };
        panel = panel.child(
            col()
                .relative()
                .overflow_hidden()
                .child(
                    body.id("session-body")
                        .role(Role::Group)
                        .aria_label("Session details")
                        .track_scroll(&m.scroll)
                        .overflow_y_scroll(),
                )
                .child(gpui_component::scroll::Scrollbar::vertical(&m.scroll)),
        );
        if !m.error.is_empty() {
            panel = panel.child(
                paragraph(u, m.error.clone())
                    .id("session-error")
                    .role(Role::Alert)
                    .text_color(u.status_error)
                    .px(u.p(24.))
                    .pb(u.p(10.)),
            );
        }
        if !m.notice.is_empty() {
            panel = panel.child(
                div()
                    .id("archive-notice")
                    .role(Role::Status)
                    .flex_none()
                    .px(u.p(24.))
                    .pb(u.p(10.))
                    .tooltip(u.hint(m.notice.clone()))
                    .child(u.label(m.notice.clone(), 13., u.status_success)),
            );
        }
        let mut footer = row()
            .flex_none()
            .border_t_1()
            .border_color(u.hairline())
            .gap(u.p(9.))
            .px(u.p(22.))
            .py(u.p(if short { 10. } else { 15. }));
        if m.busy {
            return panel.child(
                footer
                    .child(u.sub("Working…"))
                    .child(space())
                    .child(m.button(u, Action::Close, "Close", false, cx)),
            );
        }
        if let Some(file) = &m.file {
            footer = footer.child(space());
            return panel.child(if !m.notice.is_empty() {
                footer.child(m.button(u, Action::Done, "Done", true, cx))
            } else {
                footer
                    .child(m.button(u, Action::Back, "Cancel", false, cx))
                    .child(m.button(
                        u,
                        Action::Confirm,
                        match file.op {
                            FileOp::Archive(Archive::Import) => "Import & merge",
                            FileOp::Archive(Archive::Export(_)) => "Export",
                            FileOp::Transfer(Transfer::Attach(..), _) => "Attach",
                            FileOp::Transfer(Transfer::Save(..), _) => "Save",
                        },
                        true,
                        cx,
                    ))
            });
        }
        if m.page == Page::Current {
            if s.connected() {
                footer = footer.child(m.button(
                    u,
                    Action::Stop,
                    match s.status {
                        Status::Hosting => "End hosting",
                        Status::Connecting => "Cancel connection",
                        _ => "Disconnect",
                    },
                    false,
                    cx,
                ));
            } else if t.location.session.is_some() {
                footer =
                    footer.child(m.button(u, Action::Local, "Return to local chat", false, cx));
            }
            footer = footer.child(space());
            if s.invite.is_some() {
                footer = footer.child(m.button(
                    u,
                    Action::Copy,
                    if t.copied {
                        "Invite copied"
                    } else {
                        "Copy invite"
                    },
                    false,
                    cx,
                ));
            }
            return panel.child(footer.child(m.button(u, Action::Done, "Done", true, cx)));
        }
        if m.page == Page::Saved && m.selected.is_none() {
            footer = footer.child(m.button(u, Action::Import, "Import…", false, cx));
        }
        footer = footer
            .child(space())
            .child(m.button(u, Action::Close, "Cancel", false, cx));
        footer = match m.page {
            Page::Current => unreachable!("current session has a dedicated footer"),
            Page::Saved if m.selected.is_none() => {
                footer.child(m.button(u, Action::Create, "New session", true, cx))
            }
            Page::New | Page::Saved => footer.child(m.button(
                u,
                Action::Open,
                match (m.mode, m.selected.is_some()) {
                    (None, false) => "Create offline",
                    (None, true) => "Open offline",
                    (Some(_), true) => "Host & share history",
                    (Some(_), false) => "Start hosting",
                },
                true,
                cx,
            )),
            Page::Join => match &m.invitation {
                Some(review) => footer.child(m.button(
                    u,
                    Action::Join,
                    if review.saved.is_some() {
                        "Join & share history"
                    } else {
                        "Join session"
                    },
                    true,
                    cx,
                )),
                None => footer.child(m.button(u, Action::Paste, "Paste invite", true, cx)),
            },
        };
        panel.child(footer)
    }
}
