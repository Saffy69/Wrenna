use super::*;

impl ForgeShell {
    pub(super) fn scroll_shortcuts(&self, key: &str) -> bool {
        let scroll = &self.ui.shortcut_scroll;
        let page = scroll.bounds().size.height * 0.88;
        let mut offset = scroll.offset();
        let bottom = -scroll.max_offset().y;
        offset.y = match key {
            "up" => offset.y + px(40.),
            "down" => offset.y - px(40.),
            "pageup" => offset.y + page,
            "pagedown" => offset.y - page,
            "home" => px(0.),
            "end" => bottom,
            _ => return false,
        }
        .clamp(bottom, px(0.));
        scroll.set_offset(offset);
        true
    }

    fn shortcut_row(&self, u: &Ui, index: usize, cx: &mut Context<Self>) -> Div {
        let (id, title, default) = keyboard::ACTIONS[index];
        let keys = &self.ui.keyboard;
        let selected = self.ui.selected == index;
        let recording = selected && keys.recording;
        let custom = keys.shortcut(id);
        let os = cx.platform_info().os;
        let binding = if recording {
            "Press keys…".into()
        } else if let Some(chord) = custom {
            keyboard::display(chord, os)
        } else {
            "Add".into()
        };
        let label = format!("{title} · {binding}");
        let button = u
            .choice(
                format!("record-{id}"),
                recording.then_some(u.select()),
                cx,
                move |s, _| {
                    if recording {
                        s.ui.keyboard.recording = false;
                        s.ui.keyboard.error = None;
                    } else {
                        s.begin_recording(index);
                    }
                },
            )
            .aria_label(label)
            .aria_selected(recording)
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(u.p(9.))
            .px(u.p(10.))
            .child(u.text(title).flex_1().min_w_0().text_ellipsis())
            .child(u.sub(keyboard::display(default, os)))
            .child(
                row()
                    .flex_none()
                    .min_w(u.p(if u.type_scale > 1.1 { 130. } else { 110. }))
                    .justify_center()
                    .gap(u.p(5.))
                    .px(u.p(7.))
                    .py(u.p(4.))
                    .rounded(u.p(6.))
                    .when(recording, |d| d.bg(u.bg_surface))
                    .when(custom.is_some() && !recording, |d| d.bg(u.select()))
                    .when(custom.is_none() && !recording, |r| {
                        r.child(u.mark("plus", 13., u.text_secondary))
                    })
                    .child(
                        u.label(
                            binding,
                            12.,
                            if recording || custom.is_some() {
                                u.active()
                            } else {
                                u.text_secondary
                            },
                        )
                        .font_weight(FontWeight::MEDIUM),
                    ),
            );
        row()
            .flex_none()
            .h(u.p(42.))
            .rounded(u.p(8.))
            .when(selected && !recording, |r| r.bg(u.hover()))
            .child(button)
            .child(div().flex_none().w(u.p(32.)).when(custom.is_some(), |d| {
                d.child(
                    u.button(format!("reset-{id}"), "close", cx, move |s, _| {
                        s.ui.selected = index;
                        s.assign_shortcut(index, None);
                    })
                    .aria_label(format!("Remove custom shortcut for {title}"))
                    .tooltip(u.hint("Remove custom shortcut")),
                )
            }))
    }

    pub(super) fn shortcut_list(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let scroll = &self.ui.shortcut_scroll;
        let keys = &self.ui.keyboard;
        let custom = keys.customize;
        let vim = keys.prefs.preset == forge_storage::Keymap::Vim;
        let mut tabs = row().rounded(u.p(9.)).p(u.p(3.)).bg(u.hover());
        for (edit, label) in [(false, "Reference"), (true, "Customize")] {
            let active = edit == custom;
            tabs = tabs.child(
                u.choice(
                    format!("keys-{label}"),
                    active.then_some(u.bg_elevated),
                    cx,
                    move |s, _| s.customize_shortcuts(edit),
                )
                .aria_label(label)
                .aria_selected(active)
                .rounded(u.p(7.))
                .px(u.p(14.))
                .h(u.p(27.))
                .when(active, |d| d.shadow_sm())
                .child(
                    u.label(
                        label,
                        12.5,
                        if active {
                            u.text_primary
                        } else {
                            u.text_secondary
                        },
                    )
                    .font_weight(FontWeight::MEDIUM),
                ),
            );
        }
        let mut list = col()
            .id("shortcut-list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .p(u.p(if custom { 10. } else { 17. }));
        if custom {
            for i in 0..keyboard::ACTIONS.len() {
                list = list.child(self.shortcut_row(u, i, cx));
            }
        } else {
            list = list.child(u.shortcuts(vim, &keys.prefs.custom, cx.platform_info().os));
        }
        let hint = if keys.recording {
            keys.error
                .as_deref()
                .unwrap_or("Press a shortcut to save it")
        } else if custom {
            "↑ ↓   Select      Enter   Record      ⌫   Remove"
        } else {
            "↑ ↓   Scroll      Tab   Customize"
        };
        col()
            .h(u.p((u.height - 170.).min(692.)))
            .child(
                row()
                    .flex_none()
                    .px(u.p(18.))
                    .py(u.p(10.))
                    .gap(u.p(7.))
                    .child(u.icon("keyboard", 18.))
                    .child(u.sub(if vim { "Vim / Neovim" } else { "VS Code" }))
                    .child(space())
                    .child(tabs),
            )
            .when(custom, |d| {
                d.child(
                    row()
                        .flex_none()
                        .px(u.p(20.))
                        .pb(u.p(10.))
                        .child(u.sub("Add a shortcut to both presets. The original stays active.")),
                )
            })
            .child(u.line())
            .child(
                div()
                    .flex_1()
                    .relative()
                    .min_h_0()
                    .overflow_hidden()
                    .child(list)
                    .child(gpui_component::scroll::Scrollbar::vertical(scroll)),
            )
            .child(u.line())
            .child(
                row()
                    .flex_none()
                    .h(u.p(38.))
                    .px(u.p(18.))
                    .gap(u.p(7.))
                    .child(
                        u.sub(hint.to_owned())
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .when(keys.error.is_some(), |s| s.text_color(u.status_error)),
                    )
                    .child(u.sub(if keys.recording {
                        "Esc   Cancel"
                    } else {
                        "Esc   Close"
                    })),
            )
    }
}

impl Ui {
    fn shortcuts(
        &self,
        vim: bool,
        custom: &[forge_storage::KeybindingEntry],
        os: gpui::OperatingSystem,
    ) -> Div {
        type Group<'a> = (&'static str, &'a [(&'static str, &'static str)]);
        let groups: &[Group] = &[
            (
                "Vim / Neovim",
                &[
                    ("Insert before or after", "i / a"),
                    ("Insert at first text or line end", "I / A"),
                    ("New line below or above", "o / O"),
                    ("Normal mode", "Esc"),
                    ("Move left, down, up, right", "h j k l"),
                    ("Word forward, back, end", "w b e"),
                    ("Line start, first text, end", "0 ^ $"),
                    ("First or last line", "gg / G"),
                    ("Visual or line selection", "v / V"),
                    ("Delete, change, yank line", "dd / cc / yy"),
                    ("Delete character", "x"),
                    ("Paste after or before", "p / P"),
                    ("Undo or redo", "u / Ctrl R"),
                    ("Find", "/"),
                    ("Save, close, save and close", ":w / :q / :wq"),
                ],
            ),
            (
                "Navigate",
                &[
                    ("Commands and files", "Ctrl K"),
                    ("Open project", "Ctrl O"),
                    ("Find a file", "Ctrl P"),
                    ("Open tabs", "Ctrl Shift E"),
                    ("Find a symbol", "Ctrl Shift O"),
                    ("Search saved files", "Ctrl Shift F"),
                    ("Back or forward", "Alt ← / →"),
                    ("Go to line and column", "Ctrl G"),
                ],
            ),
            (
                "Workspace",
                &[
                    ("Mission Control", "Ctrl 1"),
                    ("Editor", "Ctrl 2"),
                    ("Assistant", "Ctrl 3"),
                    ("Collaboration", "Ctrl 4"),
                    ("Model Cockpit", "Ctrl 5"),
                    ("Extensions", "Ctrl 6"),
                    ("Settings", "Ctrl ,"),
                    ("Switch theme", "Ctrl Shift T"),
                    ("Toggle glass", "Ctrl Shift G"),
                    ("Toggle sidebar", "Ctrl B"),
                    ("Toggle inspector", "Ctrl Shift B"),
                    ("Toggle terminal", "Ctrl J / Ctrl `"),
                    ("Split editor", "Ctrl \\"),
                    ("Full screen", "F11"),
                ],
            ),
            (
                "Assistant",
                &[
                    ("New conversation", "Ctrl N"),
                    ("Search conversations", "Ctrl F"),
                    ("Next section", "Ctrl Tab"),
                    ("Previous section", "Ctrl Shift Tab"),
                    ("Select a setting", "↑ / ↓"),
                    ("Change a setting", "Space / Enter"),
                    ("Return to Chat", "Esc"),
                    ("Attach an open tab", "Alt F"),
                    ("Toggle suggested edit", "Alt E"),
                    ("Include prior exchange in review", "Alt H"),
                    ("Confirm request", "Ctrl Enter"),
                    ("Stop current request", "Alt S"),
                    ("Refresh or cancel model list", "Ctrl R"),
                    ("Apply suggested edit", "Ctrl Alt A"),
                    ("Undo unsaved edit", "Ctrl Alt Z"),
                    ("Discard or restore suggestion", "Ctrl Alt D / R"),
                    ("Copy patch", "Ctrl Alt C"),
                    ("Open suggested file", "Ctrl Alt O"),
                ],
            ),
            (
                "Collaboration",
                &[
                    ("Next or previous room", "Ctrl Tab / Ctrl Shift Tab"),
                    ("Focus main chat", "Ctrl N"),
                    ("Quote latest or earlier message", "Ctrl Shift R"),
                    ("Send or add a line", "Enter / Shift Enter"),
                    ("Search messages", "Ctrl F"),
                    ("Select matching message", "↑ / ↓"),
                    ("Open matching thread", "Enter"),
                    ("Show or hide thread", "Ctrl R"),
                    ("Cancel quote, close panel or clear filter", "Esc"),
                ],
            ),
            (
                "Extensions",
                &[
                    ("Search catalog", "Ctrl F"),
                    ("Filter extensions", "Alt F"),
                    ("Refresh from GitHub", "Ctrl R"),
                    ("Catalog actions", "Alt M"),
                    ("Select listing or group", "↑ / ↓"),
                    ("Collapse or expand", "← / →"),
                    ("Manage selection", "Enter"),
                    ("Next or previous tab", "Ctrl Tab / Ctrl Shift Tab"),
                    ("Move through details", "Tab / Shift Tab"),
                    ("Activate detail", "Space / Enter"),
                    ("Scroll details", "Page Up / Down"),
                    ("Back or forward", "Alt ← / →"),
                    ("Show or hide catalog", "Ctrl B"),
                    ("Clear search and filters", "Esc"),
                ],
            ),
            (
                "Editor",
                &[
                    ("New scratch tab", "Ctrl N"),
                    ("Save", "Ctrl S"),
                    ("Save as", "Ctrl Shift S"),
                    (
                        "Reload clean file",
                        if vim { "Insert · Ctrl R" } else { "Ctrl R" },
                    ),
                    ("Close tab", "Ctrl W"),
                    ("Next tab", "Ctrl Tab"),
                    ("Previous tab", "Ctrl Shift Tab"),
                    ("Find", "Ctrl F"),
                    ("Replace", "Ctrl H"),
                    ("Suggestions and snippets", "Ctrl Space"),
                    ("Select next match", "Ctrl D"),
                    (
                        "Duplicate line",
                        if vim {
                            "Ctrl Shift D"
                        } else {
                            "Ctrl Shift D / Alt Shift ↑ ↓"
                        },
                    ),
                    ("Delete line", if vim { "dd" } else { "Ctrl Shift K" }),
                    ("Undo or redo", "Ctrl Z / Y"),
                    ("Toggle comment", "Ctrl /"),
                    ("Format document", "Alt Shift F"),
                    ("Wrap long lines", "Alt Z"),
                    ("Text size or image zoom", "Ctrl + / −"),
                    ("Reset size or fit image", "Ctrl 0"),
                ],
            ),
        ];
        let mut content = col().flex_none().gap(self.p(8.));
        if !custom.is_empty() {
            content = content.child(self.title("Custom shortcuts"));
            let mut block = self.card().p(self.p(10.)).gap(self.p(8.));
            for entry in custom {
                if let Some((_, title, _)) =
                    keyboard::ACTIONS.iter().find(|a| a.0 == entry.command_id)
                {
                    block = block.child(
                        row()
                            .child(self.text(*title))
                            .child(space())
                            .child(self.sub(keyboard::display(&entry.chord, os))),
                    );
                }
            }
            content = content.child(block);
        }
        for (i, &(title, rows)) in groups.iter().skip(usize::from(!vim)).enumerate() {
            content = content.child(self.title(title).mt(self.p(if i == 0 { 0. } else { 10. })));
            let mut group = self.card().p(self.p(5.));
            for (j, &(label, keys)) in rows.iter().enumerate() {
                group = group.child(
                    row()
                        .py(self.p(7.))
                        .px(self.p(10.))
                        .flex_none()
                        .when(j > 0, |r| r.border_t_1().border_color(self.hairline()))
                        .child(self.text(label))
                        .child(space())
                        .child(
                            self.label(keys, 12., self.ink())
                                .font_weight(FontWeight::MEDIUM)
                                .px(self.p(7.))
                                .py(self.p(2.))
                                .rounded(self.p(5.))
                                .bg(self.hover()),
                        ),
                );
            }
            content = content.child(group);
        }
        content
    }
}
