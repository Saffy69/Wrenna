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
    Editor(&'static str),
    Customize,
    Preset(forge_storage::Keymap),
    Quick(usize),
    Sierra,
    Tab(usize),
    File(PathBuf),
    Open(Sheet),
    Jump(lsp_types::Position),
    Problem(lsp_types::Position),
    /// A search result by its index.
    Match(usize),
}
impl ForgeShell {
    fn choices(&self, cx: &App) -> Vec<Choice> {
        if matches!(self.ui.sheet, Some(SearchProject | References)) {
            let filter = if self.ui.sheet == Some(References) {
                self.ui.draft.trim().to_lowercase()
            } else {
                String::new()
            };
            let hits = self.ui.search.results.iter().enumerate();
            return hits
                .filter(|(_, hit)| {
                    filter.is_empty()
                        || hit.excerpt.to_lowercase().contains(&filter)
                        || hit.path.to_string_lossy().to_lowercase().contains(&filter)
                })
                .map(|(i, hit)| Choice {
                    label: hit.path.display().to_string(),
                    detail: format!(
                        "Ln {}, Col {}",
                        hit.position.line + 1,
                        hit.position.character + 1
                    ),
                    action: ChoiceAction::Match(i),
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
        let tab_query = navigation::path_key(&q);
        let tabs = || {
            self.workspace.tabs.iter().enumerate().filter_map(|(i, t)| {
                let path = t.path.display().to_string();
                let key = navigation::path_key(&path).to_lowercase();
                key.contains(tab_query.as_ref()).then(|| Choice {
                    label: path,
                    detail: match (t.dirty, t.scratch, i == self.workspace.current_index()) {
                        (true, true, _) => "Unsaved scratch",
                        (true, _, _) => "Modified",
                        (_, true, _) if t.outside => "Outside this project",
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
        let shortcut = |chord| self.ui.keyboard.palette_shortcut(chord, cx);
        let project = self.workspace.root.is_some();
        let editor = self.ui.last_view == Some(View::Editor)
            && !self.ui.preview_expanded
            && self.ui.browser.is_none()
            && self
                .workspace
                .current()
                .is_some_and(|tab| tab.state.is_some());
        for (i, (_, label)) in tools::ACTIONS.into_iter().enumerate() {
            let alias = match i {
                0 => "new draft",
                1 if !project => "open folder switch branch project.open",
                1 => "open folder project.open",
                2 => "switch theme",
                3 => "marketplace",
                4 => "workspace logs",
                _ => "",
            };
            if command_matches(&q, label, alias) {
                choices.push(Choice {
                    label: label.to_owned(),
                    detail: match i {
                        1 => shortcut("ctrl-o"),
                        2 => shortcut("ctrl-shift-t"),
                        3 => shortcut("ctrl-6"),
                        _ => "Quick action".into(),
                    },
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
            ProjectPath,
            Shortcuts,
            NewFile,
            Missions,
            Metrics,
            Notifications,
            LiveSessions,
            Sessions,
            Profile,
            Map,
            Hub,
            Pro,
            GitStatus,
            Branch,
            Commit,
            Run,
        ] {
            if (matches!(sheet, GitStatus | Run) && !project)
                || (matches!(sheet, Branch | Commit)
                    && (!project || self.project.branch.is_empty()))
                || (sheet == Run && self.project.running.is_some())
            {
                continue;
            }
            let title = if sheet == GitStatus {
                "Git status and changes"
            } else {
                sheet.title()
            };
            let (alias, chord) = match sheet {
                Files => ("find a file quick open project.files", Some("ctrl-p")),
                Tabs => ("switch tab project.tabs", Some("ctrl-shift-e")),
                Symbols => ("find a symbol project.symbols", Some("ctrl-shift-o")),
                SearchProject => (
                    "find in files search saved files project.search",
                    Some("ctrl-shift-f"),
                ),
                Shortcuts => ("reference help keybindings", Some("f1")),
                NewFile => ("new file editor.new", Some("ctrl-n")),
                Run => ("terminal", None),
                GitStatus => ("source control", None),
                Map => (
                    "mind map diagram visual workflow architecture state variables symbols",
                    None,
                ),
                Hub => (
                    "github repositories branch history clone fetch pull push issues compare review",
                    None,
                ),
                Branch => ("git create switch", None),
                Commit => ("git staged changes", None),
                _ => ("", None),
            };
            if command_matches(&q, title, alias) {
                choices.push(Choice {
                    label: title.into(),
                    detail: chord.map(shortcut).unwrap_or_else(|| "Workspace".into()),
                    action: ChoiceAction::Open(sheet),
                })
            }
        }
        for (label, alias, action) in [
            (
                "Customize keyboard shortcuts",
                "record keybindings",
                ChoiceAction::Customize,
            ),
            (
                "Use Vim / Neovim keymap",
                "keyboard preset",
                ChoiceAction::Preset(forge_storage::Keymap::Vim),
            ),
            (
                "Use VS Code keymap",
                "keyboard preset",
                ChoiceAction::Preset(forge_storage::Keymap::VsCode),
            ),
        ] {
            if command_matches(&q, label, alias) {
                choices.push(Choice {
                    label: label.into(),
                    detail: "Settings".into(),
                    action,
                });
            }
        }
        if editor {
            for &(id, title, chord) in keyboard::ACTIONS {
                if id == "editor.new"
                    || !id.starts_with("editor.")
                    || (!project && id == "editor.reload")
                {
                    continue;
                }
                let alias = match id {
                    "editor.goto" => "go to line column",
                    "editor.match" => "select next occurrence",
                    "editor.suggest" => "completion snippets",
                    "editor.definition" => "jump declaration",
                    "editor.references" => "usages",
                    "editor.fix" => "code actions refactor import",
                    "editor.hover" => "hover type",
                    "editor.wrap" => "soft wrap word wrap",
                    _ => "",
                };
                if command_matches(&q, title, &format!("{id} {alias}")) {
                    choices.push(Choice {
                        label: title.into(),
                        detail: shortcut(chord),
                        action: ChoiceAction::Editor(id),
                    });
                }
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
                detail: keyboard::ACTIONS
                    .iter()
                    .find(|a| a.0 == c.id)
                    .map(|a| shortcut(a.2))
                    .unwrap_or_else(|| c.category.clone()),
                action: ChoiceAction::Command(c.id.clone()),
            })
        }
        // Commands stay in place as the background file scan completes.
        if !q.is_empty() {
            // Keep exact command names (such as Save) ahead of incidental
            // token matches while retaining stable order within each rank.
            choices.sort_by_key(|choice| {
                let label = choice.label.to_lowercase();
                if label == q {
                    0
                } else if label.starts_with(&q) {
                    1
                } else {
                    2
                }
            });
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
        let Some(choice) = self.choices(cx).into_iter().nth(i) else {
            return;
        };
        let mut hits = std::mem::take(&mut self.ui.search.results);
        self.open(None);
        match choice.action {
            ChoiceAction::Command(cmd) => self.run_command(&cmd, cx),
            ChoiceAction::Editor(id) => {
                if let Some(tab) = self.workspace.current() {
                    self.ui.keyboard.pending = Some((id, tab.id));
                    self.ui.focus_request = Some(FocusTarget::Editor);
                }
            }
            ChoiceAction::Customize => self.customize_shortcuts(true),
            ChoiceAction::Preset(preset) => {
                let mut prefs = self.ui.keyboard.prefs.clone();
                prefs.preset = preset;
                self.save_keyboard(prefs);
            }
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
            ChoiceAction::Open(Map) => self.open_map(cx),
            ChoiceAction::Open(Hub) => self.show_hub(cx),
            ChoiceAction::Open(sheet @ (Branch | Commit)) => self.start_git_review(sheet, cx),
            ChoiceAction::Open(sheet) => self.open(Some(sheet)),
            ChoiceAction::Match(i) => {
                let hit = hits.swap_remove(i);
                self.show_place(&hit.path, Some(hit.position), cx);
            }
            ChoiceAction::Problem(pos) | ChoiceAction::Jump(pos) => {
                self.ui.jump = Some((pos.line, pos.character));
                self.run_command("env.editor", cx)
            }
        }
    }

    pub(in crate::shell) fn move_picker(&mut self, key: &str, cx: &mut Context<Self>) {
        let count = self.choices(cx).len();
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
        cx.notify();
        self.ui
            .picker_scroll
            .scroll_to_item(self.ui.selected, ScrollStrategy::Nearest);
    }

    pub(super) fn cycle_picker(&mut self, current: Sheet, reverse: bool) {
        let modes = [Palette, Files, Tabs, Symbols, SearchProject];
        if let Some(i) = modes.iter().position(|s| *s == current) {
            let step = if reverse { modes.len() - 1 } else { 1 };
            self.switch_picker(modes[(i + step) % modes.len()]);
        }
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
            ChoiceAction::Editor(_) => u.mark("editor", 18., tint).into_any_element(),
            ChoiceAction::Customize | ChoiceAction::Preset(_) => {
                u.mark("keyboard", 18., tint).into_any_element()
            }
            ChoiceAction::Quick(i) => u.mark(tools::ACTIONS[*i].0, 18., tint).into_any_element(),
            ChoiceAction::Sierra => img("sierra.svg").size(u.p(20.)).into_any_element(),
            ChoiceAction::File(path) => u.document(path, 20.).into_any_element(),
            ChoiceAction::Match(i) => u
                .document(&self.ui.search.results[*i].path, 20.)
                .into_any_element(),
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
        if let ChoiceAction::Match(hit) = choice.action
            && let Some(hit) = self.ui.search.results.get(hit)
        {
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
            SearchProject if self.workspace.root.is_none() && !self.workspace.compass => {
                "Open a project to search saved files"
            }
            SearchProject if self.workspace.compass => {
                if self.ui.search.busy {
                    "Searching Compass…"
                } else if self.ui.search.completed {
                    "No matches in Compass"
                } else {
                    "Press Enter to search Compass files in memory"
                }
            }
            SearchProject if self.ui.search.busy => "Searching saved project files…",
            SearchProject if self.ui.search.completed => "No matches in saved files",
            SearchProject => "Press Enter to search saved files in this project",
            References if self.ui.search.busy => "Finding references…",
            References if self.ui.search.results.is_empty() => "No references",
            References => "No matching references",
            Palette if !self.ui.navigator.loading => "No matching commands or files",
            Tabs if self.workspace.tabs.is_empty() => "No open tabs",
            Tabs => "No matching tabs",
            _ => &self.ui.navigator.message,
        }
    }

    pub(super) fn picker(&self, u: &Ui, sheet: Sheet, cx: &mut Context<Self>) -> Div {
        let options = self.choices(cx);
        let count = options.len();
        let search = sheet == SearchProject;
        let excerpts = search || sheet == References;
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
        let kinds = [
            (Palette, "All", "ctrl-k"),
            (Files, "Files", "ctrl-p"),
            (Tabs, "Tabs", "ctrl-shift-e"),
            (Symbols, "Symbols", "ctrl-shift-o"),
            (SearchProject, "In files", "ctrl-shift-f"),
        ];
        // References belong to one place in the code. They aren't a mode.
        if sheet == References {
            modes = modes.child(u.sub(sheet.title()).pl(u.p(5.)));
        }
        for (mode, title, chord) in kinds.into_iter().filter(|_| sheet != References) {
            let on = mode == sheet;
            let tip = format!(
                "{}  ·  {}",
                mode.title(),
                keyboard::default_display(chord, cx.platform_info().os)
            );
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
            let height = if excerpts { 60. } else { 41. } * u.type_scale.max(1.);
            let rows = (((u.height - 260.) / height).floor() as usize)
                .clamp(3, if excerpts { 7 } else { 9 })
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
        "language.support" => "bug",
        _ => "split",
    }
}

fn command_matches(query: &str, title: &str, aliases: &str) -> bool {
    let haystack = format!("{title} {aliases}").to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(word))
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
