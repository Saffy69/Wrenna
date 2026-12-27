//! Session status and controls inside Collaboration.
use super::*;
use session::{Review, Status};

impl ForgeShell {
    pub(super) fn sessions_link(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let s = &t.session;
        let active = t.location.session.is_some();
        let live = !s.members.is_empty();
        let compact = self.ui.docks.sidebar.unwrap_or_default() < 204. * u.type_scale;
        let status = if compact {
            match s.status {
                Status::Hosting => format!("Hosting · {}", s.members.len()),
                Status::Joined => format!("{} online", s.members.len()),
                Status::Connecting => "Connecting".into(),
                Status::Cancelled => "Cancelled".into(),
                Status::Failed => "Failed".into(),
                Status::Offline => "Offline".into(),
                Status::Disconnected => "Disconnected".into(),
            }
        } else {
            s.label()
        };
        let link = u
            .hit("session-manager", cx, Self::show_sessions)
            .px(u.p(10.))
            .py(u.p(8.))
            .gap(u.p(9.))
            .bg(if active { u.select() } else { u.hover() })
            .tooltip(u.hint("Create, host or join a session"))
            .child(u.mark("team", 18., u.active()))
            .child(
                col()
                    .flex_1()
                    .child(
                        u.label("Live sessions", 13.5, u.active())
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when(active, |d| d.child(u.sub(status))),
            )
            .when(live && !compact, |d| d.child(u.dot(7., u.status_success)))
            .when(!live && !compact, |d| d.child(u.icon("right", 14.)));
        col()
            .flex_none()
            .gap(u.p(3.))
            .mb(u.p(6.))
            .child(link)
            .when(s.invite.is_some(), |d| {
                let warning =
                    "Keep private. Anyone with the invite can read and save all history and files.";
                d.child(
                    u.hit("copy-live-invite", cx, Self::copy_session_invite)
                        .px(u.p(10.))
                        .py(u.p(6.))
                        .gap(u.p(9.))
                        .tooltip(u.hint(warning))
                        .child(u.mark("copy", 17., u.active()))
                        .child(u.label(
                            if t.copied {
                                "Invite copied"
                            } else {
                                "Copy invite"
                            },
                            13.,
                            u.active(),
                        )),
                )
            })
    }

    pub(super) fn active_session_menu(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let s = &self.team.session;
        col()
            .flex_none()
            .gap(u.p(6.))
            .p(u.p(9.))
            .rounded(u.p(10.))
            .bg(u.bg_surface)
            .child(u.title(s.title.clone()))
            .child(u.sub(format!("As {}", s.name)))
            .when(s.connected(), |d| {
                d.child(
                    u.hit("session-stop", cx, Self::disconnect_session)
                        .py(u.p(5.))
                        .child(u.label(
                            match s.status {
                                Status::Hosting => "End hosting",
                                Status::Connecting => "Cancel connection",
                                _ => "Disconnect",
                            },
                            13.,
                            u.active(),
                        )),
                )
            })
            .child(
                u.hit("session-leave", cx, |s, _| s.change_chat_workspace())
                    .py(u.p(5.))
                    .child(u.label(
                        if s.connected() {
                            "Disconnect and leave"
                        } else {
                            "Return to local chat"
                        },
                        13.,
                        u.active(),
                    )),
            )
    }
    pub(super) fn review_bar(&self, u: &Ui, review: &Review, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let kind = if review.post.reaction.is_some() {
            "Reaction"
        } else if review.post.call.is_some() {
            "Meeting invite"
        } else {
            "Message"
        };
        let status = if t.sending {
            "Saving…"
        } else {
            "Unconfirmed"
        };
        row()
            .flex_none()
            .px(u.p(16.))
            .gap(u.p(10.))
            .child(u.sub(format!(
                "{status} · {kind} in #{}",
                ROOMS[review.target.room]
            )))
            .when(t.loaded && !t.sending, |d| {
                d.child(
                    u.hit("retry-session-post", cx, Self::publish_review)
                        .py(u.p(6.))
                        .child(u.label("Retry", 13., u.active())),
                )
                .child(
                    u.hit("edit-session-post", cx, |s, cx| s.team.edit_review(cx))
                        .py(u.p(6.))
                        .tooltip(u.hint(
                            "The original may have arrived. Sending as new may create a duplicate.",
                        ))
                        .child(u.label(
                            if review.post.reaction.is_some() || review.post.call.is_some() {
                                "Dismiss"
                            } else {
                                "Edit as new"
                            },
                            13.,
                            u.active(),
                        )),
                )
            })
    }
}
