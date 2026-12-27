use super::*;

impl ForgeShell {
    pub(super) fn reply_preview(
        &self,
        u: &Ui,
        original: Option<&Post>,
        sent: Option<Uuid>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut preview = row()
            .min_w_0()
            .gap(u.p(5.))
            .rounded(u.p(8.))
            .bg(u.active().opacity(if u.light() { 0.055 } else { 0.09 }))
            .when(sent.is_some(), |d| d.max_w(u.p(558. * u.type_scale)));
        if let Some(post) = original {
            let id = post.id;
            let name = post.author.split_whitespace().collect::<Vec<_>>().join(" ");
            let label = if sent.is_some() {
                name
            } else {
                format!("Replying to {name}")
            };
            let key = sent.map_or_else(|| "draft-original".into(), |id| format!("original-{id}"));
            preview = preview.child(
                u.hit(key, cx, move |s, _| s.team.reveal_original(id))
                    .min_w_0()
                    .flex_1()
                    .gap(u.p(8.))
                    .px(u.p(9.))
                    .py(u.p(6.))
                    .aria_label(format!("Show original message from {}", post.author))
                    .tooltip(u.hint("Show original message"))
                    .child(u.mark("reply", 15., u.active()))
                    .child(
                        u.label(label, 12.5, u.active())
                            .font_weight(FontWeight::SEMIBOLD)
                            .max_w(gpui::relative(0.48)),
                    )
                    .child(
                        u.sub(
                            if post.text.trim().is_empty()
                                && (self.team.session.files.contains_key(&post.id)
                                    || self.team.session.calls.contains_key(&post.id))
                            {
                                self.team.message_text(post).replace('\n', " · ")
                            } else {
                                post.excerpt()
                            },
                        )
                        .flex_1(),
                    ),
            );
        } else {
            preview = preview.child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(u.p(8.))
                    .px(u.p(9.))
                    .py(u.p(6.))
                    .child(u.icon("reply", 15.))
                    .child(u.sub("Original message unavailable")),
            );
        }
        preview.when(sent.is_none(), |d| {
            d.child(
                action(
                    u,
                    "cancel-reply",
                    "close",
                    "Cancel reply  ·  Esc",
                    cx,
                    |s, _| s.team.set_reply(None),
                )
                .size(u.p(28.)),
            )
        })
    }
    fn team_picker(&self, u: &Ui, target: Target, picker: Picker, cx: &mut Context<Self>) -> Div {
        let mut choices = row()
            .id("team-insert")
            .flex_wrap()
            .flex_none()
            .max_h(u.p(96.))
            .overflow_y_scroll()
            .gap(u.p(4.));
        match picker {
            Picker::Mention => {
                for name in self.team.members() {
                    let text = format!("@{name} ");
                    choices = choices.child(
                        u.hit(format!("mention-{name}"), cx, move |s, _| {
                            s.team.insert(target, text.clone())
                        })
                        .p(u.p(6.))
                        .max_w(u.p(210.))
                        .gap(u.p(5.))
                        .child(avatar(u, name, 19., self.team.sample))
                        .child(u.label(
                            format!("@{name}"),
                            13.,
                            u.active(),
                        )),
                    );
                }
            }
            Picker::Emoji => {
                for symbol in ["🙂", "👍", "❤️", "🎉", "👀", "🙌", "🚀", "✅"] {
                    choices = choices.child(
                        u.hit(format!("emoji-{symbol}"), cx, move |s, _| {
                            s.team.insert(target, symbol.into())
                        })
                        .size(u.p(32.))
                        .justify_center()
                        .text_size(u.p(18.))
                        .child(symbol),
                    );
                }
            }
            Picker::Format => {
                for (label, before, after) in [
                    ("Code block", "\n```code\n", "\n```\n"),
                    ("Quote", "❯ ", "\n"),
                    ("List", "• ", "\n"),
                ] {
                    choices = choices.child(
                        u.hit(format!("format-{label}"), cx, move |s, _| {
                            s.team.drafts.entry(target).or_default().format = Some((before, after));
                            s.team.picker = None;
                            s.team.focus = Some(target);
                        })
                        .p(u.p(6.))
                        .child(u.text(label)),
                    );
                }
            }
            Picker::Attach if self.team.location.session.is_some() => {}
            Picker::Attach => {
                if let Some(tab) = self.workspace.current().filter(|t| !t.scratch)
                    && let Some(root) = self.workspace.root.clone()
                {
                    let path = root.join(&tab.path);
                    choices = choices.child(
                        u.hit("add-current-file", cx, move |s, _| {
                            s.team.attach(target, &root, &path);
                            s.team.picker = None;
                            s.team.focus = Some(target);
                        })
                        .p(u.p(6.))
                        .gap(u.p(6.))
                        .max_w(u.p(210.))
                        .child(u.document(&tab.path, 16.))
                        .child(u.text(tab.name())),
                    );
                }
                choices = choices.child(
                    u.hit("add-other-file", cx, move |s, cx| {
                        s.team.picker = None;
                        s.choose_reference(target, cx)
                    })
                    .p(u.p(6.))
                    .gap(u.p(6.))
                    .child(u.icon("folder", 16.))
                    .child(u.text("Browse…")),
                );
            }
        }
        col()
            .flex_none()
            .mb(u.p(6.))
            .p(u.p(6.))
            .rounded(u.p(10.))
            .bg(u.bg_elevated)
            .border_1()
            .border_color(u.hairline())
            .when(picker == Picker::Attach, |d| {
                d.child(u.sub("Attach a project path only").ml(u.p(6.)))
            })
            .child(choices)
    }
    pub(super) fn team_composer(&self, u: &Ui, target: Target, cx: &mut Context<Self>) -> Div {
        let t = &self.team;
        let thread = target.parent.is_some();
        if thread
            && t.posts
                .iter()
                .any(|p| Some(p.id) == target.parent && p.parent.is_some())
        {
            return row()
                .p(u.p(10.))
                .child(u.sub("Waiting for original message…"));
        }
        if t.location.archive && !thread {
            return row().justify_center().p(u.p(12.)).child(
                u.hit("leave-archive", cx, Self::pick_team)
                    .p(u.p(8.))
                    .child(u.label("Back to project chat", 14., u.active())),
            );
        }
        let Some(d) = t.drafts.get(&target) else {
            return div();
        };
        let Some(input) = d.input.as_ref() else {
            return div();
        };
        let id = if thread { "reply" } else { "post" };
        let ready = t.loaded && !t.sending && t.session.review.is_none() && d.ready(cx);
        let replying = !thread && d.reply_to.is_some();
        let mut frame =
            Self::team_keys(u.composer_frame(replying && t.focused == Some(target)), cx)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, _, cx| {
                        s.team.focus = Some(target);
                        cx.notify();
                    }),
                );
        if !thread && let Some(id) = d.reply_to {
            frame = frame.child(self.reply_preview(u, t.original(id), None, cx));
        }
        if !d.files.is_empty() {
            let mut list = row()
                .id(format!("{id}-files"))
                .flex_wrap()
                .gap(u.p(5.))
                .max_h(u.p(74.))
                .overflow_y_scroll();
            for (i, path) in d.files.iter().enumerate() {
                list = list.child(
                    u.hit(format!("{id}-remove-{i}"), cx, move |s, _| {
                        if let Some(d) = s.team.drafts.get_mut(&target)
                            && i < d.files.len()
                        {
                            d.files.remove(i);
                            s.team.focus = Some(target);
                        }
                    })
                    .aria_label(format!("Remove {}", path.display()))
                    .tooltip(u.hint(format!("Remove {}", path.display())))
                    .gap(u.p(6.))
                    .p(u.p(5.))
                    .bg(u.hover())
                    .child(u.document(path, 16.))
                    .child(u.sub(path.display().to_string()).max_w(u.p(135.)))
                    .child(u.icon("close", 13.)),
                )
            }
            frame = frame.child(list)
        }
        if !d.attachments.is_empty() {
            let mut list = row()
                .id(format!("{id}-attachments"))
                .flex_wrap()
                .gap(u.p(5.))
                .max_h(u.p(80. * u.type_scale))
                .overflow_y_scroll();
            for (i, file) in d.attachments.iter().enumerate() {
                let label = format!("Remove {} · {}", file.name, file_size(file));
                list = list.child(
                    u.hit(format!("{id}-detach-{i}"), cx, move |s, _| {
                        s.team.remove_attachment(target, Some(i));
                    })
                    .role(gpui::Role::Button)
                    .tab_index(0)
                    .focus_visible(|d| d.bg(u.select()))
                    .aria_label(label.clone())
                    .tooltip(u.hint(label))
                    .min_w_0()
                    .max_w_full()
                    .gap(u.p(6.))
                    .px(u.p(7.))
                    .py(u.p(5.))
                    .bg(u.hover())
                    .child(u.mark("file", 16., u.active()))
                    .child(u.text(file.name.clone()).max_w(u.p(140.)))
                    .child(u.sub(file_size(file)).flex_none())
                    .child(u.mark("close", 13., u.ink())),
                );
            }
            frame = frame.child(list);
        }
        let mut toolbar = row().gap(u.p(3.));
        for (picker, icon, tip) in [
            (Picker::Attach, "plus-circle", "Attach a project reference"),
            (Picker::Mention, "at", "Mention a participant"),
            (Picker::Emoji, "smile", "Insert emoji"),
        ] {
            if picker == Picker::Attach && t.location.session.is_some() {
                let full = d.attachments.len() >= forge_sessions::MAX_FILES;
                toolbar = toolbar.child(
                    action(
                        u,
                        format!("{id}-attach"),
                        "attach",
                        if full {
                            "Four files attached · Remove one to add another"
                        } else {
                            "Attach a file · Ctrl U"
                        },
                        cx,
                        move |s, _| s.attach_file(target),
                    )
                    .tab_index(0)
                    .focus_visible(|d| d.bg(u.select()))
                    .when(full || !t.loaded, |d| d.opacity(0.5)),
                );
                continue;
            }
            toolbar = toolbar.child(
                action(u, format!("{id}-{icon}"), icon, tip, cx, move |s, _| {
                    if picker == Picker::Mention && s.team.members().is_empty() {
                        s.team.insert(target, "@".into());
                    } else {
                        s.team.toggle_picker(target, picker);
                    }
                })
                .when(t.picker == Some((target, picker)), |d| d.bg(u.select())),
            );
        }
        toolbar = toolbar
            .child(action(
                u,
                format!("{id}-snippet"),
                "code",
                "Insert the code selected in the editor",
                cx,
                move |s, cx| s.draft_selection(target, cx),
            ))
            .child(
                u.hit(format!("{id}-format"), cx, move |s, _| {
                    s.team.toggle_picker(target, Picker::Format)
                })
                .size(u.p(31.))
                .justify_center()
                .aria_label("Format selection")
                .tooltip(u.hint("Format selection"))
                .when(t.picker == Some((target, Picker::Format)), |d| {
                    d.bg(u.select())
                })
                .child(u.label("Aa", 14.5, u.ink()).font_weight(FontWeight::MEDIUM)),
            )
            .child(space())
            .child(u.send_control(
                if thread { "send-reply" } else { "send-post" },
                ready,
                cx,
                move |s, cx| s.send_team(target, None, cx),
            ));
        let mut parent = col()
            .flex_none()
            .mx(u.p(if thread { 16. } else { 23. }))
            .mt(u.p(8.))
            .mb(u.p(if u.height < 780. { 14. } else { 23. }));
        if let Some((dest, picker)) = t.picker
            && dest == target
        {
            parent = parent.child(self.team_picker(u, target, picker, cx));
        }
        if let Some(previous) = t.unsent.get(&target) {
            parent = parent.child(
                u.hit(format!("unsent-{id}"), cx, move |s, cx| {
                    let keep = s
                        .team
                        .drafts
                        .get(&target)
                        .is_some_and(|d| d.has_content(cx));
                    s.team.restore_unsent(target, keep)
                })
                .p(u.p(6.))
                .gap(u.p(6.))
                .child(u.icon("warning", 16.))
                .child(u.sub(format!("Switch to unsent draft ({})", previous.len()))),
            );
        }
        parent.child(
            frame
                .child(
                    div().min_w_0().text_size(u.p(14.5 * u.type_scale)).child(
                        Textarea::new(input)
                            .appearance(false)
                            .bordered(false)
                            .aria_label(if thread {
                                "Thread message"
                            } else if replying {
                                "Reply in main chat"
                            } else {
                                "Channel message"
                            }),
                    ),
                )
                .child(toolbar),
        )
    }
}
