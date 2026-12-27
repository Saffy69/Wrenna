//! Invitations are ordinary durable session records. No device, browser or
//! service is touched when opening the preview or rendering received history.
use super::*;

pub(super) fn title(call: Call) -> &'static str {
    if call.audio_only {
        "Jitsi Meet · Audio meeting"
    } else {
        "Jitsi Meet · Video meeting"
    }
}

// Neither message bodies nor imported values can specify a URL or a command.
fn link(call: Call) -> String {
    format!(
        "https://meet.jit.si/Forge-{}#config.startWithVideoMuted={}",
        call.id, call.audio_only
    )
}

#[cfg(target_os = "linux")]
fn browser(desktop: &str) -> Option<&'static str> {
    // Avoid interpreting desktop Exec fields, shell text or $BROWSER. Leave
    // packages with custom launchers (including sandboxed apps) to the OS.
    match desktop.trim() {
        "firefox.desktop" => Some("firefox"),
        "chromium.desktop" => Some("chromium"),
        "chromium-browser.desktop" => Some("chromium-browser"),
        "google-chrome.desktop" => Some("google-chrome"),
        "brave-browser.desktop" => Some("brave-browser"),
        "microsoft-edge.desktop" => Some("microsoft-edge"),
        _ => None,
    }
}

impl Team {
    pub(super) fn preview_call(&mut self, audio_only: bool) {
        self.picker = None;
        self.reacting = None;
        self.meeting = Some(Call {
            id: Uuid::new_v4(),
            audio_only,
        });
    }

    fn can_share_call(&self) -> bool {
        self.loaded
            && self.location.session.is_some()
            && self.room < DIRECT
            && !self.sending
            && self.session.review.is_none()
            && self.session.status != session::Status::Connecting
    }
}

impl ForgeShell {
    pub(in crate::shell::team) fn copy_call(&mut self, call: Call, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(link(call)));
        self.team.copied = false;
        self.team.copied_call = Some(call);
        let epoch = self.team.session.epoch;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.team.session.epoch == epoch && s.team.copied_call == Some(call) {
                    s.team.copied_call = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::shell::team) fn join_call(&mut self, call: Call, cx: &mut Context<Self>) {
        let url = link(call);
        #[cfg(not(target_os = "linux"))]
        cx.open_url(&url);

        #[cfg(target_os = "linux")]
        {
            use async_process::{Command, Stdio};
            let epoch = self.team.session.epoch;
            cx.spawn(async move |this, cx| {
                let default = cx
                    .background_executor()
                    .spawn(async {
                        let output = Command::new("xdg-mime")
                            .env_remove("FORGE_AI_API_KEY")
                            .args(["query", "default", "x-scheme-handler/https"])
                            .output()
                            .await
                            .ok()?;
                        output.status.success().then_some(())?;
                        browser(std::str::from_utf8(&output.stdout).ok()?)
                    })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if s.team.session.epoch != epoch {
                        return;
                    }
                    // A browser may keep running for the lifetime of its window.
                    // async-process reaps it without blocking the UI on exit.
                    let launched = default.is_some_and(|app| {
                        Command::new(app)
                            .env_remove("FORGE_AI_API_KEY")
                            .args(["--new-window", &url])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                            .is_ok()
                    });
                    if !launched {
                        cx.open_url(&url);
                    }
                });
            })
            .detach();
        }
    }

    fn share_call(&mut self, call: Call, cx: &mut Context<Self>) {
        let t = &mut self.team;
        if t.meeting != Some(call) || !t.can_share_call() || self.ui.sheet.is_some() {
            return;
        }
        // Share a standalone invite. Never take text, replies or files from
        // the user's composer. A retry keeps both the post and room IDs.
        let target = t.target(None);
        let post = Post {
            id: Uuid::new_v4(),
            at: chrono::Local::now().timestamp_millis(),
            room: target.room,
            ..Default::default()
        };
        t.switch(target.room);
        self.send_session(target, post, None, Some(call), cx);
    }

    pub(super) fn call_card(&self, u: &Ui, call: Call, key: String, cx: &mut Context<Self>) -> Div {
        let tint = if call.audio_only {
            u.status_success
        } else {
            u.violet()
        };
        let icon = if call.audio_only { "phone" } else { "video" };
        let copied = self.team.copied_call == Some(call);
        u.card()
            .min_w_0()
            .max_w(u.p(370. * u.type_scale))
            .p(u.p(12.))
            .gap(u.p(8.))
            .child(
                row().gap(u.p(9.)).child(u.mark(icon, 23., tint)).child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(u.text(title(call)).font_weight(FontWeight::SEMIBOLD))
                        .child(u.sub(format!("meet.jit.si  ·  {}", &call.id.to_string()[..8]))),
                ),
            )
            .child(
                div()
                    .text_size(u.p(12.5 * u.type_scale))
                    .text_color(u.text_secondary)
                    .child("External meeting. A moderator may need to sign in."),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(u.p(4.))
                    .child(
                        u.hit(format!("{key}-join"), cx, move |s, cx| {
                            s.join_call(call, cx)
                        })
                        .tab_index(0)
                        .role(gpui::Role::Button)
                        .aria_label("Join in browser at meet.jit.si")
                        .focus_visible(|d| d.border_color(u.border_focus))
                        .border_1()
                        .border_color(u.hairline())
                        .px(u.p(9.))
                        .py(u.p(7.))
                        .gap(u.p(6.))
                        .bg(u.active().opacity(0.12))
                        .child(u.mark("diagonal", 15., u.active()))
                        .child(
                            u.label("Join in browser", 13., u.active())
                                .font_weight(FontWeight::MEDIUM),
                        ),
                    )
                    .child(
                        u.hit(format!("{key}-copy"), cx, move |s, cx| {
                            s.copy_call(call, cx)
                        })
                        .tab_index(0)
                        .role(gpui::Role::Button)
                        .aria_label("Copy meeting link")
                        .focus_visible(|d| d.bg(u.select()))
                        .px(u.p(9.))
                        .py(u.p(7.))
                        .gap(u.p(6.))
                        .child(u.mark(if copied { "checked" } else { "copy" }, 15., u.ink()))
                        .child(u.text(if copied {
                            "Copied"
                        } else {
                            "Copy link"
                        })),
                    ),
            )
    }

    pub(super) fn session_lobby(&self, u: &Ui, call: Call, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let mut modes = row()
            .gap(u.p(4.))
            .p(u.p(3.))
            .rounded(u.p(10.))
            .bg(u.hover());
        for (audio_only, icon, label) in [(true, "phone", "Audio"), (false, "video", "Video")] {
            let active = call.audio_only == audio_only;
            modes = modes.child(
                u.choice(
                    format!("choose-{icon}"),
                    active.then(|| u.select()),
                    cx,
                    move |s, _| {
                        s.team.meeting = Some(Call { audio_only, ..call });
                    },
                )
                .tab_index(0)
                .role(gpui::Role::Button)
                .aria_label(label)
                .aria_selected(active)
                .focus_visible(|d| d.border_color(u.border_focus))
                .border_1()
                .border_color(gpui::transparent_black())
                .flex_1()
                .justify_center()
                .gap(u.p(8.))
                .py(u.p(8.))
                .child(u.icon(icon, 17.))
                .child(u.text(label)),
            );
        }
        let destination = if t.session.connected() {
            "Share in"
        } else {
            "Save to"
        };
        let label = format!("{destination} #{}", ROOMS[t.room]);
        let body = col().flex_none().w_full().max_w(u.p(370. * u.type_scale)).gap(u.p(14.))
            .child(u.label("New meeting", 23., u.text_primary).font_weight(FontWeight::SEMIBOLD))
            .child(modes)
            .child(self.call_card(u, call, "lobby".into(), cx))
            .child(div().text_size(u.p(13.5 * u.type_scale)).text_color(u.text_secondary)
                .child("Jitsi handles camera, microphone and screen sharing in your browser. Anyone with the link can try to join. Shared links stay in session history and exports."))
            .when(t.can_share_call(), |d| d.child(
                u.hit("share-call", cx, move |s, cx| s.share_call(call, cx))
                    .tab_index(0).role(gpui::Role::Button).aria_label(label.clone())
                    .focus_visible(|d| d.border_color(u.border_focus))
                    .border_1().border_color(u.hairline())
                    .py(u.p(10.)).gap(u.p(9.)).justify_center().bg(u.active().opacity(0.16))
                    .child(u.mark("chat", 17., u.active()))
                    .child(u.label(label, 14., u.active()).font_weight(FontWeight::SEMIBOLD))))
            .when(!t.can_share_call(), |d| d.child(u.sub("Sharing unavailable while delivery is pending.")))
            .child(u.hit("back-chat", cx, |s, _| s.team.meeting = None)
                .tab_index(0).role(gpui::Role::Button).aria_label("Back to messages")
                .focus_visible(|d| d.bg(u.select()))
                .justify_center().p(u.p(8.)).child(u.sub("Back to messages  ·  Esc")));
        col().flex_1().min_h_0().child(
            col()
                .id("meeting-preview")
                .overflow_y_scroll()
                .size_full()
                .items_center()
                .px(u.p(18.))
                .py(u.p(20.))
                .child(space())
                .child(body)
                .child(space()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_does_not_consume_a_draft_or_reuse_a_room() {
        let mut team = Team::default();
        let target = team.target(None);
        team.insert(target, "Unsent".into());
        team.preview_call(true);
        let audio = team.meeting.unwrap();
        assert!(audio.audio_only);
        assert_eq!(audio.id.get_version(), Some(uuid::Version::Random));
        assert!(team.dismiss());
        team.preview_call(false);
        let video = team.meeting.unwrap();
        assert!(!video.audio_only);
        assert_ne!(video.id, audio.id);
        assert_eq!(team.drafts[&target].insert.as_deref(), Some("Unsent"));
        assert!(!team.can_share_call());
        team.location.session = Some(Uuid::new_v4());
        team.loaded = true;
        assert!(team.can_share_call());
        team.session.status = session::Status::Connecting;
        assert!(!team.can_share_call());
    }

    #[test]
    fn only_uuid_and_video_preference_reach_jitsi() {
        let id = Uuid::new_v4();
        for audio_only in [true, false] {
            let call = Call { id, audio_only };
            assert_eq!(
                link(call),
                format!("https://meet.jit.si/Forge-{id}#config.startWithVideoMuted={audio_only}")
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn unknown_handlers_are_left_to_the_desktop() {
        assert_eq!(browser("firefox.desktop\n"), Some("firefox"));
        for id in [
            "custom.desktop",
            "/tmp/firefox.desktop",
            "firefox.desktop --flag",
            "org.mozilla.firefox.desktop",
        ] {
            assert_eq!(browser(id), None);
        }
    }
}
