use super::*;
use gpui_component::input::{Input, Textarea};

fn title(op: Op) -> &'static str {
    use Op::*;
    match op {
        Repos => "Repositories",
        CreateRepo => "Create repository",
        Issues => "Issues",
        Pulls => "Pull requests",
        Issue => "New issue",
        Pull => "New pull request",
        View => "Details",
        Comments => "Conversation",
        Comment => "Comment",
        Close => "Close",
        Reopen => "Reopen",
        Edit => "Edit title and body",
        Merge => "Merge",
        Review => "Changed files",
        Approve => "Approve",
        RequestChanges => "Request changes",
        Activity => "Activity",
        Commits => "Commits",
        Branches => "Branches",
        Compare => "Compare",
        Clone => "Clone",
        Fetch => "Fetch",
        FastForward => "Pull · fast-forward",
        Push => "Push",
        LocalHistory => "Local history",
        LocalCompare => "Local diff",
    }
}

fn summary(q: &Query) -> String {
    let mut lines = vec![format!("{}  ·  {}", title(q.operation), q.repo)];
    if q.operation == Op::CreateRepo {
        lines.push(if q.public {
            "Public repository".into()
        } else {
            "Private repository".into()
        });
    }
    for (label, value) in [
        ("Target", &q.target),
        ("Base", &q.base),
        ("Head", &q.head),
        ("Title", &q.title),
        ("Message", &q.body),
    ] {
        if !value.is_empty() {
            lines.push(format!("{label}    {value}"));
        }
    }
    lines.join("\n")
}

impl ForgeShell {
    fn operations(&self, ops: &[Op], u: &Ui, cx: &mut Context<Self>) -> Div {
        let mut group = row().flex_none().w_full().flex_wrap().gap(u.p(4.));
        for &op in ops {
            let selected = op == self.ui.hub.query.operation;
            group = group.child(
                u.choice(
                    format!("hub-{op:?}"),
                    selected.then(|| u.select()),
                    cx,
                    move |s, cx| s.choose_hub(op, cx),
                )
                .h(u.p(28.))
                .px(u.p(9.))
                .aria_label(title(op))
                .aria_selected(selected)
                .child(
                    u.label(title(op), 12.6, if selected { u.active() } else { u.ink() })
                        .font_weight(FontWeight::MEDIUM),
                ),
            );
        }
        group
    }
    pub(in crate::shell) fn hub_panel(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let hub = &self.ui.hub;
        let q = &hub.query;
        let op = q.operation;
        let connected = self.profile.signed_in().is_some();
        let mut body = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap(u.p(9.))
            .px(u.p(18.))
            .py(u.p(13.));
        let mut header = row()
            .flex_none()
            .gap(u.p(8.))
            .flex_wrap()
            .child(u.dot(
                7.,
                if connected {
                    u.status_success
                } else {
                    u.text_muted
                },
            ))
            .child(
                u.label(
                    if connected {
                        self.profile_label()
                    } else {
                        "Local Git".into()
                    },
                    14.,
                    u.ink(),
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(space());
        if hub.job.is_some() {
            header = header.child(
                u.hit("hub-cancel", cx, |s, _| {
                    if let Some(job) = &s.ui.hub.job {
                        job.cancel.cancel();
                    }
                    s.ui.hub.status = "Stopping…".into();
                })
                .h(u.p(28.))
                .px(u.p(9.))
                .child(u.text("Stop")),
            );
        } else {
            header = header
                .child(
                    u.hit("hub-account", cx, |s, _| s.open(Some(Sheet::Profile)))
                        .child(u.sub("Account"))
                        .px(u.p(9.))
                        .h(u.p(27.)),
                )
                .child(
                    u.hit("hub-connect", cx, |s, cx| {
                        s.open(Some(Sheet::Profile));
                        s.profile_page(Page::GitHub);
                        if let Some(id) = api::configured_client_id() {
                            s.start_repository_flow(id, cx);
                        }
                    })
                    .bg(u.select())
                    .h(u.p(29.))
                    .px(u.p(11.))
                    .child(u.label(
                        if connected {
                            "Authorize repositories"
                        } else {
                            "Connect GitHub"
                        },
                        13.,
                        u.active(),
                    )),
                );
        }
        body=body.child(header)
            .child(crate::shell::profile::view::paragraph(u,"Repository authorization requests the GitHub repo scope, including read and write access to private repositories. Review access on GitHub."))
            .child(u.line());
        if !hub.review {
            body = body.child(self.operations(
                &[
                    Op::Repos,
                    Op::Issues,
                    Op::Pulls,
                    Op::Branches,
                    Op::Commits,
                    Op::Activity,
                    Op::Compare,
                    Op::LocalHistory,
                    Op::LocalCompare,
                ],
                u,
                cx,
            ));
            let actions = if op.numbered() {
                if hub.selected_pull
                    || matches!(
                        op,
                        Op::Review | Op::Approve | Op::RequestChanges | Op::Merge
                    )
                {
                    vec![
                        Op::View,
                        Op::Comments,
                        Op::Comment,
                        Op::Edit,
                        Op::Close,
                        Op::Reopen,
                        Op::Review,
                        Op::Approve,
                        Op::RequestChanges,
                        Op::Merge,
                    ]
                } else {
                    vec![
                        Op::View,
                        Op::Comments,
                        Op::Comment,
                        Op::Edit,
                        Op::Close,
                        Op::Reopen,
                    ]
                }
            } else {
                vec![
                    Op::CreateRepo,
                    Op::Clone,
                    Op::Fetch,
                    Op::FastForward,
                    Op::Push,
                    Op::Issue,
                    Op::Pull,
                ]
            };
            body = body.child(self.operations(&actions, u, cx));
        }
        let mut content = col()
            .id("repository-content")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&hub.scroll)
            .gap(u.p(8.))
            .pr(u.p(8.))
            .pb(u.p(15.));
        if hub.review {
            content=content.child(u.title("Review this operation"))
                .child(crate::shell::profile::view::paragraph(u,summary(q)).text_color(u.ink()).p(u.p(14.)).bg(u.bg_canvas).rounded(u.p(12.)))
                .child(crate::shell::profile::view::paragraph(u,"Confirm to make this change with the connected account. Closing this review leaves the operation unsubmitted."))
                .child(row().gap(u.p(12.)).justify_end().flex_none()
                    .child(u.hit("hub-revise",cx,|s,_|s.ui.hub.review=false).h(u.p(30.)).px(u.p(12.)).child(u.text("Back")))
                    .child(u.hit("hub-confirm",cx,Self::submit_hub).h(u.p(33.)).px(u.p(14.)).bg(u.accent_primary)
                        .child(u.label("Confirm operation",13.,gpui::white()).font_weight(FontWeight::MEDIUM))));
        } else {
            let mut form = col()
                .gap(u.p(6.))
                .flex_none()
                .rounded(u.p(12.))
                .bg(u.bg_canvas)
                .p(u.p(10.));
            for (field, state) in &hub.fields {
                let label = field.label(op);
                form = form.child(
                    row()
                        .gap(u.p(7.))
                        .h(u.p(31.))
                        .flex_none()
                        .child(u.sub(label).w(u.p(163.)).text_ellipsis())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .rounded(u.p(7.))
                                .bg(u.bg_elevated)
                                .px(u.p(7.))
                                .child(
                                    Input::new(state)
                                        .appearance(false)
                                        .bordered(false)
                                        .aria_label(label),
                                ),
                        ),
                );
            }
            if let Some(field) = &hub.body {
                form = form.child(
                    div()
                        .h(u.p(80.))
                        .px(u.p(8.))
                        .bg(u.bg_elevated)
                        .rounded(u.p(8.))
                        .child(
                            Textarea::new(field)
                                .appearance(false)
                                .bordered(false)
                                .aria_label("Description"),
                        ),
                );
            }
            if op == Op::CreateRepo {
                form = form.child(
                    u.hit("public-repo", cx, |s, _| {
                        s.ui.hub.query.public = !s.ui.hub.query.public
                    })
                    .gap(u.p(10.))
                    .h(u.p(32.))
                    .child(u.switch_track("Public repository", q.public))
                    .child(u.text("Public repository")),
                );
            }
            if matches!(op, Op::Push | Op::FastForward) {
                form = form.child(u.sub(format!("Current branch  ·  {}", q.head)));
            }
            let mut line = row().flex_none().gap(u.p(8.)).flex_wrap().child(
                u.label(title(op), 13.5, u.ink())
                    .font_weight(FontWeight::SEMIBOLD),
            );
            if hub.job.is_none() {
                if op.paged() || op == Op::LocalHistory {
                    for (forward, icon) in [(false, "left"), (true, "right")] {
                        if (!forward && q.page > 1) || (forward && hub.rows.len() == 30) {
                            line = line.child(
                                u.button(format!("page-{icon}"), icon, cx, move |s, cx| {
                                    let q = &mut s.ui.hub.query;
                                    q.page = if forward {
                                        q.page.max(1) + 1
                                    } else {
                                        q.page.saturating_sub(1).max(1)
                                    };
                                    s.submit_hub(cx);
                                })
                                .size(u.p(23.))
                                .tooltip(u.hint(if forward {
                                    "Next page"
                                } else {
                                    "Previous page"
                                })),
                            );
                        }
                    }
                    if q.page > 1 {
                        line = line.child(u.sub(format!("Page {}", q.page)));
                    }
                }
                line = line.child(space()).child(
                    u.hit("hub-submit", cx, Self::submit_hub)
                        .h(u.p(31.))
                        .px(u.p(13.))
                        .bg(u.select())
                        .child(
                            u.label(
                                if op.writes() { "Review…" } else { "Load" },
                                13.,
                                u.active(),
                            )
                            .font_weight(FontWeight::MEDIUM),
                        ),
                );
            }
            content = content.child(form.child(line));
        }
        if !hub.status.is_empty() {
            content = content.child(
                crate::shell::profile::view::paragraph(u, hub.status.clone()).text_color(
                    if hub.failed {
                        u.status_error
                    } else {
                        u.text_secondary
                    },
                ),
            );
        }
        if let Some(path) = hub.cloned.clone() {
            content = content.child(
                u.hit("open-clone", cx, move |s, cx| {
                    s.load_workspace(path.clone(), cx)
                })
                .h(u.p(33.))
                .px(u.p(12.))
                .child(u.label("Open cloned project", 13., u.active())),
            );
        }
        if !hub.review {
            for (i, item) in hub.rows.iter().enumerate() {
                let selectable = !item.key.is_empty() && op != Op::View;
                let diff = matches!(op, Op::Compare | Op::Review | Op::LocalCompare);
                let mut entry = col()
                    .flex_none()
                    .w_full()
                    .gap(u.p(5.))
                    .p(u.p(10.))
                    .rounded(u.p(10.))
                    .child(
                        row()
                            .gap(u.p(9.))
                            .child(
                                u.label(
                                    item.title.clone(),
                                    13.5,
                                    if selectable { u.active() } else { u.ink() },
                                )
                                .font_weight(FontWeight::MEDIUM)
                                .flex_1()
                                .text_ellipsis(),
                            )
                            .when(selectable, |d| d.child(u.icon("right", 13.))),
                    );
                if !item.detail.is_empty() {
                    entry = entry.child(
                        crate::shell::profile::view::paragraph(u, item.detail.clone()).when(
                            diff,
                            |d| {
                                d.font_family("JetBrains Mono")
                                    .text_size(u.p(12.))
                                    .text_color(u.text_primary)
                                    .bg(u.bg_canvas)
                                    .p(u.p(10.))
                            },
                        ),
                    );
                }
                if selectable {
                    content = content.child(
                        u.hit(format!("hub-item-{i}"), cx, move |s, cx| {
                            s.choose_row(i, cx)
                        })
                        .flex_none()
                        .child(entry),
                    );
                } else {
                    content = content.child(entry);
                }
                content = content.child(u.line().bg(u.hairline()));
            }
        }
        body.child(
            div()
                .relative()
                .min_h_0()
                .flex_1()
                .flex()
                .flex_col()
                .child(content)
                .child(gpui_component::scroll::Scrollbar::vertical(&hub.scroll)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparison_parser_preserves_branch_paths() {
        let req = to_request(Tool::GitHubRead {
            action: "compare".into(),
            repo: "owner/repo".into(),
            target: "main...topic/branch".into(),
        })
        .unwrap();
        assert_eq!(req.base, "main");
        assert_eq!(req.head, "topic/branch");
        assert!(!req.operation.writes());
    }
}
