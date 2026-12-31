use super::*;
use gpui::{HighlightStyle, StyledText};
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
    if let Some(tip) = &q.expected_tip {
        lines.push(format!("Local commit    {tip}"));
    }
    for (label, value) in [
        ("Target", &q.target),
        (
            if q.operation.needs_review_commit() {
                "Reviewed base"
            } else {
                "Base"
            },
            &q.base,
        ),
        (
            if q.operation.needs_review_commit() {
                "Reviewed head"
            } else {
                "Head"
            },
            &q.head,
        ),
        ("Title", &q.title),
        ("Message", &q.body),
    ] {
        if let Some(original) = &q.original {
            if label == "Title" && *value == original.title {
                continue;
            }
            if label == "Message" {
                if *value != original.body {
                    lines.push(if value.is_empty() {
                        "Remove the current description".into()
                    } else {
                        format!("New description    {value}")
                    });
                }
                continue;
            }
        }
        if !value.is_empty() {
            lines.push(format!("{label}    {value}"));
        }
    }
    lines.join("\n")
}

fn badge(u: &Ui, text: impl Into<SharedString>, color: Hsla) -> Div {
    u.label(text, 11., color)
        .font_weight(FontWeight::MEDIUM)
        .px(u.p(7.))
        .py(u.p(3.))
        .rounded_full()
        .bg(color.opacity(0.09))
}

fn branch(u: &Ui, label: &str, name: &str, sha: &str) -> Div {
    col()
        .flex_1()
        .min_w_0()
        .gap(u.p(2.))
        .child(u.sub(label.to_owned()))
        .child(
            u.label(name.to_owned(), 12.5, u.ink())
                .font_weight(FontWeight::MEDIUM)
                .text_ellipsis(),
        )
        .child(
            u.label(
                sha.chars().take(12).collect::<String>(),
                11.5,
                u.text_secondary,
            )
            .font_family("JetBrains Mono"),
        )
}

fn pull_card(u: &Ui, row_data: &Row, pull: &api::PullRequest) -> Div {
    let (state, color) = if pull.merged {
        ("Merged", u.accent_primary)
    } else if !pull.open {
        ("Closed", u.text_muted)
    } else if pull.draft {
        ("Draft", u.text_secondary)
    } else {
        ("Open", u.status_success)
    };
    col()
        .w_full()
        .flex_none()
        .gap(u.p(10.))
        .bg(u.bg_elevated)
        .border_1()
        .border_color(u.hairline())
        .rounded(u.p(12.))
        .p(u.p(14.))
        .child(
            row()
                .gap(u.p(8.))
                .child(u.mark("branch", 15., u.active()))
                .child(
                    u.label(row_data.title.clone(), 15., u.ink())
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(badge(u, state, color)),
        )
        .child(
            row()
                .gap(u.p(12.))
                .p(u.p(10.))
                .bg(u.bg_canvas)
                .rounded(u.p(8.))
                .child(branch(u, "Base", &pull.base, &pull.base_sha))
                .child(u.mark("left", 13., u.text_muted))
                .child(branch(u, "Head", &pull.head, &pull.head_sha)),
        )
        .child(
            row()
                .gap(u.p(8.))
                .child(u.sub(format!("{} changed files", pull.changed_files)))
                .child(badge(u, format!("+{}", pull.additions), u.status_success))
                .child(badge(u, format!("−{}", pull.deletions), u.status_error)),
        )
        .when(!row_data.detail.trim().is_empty(), |d| {
            d.child(crate::shell::profile::view::paragraph(
                u,
                row_data.detail.clone(),
            ))
        })
}

fn patch(u: &Ui, index: usize, text: String) -> gpui::Stateful<Div> {
    let mut offset = 0;
    let highlights = text
        .split_inclusive('\n')
        .filter_map(|line| {
            let start = offset;
            offset += line.len();
            let color = if line.starts_with('+') {
                u.status_success
            } else if line.starts_with('-') {
                u.status_error
            } else if line.starts_with("@@") {
                u.accent_primary
            } else {
                return None;
            };
            Some((
                start..offset,
                HighlightStyle {
                    color: Some(color),
                    ..Default::default()
                },
            ))
        })
        .collect::<Vec<_>>();
    div()
        .id(format!("hub-patch-{index}"))
        .w_full()
        .min_w_0()
        .overflow_x_scroll()
        .whitespace_nowrap()
        .font_family("JetBrains Mono")
        .text_size(u.p(11.8 * u.type_scale))
        .line_height(u.p(18. * u.type_scale))
        .text_color(u.text_primary)
        .bg(u.bg_canvas)
        .p(u.p(10.))
        .child(StyledText::new(text).with_highlights(highlights))
}

impl ForgeShell {
    fn repository_navigation(&self, u: &Ui, wide: bool, cx: &mut Context<Self>) -> Div {
        let hub = &self.ui.hub;
        let mut list = col()
            .id("repository-navigation")
            .flex_1()
            .min_h_0()
            .track_scroll(&hub.navigation_scroll)
            .overflow_y_scroll()
            .gap(u.p(2.))
            .p(u.p(6.));
        for (section, commands) in hub.groups() {
            for (index, &op) in commands.iter().enumerate() {
                let selected = op == hub.query.operation;
                let highlighted = hub.navigation == Some(op);
                let color = if selected { u.active() } else { u.ink() };
                let button = u
                    .choice(
                        format!("hub-{op:?}"),
                        selected.then(|| u.select()),
                        cx,
                        move |s, cx| s.choose_hub(op, cx),
                    )
                    .h(u.p(30. * u.type_scale.max(1.)))
                    .gap(u.p(8.))
                    .px(u.p(8.))
                    .border_1()
                    .border_color(if highlighted {
                        u.border_focus
                    } else {
                        gpui::transparent_black()
                    })
                    .role(gpui::Role::Button)
                    .aria_label(title(op))
                    .aria_selected(selected)
                    .when(highlighted, |d| d.aria_active_descendant())
                    .tooltip(u.hint(format!("{}  ·  Ctrl Tab to navigate", title(op))))
                    .when(hub.job.is_some(), |d| d.opacity(0.6).cursor_default())
                    .child(u.mark(navigation::icon(op), 15., color))
                    .child(u.label(title(op), 13., color).font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }));
                list = list.child(
                    col()
                        .flex_none()
                        .when(index == 0, |d| {
                            d.child(
                                u.label(section, 12., u.text_secondary)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .px(u.p(8.))
                                    .mt(u.p(8.))
                                    .mb(u.p(5.)),
                            )
                        })
                        .child(button),
                );
            }
        }
        col()
            .relative()
            .flex_none()
            .bg(u.bg_canvas)
            .rounded(u.p(12.))
            .overflow_hidden()
            .when(wide, |d| d.w(u.p(194. * u.type_scale.max(1.))))
            .when(!wide, |d| d.h(u.p(124.)).w_full())
            .child(list)
            .child(gpui_component::scroll::Scrollbar::vertical(
                &hub.navigation_scroll,
            ))
    }

    pub(in crate::shell) fn hub_panel(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let hub = &self.ui.hub;
        let q = &hub.query;
        let op = q.operation;
        let account = self.profile.signed_in();
        let access = account
            .map(|account| account.data.repository_access)
            .unwrap_or_default();
        let authorized = access == api::RepositoryAccess::Private;
        let access_label = match (account.is_some(), access) {
            (true, api::RepositoryAccess::Private) => "Private and public repositories",
            (true, api::RepositoryAccess::Public) => "Public repositories",
            (true, api::RepositoryAccess::Profile) => "GitHub profile access",
            (false, _) => "GitHub disconnected",
        };
        let mut body = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap(u.p(9.))
            .px(u.p(18.))
            .py(u.p(13.));
        let mut header = row()
            .flex_none()
            .gap(u.p(9.))
            .flex_wrap()
            .child(crate::shell::profile::view::portrait(u, account, 29.))
            .child(
                col()
                    .gap(u.p(2.))
                    .child(
                        u.label(
                            account
                                .map(|_| self.profile_label())
                                .unwrap_or_else(|| "Local Git".into()),
                            14.,
                            u.ink(),
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(u.sub(access_label)),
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
                .when(!authorized, |header| {
                    header.child(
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
                            if account.is_some() {
                                "Authorize repositories"
                            } else {
                                "Connect GitHub"
                            },
                            13.,
                            u.active(),
                        )),
                    )
                });
        }
        body = body
            .child(header)
            .when(!authorized, |body| {
                body.child(crate::shell::profile::view::paragraph(
                    u,
                    "GitHub repository authorization allows read and write access to private repositories. Review access on GitHub.",
                ))
            })
            .child(u.line());
        let mut results = col()
            .id("repository-content")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&hub.scroll)
            .gap(u.p(8.))
            .pr(u.p(8.))
            .pb(u.p(15.));
        let mut content = col().flex_none().gap(u.p(8.));
        if hub.review {
            content=content.child(u.title("Review this operation"))
                .child(crate::shell::profile::view::paragraph(u,summary(q)).text_color(u.ink()).p(u.p(14.)).bg(u.bg_canvas).rounded(u.p(12.)))
                .child(crate::shell::profile::view::paragraph(
                    u,
                    if q.operation.needs_review_commit() {
                        "This action applies to the displayed head commit. Reload the changed files if the pull request has changed."
                    } else {
                        "Confirm to make this change with the connected account."
                    },
                ))
                .child(row().gap(u.p(12.)).justify_end().flex_none()
                    .child(u.hit("hub-revise",cx,|s,_|s.ui.hub.review=false).h(u.p(30.)).px(u.p(12.)).child(u.text("Back")))
                    .child(u.hit("hub-confirm",cx,Self::submit_hub).tooltip(u.hint("Confirm  ·  Ctrl Shift Enter")).h(u.p(33.)).px(u.p(14.)).bg(u.accent_primary)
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
                                        .disabled(
                                            hub.job.is_some()
                                                || (op == Op::Edit
                                                    && q.original.is_some()
                                                    && matches!(
                                                        field,
                                                        Field::Repo | Field::Number
                                                    )),
                                        )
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
                                .disabled(hub.job.is_some())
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
            let mut line = row().flex_none().gap(u.p(8.)).flex_wrap();
            if let Some(previous) = hub.previous.last()
                && hub.job.is_none()
                && !op.writes()
            {
                let back = title(previous.query.operation);
                line = line.child(
                    u.hit("hub-back", cx, |s, _| {
                        if s.ui.hub.restore_list() {
                            s.ui.restore_shell_focus = true;
                        }
                    })
                    .h(u.p(27.))
                    .px(u.p(6.))
                    .gap(u.p(3.))
                    .aria_label(format!("Back to {back}"))
                    .tooltip(u.hint(format!("Back to {back}  ·  Alt ←")))
                    .child(u.mark("left", 13., u.active()))
                    .child(u.label(back, 12.5, u.active())),
                );
            }
            line = line.child(
                u.label(title(op), 13.5, u.ink())
                    .font_weight(FontWeight::SEMIBOLD),
            );
            if hub.job.is_none() {
                for (forward, icon, hint) in [
                    (false, "left", "Previous page  ·  Ctrl Page Up"),
                    (true, "right", "Next page  ·  Ctrl Page Down"),
                ] {
                    if hub.can_page(forward) {
                        line = line.child(
                            u.button(format!("page-{icon}"), icon, cx, move |s, cx| {
                                if s.ui.hub.change_page(forward) {
                                    s.submit_hub(cx);
                                }
                            })
                            .size(u.p(23.))
                            .aria_label(hint)
                            .tooltip(u.hint(hint)),
                        );
                    }
                }
                if q.page > 1 {
                    line = line.child(u.sub(format!("Page {}", q.page)));
                }
                line = line.child(space()).child(
                    u.hit("hub-submit", cx, Self::submit_hub)
                        .h(u.p(31.))
                        .px(u.p(13.))
                        .bg(u.select())
                        .child(
                            u.label(
                                if op.writes() && (op != Op::Edit || q.original.is_some()) {
                                    "Review…"
                                } else {
                                    "Load"
                                },
                                13.,
                                u.active(),
                            )
                            .font_weight(FontWeight::MEDIUM),
                        ),
                );
            }
            if op.needs_review_commit() {
                form = form.child(u.sub(if let Some(pull) = hub.selected_review() {
                    format!(
                        "Reviewed {} at {}",
                        pull.head,
                        pull.head_sha.chars().take(12).collect::<String>(),
                    )
                } else {
                    "Open Changed files to load the current review commit.".into()
                }));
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
            let files: Vec<_> = hub.rows.iter().filter_map(|r| r.file.as_ref()).collect();
            if !files.is_empty() && !matches!(op, Op::Review) {
                let additions = files.iter().map(|f| f.additions).sum::<u64>();
                let deletions = files.iter().map(|f| f.deletions).sum::<u64>();
                let all_open = hub
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.file.is_some() && !r.detail.is_empty())
                    .all(|(index, _)| hub.expanded.contains(&index));
                content = content.child(
                    row()
                        .flex_none()
                        .gap(u.p(6.))
                        .flex_wrap()
                        .child(
                            u.label("Changes", 13., u.ink())
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(badge(u, format!("+{additions}"), u.status_success))
                        .child(badge(u, format!("−{deletions}"), u.status_error))
                        .child(space())
                        .child(
                            u.hit("hub-patches", cx, move |s, _| {
                                let hub = &mut s.ui.hub;
                                hub.expanded.clear();
                                if !all_open {
                                    hub.expanded.extend(
                                        hub.rows
                                            .iter()
                                            .enumerate()
                                            .filter(|(_, r)| {
                                                r.file.is_some() && !r.detail.is_empty()
                                            })
                                            .map(|(i, _)| i),
                                    );
                                }
                            })
                            .h(u.p(26.))
                            .px(u.p(8.))
                            .child(u.label(
                                if all_open {
                                    "Collapse all"
                                } else {
                                    "Expand all"
                                },
                                12.5,
                                u.active(),
                            )),
                        ),
                );
            }
        }
        results = results.child(content);
        if !hub.review {
            for (i, item) in hub.rows.iter().enumerate() {
                let focused = hub.result_focus == Some(i);
                if let Some(pull) = &item.pull_request {
                    results = results.child(pull_card(u, item, pull));
                    continue;
                }
                if let Some(file) = &item.file {
                    let open = hub.expanded.contains(&i);
                    let clickable = !item.detail.is_empty();
                    let path = file
                        .previous_path
                        .as_ref()
                        .map(|old| format!("{old} → {}", file.path))
                        .unwrap_or_else(|| file.path.clone());
                    let header = u
                        .choice(
                            format!("hub-file-{i}"),
                            open.then(|| u.hover()),
                            cx,
                            move |s, _| s.ui.hub.toggle_patch(i),
                        )
                        .w_full()
                        .p(u.p(8.))
                        .gap(u.p(7.))
                        .aria_label(path.clone())
                        .aria_expanded(open)
                        .when(focused, |d| d.aria_active_descendant().bg(u.select()))
                        .when(!clickable, |d| d.cursor_default())
                        .when(clickable, |d| {
                            d.child(u.icon(if open { "down" } else { "right" }, 12.))
                        })
                        .child(
                            u.label(path, 12., u.ink())
                                .font_family("JetBrains Mono")
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis(),
                        )
                        .when(!file.status.is_empty(), |d| {
                            d.child(u.sub(file.status.clone()))
                        })
                        .child(badge(u, format!("+{}", file.additions), u.status_success))
                        .child(badge(u, format!("−{}", file.deletions), u.status_error));
                    results = results.child(
                        col()
                            .w_full()
                            .flex_none()
                            .rounded(u.p(9.))
                            .border_1()
                            .border_color(u.hairline())
                            .overflow_hidden()
                            .child(header)
                            .when(open, |card| card.child(patch(u, i, item.detail.clone()))),
                    );
                    continue;
                }
                let selectable = hub.selectable(item);
                let diff = matches!(op, Op::Compare | Op::Review | Op::LocalCompare);
                let mut entry = col()
                    .flex_none()
                    .w_full()
                    .gap(u.p(5.))
                    .p(u.p(10.))
                    .border_b_1()
                    .border_color(u.hairline())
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
                            .when(
                                matches!(op, Op::LocalHistory | Op::Commits) || q.single_commit(),
                                |d| {
                                    let sha = item.key.clone();
                                    d.child(
                                        u.button(
                                            format!("copy-commit-{i}"),
                                            "copy",
                                            cx,
                                            move |_, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    sha.clone(),
                                                ));
                                            },
                                        )
                                        .aria_label("Copy commit ID")
                                        .tooltip(u.hint("Copy commit ID"))
                                        .size(u.p(23.)),
                                    )
                                },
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
                    results = results.child(
                        u.hit(format!("hub-item-{i}"), cx, move |s, cx| {
                            s.choose_row(i, cx)
                        })
                        .flex_none()
                        .role(gpui::Role::Button)
                        .aria_label(item.title.clone())
                        .when(focused, |d| d.aria_active_descendant().bg(u.select()))
                        .child(entry),
                    );
                } else {
                    results = results.child(entry);
                }
            }
        }
        let wide = u.width >= 720. * u.type_scale.max(1.);
        let panes = if wide { row().items_stretch() } else { col() };
        body.child(
            panes
                .min_w_0()
                .min_h_0()
                .flex_1()
                .gap(u.p(12.))
                .when(!hub.review, |d| {
                    d.child(self.repository_navigation(u, wide, cx))
                })
                .child(
                    col()
                        .relative()
                        .flex_1()
                        .child(results)
                        .child(gpui_component::scroll::Scrollbar::vertical(&hub.scroll)),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_head_is_bound_to_number_and_repository() {
        let mut hub = Hub {
            query: Query {
                operation: Op::Approve,
                repo: "owner/repo".into(),
                target: "42".into(),
                ..Default::default()
            },
            reviewed: Some(ReviewedPull {
                repository: "Owner/Repo".into(),
                number: "42".into(),
                pull: api::PullRequest {
                    base: "main".into(),
                    base_sha: "a".repeat(40),
                    head: "feature".into(),
                    head_sha: "b".repeat(40),
                    changed_files: 1,
                    additions: 1,
                    deletions: 0,
                    draft: false,
                    merged: false,
                    open: true,
                },
            }),
            ..Default::default()
        };
        assert_eq!(hub.selected_review().unwrap().head_sha, "b".repeat(40));
        hub.query.target = "43".into();
        assert!(hub.selected_review().is_none());
        hub.query.target = "42".into();
        hub.query.repo = "other/repo".into();
        assert!(hub.selected_review().is_none());
    }

    #[test]
    fn agent_transfers_use_only_the_reviewed_local_tip() {
        for action in ["push", "pull_ff"] {
            let tool = |head: &str| Tool::GitHubWrite {
                action: action.into(),
                repo: "owner/repo".into(),
                target: String::new(),
                title: String::new(),
                body: String::new(),
                base: String::new(),
                head: head.into(),
            };
            let snapshot = || Some(("topic".into(), "a".repeat(40)));
            assert!(to_request(tool(""), None).is_err());
            assert!(to_request(tool("other"), snapshot()).is_err());
            let request = to_request(tool(""), snapshot()).unwrap();
            assert_eq!(request.head, "topic");
            assert_eq!(request.expected_tip, Some("a".repeat(40)));
        }
    }

    #[test]
    fn agent_github_requests_preserve_commit_paths_and_page_numbers() {
        let read = |action: &str, target: &str, page| {
            to_request(
                Tool::GitHubRead {
                    action: action.into(),
                    repo: "owner/repo".into(),
                    target: target.into(),
                    page,
                },
                None,
            )
        };
        let commit = read("commit", "topic/branch", 2).unwrap();
        assert!(commit.single_commit());
        assert_eq!(commit.head, "topic/branch");
        assert_eq!(commit.page, 2);
        assert!(read("commit", "bad..ref", 1).is_err());
        for (action, op, target, page) in [
            ("view", Op::View, "18", 1),
            ("review", Op::Review, "18", 3),
            ("branches", Op::Branches, "", 4),
        ] {
            let req = read(action, target, page).unwrap();
            assert_eq!(req.operation, op);
            assert_eq!(req.page, page);
            assert_eq!(req.target, target);
            assert!(!req.operation.writes());
        }
    }

    #[test]
    fn agent_commit_results_include_full_sha_and_keep_late_files_in_budget() {
        let sha = "a".repeat(40);
        let mut rows = vec![Row {
            key: sha.clone(),
            title: "Fix".into(),
            ..Default::default()
        }];
        for i in 1..=30 {
            rows.push(Row {
                title: format!("src/file-{i}.rs"),
                detail: "🪶".repeat(4096),
                file: Some(api::ChangedFile {
                    path: "".into(),
                    previous_path: None,
                    status: "modified".into(),
                    additions: 1,
                    deletions: 0,
                }),
                ..Default::default()
            });
        }
        let text = agent_output(Op::Compare, Some(3), &rows);
        assert!(text.contains(&sha));
        assert!(text.contains("Page 3 · 30"));
        assert!(text.contains("src/file-30.rs"));
        assert!(text.contains("[truncated]"));
        assert!(text.len() <= forge_assistant::agent::MAX_RESULT);
    }

    #[test]
    fn comparison_parser_preserves_branch_paths() {
        let req = to_request(
            Tool::GitHubRead {
                action: "compare".into(),
                repo: "owner/repo".into(),
                target: "main...topic/branch".into(),
                page: 1,
            },
            None,
        )
        .unwrap();
        assert_eq!(req.base, "main");
        assert_eq!(req.head, "topic/branch");
        assert!(!req.operation.writes());
    }
}
