//! The Problems list, the status bar text, and the sheets for language
//! support and for reviewing edits.
use super::*;
use forge_lsp::Severity;
use gpui::Div;
use gpui_component::scroll::Scrollbar;
use refactor::Mark as Line;

/// The compiler puts the summary on the first line and the explanation, such
/// as the types it expected and found, on the next ones.
fn split_message(message: &str) -> (String, String) {
    let (summary, rest) = message.split_once('\n').unwrap_or((message, ""));
    let rest: Vec<_> = rest.split_whitespace().collect();
    (summary.trim().to_owned(), rest.join(" "))
}

impl Host {
    /// Needs the user's attention.
    fn broken(&self) -> bool {
        matches!(self.state, State::Failed(_)) || (self.state == State::Running && !self.healthy)
    }

    /// Servers name their steps for their own developers.
    fn activity(&self) -> String {
        match self.work.as_deref() {
            Some("cargo check") => "Running cargo check…".into(),
            Some(work) if work.starts_with("Indexing") => format!("{work}…"),
            _ if self.loaded => "Checking…".into(),
            _ => "Loading the project…".into(),
        }
    }

    fn headline(&self) -> String {
        let server = self.kind.server();
        match (&self.setup, &self.state) {
            (Setup::Unneeded, _) => "Open a Rust file that belongs to a Cargo project.".into(),
            (Setup::Missing, _) => format!("{server} isn't installed on this computer."),
            (_, State::Failed(reason)) => format!("{server} stopped. {reason}"),
            (_, State::Starting) => match &self.note {
                Some(reason) => format!("Restarting {server}. {reason}"),
                None => format!("Starting {server}…"),
            },
            (_, State::Running) => match &self.note {
                Some(note) if !self.healthy => note.clone(),
                _ if self.busy() => self.activity(),
                Some(note) => note.clone(),
                None => "Running.".into(),
            },
            (_, State::Stopped) => "Ready to start.".into(),
        }
    }
}

impl Language {
    pub(in crate::shell) fn available(&self) -> bool {
        self.hosts.iter().any(|host| host.setup != Setup::Unneeded)
    }

    fn installed(&self) -> bool {
        let mut hosts = self.hosts.iter();
        hosts.any(|host| matches!(host.setup, Setup::Ready(_)))
    }

    /// The first language that could be set up, until the user decides.
    fn offered(&self) -> Option<&Host> {
        let mut hosts = self.hosts.iter().filter(|_| self.allowed.is_none());
        hosts.find(|host| host.setup != Setup::Unneeded)
    }

    /// The one thing to do next, which also answers to Ctrl Enter.
    fn step(&self) -> Option<&'static str> {
        if !self.available() {
            None
        } else if !self.installed() {
            Some("Look again")
        } else if self.allowed != Some(true) {
            Some("Trust this project and turn on")
        } else if self.hosts.iter().any(Host::broken) {
            Some("Try again")
        } else {
            Some("Restart")
        }
    }
}

impl ForgeShell {
    pub(in crate::shell) fn language_offer(&self) -> Option<String> {
        let host = self.language.offered()?;
        Some(format!("Set up {} support", host.kind.name()))
    }

    pub(in crate::shell) fn problems_hint(&self) -> &'static str {
        if self.language.active() {
            "Problems in this project"
        } else {
            "Syntax problems in this file"
        }
    }

    /// `None` when only the syntax check applies.
    pub(in crate::shell) fn language_status(&self, u: &Ui) -> Option<(&'static str, String, Hsla)> {
        let lang = &self.language;
        if let Some(host) = lang.hosts.iter().find(|host| host.broken()) {
            let name = host.kind.name();
            return Some(if host.active() {
                ("error", format!("{name} project error"), u.status_error)
            } else {
                (
                    "warning",
                    format!("{name} support stopped"),
                    u.status_warning,
                )
            });
        }
        if !lang.active() {
            return None;
        }
        let count = counts(lang.errors, lang.warnings);
        if lang.errors > 0 {
            return Some(("error", count, u.status_error));
        }
        if lang.warnings > 0 {
            return Some(("warning", count, u.status_warning));
        }
        let mut waiting = lang.hosts.iter().filter(|host| host.active());
        if let Some(host) = waiting.find(|host| host.state == State::Starting || host.busy()) {
            return Some(("pulse", host.headline(), u.text_secondary));
        }
        Some(("success", count, u.status_success))
    }

    pub(in crate::shell) fn problems(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let lang = &self.language;
        let mut pane = col().flex_1().min_h_0().px(u.p(14.)).pb(u.p(6.));
        let broken = lang.hosts.iter().find(|host| host.broken());
        if let Some(host) = broken.or_else(|| lang.offered()) {
            let offer = "See type errors, definitions and suggestions from a language server.";
            let (icon, tint, text, action) = if host.broken() {
                let (summary, _) = split_message(&host.headline());
                ("warning", u.status_warning, summary, "Details")
            } else {
                ("bug", u.accent_primary, offer.into(), "Set up")
            };
            pane = pane.child(
                row()
                    .flex_none()
                    .min_w_0()
                    .h(u.p(32.))
                    .mb(u.p(3.))
                    .px(u.p(7.))
                    .gap(u.p(8.))
                    .child(u.mark(icon, 16., tint))
                    .child(u.sub(text).flex_1().min_w_0().truncate())
                    .child(
                        u.hit("problems-language", cx, |s, _| {
                            s.open(Some(Sheet::LanguageSupport))
                        })
                        .flex_none()
                        .h(u.p(25.))
                        .px(u.p(9.))
                        .bg(u.select())
                        .child(u.text(action)),
                    ),
            );
        }
        if lang.rows.is_empty() {
            let outline = &self.ui.outline;
            let active = || lang.hosts.iter().filter(|host| host.active());
            let waiting = active().find(|host| host.state == State::Starting || host.busy());
            let tab = self.workspace.current();
            let message = if let Some(host) = waiting {
                host.headline()
            } else if tab.is_some_and(|tab| lang.covers(tab)) {
                if active().all(|host| host.kind.whole_project()) {
                    "No problems in this project.".into()
                } else {
                    "No problems found.".into()
                }
            } else if outline.pending {
                "Checking syntax…".into()
            } else if let Some(message) = &outline.message {
                message.clone()
            } else if self.workspace.current().is_none_or(|t| t.state.is_none()) {
                "Open a source file to check its syntax.".into()
            } else {
                "No syntax errors in this file.".into()
            };
            return pane.child(u.sub(message).p(u.p(7.)));
        }
        let style = u.clone();
        pane.child(
            gpui::uniform_list(
                "problems",
                lang.rows.len(),
                cx.processor(move |shell, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| shell.problem_row(&style, i, cx))
                        .collect()
                }),
            )
            .track_scroll(&lang.scroll)
            .w_full()
            .min_h_0()
            .flex_1(),
        )
    }

    fn problem_row(
        &self,
        u: &Ui,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let (file, severity, (label, rest), code, position, detail) =
            match self.language.rows.get(index)? {
                Row::File {
                    path,
                    errors,
                    warnings,
                } => {
                    let target = path.clone();
                    return Some(
                        u.hit(format!("problem-file-{index}"), cx, move |s, cx| {
                            s.show_problem(Some(&target), None, cx)
                        })
                        .w_full()
                        .h(u.p(28.))
                        .px(u.p(7.))
                        .gap(u.p(8.))
                        .child(u.document(path, 16.))
                        .child(
                            u.text(path.display().to_string())
                                .font_weight(FontWeight::MEDIUM)
                                .min_w_0()
                                .text_ellipsis_start(),
                        )
                        .child(u.sub(counts(*errors, *warnings)).flex_none()),
                    );
                }
                Row::Found { path, index } => {
                    let item = self.language.store.get(path, *index)?;
                    (
                        Some(path.to_path_buf()),
                        item.severity,
                        split_message(&item.message),
                        item.code.clone(),
                        item.range.start,
                        item.message.clone(),
                    )
                }
                Row::Syntax(entry) => {
                    let entry = self.ui.outline.entries.get(*entry)?;
                    let navigation::Destination::Code(position) = entry.target else {
                        return None;
                    };
                    let label = entry.label.clone();
                    let text = (label.clone(), String::new());
                    (None, Severity::Error, text, None, position, label)
                }
            };
        let (icon, tint) = match severity {
            Severity::Error => ("error", u.status_error),
            Severity::Warning => ("warning", u.status_warning),
            Severity::Info => ("info", u.text_secondary),
        };
        let nested = self.language.active();
        Some(
            u.hit(format!("problem-{index}"), cx, move |s, cx| {
                s.show_problem(file.as_deref(), Some(position), cx)
            })
            .w_full()
            .h(u.p(28.))
            .pl(u.p(if nested { 20. } else { 7. }))
            .pr(u.p(7.))
            .gap(u.p(8.))
            .tooltip(u.hint(detail))
            .child(u.mark(icon, 16., tint))
            .child(u.text(label).flex_none().max_w_3_4().truncate())
            .child(u.sub(rest).flex_1().min_w_0().truncate())
            .when_some(code, |d, code| {
                d.child(u.sub(code).flex_none().max_w(u.p(190.)).truncate())
            })
            .child(
                u.sub(format!(
                    "Ln {}, Col {}",
                    position.line + 1,
                    position.character + 1
                ))
                .flex_none(),
            ),
        )
    }

    /// Without a file the position is in the active editor.
    fn show_problem(
        &mut self,
        file: Option<&Path>,
        position: Option<lsp_types::Position>,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = file {
            self.workspace.select(path, false);
            self.workspace.reveal_current();
        }
        self.ui.jump = position.map(|p| (p.line, p.character));
        self.ui.last_editor = None;
        cx.notify();
    }

    pub(in crate::shell) fn language_sheet(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let lang = &self.language;
        let note = |text: &'static str| {
            div()
                .flex_none()
                .py(u.p(4.))
                .text_size(u.p(13.))
                .line_height(u.p(21.))
                .text_color(u.text_secondary)
                .child(text)
        };
        let fact = |label: &'static str, value: String| {
            row()
                .flex_none()
                .min_w_0()
                .gap(u.p(10.))
                .h(u.p(25.))
                .child(u.sub(label).flex_none().w(u.p(70.)))
                .child(
                    u.label(value, 12.4, u.text_primary)
                        .font_family("JetBrains Mono")
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis_start(),
                )
        };
        let mut panel = col().gap(u.p(6.));
        if !lang.available() {
            return panel.child(note(
                "Open a Rust, Go, Python, TypeScript or JavaScript file of this project to see type errors, definitions and suggestions from a language server.",
            ));
        }
        let undecided = lang.allowed != Some(true);
        if undecided && lang.installed() {
            panel = panel.child(note(
                "This starts the language servers that are already installed on this computer. They can run code from the project, such as build scripts, macros or its own compiler, and may download dependencies. Only continue if you trust where this project came from.",
            ));
        }
        for host in lang.hosts.iter().filter(|h| h.setup != Setup::Unneeded) {
            let tint = match host.state {
                _ if host.broken() => u.status_error,
                State::Running => u.status_success,
                _ => u.text_muted,
            };
            let mut card = u.card().p(u.p(12.)).gap(u.p(2.)).child(
                row()
                    .flex_none()
                    .gap(u.p(8.))
                    .child(u.dot(7., tint))
                    .child(u.text(host.kind.name()).font_weight(FontWeight::MEDIUM)),
            );
            card = card.child(
                div()
                    .flex_none()
                    .py(u.p(3.))
                    .text_size(u.p(13.))
                    .line_height(u.p(20.))
                    .text_color(if host.broken() {
                        u.status_error
                    } else {
                        u.text_secondary
                    })
                    .child(host.headline()),
            );
            // rustup installs a launcher even when the component is missing.
            let unusable = matches!(host.state, State::Failed(_)) && host.version.is_none();
            if let Setup::Ready(launch) = &host.setup {
                card = card.child(fact("Program", launch.program.display().to_string()));
            }
            if let Some(version) = &host.version {
                card = card.child(fact("Version", version.clone()));
            }
            if host.setup == Setup::Missing || unusable {
                card = card.child(fact("Install", host.kind.install().into()));
            }
            panel = panel.child(card);
        }
        let hint = if undecided {
            "Wrenna remembers your choice for this project on this device. Syntax checks work either way."
        } else if lang
            .hosts
            .iter()
            .any(|h| h.kind == Kind::Rust && h.broken())
        {
            "Look for a mistake in Cargo.toml, or run cargo check in the terminal to see the cause. Wrenna tries again when you save it."
        } else if lang
            .hosts
            .iter()
            .any(|h| h.kind == Kind::Rust && h.active())
        {
            "Rust type errors appear after you save. Most other problems appear while you type."
        } else if lang.active() {
            "Problems appear while you type."
        } else {
            ""
        };
        panel = panel.when(!hint.is_empty(), |panel| panel.child(note(hint)));
        let action = |id: &'static str, icon: &str, label: &'static str, d: gpui::Stateful<Div>| {
            d.id(id)
                .flex_none()
                .h(u.p(40.))
                .gap(u.p(8.))
                .px(u.p(12.))
                .child(u.icon(icon, 16.))
                .child(u.text(label))
        };
        if let Some(label) = lang.step() {
            let icon = if undecided && lang.installed() {
                "check"
            } else {
                "refresh"
            };
            let hit = u.hit("language-step", cx, Self::language_step);
            panel = panel.child(
                action("language-step", icon, label, hit)
                    .bg(u.select())
                    .child(space())
                    .child(u.sub("Ctrl Enter")),
            );
        }
        if lang.allowed == Some(true) {
            let hit = u.hit("language-off", cx, |s, cx| s.allow_language(false, cx));
            panel = panel.child(action(
                "language-off",
                "stop",
                "Turn off for this project",
                hit,
            ));
        } else if lang.offered().is_some() {
            let hit = u.hit("language-decline", cx, |s, cx| {
                s.allow_language(false, cx);
                s.open(None);
            });
            panel = panel.child(action("language-decline", "close", "Keep off", hit));
        }
        panel
    }

    fn language_step(&mut self, cx: &mut Context<Self>) {
        if self.language.allowed != Some(true) && self.language.installed() {
            self.open(None);
            self.allow_language(true, cx);
        } else {
            self.restart_servers(cx);
        }
    }

    pub(in crate::shell) fn edits_sheet(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let Some(review) = &self.language.review else {
            return col();
        };
        let style = u.clone();
        let height = 21. * u.type_scale.max(1.);
        let rows = (((u.height - 300.) / height).floor() as usize).clamp(4, 20);
        let list = gpui::uniform_list(
            "review-edits",
            review.lines.len(),
            cx.processor(move |s, range: std::ops::Range<usize>, _, _| {
                let Some(review) = &s.language.review else {
                    return vec![];
                };
                let lines = review.lines.get(range).unwrap_or_default().iter();
                lines.map(|line| edit_line(&style, line, height)).collect()
            }),
        )
        .track_scroll(&review.scroll)
        .size_full();
        col()
            .gap(u.p(9.))
            .child(
                row()
                    .flex_none()
                    .gap(u.p(10.))
                    .child(
                        u.text(review.title.clone())
                            .font_weight(FontWeight::MEDIUM)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(u.sub(review.summary()).flex_none()),
            )
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(u.p(rows.min(review.lines.len()) as f32 * height + 12.))
                    .p(u.p(6.))
                    .rounded(u.p(9.))
                    .bg(u.bg_elevated)
                    .child(list)
                    .when(review.lines.len() > rows, |d| {
                        d.child(Scrollbar::vertical(&review.scroll))
                    }),
            )
            .when_some(review.error.clone(), |d, error| {
                d.child(u.label(error, 12.8, u.status_error))
            })
            .child(
                u.hit("apply-edits", cx, Self::apply_review)
                    .flex_none()
                    .h(u.p(40.))
                    .gap(u.p(8.))
                    .px(u.p(12.))
                    .bg(u.select())
                    .child(u.icon("check", 16.))
                    .child(u.text("Apply and save"))
                    .child(space())
                    .child(u.sub("Ctrl Enter")),
            )
    }

    /// Plain Enter does nothing here. These sheets can open right after that
    /// key was pressed, and trusting a project shouldn't be an accident.
    pub(in crate::shell) fn language_sheet_key(
        &mut self,
        key: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = key.modifiers;
        if key.key != "enter" || !(m.control || m.platform) || m.shift || m.alt {
            return false;
        }
        match self.ui.sheet {
            Some(Sheet::LanguageSupport) if self.language.step().is_some() => {
                self.language_step(cx);
            }
            Some(Sheet::ReviewEdits) => self.apply_review(cx),
            _ => return false,
        }
        cx.notify();
        true
    }
}

fn edit_line(u: &Ui, (mark, text): &(Line, String), height: f32) -> Div {
    let line = row().w_full().h(u.p(height)).px(u.p(8.)).gap(u.p(8.));
    let code = |line: Div, sign: &'static str, tint: Hsla| {
        let value = text.replace('\t', "    ");
        let text = |value: String, color| {
            u.label(value, 12.4, color)
                .font_family("JetBrains Mono")
                .whitespace_nowrap()
        };
        line.bg(tint.opacity(0.11))
            .child(text(sign.into(), tint).flex_none())
            .child(text(value, u.text_primary).min_w_0().truncate())
    };
    match mark {
        Line::File => line
            .child(u.document(Path::new(text), 15.))
            .child(u.text(text.clone()).font_weight(FontWeight::MEDIUM)),
        Line::Line => line.child(u.sub(text.clone())),
        Line::Removed => code(line, "−", u.status_error),
        Line::Added => code(line, "+", u.status_success),
    }
}
