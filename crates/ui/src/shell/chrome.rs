use super::*;
use std::sync::atomic::Ordering;

pub(super) fn history_key(key: &gpui::Keystroke, os: gpui::OperatingSystem) -> Option<bool> {
    let m = key.modifiers;
    // Option+Arrow moves by word on macOS.
    if !m.alt || m.shift || m.platform || (os == gpui::OperatingSystem::Mac && !m.control) {
        return None;
    }
    match key.key.as_str() {
        "left" => Some(true),
        "right" => Some(false),
        _ => None,
    }
}

pub(super) const NAV: [(&str, &str, View, &str); 5] = [
    (
        "home",
        "Mission Control",
        View::MissionControl,
        "env.mission_control",
    ),
    ("editor", "Editor", View::Editor, "env.editor"),
    ("ai", "Assistant", View::Ai, "env.ai"),
    (
        "team",
        "Collaboration",
        View::Collaboration,
        "env.collaboration",
    ),
    (
        "extensions",
        "Extensions",
        View::Extensions,
        "env.extensions",
    ),
];

pub(super) fn drag_region() -> Div {
    let region = div().flex_1().h_full();
    if cfg!(target_os = "windows") {
        return region.window_control_area(gpui::WindowControlArea::Drag);
    }
    region.on_mouse_down(MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.zoom_window()
        } else {
            window.start_window_move()
        }
    })
}

impl ForgeShell {
    pub(super) fn header_jump(&mut self, back: bool, cx: &mut Context<Self>) {
        let editing = self.ui.last_view == Some(View::Editor) && self.ui.browser.is_none();
        if !back || editing {
            if !self.workspace.can_navigate(back) {
                return;
            }
            let editor = self.workspace.current().and_then(|tab| tab.state.as_ref());
            let here = editor.map(|state| state.read(cx).cursor_position());
            let jump = self
                .workspace
                .navigate(back, here.map(|at| (at.line, at.character)));
            if jump.is_some() {
                self.ui.jump = jump;
            }
        }
        self.run_command("env.editor", cx);
    }

    pub(super) fn traffic(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let mut dots = row().flex_none().gap(u.p(8.)).group("traffic");
        for (i, (color, icon, title)) in [
            (0xff6059, "close", "Close window"),
            (0xfebc2e, "minus", "Minimize window"),
            (0x28c941, "expand", "Maximize or restore window"),
        ]
        .into_iter()
        .enumerate()
        {
            dots = dots.child(
                row()
                    .id(("window", i))
                    .size(u.p(12.5))
                    .rounded_full()
                    .bg(rgb(color))
                    .justify_center()
                    .role(gpui::Role::Button)
                    .aria_label(title)
                    .cursor_pointer()
                    // On Windows zoom_window only maximizes. A native Max
                    // hit target also restores and supports Snap Layouts.
                    .when(cfg!(target_os = "windows") && i == 2, |d| {
                        d.window_control_area(gpui::WindowControlArea::Max)
                    })
                    .child(
                        u.icon(icon, 10.)
                            .text_color(rgb(0x38250b))
                            .opacity(0.)
                            .group_hover("traffic", |s| s.opacity(0.7)),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| match i {
                        0 => {
                            if s.allow_close(cx) {
                                cx.quit()
                            }
                        }
                        1 => w.minimize_window(),
                        _ if w.is_fullscreen() => w.toggle_fullscreen(),
                        _ if cfg!(target_os = "windows") => (),
                        _ => w.zoom_window(),
                    })),
            )
        }
        dots
    }

    pub(super) fn sidebar_toggle(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let toggle = u
            .button("toggle-sidebar", "sidebar", cx, |s, cx| {
                s.run_command("dock.toggle_left", cx)
            })
            .aria_label("Toggle sidebar")
            .tooltip(u.hint("Toggle sidebar  ·  Ctrl B"));
        let mut controls = row().flex_none().gap(u.p(3.)).child(toggle);
        if (self.ui.docks.sidebar.is_none() || self.ui.last_view == Some(View::Extensions))
            && let Some(label) = self.agent_review_label()
        {
            let wide = u.width > 1060. && self.ui.last_view != Some(View::Extensions);
            controls = controls.child(
                u.hit("return-to-agent", cx, |s, cx| s.run_command("env.ai", cx))
                    .aria_label(label)
                    .tooltip(u.hint(label))
                    .h(u.p(28.))
                    .px(u.p(7.))
                    .gap(u.p(5.))
                    .bg(u.active().opacity(0.12))
                    .child(u.icon("ai", 16.).text_color(u.active()))
                    .when(wide, |d| {
                        d.child(
                            u.label("Review", 12., u.active())
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                    }),
            );
        }
        controls
    }

    pub(super) fn git_status(&mut self, cx: &mut Context<Self>) {
        if self.workspace.root.is_some() {
            self.open(Some(Sheet::GitStatus));
            self.refresh_git(cx)
        } else {
            self.open(Some(Sheet::Projects))
        }
    }

    pub(super) fn branch_name(&self) -> String {
        if self.workspace.root.is_none() {
            "Open folder".into()
        } else if self.project.branch.is_empty() {
            "Git".into()
        } else {
            self.project.branch.clone()
        }
    }

    pub(super) fn run_or_stop(&mut self, _cx: &mut Context<Self>) {
        if let Some(stop) = &self.project.running {
            stop.store(true, Ordering::Relaxed);
        } else if self.workspace.root.is_some() {
            self.open(Some(Sheet::Run));
        } else {
            self.open(Some(Sheet::Projects));
        }
    }

    pub(super) fn page_toolbar(&self, u: &Ui, height: f32, cx: &mut Context<Self>) -> Div {
        self.pane_toolbar(u, height, true, cx)
    }
    pub(super) fn pane_toolbar(
        &self,
        u: &Ui,
        height: f32,
        leading: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let collapsed = leading && self.ui.docks.sidebar.is_none();
        row()
            .flex_none()
            .h(u.p(height))
            .gap(u.p(5.))
            .px(u.p(16.))
            .bg(u.bg_surface)
            .border_b_1()
            .border_color(u.hairline())
            .rounded_tr(u.corners.top_right)
            .when(collapsed, |d| {
                d.rounded_tl(u.corners.top_left)
                    .child(self.traffic(u, cx))
                    .child(self.sidebar_toggle(u, cx))
                    .child(u.separator().mr(u.p(7.)))
            })
    }

    pub(super) fn header(&self, u: &Ui, layout: HeaderLayout, cx: &mut Context<Self>) -> Div {
        let HeaderLayout {
            available,
            sidebar,
            right,
            bottom,
            editor,
        } = layout;
        let wide = available >= 1000.;
        let medium = available >= 810.;
        let running = self.project.running.is_some();
        let mut leading = row().flex_1().min_w_0().h_full().gap(u.p(3.));
        if !sidebar {
            leading = leading
                .child(self.traffic(u, cx))
                .child(u.separator().mx(u.p(6.)))
                .child(self.sidebar_toggle(u, cx));
        }
        if (sidebar && medium) || available > 1130. {
            let modifier = if cx.platform_info().os == gpui::OperatingSystem::Mac {
                "Ctrl ⌥"
            } else {
                "Alt"
            };
            for (back, icon, label, arrow) in [
                (
                    true,
                    "left",
                    if editor { "Back" } else { "Back to editor" },
                    "←",
                ),
                (false, "right", "Forward", "→"),
            ] {
                let title = format!("{label}  ·  {modifier} {arrow}");
                let enabled = self.workspace.can_navigate(back) || (back && !editor);
                leading = leading.child(
                    u.button(format!("jump-{icon}"), icon, cx, move |s, cx| {
                        if enabled {
                            s.header_jump(back, cx);
                        }
                    })
                    .size(u.p(30.))
                    .aria_label(title.clone())
                    .tooltip(u.hint(title))
                    .when(!enabled, |d| d.opacity(0.42).cursor_default()),
                );
            }
        }
        leading = leading.child(
            u.hit("project-switch", cx, |s, _| s.open(Some(Sheet::Projects)))
                .px(u.p(7.))
                .h(u.p(34.))
                .gap(u.p(7.))
                .min_w_0()
                .max_w(u.p(if wide { 189. } else { 145. }))
                .aria_label("Switch projects")
                .tooltip(u.hint(format!(
                    "{}  ·  Switch projects  ·  Ctrl O",
                    self.workspace.name()
                )))
                .child(self.project_image(u, 22.))
                .child(
                    u.label(self.workspace.name(), 14., u.text_primary)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(u.icon("down", 11.)),
        );
        if available >= if sidebar { 906. } else { 1170. } {
            leading = leading.child(u.separator().mx(u.p(6.))).child(
                u.hit("branch-picker", cx, Self::git_status)
                    .gap(u.p(6.))
                    .px(u.p(6.))
                    .h(u.p(30.))
                    .min_w_0()
                    .tooltip(u.hint(format!("{}  ·  Source control", self.branch_name())))
                    .child(u.icon("branch", 16.))
                    .child(u.sub(self.branch_name()).max_w(u.p(113.)))
                    .child(u.icon("down", 11.)),
            );
        }
        let mut trailing = row()
            .h_full()
            .flex_1()
            .min_w_0()
            .justify_end()
            .gap(u.p(2.))
            .child(drag_region())
            .child(
                u.hit("run", cx, Self::run_or_stop)
                    .aria_label(if running {
                        "Stop command"
                    } else {
                        "Run command"
                    })
                    .tooltip(u.hint(if running {
                        "Stop command"
                    } else {
                        "Run shell command"
                    }))
                    .h(u.p(31.))
                    .px(u.p(7.))
                    .gap(u.p(4.))
                    .child(if running {
                        u.icon("stop", 16.).text_color(u.status_error)
                    } else {
                        u.icon("play", 16.)
                    })
                    .when(medium, |d| {
                        d.child(
                            u.label(if running { "Stop" } else { "Run" }, 13., u.text_primary)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                    }),
            )
            .child(u.separator().mx(u.p(if medium { 7. } else { 3. })))
            .child(
                u.button(
                    "theme",
                    if u.light() { "moon" } else { "sun" },
                    cx,
                    |s, cx| s.run_command("theme.toggle", cx),
                )
                .aria_label("Switch theme")
                .tooltip(u.hint(if u.light() {
                    "Switch to Charcoal"
                } else {
                    "Switch to Ivory"
                })),
            );
        for (icon, title, cmd, on, visible) in [
            (
                "bottom",
                "Toggle terminal  ·  Ctrl J",
                "dock.toggle_bottom",
                bottom,
                editor,
            ),
            (
                "dock",
                "Toggle inspector  ·  Ctrl Shift B",
                "dock.toggle_right",
                right,
                editor && !self.core.lock().layout().split_active,
            ),
        ] {
            if visible {
                trailing = trailing.child(
                    u.hit(cmd, cx, move |s, cx| s.run_command(cmd, cx))
                        .size(u.p(31.))
                        .justify_center()
                        .tooltip(u.hint(title))
                        .aria_label(title)
                        .aria_selected(on)
                        .child(if on {
                            u.icon(&format!("{icon}-fill"), 19.)
                                .text_color(u.accent_primary)
                        } else {
                            u.icon(icon, 19.)
                        }),
                );
            }
        }
        row()
            .h(u.p(u.header_h()))
            .flex_none()
            .w_full()
            .bg(u.bg_surface)
            .rounded_tr(u.corners.top_right)
            .when(!sidebar, |d| d.rounded_tl(u.corners.top_left))
            .border_b_1()
            .border_color(u.hairline())
            .px(u.p(if medium { 15. } else { 10. }))
            .gap(u.p(4.))
            .child(leading.child(drag_region()))
            .child(
                u.hit("search", cx, |s, _| s.open(Some(Sheet::Palette)))
                    .h(u.p(32.))
                    .w(u.p((available * if wide { 0.31 } else { 0.275 }).min(379.)))
                    .rounded(u.p(9.))
                    .bg(u.hover())
                    .border_1()
                    .border_color(u.hairline())
                    .pl(u.p(10.))
                    .pr(u.p(6.))
                    .gap(u.p(7.))
                    .aria_label("Search commands and files")
                    .child(u.icon("search", 16.).text_color(u.text_secondary))
                    .child(
                        u.label(
                            if available >= 956. {
                                "Search commands and files"
                            } else {
                                "Search…"
                            },
                            13.,
                            u.text_secondary,
                        )
                        .flex_1(),
                    )
                    .when(wide, |d| {
                        d.child(
                            u.label("Ctrl K", 11.5, u.text_secondary)
                                .rounded(u.p(5.))
                                .bg(u.hover())
                                .px(u.p(5.))
                                .py(u.p(2.)),
                        )
                    }),
            )
            .child(trailing)
    }

    pub(super) fn project_image(&self, u: &Ui, size: f32) -> gpui::Img {
        if self.workspace.is_sierra() {
            img("sierra.svg").size(u.p(size)).flex_none()
        } else {
            u.folder(std::path::Path::new(""), false, size)
        }
    }

    fn project_row(
        &self,
        u: &Ui,
        active: View,
        width: f32,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let compact = u.height < 835.;
        let (level, path, folder) = self.workspace.rows()[index].clone();
        let open = self.workspace.expanded.contains(&path);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.workspace.name());
        let selected = self
            .workspace
            .current()
            .is_some_and(|t| !t.scratch && t.path == path);
        let marker = self.project.marker(&path);
        let hint = if level == 0 {
            self.workspace
                .root
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| name.clone())
        } else {
            path.display().to_string()
        };
        let image = if folder {
            let root = std::path::Path::new(&name);
            u.folder(
                if level == 0 && self.workspace.is_sierra() {
                    root
                } else {
                    &path
                },
                open,
                20.,
            )
        } else {
            u.document(&path, 18.)
        };
        u.choice(
            format!("file-{}", path.display()),
            selected.then(|| u.selected_row()),
            cx,
            move |s, cx| {
                s.workspace.select(&path, folder);
                if !folder {
                    s.ui.focus_request = Some(FocusTarget::Editor);
                    s.ui.preview_expanded = false;
                    if active != View::Editor || s.ui.browser.is_some() {
                        s.run_command("env.editor", cx);
                    }
                }
            },
        )
        .w_full()
        .flex_none()
        .h(u.p(if compact { 26.5 } else { 29. }))
        .gap(u.p(6.))
        .pl(u.p(5. + (level.min(6) as f32) * if width < 220. { 11. } else { 15. }))
        .pr(u.p(9.))
        .aria_label(name.clone())
        .tooltip(u.hint(hint))
        .aria_selected(selected)
        .child(
            u.icon(if open { "down" } else { "right" }, 11.)
                .opacity(if folder { 1. } else { 0. }),
        )
        .child(image)
        .child(
            u.label(name, if width < 220. { 13. } else { 13.6 }, u.text_primary)
                .text_ellipsis_middle()
                .font_weight(if selected || level == 0 {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .flex_1(),
        )
        .when_some(marker, |d, code| {
            d.child(
                u.label(
                    code,
                    11.,
                    if code == "M" {
                        u.status_warning
                    } else {
                        u.status_success
                    },
                )
                .font_family("JetBrains Mono"),
            )
        })
    }

    pub(super) fn sidebar(&self, u: &Ui, active: View, width: f32, cx: &mut Context<Self>) -> Div {
        let compact = u.height < 835.;
        // Reserve space for the avatar, buttons, gaps and insets. Drop the
        // chevron before falling back to the avatar at large type sizes.
        let profile_width = 153. + 48. * u.type_scale;
        let step = if compact { 31. } else { 34. };
        let mut navigation = col().flex_none().px(u.p(11.)).gap(u.p(1.));
        for (icon, label, view, cmd) in NAV {
            let selected = active == view;
            let activity = view == View::Collaboration && !selected && self.team.has_activity();
            let review = (view == View::Ai)
                .then(|| self.agent_review_label())
                .flatten();
            let color = if selected { u.active() } else { u.text_primary };
            navigation = navigation.child(
                u.choice(cmd, selected.then(|| u.select()), cx, move |s, cx| {
                    s.run_command(cmd, cx)
                })
                .h(u.p(step))
                .flex_none()
                .px(u.p(if width < 215. { 9. } else { 11. }))
                .gap(u.p(if width < 215. { 8. } else { 11. }))
                .aria_label(if let Some(review) = review {
                    review
                } else if activity {
                    "Collaboration, new messages"
                } else {
                    label
                })
                .aria_selected(selected)
                .child(if selected {
                    u.icon(&format!("{icon}-fill"), 19.).text_color(color)
                } else {
                    u.icon(icon, 19.)
                })
                .child(
                    u.label(label, if width < 220. { 13.3 } else { 14. }, color)
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                )
                .when(activity, |d| d.child(space()).child(u.dot(7., u.active())))
                .when_some(review, |d, review| {
                    d.tooltip(u.hint(review))
                        .child(space())
                        .child(if width < 205. * u.type_scale {
                            u.dot(8., u.status_warning)
                        } else {
                            u.label("Review", 11.5, u.active())
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_none()
                                .rounded_full()
                                .bg(u.active().opacity(0.12))
                                .px(u.p(8.))
                                .py(u.p(1.))
                        })
                }),
            )
        }
        col()
            .flex_none()
            .w(u.p(width))
            .h_full()
            .bg(u.bg_rail)
            .overflow_hidden()
            .rounded_tl(u.corners.top_left)
            .rounded_bl(u.corners.bottom_left)
            .child(
                row()
                    .h(u.p(u.header_h()))
                    .flex_none()
                    .pl(u.p(21.))
                    .pr(u.p(13.))
                    .child(self.traffic(u, cx))
                    .child(drag_region())
                    .child(self.sidebar_toggle(u, cx)),
            )
            .child(
                row()
                    .flex_none()
                    .pl(u.p(19.))
                    .pr(u.p(14.))
                    .mt(u.p(if compact { 0. } else { 4. }))
                    .mb(u.p(if compact { 9. } else { 14. }))
                    .gap(u.p(9.))
                    .child(u.brand(32.))
                    .child(
                        u.label("Wrenna", 21., u.text_primary)
                            .font_weight(FontWeight::BOLD),
                    )
                    .child(space())
                    .child(
                        u.button("search-project", "search", cx, |s, _| {
                            s.open(Some(Sheet::SearchProject))
                        })
                        .aria_label("Search project")
                        .tooltip(u.hint("Find in project  ·  Ctrl Shift F")),
                    ),
            )
            .child(navigation)
            .child(match active {
                View::Ai => self.conversations_sidebar(u, width, cx),
                View::Collaboration => self.team_sidebar(u, cx),
                _ => self.projects_sidebar(u, active, width, cx),
            })
            .child(
                row()
                    .flex_none()
                    .mx(u.p(14.))
                    .h(u.p(if compact { 53. } else { 62. }))
                    .border_t_1()
                    .border_color(u.hairline())
                    .gap(u.p(4.))
                    .child(
                        u.hit("profile", cx, |s, _| s.open(Some(Sheet::Profile)))
                            .gap(u.p(9.))
                            .px(u.p(6.))
                            .h(u.p(34.))
                            .aria_label("Profile")
                            .tooltip(u.hint("Profile and GitHub"))
                            .min_w_0()
                            .child(self.profile_badge(u, 28.))
                            .when(width >= profile_width, |d| {
                                d.child(
                                    u.text(self.profile_label())
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_ellipsis(),
                                )
                            })
                            .when(width >= profile_width + 20., |d| {
                                d.child(u.icon("down", 11.))
                            }),
                    )
                    .child(space())
                    .child(
                        u.button("notes", "bell", cx, |s, _| {
                            s.open(Some(Sheet::Notifications))
                        })
                        .aria_label("Notifications")
                        .tooltip(u.hint("Notifications")),
                    )
                    .child(
                        u.button(
                            "settings",
                            if active == View::Settings {
                                "settings-fill"
                            } else {
                                "settings"
                            },
                            cx,
                            |s, cx| s.run_command("env.settings", cx),
                        )
                        .aria_label("Settings")
                        .tooltip(u.hint("Settings  ·  Ctrl ,")),
                    ),
            )
    }
    fn projects_sidebar(&self, u: &Ui, active: View, width: f32, cx: &mut Context<Self>) -> Div {
        let compact = u.height < 835.;
        let style = u.clone();
        let scroll = &self.workspace.tree_scroll;
        let tree = gpui::uniform_list(
            "files",
            self.workspace.rows().len(),
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| s.project_row(&style, active, width, index, cx))
                    .collect()
            }),
        )
        .track_scroll(scroll)
        .size_full();
        let tree = div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .px(u.p(11.))
            .pb(u.p(6.))
            .child(tree)
            .child(gpui_component::scroll::Scrollbar::vertical(scroll));
        col()
            .flex_1()
            .child(
                row()
                    .h(u.p(31.))
                    .flex_none()
                    .mt(u.p(if compact { 10. } else { 18. }))
                    .mb(u.p(if compact { 3. } else { 6. }))
                    .pl(u.p(22.))
                    .pr(u.p(14.))
                    .child(u.sub("Projects").font_weight(FontWeight::SEMIBOLD))
                    .child(space())
                    .child(
                        u.button("browse", "grid", cx, |s, cx| {
                            let showing = s.ui.browser.is_some();
                            s.run_command("env.editor", cx);
                            if !showing {
                                s.browse(PathBuf::new(), cx);
                            }
                        })
                        .size(u.p(27.))
                        .aria_label("Browse files")
                        .tooltip(u.hint("Browse project files")),
                    )
                    .child(
                        u.button("open-project", "plus", cx, |s, _| {
                            s.open(Some(Sheet::Projects))
                        })
                        .size(u.p(27.))
                        .aria_label("Open project")
                        .tooltip(u.hint("Open project  ·  Ctrl O")),
                    ),
            )
            .child(tree)
    }
    pub(super) fn status(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let active = self.core.lock().layout().active_environment;
        let status = row()
            .flex_none()
            .h(u.p(u.status_h()))
            .px(u.p(14.))
            .gap(u.p(if width < 860. { 8. } else { 12. }))
            .border_t_1()
            .border_color(u.hairline())
            .bg(u.bg_surface)
            .rounded_br(u.corners.bottom_right)
            .when(self.ui.docks.sidebar.is_none(), |d| {
                d.rounded_bl(u.corners.bottom_left)
            });
        let text = |value: String| u.label(value, 11.9, u.text_secondary);
        if active == View::Collaboration {
            return status
                .child(u.icon("chat", 15.))
                .child(u.sub("Team chat"))
                .child(space())
                .child(u.sub(if self.team.in_meeting() {
                    "Call lobby  ·  Jitsi Meet in browser"
                } else {
                    "Shift Enter for a new line    ·    Enter to send"
                }));
        }
        let changes = self.project.rows.len();
        let git = !self.project.branch.is_empty();
        let bar = status
            .child(
                u.hit("branch", cx, Self::git_status)
                    .gap(u.p(6.))
                    .tooltip(u.hint("Source control"))
                    .child(u.icon("branch", 15.))
                    .child(text(self.branch_name()).max_w(u.p(115.))),
            )
            .when(git, |d| {
                d.child(u.separator().h(u.p(12.))).child(
                    u.hit("status-changes", cx, |s, cx| {
                        s.show_tools(project_tools::Dock::Changes, cx)
                    })
                    .gap(u.p(5.))
                    .child(u.icon("diff", 14.))
                    .child(text(match changes {
                        0 => "No changes".into(),
                        1 => "1 change".into(),
                        n => format!("{n} changes"),
                    })),
                )
            })
            .when(width > 780., |d| {
                let (icon, label, color) = self.check_status(u);
                d.child(u.separator().h(u.p(12.))).child(
                    u.hit("status-checks", cx, |s, cx| {
                        s.show_tools(project_tools::Dock::Problems, cx)
                    })
                    .gap(u.p(5.))
                    .tooltip(u.hint(self.problems_hint()))
                    .child(u.mark(icon, 15., color))
                    .child(text(label)),
                )
            })
            .when_some(
                self.language_offer().filter(|_| width > 900.),
                |d, label| {
                    d.child(u.separator().h(u.p(12.))).child(
                        u.hit("status-language", cx, |s, _| {
                            s.open(Some(Sheet::LanguageSupport))
                        })
                        .gap(u.p(5.))
                        .tooltip(u.hint("Find errors and definitions with a language server"))
                        .child(u.icon("bug", 14.))
                        .child(text(label)),
                    )
                },
            )
            .child(space());
        if active != View::Editor || self.ui.browser.is_some() || self.ui.preview_expanded {
            return bar
                .child(text(if self.ui.browser.is_some() {
                    "Files".into()
                } else {
                    active.label().into()
                }))
                .child(
                    u.button("metrics", "pulse", cx, |s, _| s.open(Some(Sheet::Metrics)))
                        .size(u.p(25.))
                        .tooltip(u.hint("System monitor")),
                );
        }
        let Some(tab) = self.workspace.current() else {
            return bar.child(u.sub("No file open"));
        };
        if let Some(image) = tab.image() {
            return bar
                .child(u.icon("lock", 13.))
                .child(u.sub("Read only"))
                .child(u.separator())
                .child(u.document(&tab.path, 16.))
                .child(u.sub(image.format()));
        }
        let Some(state) = tab.state.as_ref() else {
            return bar.child(u.sub(tab.name()));
        };
        let vim = self.ui.keyboard.prefs.preset == forge_storage::Keymap::Vim;
        let bar = bar.when(vim, |r| {
            r.child(
                u.hit("vim-mode", cx, |s, _| s.open(Some(Sheet::Shortcuts)))
                    .tooltip(u.hint("Vim / Neovim shortcuts  ·  F1"))
                    .px(u.p(7.))
                    .py(u.p(2.))
                    .bg(u.select())
                    .rounded(u.p(5.))
                    .child(
                        u.label(self.ui.keyboard.vim.label(), 11.8, u.active())
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
        });
        let pos = state.read(cx).cursor_position();
        let indent = state.read(cx).indent_tab_size();
        bar.child(
            u.hit("line", cx, |s, _| s.open(Some(Sheet::GoTo)))
                .tooltip(u.hint("Go to line  ·  Ctrl G"))
                .child(text(format!(
                    "Ln {}, Col {}",
                    pos.line + 1,
                    pos.character + 1
                ))),
        )
        .when(width > if vim { 740. } else { 620. }, |d| {
            d.child(
                u.hit("indent", cx, |s, cx| {
                    if let Some(state) = s.workspace.current().and_then(|t| t.state.as_ref()) {
                        state.update(cx, |v, cx| {
                            let mut tab = v.indent_tab_size();
                            (tab.tab_size, tab.hard_tabs) = match (tab.tab_size, tab.hard_tabs) {
                                (_, true) => (2, false),
                                (2, false) => (4, false),
                                _ => (4, true),
                            };
                            v.set_tab_size(tab, cx);
                        });
                    }
                })
                .tooltip(u.hint("Cycle indentation · 2 spaces, 4 spaces, tabs"))
                .child(text(if indent.hard_tabs {
                    "Tabs".into()
                } else {
                    format!("Spaces: {}", indent.tab_size)
                })),
            )
        })
        .when(width > if vim { 850. } else { 720. }, |d| {
            d.child(text("UTF-8".into()))
                .child(text(tab.endings.label().into()))
        })
        .child(
            u.hit("outline", cx, |s, _| s.open(Some(Sheet::Symbols)))
                .tooltip(u.hint("Symbols and syntax errors  ·  Ctrl Shift O"))
                .gap(u.p(5.))
                .child(u.document(&tab.path, 15.))
                .child(text(tab.language().into())),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Keystroke, OperatingSystem::*};

    #[test]
    fn history_keys_leave_native_word_navigation_and_selection_alone() {
        for os in [Linux, Windows, Mac] {
            let key = |key| history_key(&Keystroke::parse_with_os(key, os).unwrap(), os);
            assert_eq!(key("left"), None);
            assert_eq!(key("alt-shift-left"), None);
            assert_eq!(key("alt-up"), None);
            if os == Mac {
                assert_eq!(key("alt-left"), None);
                assert_eq!(key("alt-right"), None);
                assert_eq!(key("ctrl-alt-left"), Some(true));
                assert_eq!(key("ctrl-alt-right"), Some(false));
            } else {
                assert_eq!(key("alt-left"), Some(true));
                assert_eq!(key("alt-right"), Some(false));
            }
        }
    }
}
