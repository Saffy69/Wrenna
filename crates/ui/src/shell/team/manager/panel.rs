//! Keep sheet navigation and the primary action visible on short displays.
//! Scroll only the content between them, including permission details.
use super::*;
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
            "LAN only · Direct encrypted connection without relays. The invite includes local addresses. Peers can see each other’s network addresses."
        }
        Mode::Internet => {
            "Internet · Peers may see each other’s addresses. Public n0 relays help connect and may carry encrypted traffic. Operators can see IPs, endpoint IDs, timing and sizes. Availability varies."
        }
    }
}

fn metadata(row: &Summary) -> String {
    let date = chrono::DateTime::from_timestamp_millis(row.updated_at)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%b %-d, %Y · %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "Unknown date".into());
    format!(
        "{date}   ·   {} {}",
        row.count,
        if row.count == 1 { "entry" } else { "entries" }
    )
}

type Button = gpui::Stateful<Div>;

impl Manager {
    // Only controls actually rendered on this page participate in tab order.
    // row is the direct child of the scroll container, if any.
    fn control(
        &self,
        u: &Ui,
        action: Action,
        label: impl Into<SharedString>,
        row: Option<usize>,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        self.controls.borrow_mut().push((action, row));
        u.choice(
            format!("live-{action:?}"),
            Some(gpui::transparent_black()),
            cx,
            move |s, cx| s.session_action(action, cx),
        )
        .role(gpui::Role::Button)
        .aria_label(label.into())
        .hover(|s| s.opacity(0.8))
        .flex_none()
        .justify_center()
        .when(self.focus == Some(action), |d| {
            d.shadow(vec![gpui::BoxShadow {
                color: u.border_focus,
                offset: Default::default(),
                blur_radius: px(0.),
                spread_radius: u.p(2.),
                inset: false,
            }])
        })
    }

    fn button(
        &self,
        u: &Ui,
        action: Action,
        label: &'static str,
        primary: bool,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        let fill = if primary {
            u.color(0x126ed7, 0x0669d5)
        } else {
            u.bg_elevated
        };
        let color = if primary {
            gpui::white()
        } else {
            u.text_primary
        };
        self.control(u, action, label, None, cx)
            .bg(fill)
            .border_1()
            .border_color(u.hairline())
            .px(u.p(13.))
            .h(u.p(34. * u.type_scale))
            .child(u.label(label, 13., color).font_weight(FontWeight::MEDIUM))
    }

    fn segmented(
        &self,
        u: &Ui,
        items: &[(Action, &'static str)],
        selected: Action,
        index: Option<usize>,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        let mut bar = row()
            .flex_none()
            .gap(u.p(3.))
            .p(u.p(3.))
            .rounded(u.p(10.))
            .bg(u.hover());
        for &(action, label) in items {
            let on = selected == action;
            bar = bar.child(
                self.control(u, action, label, index, cx)
                    .flex_1()
                    .min_w_0()
                    .h(u.p(30. * u.type_scale))
                    .aria_selected(on)
                    .when(on, |d| {
                        d.bg(u.selected_row())
                            .when(self.focus != Some(action), |d| d.shadow_sm())
                    })
                    .child(
                        u.label(
                            label,
                            13.,
                            if on { u.text_primary } else { u.text_secondary },
                        )
                        .font_weight(if on {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                    ),
            );
        }
        bar
    }

    fn input(&self, u: &Ui, action: Action, label: &'static str) -> Div {
        let mut field = col()
            .flex_1()
            .gap(u.p(6.))
            .child(u.text(label).font_weight(FontWeight::MEDIUM));
        if let Some(input) = self.field(action) {
            self.controls.borrow_mut().push((action, Some(0)));
            field = field.child(Input::new(input));
        }
        field
    }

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
                .flex_1()
                .child(u.mark("checked", 34., u.status_success))
                .child(u.title("File saved"));
        }
        let (label, detail, title, note) = match op {
            FileOp::Transfer(Transfer::Attach(..), _) => (
                "File to attach",
                "Choose a regular file up to 4 MiB. You can attach four files per message. Forge keeps a copy in this draft until you send or remove it.",
                "Before you send",
                "Everyone in this session can keep the file, even if you send it offline and host later. It will also be included in session exports.",
            ),
            FileOp::Transfer(Transfer::Save(..), _) => (
                "Save as",
                "Choose a new file name and location. Forge never replaces or opens a file.",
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
                "Choose a new file name. Forge adds .forge-session if needed and never replaces an existing file. The session stays saved on this device.",
                "Keep this archive private",
                ARCHIVE_NOTICE,
            ),
        };
        body.child(
            row()
                .flex_none()
                .items_end()
                .gap(u.p(12.))
                .child(self.input(u, Action::Path, label))
                .child(self.button(u, Action::Browse, "Browse…", false, cx)),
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
            col()
                .flex_none()
                .gap(u.p(5.))
                .rounded(u.p(10.))
                .bg(u.hover())
                .p(u.p(14.))
                .child(u.title(title))
                .child(paragraph(u, note)),
        )
    }

    fn library(&self, u: &Ui, mut body: Div, cx: &mut Context<ForgeShell>) -> Div {
        if self.saved.is_empty() && !self.busy && self.error.is_empty() {
            return body.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(u.p(9.))
                    .child(u.tile("chat", 52., u.active()))
                    .child(u.title("No saved sessions yet"))
                    .child(paragraph(
                        u,
                        "Start offline, host a group or join with an invite.",
                    ))
                    .child(paragraph(u, "History saves automatically on this device.")),
            );
        }
        body = body.child(
            u.sub("Saved on this device  ·  Most recent first")
                .flex_none(),
        );
        for (i, r) in self.saved.iter().enumerate() {
            body = body.child(
                self.control(u, Action::Pick(r.id), r.title.clone(), Some(i + 1), cx)
                    .tooltip(u.hint(r.title.clone()))
                    .gap(u.p(12.))
                    .px(u.p(12.))
                    .py(u.p(10.))
                    .border_1()
                    .border_color(u.hairline())
                    .child(u.mark("chat", 21., u.active()))
                    .child(
                        col()
                            .flex_1()
                            .gap(u.p(3.))
                            .child(u.title(r.title.clone()))
                            .child(u.sub(metadata(r))),
                    )
                    .child(u.mark("right", 15., u.text_secondary)),
            );
        }
        if self.more {
            body = body.child(
                self.control(u, Action::More, "Show more", Some(self.saved.len() + 1), cx)
                    .py(u.p(6.))
                    .child(u.label("Show more", 13., u.active())),
            );
        }
        body
    }

    fn setup(&self, u: &Ui, body: Div, cx: &mut Context<ForgeShell>) -> Div {
        let title = if let Some((_, title)) = &self.selected {
            col()
                .flex_1()
                .gap(u.p(5.))
                .child(
                    row().gap(u.p(6.)).child(u.sub("Saved session")).child(
                        self.control(u, Action::Export, "Export session", Some(0), cx)
                            .px(u.p(6.))
                            .py(u.p(3.))
                            .child(u.label("Export…", 13., u.active())),
                    ),
                )
                .child(
                    paragraph(u, title.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(u.text_primary),
                )
        } else {
            self.input(u, Action::Title, "Session name")
        };
        let body = body
            .child(
                row()
                    .items_start()
                    .flex_none()
                    .gap(u.p(14.))
                    .child(title)
                    .child(self.input(u, Action::Name, "Display name")),
            )
            .child(self.segmented(
                u,
                &[
                    (Action::Mode(None), "Offline"),
                    (Action::Mode(Some(Mode::Lan)), "Host on LAN"),
                    (Action::Mode(Some(Mode::Internet)), "Host on Internet"),
                ],
                Action::Mode(self.mode),
                Some(1),
                cx,
            ));
        if let Some(mode) = self.mode {
            body.child(paragraph(u,network(mode)))
                .child(paragraph(u,"Hosting creates a fresh invite. Anyone with it can read and keep the entire history, including offline messages and files. Share privately. Names are unverified.").text_color(u.text_primary))
        } else {
            body.child(paragraph(u, "Work on this device without connecting. Messages and files save locally. You can host later to share the entire session."))
        }
    }

    fn joining(&self, u: &Ui, body: Div, cx: &mut Context<ForgeShell>) -> Div {
        let body = body.child(
            row()
                .flex_none()
                .items_end()
                .gap(u.p(12.))
                .child(self.input(u, Action::Name, "Display name"))
                .child(self.button(
                    u,
                    Action::Paste,
                    if self.invitation.is_some() {
                        "Replace invite"
                    } else {
                        "Paste invite"
                    },
                    false,
                    cx,
                )),
        );
        let Some(review) = &self.invitation else {
            return body.child(paragraph(u,"Copy a private invite from the host, then choose Paste invite to review it here. Forge checks it offline. Only Join starts a connection."));
        };
        let body = body.child(paragraph(u, network(review.invite.mode())));
        if let Some(title) = &review.saved {
            body.child(paragraph(u,format!("Saved here · {title}")).text_color(u.text_primary).font_weight(FontWeight::SEMIBOLD))
                .child(paragraph(u,"Joining merges this history and shares all local messages and files, including offline additions, with the host and participants. They can keep copies. Names are unverified."))
        } else {
            body.child(paragraph(u,"Joining saves the group’s history and files here. Everyone in the session can keep your messages, files and display name. Names are unverified."))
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
            row()
                .flex_none()
                .gap(u.p(12.))
                .child(
                    col()
                        .flex_1()
                        .gap(u.p(4.))
                        .child(
                            u.title(title.clone())
                                .id("current-session-title")
                                .tooltip(u.hint(title)),
                        )
                        .child(
                            u.sub(format!("{}  ·  As {}", s.label(), s.name))
                                .id("current-session-name")
                                .tooltip(u.hint(s.name.clone())),
                        ),
                )
                .when(t.loaded && !s.connected(), |d| {
                    d.child(self.manager.button(u, Action::Export, "Export…", false, cx))
                        .child(
                            self.manager
                                .button(u, Action::Resume, "Host session…", false, cx),
                        )
                }),
        );
        if !t.error.is_empty() {
            body = body.child(paragraph(u, t.error.clone()).text_color(u.status_error));
        }
        if s.invite.is_some() {
            body = body.child(paragraph(u,"Keep the invite private, including in clipboard history. It grants full history and file access until you end hosting. Everyone keeps their local copy."));
        }
        if !live {
            return body.child(paragraph(u, if s.connected() {
                "Waiting for the encrypted connection and history sync."
            } else if t.loaded {
                "Changes save locally. Host with a fresh invite or join with one from the new host."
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
            Some(FileOp::Transfer(Transfer::Attach(..), _)) => "Attach file",
            Some(FileOp::Transfer(Transfer::Save(..), _)) => "Save attachment",
            Some(FileOp::Archive(Archive::Import)) => "Import session",
            Some(FileOp::Archive(Archive::Export(_))) => "Export session",
            None => "Live sessions",
        };
        let mut panel = panel
            .h(u.p((u.height - 48.).min(if m.transferring() { 450. } else { 510. })))
            .child(
                row()
                    .flex_none()
                    .px(u.p(22.))
                    .h(u.p(65.))
                    .gap(u.p(11.))
                    .child(u.mark(
                        if m.transferring() { "file" } else { "team" },
                        24.,
                        u.active(),
                    ))
                    .child(
                        u.label(title, 20., u.text_primary)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(space())
                    .child(
                        m.control(u, Action::Close, "Close", None, cx)
                            .size(u.p(30.))
                            .tooltip(u.hint("Close  ·  Esc"))
                            .child(u.icon("close", 16.)),
                    ),
            );
        if !s.connected() && m.file.is_none() {
            let mut tabs = Vec::new();
            if t.location.session.is_some() {
                tabs.push((Action::Show(Page::Current), "Current"));
            }
            tabs.extend([
                (Action::Show(Page::Saved), "Saved"),
                (Action::Show(Page::New), "New session"),
                (Action::Show(Page::Join), "Join"),
            ]);
            panel = panel.child(div().flex_none().px(u.p(22.)).child(m.segmented(
                u,
                &tabs,
                Action::Show(m.page),
                None,
                cx,
            )));
        }
        let body = col().px(u.p(24.)).py(u.p(18.)).gap(u.p(13.));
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
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    body.id("session-body")
                        .absolute()
                        .inset_0()
                        .track_scroll(&m.scroll)
                        .overflow_y_scroll(),
                )
                .child(gpui_component::scroll::Scrollbar::vertical(&m.scroll)),
        );
        if !m.error.is_empty() {
            panel = panel.child(
                paragraph(u, m.error.clone())
                    .text_color(u.status_error)
                    .px(u.p(24.))
                    .pb(u.p(10.)),
            );
        }
        if !m.notice.is_empty() {
            panel = panel.child(
                div()
                    .id("archive-notice")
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
            .gap(u.p(10.))
            .px(u.p(22.))
            .py(u.p(14.));
        if let Some(file) = &m.file {
            footer = footer.child(space());
            return panel.child(if !m.notice.is_empty() {
                footer.child(m.button(u, Action::Done, "Done", true, cx))
            } else if m.busy {
                footer.child(u.sub("Working…"))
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
        if t.location.session.is_some() && !s.connected() {
            footer = footer.child(m.button(u, Action::Local, "Return to local chat", false, cx));
        }
        footer = footer.child(space());
        if m.busy {
            footer = footer.child(u.sub("Working…"));
        } else {
            footer = match m.page {
                Page::Current => {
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
                    }
                    if s.invite.is_some() {
                        footer.child(m.button(
                            u,
                            Action::Copy,
                            if t.copied {
                                "Invite copied"
                            } else {
                                "Copy invite"
                            },
                            true,
                            cx,
                        ))
                    } else {
                        footer.child(m.button(u, Action::Done, "Done", true, cx))
                    }
                }
                Page::Saved if m.selected.is_none() => footer
                    .child(m.button(u, Action::Import, "Import…", false, cx))
                    .child(m.button(u, Action::Create, "New session", true, cx)),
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
                    None => footer.child(u.sub("Only paste invites from people you trust.")),
                },
            };
        }
        panel.child(footer)
    }
}
