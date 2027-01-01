mod picker;
mod shortcuts;
use super::*;
use Sheet::*;
use assistant::AGENTS;
use gpui::{AppContext, PathPromptOptions};
use gpui_component::input::{Input, InputEvent, InputState};

impl Sheet {
    pub(super) fn is_picker(self) -> bool {
        matches!(
            self,
            Palette | Tabs | Files | Symbols | SearchProject | References
        )
    }

    fn title(self) -> &'static str {
        match self {
            GitStatus => "Source control",
            Map => "Project map",
            Hub => "GitHub and local history",
            Diff => "Review changes",
            Files => "Open file",
            Tabs => "Open tabs",
            Shortcuts => "Keyboard shortcuts",
            Symbols => "Symbols and syntax errors",
            Run => "Run shell command",
            LanguageSupport => "Language support",
            References => "References",
            Rename => "Rename symbol",
            ReviewEdits => "Review edits",
            SaveAs => "Save as a new file",
            SaveAsAndClose => "Save and close tab",
            Unsaved(_) => "Unsaved changes",
            GoTo => "Go to line",
            SearchProject => "Search project",
            Palette => "Search commands and files",
            Projects => "Open project",
            ProjectPath => "Open folder by path",
            NewMission => "New mission",
            EditMission(_) => "Edit mission draft",
            DeleteMission(_) => "Delete mission draft",
            Notifications => "Notifications",
            Profile => "Profile and GitHub",
            Pro => "About Wrenna",
            Branch => "Local branches",
            CreateBranch => "New local branch",
            ConfirmBranch => "Switch branch",
            Logs => "Workspace logs",
            Commit => "Commit changes",
            Discard => "Restore working copy",
            Sessions => "Agent sessions",
            SharePrompt => "Review request",
            AttachTab => "Attach an open tab",
            Connection => "Configure provider",
            ModelId => "Choose a model",
            LiveSessions => "Live sessions",
            Agent(i) => AGENTS[i].0,
            Metrics => "System Monitor",
            NewFile => "New scratch tab",
            Missions => "Mission drafts",
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            Map => "plan",
            GitStatus | Diff | Hub => "branch",
            Files => "open",
            Tabs => "split",
            Shortcuts => "command",
            Symbols => "editor",
            Run => "log",
            LanguageSupport => "bug",
            Rename | ReviewEdits => "compose",
            SaveAs | SaveAsAndClose => "save",
            Unsaved(_) => "warning",
            GoTo | SearchProject | References | Palette => "search",
            Projects | ProjectPath => "open",
            NewMission | EditMission(_) | Missions => "circle",
            Notifications => "bell",
            LiveSessions => "team",
            Profile => "profile",
            Pro => "wrenna",
            Branch | Commit | CreateBranch | ConfirmBranch => "branch",
            Logs => "log",
            Discard | DeleteMission(_) => "delete",
            Sessions => "bot",
            SharePrompt => "lock",
            AttachTab => "attach",
            Connection | ModelId => "models",
            Agent(i) => ["agent0", "agent1", "agent2"][i],
            Metrics => "pulse",
            NewFile => "add-file",
        }
    }
    fn field(self) -> Option<&'static str> {
        match self {
            ModelId => Some("Search or enter a model ID"),
            ProjectPath => Some("Enter or paste the full path to a folder"),
            Files => Some("Search by file name or path…"),
            Tabs => Some("Filter open tabs by name or path…"),
            Symbols => Some("Filter symbols and errors in this file…"),
            Run => Some("Enter a command"),
            SaveAs | SaveAsAndClose => Some("Project path, e.g. src/lib.rs"),
            GoTo => Some("Line or line:column"),
            SearchProject => Some("Search file contents and press Enter"),
            References => Some("Filter by file or code…"),
            Rename => Some("New name"),
            Palette => Some("Type a command or file name…"),
            NewMission | EditMission(_) => Some("What should happen next?"),
            NewFile => Some("File name"),
            Commit => Some("Commit message"),
            CreateBranch => Some("Branch name"),
            _ => None,
        }
    }
}

impl ForgeShell {
    pub(super) fn prepare_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ui.sheet == Some(Map) {
            self.prepare_map(window, cx);
            return;
        }
        if self.ui.sheet == Some(Hub) {
            self.prepare_hub(window, cx);
            return;
        }
        if self.ui.sheet == Some(Connection) {
            self.prepare_connection(window, cx);
            return;
        }
        let profile = self.ui.sheet == Some(Profile);
        let placeholder = if profile {
            self.profile.placeholder()
        } else if matches!(self.ui.sheet, Some(SaveAs | SaveAsAndClose))
            && self.workspace.root.is_none()
        {
            Some("Absolute path to a new file")
        } else {
            self.ui.sheet.and_then(Sheet::field)
        };
        let Some(placeholder) = placeholder else {
            return;
        };
        if self.ui.field.is_some() {
            return;
        }
        let input = cx.new(|cx| {
            let field = InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(self.ui.draft.clone());
            if profile {
                field.validate(|text, _| text.len() <= 64)
            } else {
                field
            }
        });
        cx.subscribe(&input, |s, input, event: &InputEvent, cx| {
            if s.ui.field.as_ref() != Some(&input) {
                return;
            }
            if let InputEvent::Change = event {
                s.ui.draft = input.read(cx).text().to_string();
                s.ui.project_path_error = None;
                if s.ui.sheet == Some(Profile) {
                    cx.notify();
                    return;
                }
                s.ui.selected = 0;
                s.ui.picker_scroll
                    .scroll_to_item(0, gpui::ScrollStrategy::Top);
                s.ui.navigator.filter(&s.ui.draft);
                if s.ui.sheet == Some(SearchProject) {
                    s.ui.search = Default::default();
                }
                cx.notify();
            }
        })
        .detach();
        input.update(cx, |v, cx| {
            let end = v.text().len();
            // Typing replaces the old name.
            let start = if self.ui.sheet == Some(Rename) {
                0
            } else {
                end
            };
            v.set_selected_range(start..end, cx);
            v.focus(window, cx);
        });
        self.ui.field = Some(input);
    }

    pub(super) fn submit(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = &self.ui.field {
            self.ui.draft = input.read(cx).text().to_string();
            self.ui.navigator.filter(&self.ui.draft);
        }
        let draft = self.ui.draft.trim().to_string();
        let Some(sheet) = self.ui.sheet else {
            return;
        };
        if matches!(sheet, Palette | Tabs | Files | Symbols | References)
            || (sheet == SearchProject && !self.ui.search.results.is_empty())
        {
            self.choose(self.ui.selected, cx);
            return;
        }
        if sheet.field().is_some() && draft.is_empty() {
            return;
        }
        match sheet {
            Run => self.project_command(draft, cx),
            ProjectPath => {
                let path = PathBuf::from(draft);
                if !path.is_absolute() {
                    self.ui.project_path_error =
                        Some("Use an absolute path to the project folder.".into());
                } else if !path.is_dir() {
                    self.ui.project_path_error = Some(
                        "This folder could not be opened. Check the path and access permissions."
                            .into(),
                    );
                } else {
                    self.load_workspace(path, cx);
                }
            }
            SaveAs => self.save_file(Some(draft.into()), cx),
            SaveAsAndClose => self.save_and_close_from_sheet(Some(draft.into()), cx),
            SearchProject if !self.ui.search.busy => self.search_project(cx),
            Rename => self.submit_rename(draft, cx),
            GoTo => {
                let (line, col) = draft.split_once(':').unwrap_or((&draft, "1"));
                if let (Ok(line), Ok(col)) = (line.parse::<u32>(), col.parse::<u32>()) {
                    self.ui.jump = Some((line.saturating_sub(1), col.saturating_sub(1)));
                    self.run_command("env.editor", cx);
                }
            }
            NewMission | EditMission(_) => {
                let index = if let EditMission(i) = sheet {
                    Some(i)
                } else {
                    None
                };
                self.save_mission(index, Some(draft));
            }
            NewFile => {
                self.workspace.add_scratch(draft.into());
                self.run_command("env.editor", cx)
            }
            Commit | CreateBranch => self.submit_git(sheet, draft, cx),
            _ => {}
        }
    }
    // The active sheet owns its input. A keyboard command for the workspace
    // must not discard a partially entered name, review or confirmation.
    pub(super) fn priority_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if keyboard::native_modifier(key, cx.platform_info().os) {
            return false;
        }
        let m = key.modifiers;
        let ctrl = m.control || m.platform;
        let k = key.key.as_str();
        let plain = !ctrl && !m.alt;
        let sheet = self.ui.sheet;
        if plain && !m.shift && k == "f11" {
            window.toggle_fullscreen();
            return true;
        }
        if plain && !m.shift && k == "f1" && matches!(sheet, None | Some(Shortcuts)) {
            self.open(sheet.is_none().then_some(Shortcuts));
            return true;
        }
        if sheet == Some(Map) {
            return self.map_key(key, window, cx);
        }
        if sheet == Some(Hub) {
            return self.hub_key(key, window, cx);
        }
        if sheet == Some(Connection) {
            return self.connection_key(key, window, cx);
        }
        if sheet == Some(Profile) {
            return plain && self.profile_key(key, window, cx);
        }
        if sheet == Some(LiveSessions) {
            return plain && self.session_key(key, window, cx);
        }
        if sheet.is_none()
            && self.ui.last_view == Some(View::Settings)
            && plain
            && self.settings_key(key, window, cx)
        {
            return true;
        }
        if self.assistant_sheet_key(key, cx)
            || self.git_sheet_key(key, cx)
            || self.language_sheet_key(key, cx)
        {
            return true;
        }
        // GPUI's root otherwise moves focus out of an agent review before
        // its key-down handler can switch between the two decisions.
        if plain && k == "tab" && self.agent_review_key(key, window, false, cx) {
            return true;
        }
        let picker = sheet.is_some_and(Sheet::is_picker);
        // These chords overlap native text actions on macOS. Resolve them
        // before GPUI so switching modes keeps both focus and the query.
        if ctrl && !m.alt && (sheet.is_none() || picker) {
            match (k, m.shift) {
                ("k", false) | ("p", true) if sheet == Some(Palette) => self.open(None),
                ("k", false) | ("p", true) => self.switch_picker(Palette),
                ("p", false) => self.switch_picker(Files),
                ("e", true) => self.switch_picker(Tabs),
                ("o", true) => self.switch_picker(Symbols),
                ("f", true) => self.switch_picker(SearchProject),
                ("o", false) => self.open(Some(Projects)),
                (",", false) => self.run_command("env.settings", cx),
                ("b", false) if sheet.is_none() => self.run_command("dock.toggle_left", cx),
                ("`", false) if m.control && sheet.is_none() => self.toggle_shell(window, cx),
                ("f", false) if sheet.is_none() => return self.context_key(key, window, cx),
                _ => return false,
            }
            return true;
        }
        let Some(sheet) = sheet else {
            if plain
                && !m.shift
                && self.ui.dock == project_tools::Dock::Tasks
                && self.terminal_focused(window, cx)
            {
                match k {
                    "escape" => self.focus_editor(window, cx),
                    "up" | "down" => self.recall_command(k == "down", window, cx),
                    _ => return false,
                }
                return true;
            }
            return false;
        };
        if ctrl
            && !m.alt
            && !m.shift
            && k == "s"
            && let Unsaved(Some(index)) = sheet
        {
            self.unsaved_choice(Some(index), 1, cx);
            return true;
        }
        if !plain {
            return false;
        }
        if sheet == Shortcuts && (self.shortcuts_key(k) || self.scroll_shortcuts(k)) {
            return true;
        }
        match k {
            "escape" => self.open(None),
            "tab" if picker => self.cycle_picker(sheet, m.shift),
            "up" | "down" | "pageup" | "pagedown" if picker && !m.shift => self.move_picker(k, cx),
            "enter" if picker || sheet.field().is_some() => self.submit(cx),
            "up" | "down" if sheet == Run && !m.shift => {
                self.recall_command(k == "down", window, cx)
            }
            _ if matches!(sheet, Projects | Unsaved(_) | Missions) => {
                return self.choice_key(sheet, k, m.shift, cx);
            }
            _ => return false,
        }
        true
    }

    fn context_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.ui.last_view {
            Some(View::Extensions) => self.extensions_key(key, window, cx),
            Some(View::Collaboration) => self.team_key(key),
            _ => self.assistant_key(key, window, cx),
        }
    }

    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() || event.prefer_character_input || self.ui.sheet.is_some() {
            return;
        }
        let key = &event.keystroke;
        if keyboard::native_modifier(key, cx.platform_info().os) {
            return;
        }
        if self.context_key(key, window, cx) || self.input_key(key, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.focus_request = Some(FocusTarget::Editor);
        self.focus_handle.focus(window, cx);
        self.ui.last_editor = None;
    }

    fn input_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.chat_search_focused(window, cx) || self.terminal_focused(window, cx) {
            return false;
        }
        if self
            .ui
            .composer
            .as_ref()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
        {
            if key.key == "escape" {
                self.focus_editor(window, cx);
                return true;
            }
            return false;
        }
        if matches!(
            self.ui.last_view,
            Some(View::Editor | View::Settings | View::MissionControl | View::ModelCockpit)
        ) && let Some(back) = chrome::history_key(key, cx.platform_info().os)
        {
            self.header_jump(back, cx);
            return true;
        }
        if self.ui.browser.is_some() && self.browser_key(key, cx) {
            return true;
        }
        let m = key.modifiers;
        let ctrl = (m.control || m.platform) && !m.alt;
        let editing = self.ui.last_view == Some(View::Editor)
            && self.ui.browser.is_none()
            && !self.ui.preview_expanded;
        let viewing_image = editing
            && self
                .workspace
                .current()
                .and_then(editor::Tab::image)
                .is_some();
        let adjust = editing || self.ui.last_view == Some(View::Settings);
        match key.key.as_str() {
            "0" if ctrl && !m.shift && viewing_image => {
                self.workspace.zoom_image(images::Zoom::Fit)
            }
            "+" | "=" if ctrl && viewing_image => self.workspace.zoom_image(images::Zoom::By(1.25)),
            "-" if ctrl && !m.shift && viewing_image => {
                self.workspace.zoom_image(images::Zoom::By(0.8))
            }
            "=" | "+" if ctrl && adjust => self.adjust_font(1.),
            "-" if ctrl && !m.shift && adjust => self.adjust_font(-1.),
            "0" if ctrl && !m.shift && adjust => self.adjust_font(0.),
            "escape" if self.ui.preview_expanded => self.ui.preview_expanded = false,
            "escape" if self.ui.browser.is_some() => self.ui.browser = None,
            "n" if ctrl && !m.shift => self.open(Some(NewFile)),
            // Images and empty/unavailable tabs have no text control.
            "w" if ctrl && !m.shift && editing => self.close_tab(self.workspace.current_index()),
            "r" if ctrl && !m.shift && editing => self.reload_file(window, cx),
            "tab" if ctrl && editing => self.editor_command(
                if m.shift {
                    "editor.previous"
                } else {
                    "editor.next"
                },
                window,
                cx,
            ),
            _ => return false,
        }
        true
    }

    fn choice_key(
        &mut self,
        sheet: Sheet,
        key: &str,
        reverse: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let count = match sheet {
            Projects => 5 + self.core.lock().recent_workspaces().len(),
            Unsaved(index) => 2 + usize::from(index.is_some()),
            Missions => self.ui.missions.items().len() + 1,
            _ => return false,
        };
        let current = self.ui.selected.min(count - 1);
        self.ui.selected = match key {
            "up" => (current + count - 1) % count,
            "down" => (current + 1) % count,
            "tab" => (current + if reverse { count - 1 } else { 1 }) % count,
            "home" => 0,
            "end" => count - 1,
            "enter" | "space" => {
                match sheet {
                    Projects => self.project_choice(current, cx),
                    Unsaved(index) => self.unsaved_choice(index, current, cx),
                    Missions => match self.ui.missions.items().get(current) {
                        Some(draft) => self.edit_mission(draft.id),
                        None => self.open(Some(NewMission)),
                    },
                    _ => unreachable!(),
                }
                return true;
            }
            _ => return false,
        };
        // Notes in the scroll container are not selectable rows.
        let notes = match sheet {
            Projects => usize::from(self.ui.selected >= 5),
            Missions => 1 + usize::from(self.ui.missions.error.is_some()),
            _ => 1,
        };
        self.ui
            .shortcut_scroll
            .scroll_to_item(self.ui.selected + notes);
        true
    }

    fn project_choice(&mut self, index: usize, cx: &mut Context<Self>) {
        match index {
            0 => self.pick(cx),
            1 => self.run_command("workspace.open_current", cx),
            2 => self.open_sierra(cx),
            4 => self.open(Some(ProjectPath)),
            3 => {
                if self.block_switch() {
                    return;
                }
                self.workspace.save(&self.core);
                self.workspace = Workspace::compass();
                self.run_command("env.mission_control", cx);
            }
            _ => {
                let path = self
                    .core
                    .lock()
                    .recent_workspaces()
                    .get(index - 5)
                    .map(|w| w.root_path.clone());
                if let Some(path) = path {
                    self.load_workspace(path, cx);
                }
            }
        }
    }

    fn unsaved_choice(&mut self, index: Option<usize>, choice: usize, cx: &mut Context<Self>) {
        match (choice, index) {
            (0, _) => {
                if let Some(i) = index {
                    self.workspace.select_tab(i);
                }
                self.run_command("env.editor", cx);
            }
            (1, Some(i)) => {
                self.workspace.select_tab(i);
                self.save_and_close_from_sheet(None, cx);
            }
            (2, Some(i)) => {
                self.workspace.close(i);
                self.open(None);
                self.ui.focus_request = Some(FocusTarget::Editor);
            }
            (1, None) => cx.quit(),
            _ => {}
        }
    }

    fn save_and_close_from_sheet(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        self.save_and_close(path, cx);
        if self.ui.sheet.is_none() {
            // The sheet's original focus belongs to the tab we just closed.
            // Without another tab, focus the shell so Ctrl P still works.
            self.ui.focus_request = Some(FocusTarget::Editor);
        }
    }

    fn open_sierra(&mut self, cx: &mut Context<Self>) {
        if self.block_switch() {
            return;
        }
        let dir = self.core.lock().paths().data_dir.clone();
        match crate::sample::install(&dir) {
            Ok(path) => {
                self.load_workspace(path, cx);
                if self.workspace.is_sierra() {
                    self.run_command("layout.preset.editor", cx);
                }
            }
            Err(e) => self.file_error(e),
        }
    }

    pub(super) fn load_workspace(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.block_switch() {
            cx.notify();
            return;
        }
        self.workspace.save(&self.core);
        let result = self.core.lock().open_workspace(&path);
        match result {
            Ok(_) => {
                self.workspace = Workspace::from_core(&self.core);
                self.run_command("env.editor", cx)
            }
            Err(e) => {
                self.core.lock().push_notification(
                    NotificationLevel::Error,
                    "Cannot open project",
                    Some(e.to_string()),
                );
                self.open(Some(Notifications));
            }
        }
        cx.notify()
    }
    pub(super) fn pick(&mut self, cx: &mut Context<Self>) {
        self.open(None);
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Project".into()),
        });
        cx.spawn(async move |view, cx| {
            let result = dialog.await;
            let _ = view.update(cx, |s, cx| match result {
                Ok(Ok(Some(mut paths))) => {
                    if let Some(path) = paths.pop() {
                        s.load_workspace(path, cx)
                    }
                }
                Ok(Ok(None)) => {}
                _ => {
                    s.open(Some(ProjectPath));
                    s.ui.project_path_error = Some(
                        "The system folder picker is unavailable. Enter a path instead.".into(),
                    );
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn overlay(&self, u: &Ui, sheet: Sheet, cx: &mut Context<Self>) -> Div {
        let popover = sheet == Notifications;
        let tint = match sheet {
            Discard => u.status_error,
            Projects | Agent(1) => u.accent_secondary,
            Agent(0) | Commit | Metrics => u.status_success,
            Agent(2) | Sessions => u.violet(),
            _ => u.accent_primary,
        };
        let mut surface = u.bg_surface;
        surface.a = if u.glass_mode { 0.97 } else { 1. };
        let count = self.core.lock().notifications().len();
        let mut panel = u
            .panel()
            .relative()
            .w(u.p(match sheet {
                Map => (u.width - 48.).min(1120.),
                Hub => (u.width - 48.).min(920.),
                Diff => (u.width - 90.).min(870.),
                GitStatus => (u.width - 80.).min(620.),
                Shortcuts => 560.,
                LiveSessions | SharePrompt | Sessions | ModelId | AttachTab => {
                    (u.width - 32.).min(582.)
                }
                Palette | Tabs | Files | Symbols | SearchProject | References => 652.,
                ReviewEdits => (u.width - 80.).min(760.),
                LanguageSupport => 560.,
                Notifications => 422.,
                _ => 480.,
            }))
            .max_h(u.p(u.height - if sheet == Connection { 48. } else { 100. }))
            .rounded(u.p(if sheet.is_picker() { 16. } else { 20. }))
            // A quiet material surface keeps the dialog legible over every
            // workspace without the decorative gradient treatment.
            .bg(surface)
            .shadow(vec![
                gpui::BoxShadow {
                    color: gpui::black().opacity(if u.light() { 0.18 } else { 0.52 }),
                    offset: gpui::point(px(0.), u.p(16.)),
                    blur_radius: u.p(46.),
                    spread_radius: px(0.),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: gpui::white().opacity(if u.light() { 0.6 } else { 0.09 }),
                    offset: gpui::point(px(0.), px(1.)),
                    blur_radius: px(1.),
                    spread_radius: px(0.),
                    inset: true,
                },
            ])
            .border_color(u.text_primary.opacity(0.17))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if sheet == LiveSessions {
            let panel = self.session_panel(u, panel.max_h(u.p(u.height - 36.)), cx);
            return self.present_sheet(u, sheet, panel, cx);
        }
        if sheet == Profile {
            let panel = self.profile_panel(u, panel, cx);
            return self.present_sheet(u, sheet, panel, cx);
        }
        if sheet.is_picker() {
            let panel = panel.child(self.picker(u, sheet, cx));
            return self.present_sheet(u, sheet, panel, cx);
        }
        let welcome = sheet == Projects
            && self.workspace.root.is_none()
            && self.core.lock().active_workspace().is_none();
        panel = panel.child(
            row()
                .flex_none()
                .px(u.p(17.))
                .pt(u.p(17.))
                .pb(u.p(4.))
                .gap(u.p(11.))
                .when(welcome, |r| r.child(u.brand(44.)))
                .when(!welcome, |r| {
                    if matches!(
                        sheet,
                        Agent(_) | Sessions | ModelId | Connection | SharePrompt
                    ) {
                        r.child(u.brand(38.))
                    } else {
                        r.child(u.tile(sheet.glyph(), 38., tint))
                    }
                })
                .child(
                    u.label(
                        if welcome {
                            "Welcome to Wrenna"
                        } else {
                            sheet.title()
                        },
                        17.,
                        u.text_primary,
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .when(popover && count > 0, |r| {
                    r.child(
                        u.label(count.to_string(), 12., tint)
                            .rounded_full()
                            .bg(u.select())
                            .px(u.p(7.))
                            .py(u.p(2.)),
                    )
                })
                .child(space())
                .when(popover && count > 0, |r| {
                    r.child(
                        u.hit("clear-notes", cx, |s, _| {
                            let mut core = s.core.lock();
                            while let Some(id) = core.notifications().last().map(|n| n.id) {
                                core.dismiss_notification(id);
                            }
                        })
                        .px(u.p(7.))
                        .h(u.p(29.))
                        .child(
                            u.label("Clear all", 12., u.accent_primary)
                                .font_weight(FontWeight::MEDIUM),
                        ),
                    )
                })
                .child(
                    u.button("close-sheet", "close", cx, |s, _| s.open(None))
                        .aria_label("Close")
                        .tooltip(u.hint("Close  ·  Esc"))
                        .size(u.p(28.))
                        .rounded_full()
                        .bg(u.text_primary.opacity(0.075)),
                ),
        );
        if sheet == Map {
            return self.present_sheet(
                u,
                sheet,
                panel
                    .h(u.p((u.height - 100.).min(880.)))
                    .child(self.map_panel(u, cx)),
                cx,
            );
        }
        if sheet == Hub {
            return self.present_sheet(
                u,
                sheet,
                panel
                    .h(u.p((u.height - 80.).min(790.)))
                    .child(self.hub_panel(u, cx)),
                cx,
            );
        }
        if sheet == Connection {
            return self.present_sheet(u, sheet, panel.child(self.connection_panel(u, cx)), cx);
        }
        if sheet == SharePrompt {
            return self.present_sheet(u, sheet, self.share_panel(u, panel, cx), cx);
        }
        if sheet == Shortcuts {
            return self.present_sheet(u, sheet, panel.child(self.shortcut_list(u, cx)), cx);
        }
        if let Some(input) = &self.ui.field {
            panel = panel.child(
                div()
                    .flex_none()
                    .mx(u.p(16.))
                    .mt(u.p(14.))
                    .px(u.p(10.))
                    .py(u.p(6.))
                    .bg(u.bg_canvas)
                    .rounded(u.p(12.))
                    .border_1()
                    .border_color(u.border_focus)
                    .child(
                        Input::new(input)
                            .appearance(false)
                            .bordered(false)
                            .aria_label(sheet.title()),
                    ),
            );
        }
        if matches!(sheet, ModelId | AttachTab | Sessions) {
            return self.present_sheet(
                u,
                sheet,
                panel.child(self.assistant_choices(u, sheet, cx)),
                cx,
            );
        }
        let mut body = col()
            .id(format!("sheet-{}", sheet.title()))
            .overflow_y_scroll()
            .p(u.p(16.))
            .gap(u.p(7.));
        let item = |d: gpui::Stateful<Div>, icon: &str, text: &str| {
            d.flex_none()
                .h(u.p(45.))
                .rounded(u.p(11.))
                .border_1()
                .border_color(u.text_primary.opacity(0.055))
                .px(u.p(13.))
                .when(!matches!(sheet, Projects | Unsaved(_)), |d| {
                    d.bg(u.bg_elevated)
                })
                .gap(u.p(12.))
                .child(u.mark(icon, 19., u.accent_primary))
                .child(u.text(text.to_owned()).font_weight(FontWeight::MEDIUM))
        };
        let note = |text: &str| {
            div()
                .flex_none()
                .py(u.p(6.))
                .text_size(u.p(13.))
                .line_height(u.p(21.))
                .text_color(u.text_secondary)
                .child(text.to_string())
        };
        if matches!(
            sheet,
            Missions | NewMission | EditMission(_) | DeleteMission(_)
        ) && let Some(error) = &self.ui.missions.error
        {
            body = body.child(note(error).text_color(u.status_error));
        }
        match sheet {
            Shortcuts | Palette | Tabs | Files | Symbols | SearchProject | References => {
                unreachable!("dedicated sheet body")
            }
            GitStatus => {
                body = body.child(
                    div()
                        .flex_none()
                        .h(u.p((u.height - 245.).min(420.)))
                        .child(self.project_git(u, cx, true)),
                );
            }
            Diff => body = body.child(self.diff_panel(u, cx)),
            Unsaved(index) => {
                let names = self
                    .workspace
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(i, t)| t.dirty && index.is_none_or(|n| n == *i))
                    .map(|(_, t)| t.path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let choice = |id, n, cx: &mut Context<Self>| {
                    let active = self.ui.selected == n;
                    u.choice(id, active.then(|| u.select()), cx, move |s, cx| {
                        s.unsaved_choice(index, n, cx)
                    })
                    .aria_selected(active)
                    .when(!active, |d| d.bg(u.bg_elevated))
                };
                body = body
                    .track_scroll(&self.ui.shortcut_scroll)
                    .child(note(&format!("Changes to {names} have not been saved.")))
                    .child(item(choice("keep", 0, cx), "editor", "Keep editing"))
                    .when_some(index, |d, i| {
                        d.child(item(
                            choice("save-before-close", 1, cx),
                            "save",
                            if self.workspace.root.is_none() {
                                "Save a copy and close…"
                            } else if self.workspace.tabs.get(i).is_some_and(|t| t.scratch) {
                                "Save as and close…"
                            } else {
                                "Save and close"
                            },
                        ))
                    })
                    .child(item(
                        choice("lose", 1 + usize::from(index.is_some()), cx),
                        "delete",
                        if index.is_some() {
                            "Discard changes and close"
                        } else {
                            "Discard all and quit"
                        },
                    ));
            }
            Run => {
                let detail = format!(
                    "Runs once with {} in {}. Only run commands you trust. No interactive input. Press ↑ or ↓ to browse command history.",
                    project_tools::SHELL_NAME,
                    self.workspace.name()
                );
                body = body.child(note(&detail)).child(
                    item(
                        u.hit("run", cx, |s, cx| s.submit(cx)),
                        "play",
                        "Run command",
                    )
                    .bg(u.select()),
                );
            }
            SaveAs | SaveAsAndClose | GoTo | Rename => {
                let (label, help) = if sheet == GoTo {
                    ("Go to line", "Use a line number or line:column.")
                } else if sheet == Rename {
                    (
                        "Rename",
                        "Changes every use in the project. You can review changes to other files first.",
                    )
                } else if self.workspace.root.is_none() {
                    (
                        if sheet == SaveAsAndClose {
                            "Save a copy and close"
                        } else {
                            "Save a copy"
                        },
                        "Enter an absolute path in an existing folder. Each save creates a new file without overwriting existing files.",
                    )
                } else {
                    (
                        if sheet == SaveAsAndClose {
                            "Save and close"
                        } else {
                            "Save file"
                        },
                        "Enter a path inside this project. Missing folders will be created. Existing files are protected.",
                    )
                };
                if sheet != GoTo
                    && let Some(error) = &self.ui.project_path_error
                {
                    body = body.child(note(error).text_color(u.status_error));
                }
                body = body.child(note(help)).child(
                    item(
                        u.hit("submit", cx, |s, cx| s.submit(cx)),
                        sheet.glyph(),
                        label,
                    )
                    .bg(u.select()),
                );
            }
            NewMission | EditMission(_) | NewFile => {
                let (description, action) = if sheet != NewFile {
                    (
                        "Drafts are stored locally for this project. Saving a draft does not start an agent.",
                        if sheet == NewMission {
                            "Save mission draft"
                        } else {
                            "Save changes"
                        },
                    )
                } else if self.workspace.root.is_none() {
                    (
                        "This tab stays in memory. Use Save to create a copy on disk.",
                        "Open tab",
                    )
                } else {
                    (
                        "Use Save to create a new file inside this project.",
                        "Open tab",
                    )
                };
                body = body.child(note(description)).child(
                    item(u.hit("submit", cx, |s, cx| s.submit(cx)), "check", action)
                        .bg(u.select())
                        .opacity(if self.ui.draft.trim().is_empty() {
                            0.6
                        } else {
                            1.
                        }),
                );
                if let EditMission(id) = sheet {
                    body = body.child(item(
                        u.hit("delete-draft", cx, move |s, _| {
                            s.open(Some(DeleteMission(id)))
                        }),
                        "delete",
                        "Delete draft…",
                    ));
                }
            }
            DeleteMission(id) => {
                body = body
                    .child(note("Remove this saved draft from the current project?"))
                    .child(item(
                        u.hit("delete-draft", cx, move |s, _| {
                            s.save_mission(Some(id), None)
                        }),
                        "delete",
                        "Delete draft",
                    ))
                    .child(item(
                        u.hit("cancel-delete-draft", cx, move |s, _| s.edit_mission(id)),
                        "close",
                        "Cancel",
                    ));
            }
            ProjectPath => {
                if let Some(error) = &self.ui.project_path_error {
                    body = body.child(note(error).text_color(u.status_error));
                }
                body = body
                    .child(
                        item(
                            u.hit("path-open", cx, Self::submit),
                            "folder",
                            "Open project",
                        )
                        .child(space())
                        .child(u.sub("Enter")),
                    )
                    .child(item(
                        u.hit("path-back", cx, |s, _| s.open(Some(Projects))),
                        "open",
                        "All projects",
                    ));
            }
            Projects => {
                let choice = |id: String, n, cx: &mut Context<Self>| {
                    let active = self.ui.selected == n;
                    u.choice(id, active.then(|| u.select()), cx, move |s, cx| {
                        s.project_choice(n, cx)
                    })
                    .aria_selected(active)
                    .when(!active, |d| d.bg(u.bg_elevated))
                };
                body = body
                    .track_scroll(&self.ui.shortcut_scroll)
                    .child(item(
                        choice("pick".into(), 0, cx),
                        "open",
                        "Choose a folder…",
                    ))
                    .child(item(
                        choice("cwd".into(), 1, cx),
                        "folder",
                        "Open current folder",
                    ))
                    .child(
                        choice("sierra".into(), 2, cx)
                            .flex_none()
                            .px(u.p(12.))
                            .gap(u.p(12.))
                            .h(u.p(45.))
                            .when(self.ui.selected != 2, |d| d.bg(u.bg_canvas))
                            .child(img("sierra.svg").size(u.p(23.)))
                            .child(u.text("Open Sierra example")),
                    )
                    .child(item(
                        choice("sample".into(), 3, cx),
                        "project",
                        "Try Compass in memory",
                    ))
                    .child(item(
                        choice("path".into(), 4, cx),
                        "folder",
                        "Open folder by path…",
                    ));
                let recent = self.core.lock().recent_workspaces().to_vec();
                if !recent.is_empty() {
                    body = body.child(note("Recent projects"))
                }
                for (i, w) in recent.into_iter().enumerate() {
                    body = body.child(
                        choice(format!("recent-{i}"), i + 5, cx)
                            .tooltip(u.hint(w.root_path.display().to_string()))
                            .h(u.p(54.))
                            .flex_none()
                            .px(u.p(13.))
                            .gap(u.p(12.))
                            .child(u.mark("history", 19., u.accent_primary))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(u.p(3.))
                                    .child(
                                        u.text(w.name)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_ellipsis_middle(),
                                    )
                                    .child(
                                        u.sub(w.root_path.display().to_string())
                                            .text_ellipsis_start(),
                                    ),
                            )
                            .child(u.icon("right", 14.)),
                    );
                }
            }
            Missions => {
                let drafts = self.ui.missions.items();
                body =
                    body.track_scroll(&self.ui.shortcut_scroll)
                        .child(note(if drafts.is_empty() {
                            "No drafts in this project. Create one to outline your next task."
                        } else {
                            "Select a draft to edit it. These drafts stay on this device."
                        }));
                for (i, mission) in drafts.iter().enumerate() {
                    let active = i == self.ui.selected;
                    body = body.child(
                        self.draft_row(u, mission, cx)
                            .aria_selected(active)
                            .when(active, |d| d.bg(u.select())),
                    );
                }
                let active = self.ui.selected == drafts.len();
                body = body.child(
                    item(
                        u.hit("mission", cx, |s, _| s.open(Some(NewMission))),
                        "plus",
                        "New mission",
                    )
                    .aria_selected(active)
                    .when(active, |d| d.bg(u.select())),
                );
            }
            Notifications | Logs => {
                let core = self.core.lock();
                if sheet == Logs {
                    body = body.child(note("Wrenna desktop ready"));
                    for task in core.background_tasks().iter().rev().take(6) {
                        body = body.child(note(&format!("{}  ·  {:?}", task.label, task.status)));
                    }
                } else if core.notifications().is_empty() {
                    body = body.child(
                        u.card()
                            .py(u.p(24.))
                            .items_center()
                            .gap(u.p(9.))
                            .child(u.icon("success", 28.))
                            .child(
                                u.text("You’re all caught up.")
                                    .font_weight(FontWeight::MEDIUM),
                            ),
                    );
                }
                for (i, n) in core.notifications().iter().enumerate().rev() {
                    let id = n.id;
                    let (glyph, tint) = match n.level {
                        NotificationLevel::Info => ("info", u.accent_secondary),
                        NotificationLevel::Success => ("success", u.status_success),
                        NotificationLevel::Warning => ("warning", u.status_warning),
                        NotificationLevel::Error => ("warning", u.status_error),
                    };
                    let time = n
                        .created_at
                        .with_timezone(&chrono::Local)
                        .format("%H:%M")
                        .to_string();
                    body = body.child(
                        u.card()
                            .flex_row()
                            .items_center()
                            .p(u.p(12.))
                            .gap(u.p(10.))
                            .child(u.tile(glyph, 32., tint))
                            .child(
                                col()
                                    .flex_1()
                                    .gap(u.p(4.))
                                    .child(u.text(n.title.clone()).font_weight(FontWeight::MEDIUM))
                                    .when_some(n.detail.as_ref(), |d, text| {
                                        d.child(note(text).py_0())
                                    }),
                            )
                            .child(u.label(time, 11.5, u.text_muted).flex_none())
                            .child(
                                u.button(format!("dismiss-{i}"), "close", cx, move |s, _| {
                                    s.core.lock().dismiss_notification(id)
                                })
                                .aria_label("Dismiss notification")
                                .size(u.p(24.))
                                .rounded_full()
                                .opacity(0.8),
                            ),
                    );
                }
                if sheet == Logs {
                    body = body.child(item(
                        u.hit("ping", cx, |s, cx| s.trigger_health_check(cx)),
                        "pulse",
                        "Run health check",
                    ));
                }
            }
            Agent(i) => {
                let (name, task, _) = AGENTS[i];
                body = body
                    .child(note(task))
                    .child(self.role_context(u))
                    .child(note("Drafts stay local until you send them. Plans update automatically. You approve other actions and choose what to share."))
                    .child(item(
                        u.hit("agent-draft", cx, move |s, cx| s.start_role(i, cx)),
                        "compose",
                        &format!("Start a {name} chat"),
                    ).child(space()).child(u.sub("Enter")));
            }
            Connection | Sessions | SharePrompt | ModelId | AttachTab => {
                unreachable!("dedicated assistant panel")
            }
            Profile | LiveSessions | Hub | Map => unreachable!("profile has its own panel"),
            Pro => {
                body = body.child(
                    col()
                        .flex_none()
                        .items_center()
                        .gap(u.p(9.))
                        .py(u.p(22.))
                        .child(u.brand(104.))
                        .child(
                            u.label("Wrenna", 24., u.text_primary)
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(u.sub(concat!("Version ", env!("CARGO_PKG_VERSION"))))
                        .child(u.sub("Powered by Forge"))
                        .child(u.sub("Rust  ·  GPUI  ·  Apache 2.0")),
                );
            }
            Metrics => {
                let snap = self.metrics.lock().snapshot();
                body = body.child(note(&format!(
                    "First render   ·   {:.1} ms",
                    snap.startup_ms.unwrap_or_default()
                )));
                if let Some(mem) = snap.rss_kib {
                    body = body.child(note(&format!(
                        "Resident memory   ·   {:.1} MiB",
                        mem as f64 / 1024.
                    )));
                }
                body = body
                    .child(note(&format!(
                        "{} open tabs  ·  {} modified  ·  {} project changes",
                        self.workspace.tabs.len(),
                        self.workspace.tabs.iter().filter(|t| t.dirty).count(),
                        self.project.rows.len(),
                    )))
                    .child(item(
                        u.hit("health-check", cx, |s, cx| {
                            s.run_command("diagnostics.ping_task", cx)
                        }),
                        "pulse",
                        "Run health check",
                    ))
                    .child(item(
                        u.hit("logs", cx, |s, _| s.open(Some(Logs))),
                        "log",
                        "View logs",
                    ));
            }
            LanguageSupport => body = body.child(self.language_sheet(u, cx)),
            ReviewEdits => body = body.child(self.edits_sheet(u, cx)),
            Commit | Discard | Branch | CreateBranch | ConfirmBranch => {
                body = body.child(self.git_review(u, sheet, cx));
            }
        }
        self.present_sheet(u, sheet, panel.child(body), cx)
    }

    fn present_sheet(&self, u: &Ui, sheet: Sheet, panel: Div, cx: &mut Context<Self>) -> Div {
        let popover = sheet == Notifications;
        let offset = u.p(if popover || sheet.is_picker() {
            -10.
        } else {
            12.
        });
        let animation = u.spring(px(0.)).from(offset);
        let panel = panel.with_spring(
            format!("appear-{}", sheet.title()),
            animation,
            move |d, y| d.top(y).opacity((1. - (y / offset).abs()).clamp(0., 1.)),
        );
        col()
            .absolute()
            .inset_0()
            .occlude()
            .items_center()
            .rounded_tl(u.corners.top_left)
            .rounded_tr(u.corners.top_right)
            .rounded_bl(u.corners.bottom_left)
            .rounded_br(u.corners.bottom_right)
            .bg(gpui::black().opacity(if popover {
                0.17
            } else if u.light() {
                0.29
            } else {
                0.52
            }))
            .when(popover, |d| d.items_end().pt(u.p(52.)).pr(u.p(18.)))
            .when(sheet.is_picker(), |d| {
                d.pt(u.p((u.height * 0.105).clamp(55., 86.)))
            })
            .when(!popover && !sheet.is_picker(), |d| d.justify_center())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.open(None);
                    cx.notify()
                }),
            )
            .child(panel)
    }
}
