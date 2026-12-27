//! Full-page Assistant navigation. The editor and this page render the same
//! workspace's chat, including any live text input and pending attachments.
use super::*;
use chrono::{Local, NaiveDate};
use stream::{MODES, tool};

fn day_label(day: NaiveDate, today: NaiveDate) -> String {
    match (today - day).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => day.format("%b %-d, %Y").to_string(),
    }
}

impl ForgeShell {
    pub(in crate::shell) fn conversations_sidebar(
        &self,
        u: &Ui,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = u.height < 805.;
        let narrow = width < 220.;
        let pad = u.p(if narrow { 8. } else { 12. });
        let gap = u.p(if narrow { 8. } else { 12. });
        let row_h = u.p(if compact { 29. } else { 31. });
        let book = &self.ui.chats;
        let today = Local::now().date_naive();
        let mut previous = None;
        let mut list = col()
            .id("assistant-recent")
            .track_scroll(&book.rail_scroll)
            .size_full()
            .gap(u.p(3.))
            .overflow_y_scroll();
        for i in book.recent() {
            let chat = &book.items[i];
            let date = chat.updated.date_naive();
            if previous != Some(date) {
                list = list.child(
                    u.label(day_label(date, today), 12., u.text_muted)
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex_none()
                        .ml(pad)
                        .mt(u.p(if compact { 12. } else { 19. }))
                        .mb(u.p(6.)),
                );
                previous = Some(date);
            }
            let name = self.ui.chat_name(i);
            let selected = i == book.current && !book.history;
            let draft = self.ui.chat_draft(i).ready();
            let tip = if chat.sample {
                format!("{name}  ·  Sierra example")
            } else if draft {
                format!("{name}  ·  Unsent draft")
            } else {
                name.clone()
            };
            list = list.child(
                u.choice(
                    format!("recent-{i}"),
                    selected.then(|| u.selected_row()),
                    cx,
                    move |s, _| s.ui.switch_chat(i),
                )
                .aria_selected(selected)
                .aria_label(name.clone())
                .tooltip(u.hint(tip))
                .flex_none()
                .h(row_h)
                .px(pad)
                .gap(gap)
                .child(u.icon(
                    if draft && !chat.sample {
                        "pencil"
                    } else {
                        "chat"
                    },
                    16.,
                ))
                .child(
                    u.label(name, if narrow { 13. } else { 13.5 }, u.text_primary)
                        .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD)),
                ),
            );
        }
        col()
            .flex_1()
            .mx(u.p(11.))
            .mt(u.p(if compact { 8. } else { 11. }))
            .pt(u.p(if compact { 8. } else { 14. }))
            .border_t_1()
            .border_color(u.hairline())
            .child(
                row()
                    .h(u.p(31.))
                    .flex_none()
                    .pl(pad)
                    .pr(u.p(3.))
                    .child(
                        u.label("Conversations", 12., u.text_muted)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(space())
                    .child(tool(
                        u,
                        "compose-conversation",
                        "compose",
                        "New conversation  ·  Ctrl N",
                        cx,
                        |s, _| s.ui.create_chat(),
                    )),
            )
            .child(
                u.hit("new-conversation", cx, |s, _| s.ui.create_chat())
                    .flex_none()
                    .aria_label("New chat")
                    .mt(u.p(4.))
                    .h(row_h)
                    .gap(gap)
                    .px(pad)
                    .child(u.icon("plus", 17.))
                    .child(u.text("New chat")),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(list)
                    .child(gpui_component::scroll::Scrollbar::vertical(
                        &book.rail_scroll,
                    )),
            )
            .child(
                u.choice(
                    "all-conversations",
                    book.history.then(|| u.selected_row()),
                    cx,
                    |s, _| s.toggle_history(),
                )
                .flex_none()
                .h(u.p(35.))
                .my(u.p(if compact { 11. } else { 22. }))
                .gap(gap)
                .px(pad)
                .aria_selected(book.history)
                .tooltip(u.hint("Search conversations  ·  Ctrl F"))
                .child(u.icon("history", 18.))
                .child(
                    u.label(
                        if width < 215. * u.type_scale {
                            "History"
                        } else {
                            "All conversations"
                        },
                        13.5,
                        u.text_secondary,
                    )
                    .font_weight(FontWeight::MEDIUM),
                )
                .child(space())
                .child(u.icon("right", 14.)),
            )
    }

    pub(super) fn toggle_history(&mut self) {
        if self.ui.chats.history {
            self.ui.show_chat();
        } else {
            self.ui.open_chat_history();
        }
    }

    pub(super) fn copy_conversation(&mut self, cx: &mut Context<Self>) {
        let transcript = self.ui.chats.active().transcript();
        if !transcript.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(transcript));
            self.ui.show_chat();
            self.ui.chats.notice = Some("Copied conversation".into());
        }
    }

    fn assistant_tabs(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let mut tabs = row()
            .flex_none()
            .h(u.p(34.))
            .w(u.p(width))
            .p(u.p(3.))
            .gap(u.p(2.))
            .rounded(u.p(10.))
            .bg(if u.light() {
                u.text_primary.opacity(0.075)
            } else {
                u.bg_canvas
            });
        for (i, (name, icon)) in MODES.into_iter().enumerate() {
            let on = self.ui.assistant == i;
            let text = if on { u.text_primary } else { u.text_secondary };
            tabs = tabs.child(
                u.choice(
                    format!("assistant-mode-{i}"),
                    on.then_some(u.bg_elevated),
                    cx,
                    move |s, _| s.ui.assistant_mode(i),
                )
                .aria_selected(on)
                .aria_label(name)
                .tooltip(u.hint(format!("{name}  ·  Cycle with Ctrl Tab")))
                .flex_1()
                .h_full()
                .justify_center()
                .rounded(u.p(7.))
                .when(on, |d| d.shadow_sm())
                .when(width >= 228. * u.type_scale, |d| {
                    d.child(u.label(name, 13., text).font_weight(if on {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }))
                })
                .when(width < 228. * u.type_scale, |d| {
                    d.child(u.icon(icon, 17.).text_color(text))
                }),
            );
        }
        tabs
    }

    fn assistant_toolbar(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let book = &self.ui.chats;
        let chat = book.active();
        let collapsed = self.ui.docks.sidebar.is_none();
        let segment =
            (width - if collapsed { 554. } else { 390. }).clamp(210., 324. * u.type_scale.max(1.));
        let leading = (width - segment) * 0.5 - if collapsed { 133. } else { 20. };
        let project = self.workspace.name();
        let title = self.ui.chat_name(book.current);
        let project_button = u
            .hit("assistant-project", cx, |s, _| {
                s.open(Some(Sheet::Projects))
            })
            .flex_none()
            .px(u.p(5.))
            .gap(u.p(9.))
            .h(u.p(32.))
            .aria_label(format!("Open project · {project}"))
            .tooltip(u.hint(format!("Open project  ·  {project}")))
            .child(self.project_image(u, 23.))
            .when(leading >= 263. * u.type_scale, |d| {
                d.child(
                    u.label(project, 14., u.text_secondary)
                        .max_w(u.p(leading * 0.32))
                        .font_weight(FontWeight::MEDIUM),
                )
            });
        let crumb = row()
            .flex_1()
            .h_full()
            .min_w_0()
            .gap(u.p(6.))
            .when(collapsed, |d| {
                d.child(self.traffic(u, cx))
                    .child(self.sidebar_toggle(u, cx))
                    .child(u.separator().mr(u.p(4.)))
            })
            .child(project_button)
            .child(u.icon("right", 13.).text_color(u.text_muted))
            .child(
                u.hit("assistant-chat-title", cx, |s, _| s.toggle_history())
                    .min_w_0()
                    .px(u.p(5.))
                    .h(u.p(30.))
                    .tooltip(u.hint(format!("Conversations  ·  {title}")))
                    .child(
                        u.label(title, 15., u.text_primary)
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .child(chrome::drag_region());
        let opened = book.menu;
        let actions = row()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(u.p(if width < 760. { 4. } else { 8. }))
            .child(chrome::drag_region())
            .child(
                tool(
                    u,
                    "find-chat",
                    "search",
                    "Search conversations  ·  Ctrl F",
                    cx,
                    |s, _| s.toggle_history(),
                )
                .when(book.history, |d| d.bg(u.select())),
            )
            .child(
                tool(
                    u,
                    "copy-thread",
                    "share",
                    "Copy conversation to clipboard",
                    cx,
                    Self::copy_conversation,
                )
                .when(chat.turns.is_empty(), |d| d.opacity(0.38).cursor_default()),
            )
            .child(tool(
                u,
                "new-thread",
                "compose",
                "New conversation  ·  Ctrl N",
                cx,
                |s, _| s.ui.create_chat(),
            ))
            .child(
                u.button("assistant-more", "more", cx, move |s, _| {
                    s.ui.chats.menu = !opened;
                    s.ui.chats.routes = false;
                })
                .size(u.p(29.))
                .aria_label("More actions")
                .when(!opened, |d| d.tooltip(u.hint("More actions")))
                .when(opened, |d| d.bg(u.hover())),
            );
        row()
            .h(u.p(if u.height < 790. { 54. } else { 62. }))
            .flex_none()
            .px(u.p(16.))
            .bg(u.bg_surface)
            .border_b_1()
            .border_color(u.hairline())
            .rounded_tr(u.corners.top_right)
            .when(collapsed, |d| d.rounded_tl(u.corners.top_left))
            .child(crumb)
            .child(self.assistant_tabs(u, segment, cx))
            .child(actions)
    }

    fn assistant_menu(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let context = if self.ui.chats.context {
            "Hide context"
        } else {
            "Show context"
        };
        let theme = if u.light() {
            "Switch to Charcoal"
        } else {
            "Switch to Ivory"
        };
        let mut menu = col()
            .absolute()
            .top(u.p(if u.height < 790. { 46. } else { 53. }))
            .right(u.p(14.))
            .w(u.p(270. * u.type_scale))
            .bg(u.bg_elevated)
            .shadow_md()
            .border_1()
            .border_color(u.hairline())
            .rounded(u.p(12.))
            .p(u.p(5.))
            .occlude()
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.ui.chats.menu = false;
                cx.notify()
            }));
        for (cmd, name, icon, shortcut) in [
            ("dock.toggle_right", context, "dock", "Ctrl Shift B"),
            ("env.editor", "Return to editor", "editor", "Ctrl 2"),
            ("palette.toggle", "Command palette", "command", "Ctrl K"),
            (
                "theme.toggle",
                theme,
                if u.light() { "moon" } else { "sun" },
                "Ctrl Shift T",
            ),
        ] {
            menu = menu.child(
                u.hit(cmd, cx, move |s, cx| {
                    s.ui.chats.menu = false;
                    s.run_command(cmd, cx);
                })
                .h(u.p(34.))
                .px(u.p(9.))
                .gap(u.p(9.))
                .child(u.icon(icon, 17.))
                .child(u.text(name))
                .child(space())
                .child(u.sub(shortcut)),
            );
        }
        menu
    }

    pub(super) fn assistant_page(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let book = &self.ui.chats;
        let context = book.context;
        let available = width - if context { 255. } else { 0. };
        let body = if book.history {
            row()
                .justify_center()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .child(self.history_view(u, cx).w(u.p(available)).h_full())
        } else if self.ui.assistant != 0 {
            self.assistant_options(u, available, true, cx)
        } else {
            self.stream(u, book.active(), true, available, cx)
        };
        let corners = u.corners;
        col()
            .relative()
            .flex_1()
            .h_full()
            .bg(u.bg_canvas)
            .rounded_tr(corners.top_right)
            .rounded_br(corners.bottom_right)
            .when(self.ui.docks.sidebar.is_none(), |d| {
                d.rounded_tl(corners.top_left)
                    .rounded_bl(corners.bottom_left)
            })
            .child(self.assistant_toolbar(u, width, cx))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(body)
                    .when(context, |d| {
                        d.child(u.separator().h_full())
                            .child(self.inspector(u, cx).rounded_br(corners.bottom_right))
                    }),
            )
            .when(book.menu, |d| d.child(self.assistant_menu(u, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_labels_follow_calendar_days_across_years() {
        let date = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).unwrap();
        let today = date(2026, 1, 1);
        assert_eq!(day_label(today, today), "Today");
        assert_eq!(day_label(date(2025, 12, 31), today), "Yesterday");
        assert_eq!(day_label(date(2025, 12, 30), today), "Dec 30, 2025");
    }
}
