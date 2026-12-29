use super::*;
use chrono::Local;
use gpui::{ObjectFit, Stateful, StyledImage, canvas, linear_color_stop, linear_gradient};
use gpui_component::{input::Input, scroll::Scrollbar};

type Button = Stateful<Div>;

pub(super) fn portrait(u: &Ui, snapshot: Option<&Snapshot>, size: f32) -> Div {
    let face = row()
        .size(u.p(size))
        .flex_none()
        .rounded_full()
        .justify_center()
        .bg(linear_gradient(
            170.,
            linear_color_stop(rgb(0x86b6ed), 0.),
            linear_color_stop(rgb(0x37649f), 1.),
        ));
    match snapshot {
        Some(Snapshot {
            avatar: Some(image),
            ..
        }) => face.child(
            img(image.clone())
                .size_full()
                .rounded_full()
                .object_fit(ObjectFit::Cover),
        ),
        Some(snapshot) => {
            let initials = snapshot
                .data
                .login
                .chars()
                .take(1)
                .collect::<String>()
                .to_uppercase();
            face.child(
                u.label(initials, size * 0.48 / u.type_scale, gpui::white())
                    .font_weight(FontWeight::SEMIBOLD),
            )
        }
        None => face.child(u.mark("person-fill", size * 0.62, gpui::white())),
    }
}

pub(super) fn paragraph(u: &Ui, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .text_size(u.p(13. * u.type_scale))
        .line_height(u.p(19. * u.type_scale))
        .text_color(u.text_secondary)
        .child(text.into())
}

pub(super) fn group(u: &Ui) -> Div {
    col()
        .flex_none()
        .rounded(u.p(13.))
        .border_1()
        .border_color(u.hairline())
        .bg(if u.light() { u.bg_elevated } else { u.bg_rail })
}

pub(super) fn metrics(u: &Ui, stats: [(&'static str, &'static str, Option<u64>); 4]) -> Div {
    let mut bar = group(u).flex_row().items_center().py(u.p(15.));
    let colors = [
        u.active(),
        u.color(0xb09cef, 0x7957be),
        u.status_success,
        u.color(0xf5ac7b, 0xb15027),
    ];
    for (i, (icon, title, count)) in stats.into_iter().enumerate() {
        if i > 0 {
            bar = bar.child(u.separator().h(u.p(37.)).bg(u.hairline()));
        }
        let count = count.map_or_else(|| "—".into(), |n| n.to_string());
        bar = bar.child(
            col()
                .flex_1()
                .items_center()
                .gap(u.p(3.))
                .child(
                    row()
                        .gap(u.p(8.))
                        .child(u.mark(icon, 19., colors[i]))
                        .child(
                            u.label(count, 21., u.text_primary)
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
                .child(u.sub(title)),
        );
    }
    bar
}

impl Profile {
    // Register only controls rendered in this state. Keyboard and pointer
    // activation share a single action, including dynamic history links.
    pub(super) fn hit(
        &self,
        u: &Ui,
        action: Action,
        label: impl Into<SharedString>,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        let selected = match action {
            Action::Show(Page::Workspace) if self.page == Page::Workspace => Some(u.select()),
            Action::Show(Page::GitHub) if self.page != Page::Workspace => Some(u.select()),
            Action::History(history) if history == self.history => Some(u.bg_elevated),
            _ => None,
        };
        self.action_control(u, action, label, selected, cx)
    }

    fn action_control(
        &self,
        u: &Ui,
        action: Action,
        label: impl Into<SharedString>,
        selected: Option<Hsla>,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        let bounds = Rc::new(Cell::default());
        self.controls.borrow_mut().push(Control {
            action,
            bounds: bounds.clone(),
        });
        let scrollable = !matches!(
            action,
            Action::Close
                | Action::Status
                | Action::Settings
                | Action::Projects
                | Action::About
                | Action::Refresh
                | Action::DismissPreview
                | Action::Show(Page::Workspace | Page::GitHub)
        );
        u.choice(format!("profile-{action:?}"), selected, cx, move |s, cx| {
            s.profile_action(action, cx)
        })
        .relative()
        .role(gpui::Role::Button)
        .aria_label(label.into())
        .flex_none()
        .when(scrollable, |d| {
            d.child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
        })
        .when(self.selected == Some(action), |d| {
            d.bg(selected.unwrap_or_else(|| u.select()))
                .shadow(vec![gpui::BoxShadow {
                    color: u.border_focus,
                    offset: Default::default(),
                    blur_radius: px(0.),
                    spread_radius: u.p(2.),
                    inset: false,
                }])
        })
    }

    pub(super) fn button(
        &self,
        u: &Ui,
        action: Action,
        text: &'static str,
        primary: bool,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        let tint = if primary {
            gpui::white()
        } else {
            u.text_primary
        };
        let fill = if primary {
            u.color(0x126ed7, 0x0669d5)
        } else {
            u.bg_elevated
        };
        self.action_control(u, action, text, Some(fill), cx)
            .hover(move |s| s.bg(fill.blend(tint.opacity(0.09))))
            .h(u.p(31. + 6. * (u.type_scale - 1.)))
            .px(u.p(13.))
            .justify_center()
            .bg(fill)
            .border_1()
            .border_color(if primary {
                gpui::black().opacity(0.06)
            } else {
                u.hairline()
            })
            .when(self.selected != Some(action), |d| d.shadow_sm())
            .child(u.label(text, 13., tint).font_weight(FontWeight::MEDIUM))
    }

    pub(super) fn link(
        &self,
        u: &Ui,
        action: Action,
        text: &'static str,
        cx: &mut Context<ForgeShell>,
    ) -> Button {
        self.hit(u, action, text, cx)
            .py(u.p(5.))
            .px(u.p(6.))
            .gap(u.p(5.))
            .child(
                u.label(text, 13., u.active())
                    .font_weight(FontWeight::MEDIUM),
            )
    }
}

impl ForgeShell {
    pub(in crate::shell) fn profile_label(&self) -> String {
        self.profile
            .signed_in()
            .map(|s| s.data.login.clone())
            .unwrap_or_else(|| "Profile".into())
    }

    pub(in crate::shell) fn profile_badge(&self, u: &Ui, size: f32) -> Div {
        row()
            .relative()
            .flex_none()
            .child(portrait(u, self.profile.signed_in(), size))
            .child(
                u.dot(size * 0.33, self.status_color(u))
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .border_1()
                    .border_color(u.bg_rail),
            )
    }

    fn status_color(&self, u: &Ui) -> Hsla {
        if self.ui.offline {
            u.text_muted
        } else {
            u.color(0x43c77f, 0x21965d)
        }
    }

    fn profile_rail(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let p = &self.profile;
        let short = u.height < 745.;
        let signed = p.signed_in();
        let name = signed.map_or_else(
            || "Local profile".into(),
            |s| s.data.name.clone().unwrap_or_else(|| s.data.login.clone()),
        );
        let mut rail = col()
            .flex_none()
            .w(u.p(222. + 42. * (u.type_scale - 1.)))
            .h_full()
            .rounded_tl(u.p(20.))
            .rounded_bl(u.p(20.))
            .bg(u.bg_rail)
            .border_r_1()
            .border_color(u.hairline())
            .px(u.p(13.))
            .pt(u.p(if short { 24. } else { 39. }))
            .pb(u.p(16.))
            .child(
                col()
                    .items_center()
                    .flex_none()
                    .child(portrait(u, signed, if short { 71. } else { 87. }))
                    .child(
                        u.label(name, 18., u.text_primary)
                            .max_w_full()
                            .text_ellipsis()
                            .font_weight(FontWeight::SEMIBOLD)
                            .mt(u.p(12.)),
                    )
                    .when_some(signed, |d, s| {
                        d.child(
                            u.sub(format!("@{}", s.data.login))
                                .max_w_full()
                                .text_ellipsis(),
                        )
                    })
                    .child(
                        p.hit(u, Action::Status, "Change local availability", cx)
                            .gap(u.p(6.))
                            .px(u.p(8.))
                            .py(u.p(5.))
                            .mt(u.p(2.))
                            .tooltip(u.hint(if self.ui.offline {
                                "Show Online in this window"
                            } else {
                                "Show Away in this window"
                            }))
                            .child(u.dot(8., self.status_color(u)))
                            .child(u.sub(if self.ui.offline { "Away" } else { "Online" }))
                            .child(u.icon("swap", 13.)),
                    ),
            )
            .child(div().flex_none().h(u.p(if short { 14. } else { 27. })));
        for (icon, label, action) in [
            ("project", "Workspace", Action::Show(Page::Workspace)),
            ("branch", "GitHub", Action::Show(Page::GitHub)),
            ("open", "Switch project", Action::Projects),
            ("settings", "Settings", Action::Settings),
            ("info", "About Wrenna", Action::About),
        ] {
            if action == Action::Projects {
                rail = rail.child(space());
            }
            let active = match action {
                Action::Show(Page::Workspace) => p.page == Page::Workspace,
                Action::Show(Page::GitHub) => p.page != Page::Workspace,
                _ => false,
            };
            let color = if active { u.active() } else { u.ink() };
            rail = rail.child(
                p.hit(u, action, label, cx)
                    .h(u.p(37.))
                    .px(u.p(11.))
                    .gap(u.p(10.))
                    .mt(u.p(2.))
                    .aria_selected(active)
                    .child(u.mark(icon, 18., color))
                    .child(u.label(label, 13.5, color).font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })),
            );
        }
        rail
    }

    pub(in crate::shell) fn profile_panel(
        &self,
        u: &Ui,
        panel: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = &self.profile;
        p.controls.borrow_mut().clear();
        let title = match p.page {
            Page::Workspace => "Workspace",
            Page::GitHub
                if p.snapshot
                    .as_ref()
                    .is_some_and(|s| s.data.source == Source::Public) =>
            {
                "Public profile"
            }
            Page::GitHub => "GitHub",
            Page::Setup => "GitHub sign-in",
            Page::Lookup => "Public profile",
            Page::Account => "Account",
        };
        let pad = if u.width < 1000. { 21. } else { 30. };
        let header = row()
            .flex_none()
            .pl(u.p(pad))
            .pr(u.p(19.))
            .h(u.p(65.))
            .gap(u.p(9.))
            .border_b_1()
            .border_color(u.hairline())
            .child(
                u.label(title, 20., u.text_primary)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(space())
            .when(p.page == Page::GitHub, |d| {
                if let Some(s) = &p.snapshot {
                    let time = s
                        .data
                        .fetched_at
                        .with_timezone(&Local)
                        .format("%b %-d, %H:%M");
                    d.child(u.sub(format!("Updated {time}")))
                        .when(p.request.is_none(), |d| {
                            d.child(
                                p.hit(u, Action::Refresh, "Refresh profile", cx)
                                    .size(u.p(30.))
                                    .justify_center()
                                    .tooltip(u.hint("Refresh profile"))
                                    .child(u.icon("refresh", 17.)),
                            )
                        })
                        .child(if s.data.source == Source::Public {
                            p.button(u, Action::DismissPreview, "Done", false, cx)
                        } else {
                            p.button(u, Action::Show(Page::Account), "Account", false, cx)
                        })
                } else {
                    d
                }
            })
            .child(
                p.hit(u, Action::Close, "Close profile", cx)
                    .ml(u.p(4.))
                    .rounded_full()
                    .size(u.p(27.))
                    .justify_center()
                    .bg(u.hover())
                    .tooltip(u.hint("Close  ·  Esc"))
                    .child(u.icon("close", 14.)),
            );
        let mut body = col().gap(u.p(20.)).px(u.p(pad)).py(u.p(24.));
        if let Some(notice) = p.storage_notice {
            body = body.child(paragraph(u, notice).text_color(if p.removal_failed {
                u.status_error
            } else {
                u.active()
            }));
        }
        if let Some(error) = p.error {
            body = body.child(paragraph(u, error.to_string()).text_color(u.status_error));
        }
        if let Some(request) = p.request {
            body = body.child(self.pending_github(u, request, cx));
        }
        body = match p.page {
            Page::Workspace => self.local_profile(u, body, cx),
            Page::GitHub if p.snapshot.is_some() => {
                if p.signed_in().is_some() {
                    body = body.child(
                        p.button(
                            u,
                            Action::Repositories,
                            "Repositories and reviews",
                            true,
                            cx,
                        )
                        .self_start(),
                    );
                }
                p.github_summary(u, body, cx)
            }
            _ if p.request.is_some() => body,
            _ => body.child(self.account_options(u, cx)),
        };
        let rail = self.profile_rail(u, cx);
        let scroll = &p.scroll;
        panel
            .w(u.p((u.width - 52.).min(950.)))
            .h(u.p(700.))
            .max_h(u.p(u.height - 47.))
            .flex_row()
            .border_1()
            .border_color(u.text_primary.opacity(0.17))
            .child(rail)
            .child(
                col().flex_1().h_full().child(header).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(
                            body.id("profile-body")
                                .absolute()
                                .inset_0()
                                .overflow_y_scroll()
                                .track_scroll(scroll),
                        )
                        .child(Scrollbar::vertical(scroll)),
                ),
            )
    }

    fn local_profile(&self, u: &Ui, mut body: Div, cx: &mut Context<Self>) -> Div {
        let p = &self.profile;
        let recent = self.core.lock().recent_workspaces().to_vec();
        let tabs = &self.workspace.tabs;
        let types = tabs
            .iter()
            .map(|t| t.path.extension().unwrap_or_default().to_ascii_lowercase())
            .collect::<std::collections::HashSet<_>>();
        body = body.child(metrics(
            u,
            [
                ("project", "Recent projects", Some(recent.len() as u64)),
                ("split", "Open tabs", Some(tabs.len() as u64)),
                ("code", "File types", Some(types.len() as u64)),
                (
                    "pencil",
                    "Unsaved tabs",
                    Some(tabs.iter().filter(|t| t.dirty).count() as u64),
                ),
            ],
        ));
        if p.snapshot.is_none() {
            body =
                body.child(
                    group(u)
                        .gap(u.p(10.))
                        .px(u.p(16.))
                        .pt(u.p(16.))
                        .pb(u.p(8.))
                        .child(
                            row()
                                .gap(u.p(13.))
                                .child(
                                    row()
                                        .size(u.p(42.))
                                        .flex_none()
                                        .rounded(u.p(11.))
                                        .justify_center()
                                        .bg(u.text_primary)
                                        .child(u.mark("branch", 25., u.bg_canvas)),
                                )
                                .child(col().flex_1().gap(u.p(3.)).child(u.title("GitHub")).child(
                                    paragraph(u, "See your public activity and repositories."),
                                ))
                                .child(p.button(
                                    u,
                                    Action::SignIn,
                                    "Sign in for a public profile",
                                    true,
                                    cx,
                                ))
                                .child(p.button(
                                    u,
                                    Action::Repositories,
                                    "Repositories and reviews",
                                    false,
                                    cx,
                                )),
                        )
                        .child(u.line().bg(u.hairline()))
                        .child(
                            row()
                                .gap(u.p(9.))
                                .child(p.link(
                                    u,
                                    Action::Show(Page::Lookup),
                                    "View a public profile",
                                    cx,
                                ))
                                .child(space())
                                .child(
                                    p.link(u, Action::Show(Page::Account), "Saved sign-in", cx)
                                        .child(u.mark("right", 12., u.active())),
                                ),
                        ),
                );
        }
        let mut projects = group(u).p(u.p(5.));
        if recent.is_empty() {
            projects =
                projects.child(paragraph(u, "Projects you open will appear here.").p(u.p(12.)));
        }
        for (i, w) in recent.iter().enumerate() {
            let current = self.workspace.root.as_ref() == Some(&w.root_path);
            let last = w
                .last_opened
                .with_timezone(&Local)
                .format("%b %-d, %Y  ·  %H:%M");
            projects = projects.child(
                p.hit(u, Action::Project(i), format!("Open {}", w.name), cx)
                    .px(u.p(11.))
                    .h(u.p(52.))
                    .gap(u.p(12.))
                    .tooltip(u.hint(w.root_path.display().to_string()))
                    .child(u.folder(&w.root_path, false, 33.))
                    .child(
                        u.text(w.name.clone())
                            .text_ellipsis()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .when(current, |d| {
                        d.child(u.label("Current", 12., u.active()).flex_none())
                    })
                    .child(space())
                    .child(u.sub(last.to_string()).flex_none())
                    .child(u.icon("right", 13.)),
            );
        }
        body = body.child(
            col()
                .flex_none()
                .gap(u.p(9.))
                .child(u.title("Recent projects"))
                .child(projects),
        );
        if !tabs.is_empty() {
            let mut open = group(u).p(u.p(5.));
            for (i, t) in tabs.iter().take(6).enumerate() {
                open = open.child(
                    p.hit(u, Action::Tab(i), format!("Open {}", t.name()), cx)
                        .px(u.p(12.))
                        .h(u.p(42.))
                        .gap(u.p(11.))
                        .tooltip(u.hint(t.description()))
                        .child(u.document(&t.path, 24.))
                        .child(
                            u.text(t.name())
                                .font_weight(FontWeight::MEDIUM)
                                .text_ellipsis(),
                        )
                        .when(t.dirty, |d| d.child(u.dot(7., u.active())))
                        .child(space())
                        .child(u.sub(t.language()).flex_none())
                        .child(u.icon("right", 13.)),
                );
            }
            body = body.child(
                col()
                    .flex_none()
                    .gap(u.p(8.))
                    .child(
                        row()
                            .child(
                                u.title(format!("Open in {}", self.workspace.name()))
                                    .text_ellipsis(),
                            )
                            .child(space())
                            .when(tabs.len() > 6, |d| {
                                d.child(p.link(u, Action::AllTabs, "All tabs", cx))
                            }),
                    )
                    .child(open),
            );
        }
        body
    }
}
impl ForgeShell {
    fn pending_github(&self, u: &Ui, request: Request, cx: &mut Context<Self>) -> Div {
        let p = &self.profile;
        let frame = group(u).gap(u.p(15.)).p(u.p(21.));
        if let Some(prompt) = &p.prompt {
            let left = prompt
                .expires
                .saturating_duration_since(Instant::now())
                .as_secs_f64()
                .ceil() as u64;
            let code = if left > 0 {
                prompt.code.clone()
            } else {
                "Expired".into()
            };
            return frame
                .child(u.title("Enter this code on GitHub"))
                .child(paragraph(u, "Open github.com/login/device and enter the code below. Check the app name and permissions before you approve. Keep this code private."))
                .child(row().gap(u.p(12.))
                    .child(u.label(code, 24., u.text_primary).font_family("JetBrains Mono").flex_1())
                    .child(p.button(u, Action::Copy, if prompt.copied { "Copied" } else { "Copy code" }, false, cx)))
                .child(u.line().bg(u.hairline()))
                .child(row().gap(u.p(9.))
                    .child(u.sub(format!("Expires in {}:{:02}", left / 60, left % 60)))
                    .child(space())
                    .child(p.button(u, Action::Cancel, "Cancel", false, cx))
                    .child(p.button(u, Action::Verify, "Open GitHub", true, cx)));
        }
        let title = match request {
            Request::Code | Request::Authorize => "Requesting a code…",
            Request::Lookup | Request::Refresh => "Updating profile…",
            Request::Restore => "Checking the keychain…",
        };
        frame.child(
            row()
                .gap(u.p(12.))
                .child(u.icon("refresh", 18.))
                .child(u.text(title))
                .child(space())
                .child(p.button(u, Action::Cancel, "Cancel", false, cx)),
        )
    }

    fn account_options(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let p = &self.profile;
        let card = group(u).gap(u.p(16.)).p(u.p(21.));
        match p.page {
            Page::Lookup | Page::Setup => {
                let setup = p.page == Page::Setup;
                let (title, intro, submit) = if setup {
                    ("Connect a GitHub OAuth app",
                     "This build needs a public client ID from a trusted app. In GitHub’s Developer settings, open OAuth Apps, select your app and enable Device Flow. Paste its Client ID here.",
                     "Get code")
                } else {
                    ("Find a public GitHub profile",
                     "Enter a username to see public activity and repositories. You’ll stay signed out. Closing Profile clears the preview.",
                     "View profile")
                };
                card.child(u.title(title))
                    .child(paragraph(u, intro))
                    .when(setup, |d| d.child(p.link(u, Action::AppSettings, "Open OAuth Apps", cx)
                        .self_start().child(u.mark("arrow-out", 15., u.active()))))
                    .when_some(self.ui.field.as_ref(), |d, field| {
                        let label = if setup { "Public client ID" } else { "GitHub username" };
                        p.controls.borrow_mut().push(Control { action: Action::Input, bounds: Default::default() });
                        d.child(col().flex_none().gap(u.p(7.)).child(u.text(label).font_weight(FontWeight::MEDIUM))
                            .child(Input::new(field).aria_label(label).text_size(u.p(14. * u.type_scale)).h(u.p(38. * u.type_scale))))
                    })
                    .when(setup, |d| d.child(paragraph(u, "Never enter a client secret, password or access token.")))
                    .child(row().gap(u.p(9.)).justify_end()
                        .child(p.button(u, Action::Back, "Cancel", false, cx))
                        .child(p.button(u, Action::Submit, submit, true, cx)))
            }
            Page::Account => {
                let mut options = card.child(row().gap(u.p(10.)).child(u.icon("lock", 19.)).child(u.title("System keychain")));
                if let Some(operation) = p.storage {
                    options = options.child(u.text(match operation {
                        Storage::Save => "Saving sign-in…",
                        Storage::Restore => "Reading saved sign-in…",
                        Storage::Forget => "Removing saved sign-in…",
                    }));
                } else if p.signed_in().is_some() {
                    if p.saved {
                        options = options.child(paragraph(u, "Your sign-in is saved on this device. Forget it to keep using GitHub until you quit Wrenna."))
                            .child(p.button(u, Action::Forget, "Forget saved sign-in", false, cx).self_start());
                    } else {
                        options = options.child(paragraph(u, "You’re signed in until you quit Wrenna. Saving replaces any previous Wrenna sign-in on this device."))
                            .child(p.button(u, Action::Save, "Save sign-in", false, cx).self_start());
                    }
                } else {
                    options = options.child(paragraph(u, "Use a GitHub sign-in you previously saved in Wrenna, or remove it from this device."))
                        .child(row().gap(u.p(10.)).flex_wrap()
                            .child(p.button(u, Action::Restore, "Use saved sign-in", true, cx))
                            .child(p.button(u, Action::Forget, "Forget saved sign-in", false, cx)));
                }
                options.when(p.signed_in().is_some(), |d| d.child(u.line().bg(u.hairline()))
                    .child(u.title("Sign out of GitHub"))
                    .child(paragraph(u, "Sign out of Wrenna on this device and remove this account’s saved sign-in. To revoke access on GitHub, go to Settings → Applications."))
                    .child(p.button(u, Action::SignOut, "Sign out", false, cx).self_start()))
                    .child(p.link(u, Action::Back, if p.back == Page::Workspace { "Back to workspace" } else { "Back to GitHub" }, cx).self_start())
            }
            _ => card.items_center().py(u.p(30.))
                .child(row().size(u.p(57.)).justify_center().rounded(u.p(15.)).bg(u.text_primary)
                    .child(u.mark("branch", 34., u.bg_canvas)))
                .child(u.label("Connect GitHub", 22., u.text_primary).font_weight(FontWeight::SEMIBOLD))
                .child(paragraph(u, "See your public repositories, followers and recent events. Wrenna requests no additional OAuth scopes. Your code and local projects stay on this device.").max_w(u.p(435.)).text_center())
                .child(p.button(u, Action::SignIn, "Sign in for a public profile", true, cx))
                .child(p.button(u, Action::Repositories,"Repositories and reviews",false,cx))
                .child(p.link(u, Action::Show(Page::Lookup), "View a public profile", cx))
                .child(u.line().bg(u.hairline()))
                .child(row().gap(u.p(16.))
                    .child(p.link(u, Action::Show(Page::Account), "Saved sign-in", cx))
                    .child(p.link(u, Action::Show(Page::Setup), "Use a client ID", cx)))
        }
    }
}
