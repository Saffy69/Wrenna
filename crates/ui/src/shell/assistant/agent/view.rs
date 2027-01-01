use super::*;

// These labels appear in the in-memory transcript. Never include file
// names, selected text, commands or tool results in a step label.
pub(super) fn label(action: &Action) -> String {
    match action {
        Action::Plan { .. } => "Update plan",
        Action::Editor {
            view: EditorView::Tabs,
        } => "List open tabs",
        Action::Editor {
            view: EditorView::Selection,
        } => "Inspect selection",
        Action::List { .. } => "List project files",
        Action::Read { .. } => "Read file",
        Action::Outline { .. } => "Inspect symbols",
        Action::Search { .. } => "Search code",
        Action::Open { .. } => "Open file",
        Action::Problems {} => "Check diagnostics",
        Action::Edit { changes } => {
            let files = changes
                .iter()
                .map(|c| &c.path)
                .collect::<std::collections::HashSet<_>>();
            if files.len() == 1 {
                "Edit one file"
            } else {
                return format!("Edit {} files", files.len());
            }
        }
        Action::Shell { .. } => "Run command",
        Action::GitRead { action, .. } | Action::GitWrite { action, .. } => {
            return format!("Git  ·  {action}");
        }
        Action::GitHubRead { action, .. } | Action::GitHubWrite { action, .. } => {
            let verb = match action.as_str() {
                "pull_ff" => "fast-forward pull",
                "pull" => "create pull request",
                "pulls" => "list pull requests",
                "issue" => "create issue",
                "view" => "view issue or pull request",
                "edit" => "edit issue or pull request",
                "clear_body" => "clear description",
                "commit" => "inspect commit",
                "create_repo" => "create repository",
                "request_changes" => "request changes",
                "repos" => "list repositories",
                other => other,
            };
            return format!("GitHub  ·  {verb}");
        }
        Action::Collaborate { .. } => "Draft team message",
        Action::Mission { .. } => "Create mission",
        Action::Map { .. } => "Add map node",
        Action::Extensions { action, .. } => match action.as_str() {
            "template" => "Open template",
            "browse" => "Browse extensions",
            _ => "List extensions",
        },
    }
    .into()
}

fn preview(action: &Action, prepared: &Prepared) -> String {
    match prepared {
        Prepared::Issue(query) => return github::preview(query),
        Prepared::Git(review) => return review.preview(),
        Prepared::Transfer((branch, tip)) => {
            let fields = preview(action, &Prepared::Direct);
            return format!("Local branch  {branch}\nCommit  {tip}\n\n{fields}");
        }
        Prepared::Files(patches) => {
            return patches
                .iter()
                .map(|patch| patch.review.as_str())
                .collect::<Vec<_>>()
                .join("\n");
        }
        Prepared::Direct => {}
    }
    match action {
        Action::Shell { command } => command.clone(),
        Action::Read { path, start } => {
            let line = if start.is_empty() { "1" } else { start };
            format!("{path}\nFrom line {line} · up to 500 lines")
        }
        Action::Outline { path } => format!("{path}\nSymbols and syntax errors"),
        Action::Open { path, line } => format!("{path}\nGo to line {line}"),
        Action::List { filter } if filter.is_empty() => "List visible project files".into(),
        Action::List { filter } => format!("File paths containing {filter:?}"),
        Action::Search { query, filter } if filter.is_empty() => {
            format!("Search saved files for {query:?}")
        }
        Action::Search { query, filter } => {
            format!("Search saved files for {query:?}\nPaths containing {filter:?}")
        }
        Action::Editor { view: EditorView::Tabs } => {
            "List open project text files, the active tab and unsaved status. Excludes file contents.".into()
        }
        Action::Editor { view: EditorView::Selection } => {
            "Read the active project file’s name, cursor positions and selected text, including unsaved edits.".into()
        }
        Action::Problems {} => "Errors and warnings from the language server if it is on,\nor syntax errors in the active file".into(),
        Action::Mission { text } | Action::Collaborate { text } => text.clone(),
        _ => {
            // Keep every supplied field visible, including empty fields that
            // determine defaults. Quote values to preserve whitespace.
            let args = serde_json::to_value(action).expect("tool arguments");
            args["arguments"]
                .as_object()
                .expect("object arguments")
                .iter()
                .map(|(key, value)| format!("{key}  {value}"))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
}

fn visible_text(text: &str) -> String {
    use std::fmt::Write;
    let mut display = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\n' | '\t' => display.push(ch),
            '\r' => display.push('␍'),
            '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => {
                let _ = write!(display, "⟨U+{:04X}⟩", ch as u32);
            }
            ch if ch.is_control() => {
                let _ = write!(display, "⟨U+{:04X}⟩", ch as u32);
            }
            _ => display.push(ch),
        }
    }
    display
}

fn review_text(u: &Ui, text: &str, diff: bool) -> gpui::StyledText {
    let mut offset = 0;
    let mut highlights = Vec::new();
    if diff {
        for line in text.split_inclusive('\n') {
            let color = if line.starts_with("+ ") {
                u.status_success
            } else if line.starts_with("- ") {
                u.status_error
            } else if line.starts_with("@@") {
                u.active()
            } else {
                u.text_primary
            };
            highlights.push((
                offset..offset + line.len(),
                gpui::HighlightStyle {
                    color: Some(color),
                    ..Default::default()
                },
            ));
            offset += line.len();
        }
    }
    gpui::StyledText::new(text.to_owned()).with_highlights(highlights)
}

/// Format a snapshot once per ticket. Paging and scrolling must never alter
/// the original result or the action awaiting approval.
#[derive(Default)]
pub(super) struct ReviewText {
    content: String,
    pages: Vec<std::ops::Range<usize>>,
    page: usize,
    scroll: gpui::ScrollHandle,
}

impl ReviewText {
    pub(super) fn new(pending: &Pending) -> Self {
        let content = match pending {
            Pending::Approval { call, prepared } => visible_text(&preview(&call.action, prepared)),
            Pending::Result { output, .. } => visible_text(output),
            Pending::Executing(_) => unreachable!("an executing action has no review"),
        };
        Self {
            pages: response::pages(&content),
            content,
            ..Self::default()
        }
    }

    fn select(&mut self, page: usize) {
        if page != self.page && page < self.pages.len() {
            self.page = page;
            self.scroll = gpui::ScrollHandle::new();
        }
    }

    fn scroll(&self, key: &str) -> bool {
        let mut offset = self.scroll.offset();
        let bottom = -self.scroll.max_offset().y;
        let amount = self.scroll.bounds().size.height * 0.85;
        match key {
            "up" => offset.y += px(36.),
            "down" => offset.y -= px(36.),
            "pageup" => offset.y += amount,
            "pagedown" => offset.y -= amount,
            "home" => offset.y = px(0.),
            "end" => offset.y = bottom,
            _ => return false,
        }
        offset.y = offset.y.clamp(bottom, px(0.));
        self.scroll.set_offset(offset);
        true
    }
}

impl ForgeShell {
    /// Enter has no authority until the user deliberately focuses the
    /// current review. The first choice always declines or withholds.
    pub(in crate::shell) fn agent_review_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        assistant_focused: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(agent) = &self.ui.models.agent else {
            return false;
        };
        if !agent.reviewing
            || !self.active_agent(agent.id)
            || self.ui.sheet.is_some()
            || self.ui.chats.menu
            || !self
                .ui
                .last_view
                .is_some_and(|view| self.ui.composer_visible(view))
            || key.modifiers.control
            || key.modifiers.platform
        {
            return false;
        }
        let buttons = &agent.review_buttons;
        let selected = buttons.iter().position(|button| button.is_focused(window));
        if key.modifiers.alt {
            if key.key == "r" && !key.modifiers.shift && (assistant_focused || selected.is_some()) {
                self.ui.chats.active().scroll.scroll_to_bottom();
                buttons[0].focus(window, cx);
                return true;
            }
            return false;
        }
        let Some(index) = selected else {
            return false;
        };
        match key.key.as_str() {
            "tab" => buttons[1 - index].focus(window, cx),
            "escape" => self.ui.focus_assistant(),
            "left" | "right" if !key.modifiers.shift => {
                let review = &mut self.ui.models.agent.as_mut().unwrap().review_text;
                let page = if key.key == "left" {
                    review.page.saturating_sub(1)
                } else {
                    review.page + 1
                };
                review.select(page);
            }
            "enter" | "space" if !key.modifiers.shift => {
                let ticket = agent.ticket;
                self.ui.focus_assistant();
                self.decide(ticket, index == 1, cx);
            }
            key_name => return !key.modifiers.shift && agent.review_text.scroll(key_name),
        }
        true
    }

    /// Decisions always happen in the conversation, even if the user has
    /// navigated elsewhere while a command or network request was in flight.
    pub(in crate::shell) fn agent_review_label(&self) -> Option<&'static str> {
        let agent = self.ui.models.agent.as_ref()?;
        if !agent.reviewing || !self.active_agent(agent.id) {
            return None;
        }
        match &agent.pending {
            Some(Pending::Result { .. }) => Some("Review agent result"),
            Some(Pending::Approval { .. }) => Some("Review agent action"),
            _ => None,
        }
    }

    pub(in crate::shell::assistant) fn agent_card(
        &self,
        u: &Ui,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let a = self.ui.models.agent.as_ref()?;
        if index + 1 != self.ui.chats.active().turns.len()
            || !a.reviewing
            || !self.active_agent(a.id)
        {
            return None;
        }
        let (call, sharing) = match a.pending.as_ref()? {
            Pending::Approval { call, .. } => (call, false),
            Pending::Result { call, .. } => (call, true),
            _ => return None,
        };
        let ticket = a.ticket;
        let ReviewText {
            content,
            pages,
            page,
            scroll,
        } = &a.review_text;
        let page = *page;
        let diff = !sharing && matches!(call.action, Action::Edit { .. });
        let display = review_text(u, &content[pages[page].clone()], diff);
        let (icon, title, _, _) = TOOLS.iter().find(|t| t.3 == call.action.access())?;
        let risk = matches!(
            call.action.access(),
            Access::GitHubWrite | Access::GitWrite | Access::Edit | Access::Shell
        );
        let color = if risk && !sharing {
            u.status_warning
        } else {
            u.active()
        };
        let location = a.root.display().to_string();
        let heading = if sharing { "Share result" } else { *title };
        let help = if sharing {
            format!(
                "Review for secrets. Share sends this result to {}.",
                self.ui.models.provider()?.destination()
            )
        } else {
            match call.action.access() {
                Access::Shell => format!(
                    "Run in {location} with your account permissions. This shell is not sandboxed."
                ),
                Access::Edit => format!(
                    "Save the listed changes to disk in {location}. Check each replacement before approving."
                ),
                Access::GitWrite => format!(
                    "Change the local repository in {location}. Review the branch and paths before approving."
                ),
                Access::GitHubWrite => {
                    "This can change a repository or publish content using your connected account."
                        .into()
                }
                _ => format!(
                    "Allow this action once in {location}. You can review the result before sharing it."
                ),
            }
        };
        let approve = if sharing {
            "Share result"
        } else {
            match call.action {
                Action::Shell { .. } => "Run once",
                Action::Edit { .. } => "Save changes",
                _ => "Allow once",
            }
        };
        let decline = if sharing { "Withhold" } else { "Decline" };
        let focus = u.border_focus;
        Some(
            col()
                .flex_none()
                .p(u.p(12.))
                .gap(u.p(9.))
                .rounded(u.p(14.))
                .border_1()
                .border_color(color.opacity(0.4))
                .bg(color.opacity(0.045))
                .child(
                    row()
                        .gap(u.p(8.))
                        .child(surfaces::glyph(u, icon, 30., color))
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    u.label(heading, 14., u.text_primary)
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(u.sub(label(&call.action))),
                        ),
                )
                .when(!sharing && !call.note.is_empty(), |d| {
                    d.child(
                        col()
                            .id(format!("agent-note-{ticket}"))
                            .overflow_y_scroll()
                            .max_h(u.p(88.))
                            .flex_none()
                            .child(options::detail(u, visible_text(&call.note)).flex_none()),
                    )
                })
                .child(options::detail(u, help).text_color(u.ink()))
                .child(
                    col()
                        .id(format!("agent-review-{ticket}-{page}"))
                        .track_scroll(scroll)
                        .overflow_y_scroll()
                        .max_h(u.p(225.))
                        .flex_none()
                        .p(u.p(10.))
                        .bg(u.bg_canvas)
                        .rounded(u.p(8.))
                        .child(
                            div()
                                .min_w_0()
                                .flex_none()
                                .text_size(u.p(12.5 * u.type_scale))
                                .font_family("JetBrains Mono")
                                .text_color(u.text_primary)
                                .line_height(u.p(18. * u.type_scale))
                                .child(display),
                        ),
                )
                .when(pages.len() > 1, |d| {
                    d.child(response::pager(
                        u,
                        "agent-review",
                        page,
                        pages.len(),
                        cx,
                        move |s, selected| {
                            if let Some(agent) = &mut s.ui.models.agent
                                && agent.ticket == ticket
                                && agent.reviewing
                            {
                                agent.review_text.select(selected);
                            }
                        },
                    ))
                })
                .child(
                    row()
                        .flex_wrap()
                        .gap(u.p(6.))
                        .justify_end()
                        .child(
                            u.hit(format!("deny-agent-{ticket}"), cx, move |s, cx| {
                                s.decide(ticket, false, cx)
                            })
                            .aria_label(decline)
                            .track_focus(&a.review_buttons[0])
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .focus(move |s| s.border_color(focus))
                            .tooltip(
                                u.hint("Focus review  ·  Alt R    Scroll  ·  ↑ ↓    Pages  ·  ← →"),
                            )
                            .h(u.p(30.))
                            .px(u.p(10.))
                            .bg(u.hover())
                            .child(u.text(decline)),
                        )
                        .child(
                            u.hit(format!("approve-agent-{ticket}"), cx, move |s, cx| {
                                s.decide(ticket, true, cx)
                            })
                            .aria_label(approve)
                            .track_focus(&a.review_buttons[1])
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .focus(move |s| s.border_color(focus))
                            .tooltip(u.hint("Focus review  ·  Alt R, then Tab"))
                            .h(u.p(30.))
                            .px(u.p(12.))
                            .bg(color.opacity(0.17))
                            .child(
                                u.label(approve, 13., color)
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn github_transfers_show_the_reviewed_branch_and_commit_with_the_destination() {
        for name in ["push", "pull_ff", "fetch"] {
            let action = Action::GitHubWrite {
                action: name.into(),
                repo: "team/editor".into(),
                target: String::new(),
                title: String::new(),
                body: String::new(),
                head: String::new(),
                base: String::new(),
            };
            assert_eq!(Prepared::needs_snapshot(&action), name != "fetch");
            if name != "fetch" {
                let tip = "1".repeat(40);
                let text = preview(
                    &action,
                    &Prepared::Transfer(("develop".into(), tip.clone())),
                );
                assert!(text.contains(&tip));
                assert!(text.contains("Local branch  develop"));
                assert!(text.contains("team/editor"));
                assert!(text.contains(name));
            }
        }
    }
    #[test]
    fn review_pages_preserve_all_lines_and_clamp_navigation() {
        let content = visible_text(&"+ use 🪶;\r\n".repeat(129));
        let mut view = ReviewText {
            pages: response::pages(&content),
            content: content.clone(),
            ..Default::default()
        };
        let mut seen = String::new();
        assert_eq!(view.pages.len(), 3);
        for page in 0..view.pages.len() {
            view.select(page);
            seen.push_str(&view.content[view.pages[view.page].clone()]);
        }
        assert_eq!(seen, content);
        view.select(view.pages.len());
        assert_eq!(view.page, 2);
        assert!(!view.scroll("enter"));
        assert!(view.scroll("pagedown"));
    }

    #[test]
    fn edits_require_both_permissions_and_shell_is_opt_in() {
        let mut ui = Session::default();
        assert_eq!(ui.allowed(), [Access::Plan]);
        ui.toggle_tool(1);
        assert!(!ui.allowed().contains(&Access::Edit));
        ui.toggle_tool(0);
        assert!(ui.allowed().contains(&Access::Edit));
        assert!(!ui.allowed().contains(&Access::Shell));
        ui.toggle_tool(2);
        assert!(ui.allowed().contains(&Access::Shell));
    }
    #[test]
    fn review_keeps_exact_command_and_utf8_limits() {
        let command = "cargo test -- --nocapture".to_string();
        assert_eq!(
            preview(
                &Action::Shell {
                    command: command.clone()
                },
                &Prepared::Direct
            ),
            command
        );
        let result = bounded("🌱".repeat(25000));
        assert!(result.len() <= MAX_RESULT && result.contains("Truncated"));
        let output = format!("Failed(1)\n{}\nerror: missing field", "🌱".repeat(25000));
        let result = command_excerpt(output);
        assert!(result.len() <= MAX_RESULT);
        assert!(result.starts_with("Failed(1)\n"));
        assert!(result.ends_with("error: missing field"));
        assert!(result.contains("omitted"));
        assert_eq!(
            visible_text("left\u{202e}right\r\n"),
            "left⟨U+202E⟩right␍\n"
        );
    }
}
