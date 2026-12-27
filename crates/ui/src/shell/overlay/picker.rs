//! Keyboard and mouse navigation for commands, paths, symbols and project search.
use super::*;
use gpui::{ScrollStrategy, StyledText, uniform_list};
use gpui_component::scroll::Scrollbar;

struct Choice {
    label: String,
    detail: String,
    action: ChoiceAction,
}
enum ChoiceAction {
    Command(String),
    Quick(usize),
    Sierra,
    Tab(usize),
    File(PathBuf),
    Open(Sheet),
    Jump(lsp_types::Position),
    Problem(lsp_types::Position),
    Match(PathBuf, lsp_types::Position),
}
impl ForgeShell {
    fn choices(&self) -> Vec<Choice> {
        if self.ui.sheet == Some(SearchProject) {
            return self
                .ui
                .search
                .results
                .iter()
                .map(|hit| Choice {
                    label: hit.path.display().to_string(),
                    detail: format!(
                        "Ln {}, Col {}",
                        hit.position.line + 1,
                        hit.position.character + 1
                    ),
                    action: ChoiceAction::Match(hit.path.clone(), hit.position),
                })
                .collect();
        }
        if matches!(self.ui.sheet, Some(Files | Symbols)) {
            return self
                .ui
                .navigator
                .visible()
                .map(|e| Choice {
                    label: e.label.clone(),
                    detail: e.detail.clone(),
                    action: match &e.target {
                        navigation::Destination::File(path) => ChoiceAction::File(path.clone()),
                        navigation::Destination::Code(pos) if e.problem => {
                            ChoiceAction::Problem(*pos)
                        }
                        navigation::Destination::Code(pos) => ChoiceAction::Jump(*pos),
                    },
                })
                .collect();
        }
        let q = self.ui.draft.trim().to_lowercase();
        let tabs = || {
            self.workspace.tabs.iter().enumerate().filter_map(|(i, t)| {
                let path = t.path.display().to_string();
                path.to_lowercase().contains(&q).then(|| Choice {
                    label: path,
                    detail: match (t.dirty, t.scratch, i == self.workspace.current_index()) {
                        (true, true, _) => "Unsaved scratch",
                        (true, _, _) => "Modified",
                        (_, true, _) => "Scratch tab",
                        (_, _, true) => "Current tab",
                        _ => "Open tab",
                    }
                    .into(),
                    action: ChoiceAction::Tab(i),
                })
            })
        };
        if self.ui.sheet == Some(Tabs) {
            return tabs().collect();
        }
        let mut choices = vec![];
        for (i, (_, label)) in tools::ACTIONS.into_iter().enumerate() {
            if label.to_lowercase().contains(&q) {
                choices.push(Choice {
                    label: label.to_owned(),
                    detail: match i {
                        1 => "Ctrl O",
                        2 => "Ctrl Shift T",
                        3 => "Ctrl 6",
                        _ => "Quick action",
                    }
                    .into(),
                    action: ChoiceAction::Quick(i),
                })
            }
        }
        if "open sierra example".contains(&q) {
            choices.push(Choice {
                label: "Open Sierra example".into(),
                detail: "Project".into(),
                action: ChoiceAction::Sierra,
            });
        }
        choices.extend(tabs());
        for sheet in [
            Files,
            Tabs,
            Symbols,
            SearchProject,
            Shortcuts,
            GoTo,
            SaveAs,
            NewFile,
            Missions,
            Metrics,
            Notifications,
            LiveSessions,
            Sessions,
            Profile,
            GitStatus,
            Run,
            Branch,
        ] {
            if (sheet == Branch && self.workspace.root.is_some())
                || (matches!(sheet, GitStatus | Run) && self.workspace.root.is_none())
                || (sheet == Run && self.project.running.is_some())
            {
                continue;
            }
            let title = if sheet == GitStatus {
                "Git status and changes"
            } else {
                sheet.title()
            };
            if title.to_lowercase().contains(&q) {
                choices.push(Choice {
                    label: title.into(),
                    detail: match sheet {
                        Files => "Ctrl P",
                        Tabs => "Ctrl Shift E",
                        Symbols => "Ctrl Shift O",
                        SearchProject => "Ctrl Shift F",
                        Shortcuts => "F1",
                        GoTo => "Ctrl G",
                        NewFile => "Ctrl N",
                        SaveAs => "Ctrl Shift S",
                        _ => "Workspace",
                    }
                    .into(),
                    action: ChoiceAction::Open(sheet),
                })
            }
        }
        for c in self.core.lock().commands().filter(&q) {
            let duplicate = match c.id.as_str() {
                "palette.toggle" => true,
                "theme.toggle" => choices
                    .iter()
                    .any(|item| matches!(item.action, ChoiceAction::Quick(2))),
                "env.extensions" => choices
                    .iter()
                    .any(|item| matches!(item.action, ChoiceAction::Quick(3))),
                _ => false,
            };
            if duplicate {
                continue;
            }
            choices.push(Choice {
                label: c.title.clone(),
                detail: c
                    .shortcut
                    .as_deref()
                    .map(shortcut)
                    .unwrap_or_else(|| c.category.clone()),
                action: ChoiceAction::Command(c.id.clone()),
            })
        }
        // Commands stay in place as the background file scan completes.
        if !q.is_empty() {
            for entry in self.ui.navigator.visible() {
                if let navigation::Destination::File(path) = &entry.target
                    && !self
                        .workspace
                        .tabs
                        .iter()
                        .any(|t| !t.scratch && t.path == *path)
                {
                    choices.push(Choice {
                        label: entry.label.clone(),
                        detail: "Project".into(),
                        action: ChoiceAction::File(path.clone()),
                    });
                }
            }
        }
        choices
    }
    pub(super) fn choose(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(choice) = self.choices().into_iter().nth(i) else {
            return;
        };
        self.open(None);
        match choice.action {
            ChoiceAction::Command(cmd) => self.run_command(&cmd, cx),
            ChoiceAction::Quick(i) => self.quick(i, cx),
            ChoiceAction::Sierra => self.open_sierra(cx),
            ChoiceAction::Tab(i) => {
                self.workspace.select_tab(i);
                self.run_command("env.editor", cx)
            }
            ChoiceAction::File(p) => {
                self.workspace.select(&p, false);
                self.run_command("env.editor", cx)
            }
            ChoiceAction::Open(LiveSessions) => {
                self.run_command("env.collaboration", cx);
                self.show_sessions(cx);
            }
            ChoiceAction::Open(GitStatus) => self.git_status(cx),
            ChoiceAction::Open(sheet) => self.open(Some(sheet)),
            ChoiceAction::Match(path, position) => {
                self.workspace.select(&path, false);
                self.ui.jump = Some((position.line, position.character));
                self.run_command("env.editor", cx);
            }
            ChoiceAction::Problem(pos) | ChoiceAction::Jump(pos) => {
                self.ui.jump = Some((pos.line, pos.character));
                self.run_command("env.editor", cx)
            }
        }
    }

    pub(super) fn navigate_picker(&mut self, key: &str) {
        let count = self.choices().len();
        let page = {
            let state = self.ui.picker_scroll.0.borrow();
            // UniformList stores the whole viewport as item.size. Compute
            // the visible row count from the fraction of the total height.
            state
                .last_item_size
                .filter(|s| s.contents.height > px(0.))
                .map_or(6, |s| {
                    ((s.item.height / s.contents.height) * count as f32).round() as usize
                })
        };
        self.ui.selected = next_row(self.ui.selected, count, page, key);
        self.ui
            .picker_scroll
            .scroll_to_item(self.ui.selected, ScrollStrategy::Nearest);
    }

    pub(in crate::shell) fn switch_picker(&mut self, mode: Sheet) {
        if self.ui.sheet != Some(mode) {
            let query = std::mem::take(&mut self.ui.draft);
            self.open(Some(mode));
            self.ui.draft = query;
            if mode == Tabs && self.ui.draft.trim().is_empty() {
                self.ui.selected = self.workspace.current_index();
                self.ui
                    .picker_scroll
                    .scroll_to_item(self.ui.selected, ScrollStrategy::Nearest);
            }
        }
    }

    fn picker_row(
        &self,
        u: &Ui,
        choice: &Choice,
        i: usize,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected = self.ui.selected == i;
        let tint = if selected { u.active() } else { u.ink() };
        let icon = match &choice.action {
            ChoiceAction::Quick(i) => u.mark(tools::ACTIONS[*i].0, 18., tint).into_any_element(),
            ChoiceAction::Sierra => img("sierra.svg").size(u.p(20.)).into_any_element(),
            ChoiceAction::File(path) | ChoiceAction::Match(path, _) => {
                u.document(path, 20.).into_any_element()
            }
            ChoiceAction::Tab(index) => u
                .document(&self.workspace.tabs[*index].path, 20.)
                .into_any_element(),
            ChoiceAction::Open(s) => u.mark(s.glyph(), 18., tint).into_any_element(),
            ChoiceAction::Command(cmd) => u.mark(command_icon(cmd), 18., tint).into_any_element(),
            ChoiceAction::Problem(_) => u.mark("warning", 18., u.status_error).into_any_element(),
            ChoiceAction::Jump(_) => u.label("ƒ", 17., tint).into_any_element(),
        };
        let label = row()
            .w_full()
            .gap(u.p(12.))
            .when(matches!(choice.action, ChoiceAction::Tab(index) if self.workspace.tabs[index].dirty), |d| {
                d.child(u.dot(6., u.accent_primary))
            })
            .child(
                u.text(choice.label.clone())
                    .flex_1()
                    .text_ellipsis_start()
                    .when(selected, |d| d.font_weight(FontWeight::MEDIUM)),
            )
            .child(
                u.sub(choice.detail.clone())
                    .flex_none()
                    .when(choice.detail.starts_with("Ctrl "), |d| {
                        d.px(u.p(6.)).py(u.p(1.)).bg(u.hover()).rounded(u.p(5.))
                    }),
            );
        let mut lines = col().flex_1().gap(u.p(3.)).child(label);
        if let Some(hit) = self.ui.search.results.get(i) {
            let snippet = StyledText::new(hit.excerpt.clone()).with_highlights([(
                hit.highlight.clone(),
                gpui::HighlightStyle {
                    color: Some(u.active()),
                    background_color: Some(u.accent_primary.opacity(0.15)),
                    ..Default::default()
                },
            )]);
            lines = lines.child(
                div()
                    .text_size(u.p(12.5 * u.type_scale))
                    .font_family("JetBrains Mono")
                    .text_color(u.text_secondary)
                    .line_height(u.p(18. * u.type_scale))
                    .truncate()
                    .child(snippet),
            );
        }
        div()
            .h(u.p(height))
            .py(u.p(1.))
            .pl(u.p(8.))
            .pr(u.p(12.))
            .child(
                u.choice(
                    format!("choice-{i}"),
                    selected.then(|| u.select()),
                    cx,
                    move |s, cx| s.choose(i, cx),
                )
                .size_full()
                .px(u.p(12.))
                .gap(u.p(11.))
                .aria_label(choice.label.clone())
                .aria_selected(selected)
                .when(choice.label.len() > 44, |d| {
                    d.tooltip(u.hint(choice.label.clone()))
                })
                .child(row().w(u.p(22.)).flex_none().justify_center().child(icon))
                .child(lines),
            )
    }

    fn picker_message(&self, sheet: Sheet) -> &str {
        match sheet {
            SearchProject if self.ui.search.busy => "Searching saved project files…",
            SearchProject if self.ui.search.completed => "No matches in saved files",
            SearchProject => "Press Enter to search saved files in this project",
            Palette if !self.ui.navigator.loading => "No matching commands or files",
            Tabs if self.workspace.tabs.is_empty() => "No open tabs",
            Tabs => "No matching tabs",
            _ => &self.ui.navigator.message,
        }
    }

    pub(super) fn picker(&self, u: &Ui, sheet: Sheet, cx: &mut Context<Self>) -> Div {
        let options = self.choices();
        let count = options.len();
        let search = sheet == SearchProject;
        let start_search = search && count == 0;
        let field = row()
            .flex_none()
            .h(u.p(58.))
            .px(u.p(18.))
            .gap(u.p(5.))
            .child(u.mark("search", 20., u.ink()))
            .when_some(self.ui.field.as_ref(), |d, field| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(u.p(16. * u.type_scale))
                        .child(
                            Input::new(field)
                                .appearance(false)
                                .bordered(false)
                                .aria_label(sheet.title()),
                        ),
                )
            })
            .when(
                start_search && !self.ui.search.busy && !self.ui.draft.trim().is_empty(),
                |d| {
                    d.child(
                        u.hit("search-project", cx, Self::submit)
                            .h(u.p(28.))
                            .px(u.p(10.))
                            .bg(u.select())
                            .child(
                                u.label("Search", 13., u.active())
                                    .font_weight(FontWeight::MEDIUM),
                            ),
                    )
                },
            )
            .child(
                u.button("close-picker", "close", cx, |s, _| s.open(None))
                    .size(u.p(26.))
                    .rounded_full()
                    .aria_label("Close")
                    .tooltip(u.hint("Close  ·  Esc")),
            );
        let mut modes = row()
            .h(u.p(40.))
            .pl(u.p(13.))
            .pr(u.p(20.))
            .gap(u.p(4.))
            .flex_none();
        for (mode, title, tip) in [
            (Palette, "All", "Commands and files  ·  Ctrl K"),
            (Files, "Files", "Open file  ·  Ctrl P"),
            (Tabs, "Tabs", "Open tabs  ·  Ctrl Shift E"),
            (Symbols, "Symbols", "Symbols and errors  ·  Ctrl Shift O"),
            (SearchProject, "In files", "Search project  ·  Ctrl Shift F"),
        ] {
            let on = mode == sheet;
            modes = modes.child(
                u.choice(
                    format!("picker-{title}"),
                    on.then(|| u.hover()),
                    cx,
                    move |s, _| s.switch_picker(mode),
                )
                .h(u.p(27.))
                .px(u.p(10.))
                .aria_selected(on)
                .aria_label(title)
                .tooltip(u.hint(tip))
                .child(
                    u.label(
                        title,
                        12.5,
                        if on { u.text_primary } else { u.text_secondary },
                    )
                    .font_weight(if on {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    }),
                ),
            );
        }
        let status = if self.ui.navigator.loading || self.ui.search.busy {
            "Searching…".into()
        } else if count == 0 {
            String::new()
        } else if search && count == files::SEARCH_LIMIT {
            format!("First {count} matches")
        } else {
            format!("{} of {count}", self.ui.selected + 1)
        };
        modes = modes.child(space()).child(u.sub(status));
        let mut picker = col().flex_none().child(field).child(u.line()).child(modes);
        if count == 0 {
            picker = picker.child(
                col()
                    .h(u.p(91.))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .child(
                        u.text(self.picker_message(sheet).to_owned())
                            .text_color(u.text_secondary),
                    ),
            );
        } else {
            let height = if search { 60. } else { 41. } * u.type_scale.max(1.);
            let rows = (((u.height - 260.) / height).floor() as usize)
                .clamp(3, if search { 7 } else { 9 })
                .min(count);
            let style = u.clone();
            let scroll = &self.ui.picker_scroll;
            let list = uniform_list(
                "picker-results",
                count,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| s.picker_row(&style, &options[i], i, height, cx))
                        .collect()
                }),
            )
            .track_scroll(scroll)
            .size_full();
            picker = picker.child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(u.p(rows as f32 * height))
                    .overflow_hidden()
                    .child(list)
                    .when(count > rows, |d| d.child(Scrollbar::vertical(scroll))),
            );
        }
        let mut footer = row().px(u.p(18.)).h(u.p(42.)).gap(u.p(6.));
        let action = if start_search {
            "Search"
        } else if sheet == Palette {
            "Select"
        } else {
            "Open"
        };
        for (key, label) in [("↑ ↓", "Navigate"), ("Enter", action), ("Esc", "Close")] {
            if count == 0 && (key == "↑ ↓" || (key == "Enter" && !start_search)) {
                continue;
            }
            footer = footer
                .child(
                    u.label(key, 11.75, u.ink())
                        .px(u.p(5.))
                        .py(u.p(1.))
                        .rounded(u.p(5.))
                        .bg(u.hover()),
                )
                .child(u.sub(label).mr(u.p(11.)));
        }
        picker
            .child(div().h(u.p(8.)).flex_none())
            .child(u.line())
            .child(footer)
    }
}

fn next_row(row: usize, count: usize, page: usize, key: &str) -> usize {
    let last = count.saturating_sub(1);
    let row = row.min(last);
    match key {
        "up" if row == 0 => last,
        "up" => row - 1,
        "down" if row == last => 0,
        "down" => row + 1,
        "pageup" => row.saturating_sub(page.max(1)),
        "pagedown" => row.saturating_add(page.max(1)).min(last),
        _ => row,
    }
}

fn command_icon(id: &str) -> &'static str {
    match id {
        "env.editor" => "editor",
        "env.ai" => "ai",
        "env.collaboration" => "team",
        "env.mission_control" => "home",
        "env.model_cockpit" => "models",
        "env.extensions" => "extensions",
        "env.settings" => "settings",
        "dock.toggle_left" => "sidebar",
        "dock.toggle_right" => "dock",
        "dock.toggle_bottom" => "bottom",
        "theme.toggle" | "theme.toggle_glass" => "appearance",
        "workspace.open_current" => "folder",
        "diagnostics.ping_task" => "pulse",
        _ => "split",
    }
}

fn shortcut(chord: &str) -> String {
    chord
        .split('-')
        .map(|part| match part {
            "ctrl" => "Ctrl".to_owned(),
            "shift" => "Shift".to_owned(),
            "alt" => "Alt".to_owned(),
            _ => part.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_wrap_but_pages_stop_at_the_first_and_last_choices() {
        assert_eq!(next_row(0, 0, 0, "down"), 0);
        assert_eq!(next_row(0, 42, 6, "up"), 41);
        assert_eq!(next_row(41, 42, 6, "down"), 0);
        assert_eq!(next_row(10, 42, 6, "pagedown"), 16);
        assert_eq!(next_row(40, 42, 6, "pagedown"), 41);
        assert_eq!(next_row(4, 42, 6, "pageup"), 0);
        assert_eq!(next_row(41, 3, 6, "up"), 1);
    }
}
