use super::*;

fn preview(action: &Action) -> String {
    match action {
        Action::Shell { command } => command.clone(),
        Action::Edit { changes } => changes
            .iter()
            .map(|change| {
                let mut result = format!(
                    "{}  {}\n",
                    if change.before.is_empty() {
                        "Create"
                    } else {
                        "Edit"
                    },
                    change.path
                );
                if !change.before.is_empty() {
                    for line in change.before.split('\n') {
                        result.push_str(&format!("- {line}\n"));
                    }
                }
                for line in change.after.split('\n') {
                    result.push_str(&format!("+ {line}\n"));
                }
                result
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => {
            let args = serde_json::to_value(action).expect("tool arguments");
            serde_json::to_string_pretty(&args["arguments"]).unwrap_or_default()
        }
    }
}

impl ForgeShell {
    /// Decisions always happen in the conversation, even if the user has
    /// navigated elsewhere while a command or network request was in flight.
    pub(in crate::shell) fn agent_review_link(
        &self,
        u: &Ui,
        view: View,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let agent = self.ui.models.agent.as_ref()?;
        if !agent.reviewing || !self.active_agent(agent.id) || self.ui.composer_visible(view) {
            return None;
        }
        let label = match &agent.pending {
            Some(Pending::Result { .. }) => "Review agent result",
            Some(Pending::Approval { .. }) => "Review agent action",
            _ => return None,
        };
        let ticket = agent.ticket;
        let link = u
            .hit("return-to-agent", cx, move |s, cx| {
                if s.ui
                    .models
                    .agent
                    .as_ref()
                    .is_some_and(|a| a.ticket == ticket && a.reviewing)
                {
                    s.ui.show_chat();
                    s.ui.chats.active().scroll.scroll_to_bottom();
                    s.run_command("env.ai", cx);
                }
            })
            .aria_label(label)
            .px(u.p(12.))
            .h(u.p(36.))
            .gap(u.p(8.))
            .child(u.icon("ai", 16.).text_color(u.active()))
            .child(
                u.label(label, 13., u.text_primary)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(u.icon("right", 14.).text_color(u.text_muted));
        Some(
            div()
                .absolute()
                .right(u.p(18.))
                .bottom(u.p(45.))
                .occlude()
                .bg(u.bg_elevated)
                .border_1()
                .border_color(u.hairline())
                .rounded(u.p(12.))
                .shadow_md()
                .child(link),
        )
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
        let (call, content, sharing) = match a.pending.as_ref()? {
            Pending::Approval { call, .. } => (call, preview(&call.action), false),
            Pending::Result { call, output } => (call, output.clone(), true),
            _ => return None,
        };
        let ticket = a.ticket;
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
            "Allow once"
        };
        let decline = if sharing { "Withhold" } else { "Decline" };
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
                    row().gap(u.p(8.)).child(u.tile(icon, 28., color)).child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(
                                u.label(heading, 14., u.text_primary)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(u.sub(call.action.name().replace('_', " "))),
                    ),
                )
                .when(!sharing && !call.note.is_empty(), |d| {
                    d.child(options::detail(u, call.note.clone()))
                })
                .child(options::detail(u, help).text_color(u.ink()))
                .child(
                    col()
                        .id(format!("agent-review-{ticket}"))
                        .overflow_y_scroll()
                        .max_h(u.p(225.))
                        .flex_none()
                        .p(u.p(10.))
                        .bg(u.bg_canvas)
                        .rounded(u.p(8.))
                        .child(
                            div()
                                .text_size(u.p(12.5))
                                .font_family("JetBrains Mono")
                                .text_color(u.text_primary)
                                .line_height(u.p(18.))
                                .child(content),
                        ),
                )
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
            preview(&Action::Shell {
                command: command.clone()
            }),
            command
        );
        let result = bounded("🌱".repeat(25000));
        assert!(result.len() <= MAX_RESULT && result.contains("Truncated"));
    }
}
