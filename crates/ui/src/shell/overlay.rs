mod picker;
mod shortcuts;
use super::*;
use Sheet::*;
use assistant::{AGENTS, PEOPLE};
use gpui::{AppContext, PathPromptOptions};
use gpui_component::input::{Input, InputEvent, InputState};
use tools::{BRANCHES, FILES};

impl Sheet {
    fn is_picker(self) -> bool {
        matches!(self, Palette | Tabs | Files | Symbols | SearchProject)
    }

    fn title(self) -> &'static str {
        match self {
            GitStatus => "Source control",
            Diff => "Review changes",
            Files => "Open file",
            Tabs => "Open tabs",
            Shortcuts => "Keyboard shortcuts",
            Symbols => "Symbols and syntax errors",
            Run => "Run shell command",
            SaveAs => "Save as a new file",
            SaveAsAndClose => "Save and close tab",
            Unsaved(_) => "Unsaved changes",
            GoTo => "Go to line",
            SearchProject => "Search project",
            Palette => "Search commands and files",
            Projects => "Open Project",
            NewMission => "New mission",
            EditMission(_) => "Edit mission draft",
            DeleteMission(_) => "Delete mission draft",
            Notifications => "Notifications",
            Share => "Share Session",
            Profile => "Profile and GitHub",
            Pro => "About Forge",
            Branch => "Switch branch",
            Logs => "Workspace logs",
            Commit => "Commit Changes",
            Discard => "Discard changes",
            Sessions => "Agent sessions",
            SharePrompt => "Review request",
            AttachTab => "Attach an open tab",
            ModelId => "Choose a model",
            LiveSessions => "Live sessions",
            Agent(i) => AGENTS[i].0,
            Member(i) => PEOPLE[i],
            Metrics => "System Monitor",
            NewFile => "New scratch tab",
            Changes(i) => FILES[i],
            Missions => "Mission drafts",
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            GitStatus | Diff => "branch",
            Files => "open",
            Tabs => "split",
            Shortcuts => "command",
            Symbols => "editor",
            Run => "log",
            SaveAs | SaveAsAndClose => "save",
            Unsaved(_) => "warning",
            GoTo | SearchProject | Palette => "search",
            Projects => "open",
            NewMission | EditMission(_) | Missions => "circle",
            Notifications => "bell",
            Share | Member(_) | LiveSessions => "team",
            Profile => "profile",
            Pro => "forge",
            Branch | Commit => "branch",
            Logs => "log",
            Discard | DeleteMission(_) => "delete",
            Sessions => "bot",
            SharePrompt => "lock",
            AttachTab => "attach",
            ModelId => "models",
            Agent(i) => ["agent0", "agent1", "agent2"][i],
            Metrics => "pulse",
            NewFile => "add-file",
            Changes(_) => "doc",
        }
    }
    fn field(self) -> Option<&'static str> {
        match self {
            ModelId => Some("Search or enter a model ID"),
            Files => Some("Search by file name or path…"),
            Tabs => Some("Filter open tabs by name or path…"),
            Symbols => Some("Filter symbols and errors in this file…"),
            Run => Some("Enter a command"),
            SaveAs | SaveAsAndClose => Some("Project path, e.g. src/lib.rs"),
            GoTo => Some("Line or line:column"),
            SearchProject => Some("Search file contents and press Enter"),
            Palette => Some("Type a command or file name…"),
            NewMission | EditMission(_) => Some("What should happen next?"),
            NewFile => Some("File name"),
            Commit => Some("Commit message"),
            _ => None,
        }
    }
}

impl ForgeShell {
    pub(super) fn prepare_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = self.ui.sheet == Some(Profile);
        let placeholder = if profile {
            self.profile.placeholder()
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
            v.set_selected_range(end..end, cx);
            v.focus(window, cx);
        });
        self.ui.field = Some(input);
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = &self.ui.field {
            self.ui.draft = input.read(cx).text().to_string();
            self.ui.navigator.filter(&self.ui.draft);
        }
        let draft = self.ui.draft.trim().to_string();
        let Some(sheet) = self.ui.sheet else {
            return;
        };
        if matches!(sheet, Palette | Tabs | Files | Symbols)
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
            SaveAs => self.save_file(Some(draft.into()), cx),
            SaveAsAndClose => self.save_and_close(Some(draft.into()), cx),
            SearchProject if !self.ui.search.busy => self.search_project(cx),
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
            Commit | Discard => {
                if !self.ui.staged.contains(&true) {
                    return;
                }
                for (change, staged) in self.ui.changes.iter_mut().zip(self.ui.staged) {
                    *change &= !staged
                }
                self.ui.staged = [false; 3];
                self.core.lock().push_notification(
                    NotificationLevel::Info,
                    if sheet == Commit {
                        "Commit preview"
                    } else {
                        "Discard preview"
                    },
                    Some("Sample changes only. Your repository is untouched.".into()),
                );
                self.open(Some(Notifications));
            }
            _ => {}
        }
    }
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() {
            return;
        }
        if self.ui.sheet == Some(LiveSessions) {
            if self.session_key(&event.keystroke, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let key = &event.keystroke;
        let ctrl = key.modifiers.control || key.modifiers.platform;
        if key.key == "f1" && matches!(self.ui.sheet, None | Some(Shortcuts)) {
            self.open(self.ui.sheet.is_none().then_some(Shortcuts));
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.ui.sheet == Some(Shortcuts) && self.scroll_shortcuts(&key.key) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.assistant_sheet_key(key, cx) {
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.ui.sheet.is_none()
            && self.ui.last_view == Some(View::Extensions)
            && self.extensions_key(key, window, cx)
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.ui.sheet.is_none() && self.assistant_key(key, window, cx) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.ui.sheet.is_none()
            && self.ui.last_view == Some(View::Collaboration)
            && self.team_key(key)
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let palette = self.ui.sheet.is_some_and(Sheet::is_picker);
        // Workspace navigation remains available from the terminal and chat.
        // When switching search modes, keep the text already entered.
        if ctrl && !key.modifiers.alt && (self.ui.sheet.is_none() || palette) {
            let mode = match (key.key.as_str(), key.modifiers.shift) {
                ("p", false) => Some(Files),
                ("e", true) => Some(Tabs),
                ("o", true) => Some(Symbols),
                ("f", true) => Some(SearchProject),
                ("k", false) | ("p", true) if palette && self.ui.sheet != Some(Palette) => {
                    Some(Palette)
                }
                _ => None,
            };
            if let Some(mode) = mode {
                self.switch_picker(mode);
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        // Keep workspace shortcuts available even in a chat or terminal.
        if ctrl && !key.modifiers.alt && !key.modifiers.shift && key.key == "o" {
            self.open(Some(Projects));
        } else if ctrl && !key.modifiers.alt && key.key == "," {
            self.run_command("env.settings", cx);
        } else if key.key == "f11" {
            window.toggle_fullscreen();
        } else {
            return self.input_key(key, palette, window, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn input_key(
        &mut self,
        key: &gpui::Keystroke,
        palette: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ctrl = key.modifiers.control || key.modifiers.platform;
        let field = self.ui.sheet.and_then(Sheet::field).is_some();
        if self.ui.sheet.is_none() && self.chat_search_focused(window, cx) {
            return;
        }
        if self.ui.sheet.is_none()
            && self
                .ui
                .composer
                .as_ref()
                .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
        {
            if key.key == "escape" {
                self.ui.focus_request = Some(FocusTarget::Editor);
                self.focus_handle.focus(window, cx);
                self.ui.last_editor = None;
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        if self.ui.sheet.is_none()
            && let Some(input) = &self.project.input
            && input.read(cx).focus_handle(cx).is_focused(window)
        {
            if key.key == "up" {
                let cmd = self.project.last_command.clone();
                input.update(cx, |v, cx| {
                    let end = v.text().len();
                    v.set_selected_range(0..end, cx);
                    v.insert(cmd, window, cx);
                });
                cx.stop_propagation();
            } else if key.key == "escape" {
                self.focus_handle.focus(window, cx);
                self.ui.last_editor = None;
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        if self.ui.sheet.is_none() && self.ui.browser.is_some() && self.browser_key(key, cx) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let editing = self.core.lock().layout().active_environment == View::Editor
            && self.ui.browser.is_none()
            && !self.ui.preview_expanded
            && !field
            && self.ui.sheet.is_none();
        let viewing_image = editing
            && self
                .workspace
                .current()
                .and_then(editor::Tab::image)
                .is_some();
        match key.key.as_str() {
            "0" if ctrl && viewing_image => self.workspace.zoom_image(images::Zoom::Fit),
            "+" | "=" if ctrl && viewing_image => self.workspace.zoom_image(images::Zoom::By(1.25)),
            "-" if ctrl && viewing_image => self.workspace.zoom_image(images::Zoom::By(0.8)),
            "d" if ctrl && editing && key.modifiers.shift => {
                self.edit_action("duplicate", window, cx)
            }
            "space" | "/" | "d" if ctrl && editing => {
                self.edit_action(key.key.as_str(), window, cx)
            }
            "[" if ctrl && key.modifiers.shift && editing => self.edit_action("fold", window, cx),
            "]" if ctrl && key.modifiers.shift && editing => self.edit_action("unfold", window, cx),
            "r" if ctrl && editing && !key.modifiers.shift => self.reload_file(window, cx),
            "s" if ctrl && editing && key.modifiers.shift && !viewing_image => {
                self.open(Some(SaveAs));
                if let Some(tab) = self.workspace.current().filter(|t| t.scratch) {
                    self.ui.draft = tab.name();
                }
            }
            "s" if ctrl && editing => self.save_file(None, cx),
            "g" if ctrl && editing && !viewing_image && !key.modifiers.shift => {
                self.open(Some(GoTo))
            }
            "f" if key.modifiers.alt && key.modifiers.shift && editing => {
                self.format_document(window, cx)
            }
            "z" if key.modifiers.alt && editing => self.toggle_wrap(),
            "=" | "+" if ctrl && editing => self.adjust_font(1.),
            "-" if ctrl && editing => self.adjust_font(-1.),
            "0" if ctrl && editing => self.adjust_font(0.),
            "tab" if ctrl && editing && !self.workspace.tabs.is_empty() => {
                let n = self.workspace.tabs.len();
                self.workspace.select_tab(
                    (self.workspace.current_index() + if key.modifiers.shift { n - 1 } else { 1 })
                        % n,
                );
            }
            "escape" if field || self.ui.sheet.is_some() => self.open(None),
            "escape" if self.ui.preview_expanded => self.ui.preview_expanded = false,
            "escape" if self.ui.browser.is_some() => self.ui.browser = None,
            "left" | "right" if key.modifiers.alt && editing => {
                self.workspace.navigate(key.key == "left")
            }
            "enter" if palette || field => self.submit(cx),
            "up" if self.ui.sheet == Some(Run) => {
                self.ui.draft.clone_from(&self.project.last_command);
                self.ui.field = None;
            }
            "up" | "down" | "pageup" | "pagedown" if palette => self.navigate_picker(&key.key),
            "n" if ctrl => self.open(Some(NewFile)),
            "w" if ctrl && editing => self.close_tab(self.workspace.current_index()),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify()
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
                    s.core.lock().push_notification(
                        NotificationLevel::Error,
                        "Folder picker unavailable",
                        Some("Open the current folder from the command palette.".into()),
                    );
                    s.open(Some(Notifications));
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
            Share | Projects | Agent(1) => u.accent_secondary,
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
                Diff => (u.width - 90.).min(870.),
                Shortcuts => 560.,
                LiveSessions | SharePrompt | Sessions | ModelId | AttachTab => {
                    (u.width - 32.).min(582.)
                }
                Palette | Tabs | Files | Symbols | SearchProject => 652.,
                Notifications => 422.,
                _ => 480.,
            }))
            .max_h(u.p(u.height - 100.))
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
        panel = panel.child(
            row()
                .flex_none()
                .px(u.p(17.))
                .pt(u.p(17.))
                .pb(u.p(4.))
                .gap(u.p(11.))
                .child(u.tile(sheet.glyph(), 38., tint))
                .child(
                    u.label(sheet.title(), 17., u.text_primary)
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
                .bg(u.bg_elevated)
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
            Shortcuts | Palette | Tabs | Files | Symbols | SearchProject => {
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
                    .map(|(_, t)| t.name())
                    .collect::<Vec<_>>()
                    .join(", ");
                body = body
                    .child(note(&format!("Changes to {names} have not been saved.")))
                    .child(
                        item(
                            u.hit("keep", cx, move |s, cx| {
                                if let Some(i) = index {
                                    s.workspace.select_tab(i)
                                }
                                s.run_command("env.editor", cx)
                            }),
                            "editor",
                            "Keep editing",
                        )
                        .bg(u.select()),
                    )
                    .when_some(index, |d, i| {
                        d.child(item(
                            u.hit("save-before-close", cx, move |s, cx| {
                                s.workspace.select_tab(i);
                                s.save_and_close(None, cx);
                            }),
                            "save",
                            if self.workspace.tabs.get(i).is_some_and(|t| t.scratch) {
                                "Save as and close…"
                            } else {
                                "Save and close"
                            },
                        ))
                    })
                    .child(item(
                        u.hit("lose", cx, move |s, cx| {
                            if let Some(i) = index {
                                s.workspace.close(i);
                                s.open(None)
                            } else {
                                cx.quit()
                            }
                        }),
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
                    "Runs once with {} in {}. Only run commands you trust. No interactive input. Press ↑ to recall your last command.",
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
            SaveAs | SaveAsAndClose | GoTo => {
                let (label, help) = if sheet != GoTo {
                    (
                        if sheet == SaveAsAndClose {
                            "Save and close"
                        } else {
                            "Save file"
                        },
                        "Choose a new path in an existing project folder. Existing files are protected.",
                    )
                } else {
                    ("Go to line", "Use a line number or line:column.")
                };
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
                } else {
                    (
                        "Press Ctrl S to save this tab inside your project.",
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
            Projects => {
                body = body
                    .child(
                        item(
                            u.hit("pick", cx, |s, cx| s.pick(cx)),
                            "open",
                            "Choose a folder…",
                        )
                        .bg(u.select()),
                    )
                    .child(item(
                        u.hit("cwd", cx, |s, cx| {
                            s.run_command("workspace.open_current", cx)
                        }),
                        "folder",
                        "Open current folder",
                    ))
                    .child(
                        u.hit("sierra", cx, Self::open_sierra)
                            .flex_none()
                            .px(u.p(12.))
                            .gap(u.p(12.))
                            .h(u.p(45.))
                            .bg(u.bg_canvas)
                            .child(img("sierra.svg").size(u.p(23.)))
                            .child(u.text("Open Sierra example")),
                    )
                    .child(item(
                        u.hit("sample", cx, |s, cx| {
                            if s.block_switch() {
                                return;
                            }
                            s.workspace.save(&s.core);
                            s.workspace = Workspace::new(None, None);
                            s.run_command("env.mission_control", cx)
                        }),
                        "project",
                        "Explore the sample project",
                    ));
                let recent = self.core.lock().recent_workspaces().to_vec();
                if !recent.is_empty() {
                    body = body.child(note("Recent projects"))
                }
                for (i, w) in recent.into_iter().enumerate() {
                    body = body.child(
                        item(
                            u.hit(format!("recent-{i}"), cx, move |s, cx| {
                                s.load_workspace(w.root_path.clone(), cx)
                            }),
                            "history",
                            &w.name,
                        )
                        .child(space())
                        .child(u.icon("right", 14.)),
                    );
                }
            }
            Missions => {
                let drafts = self.ui.missions.items();
                body = body.child(note(if drafts.is_empty() {
                    "No drafts in this project. Create one to outline your next task."
                } else {
                    "Select a draft to edit it. These drafts stay on this device."
                }));
                for mission in drafts {
                    body = body.child(self.draft_row(u, mission, cx));
                }
                body = body.child(item(
                    u.hit("mission", cx, |s, _| s.open(Some(NewMission))),
                    "plus",
                    "New mission",
                ));
            }
            Notifications | Logs => {
                let core = self.core.lock();
                if sheet == Logs {
                    body = body.child(note("FORGE desktop ready"));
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
                    .child(note("This role guides the model’s response. Start with an editable draft and review each request before sending."))
                    .child(item(
                        u.hit("agent-draft", cx, move |s, cx| s.start_role(i, cx)),
                        "compose",
                        &format!("Start a {name} chat"),
                    ).child(space()).child(u.sub("Enter")));
            }
            Sessions | SharePrompt | ModelId | AttachTab => {
                unreachable!("dedicated assistant panel")
            }
            Share => {
                body = body
                    .child(note(
                        "Session preview only. No files or links will be shared.",
                    ))
                    .child(item(
                        u.hit("role", cx, |s, _| s.ui.read_only = !s.ui.read_only),
                        "config",
                        if self.ui.read_only {
                            "Guest access   ·   View only"
                        } else {
                            "Guest access   ·   Can edit"
                        },
                    ))
                    .child(item(
                        u.hit("team", cx, |s, cx| s.run_command("env.collaboration", cx)),
                        "team",
                        "View session members",
                    ));
            }
            Member(i) => {
                body = body
                    .child(
                        row()
                            .gap(u.p(14.))
                            .child(u.avatar(if i == 4 { 6 } else { i }, 48.))
                            .child(u.text(if i == 4 { "Away" } else { "Online" })),
                    )
                    .child(item(
                        u.hit("members", cx, |s, cx| {
                            s.run_command("env.collaboration", cx)
                        }),
                        "team",
                        "View session",
                    ));
            }
            Profile | LiveSessions => unreachable!("profile has its own panel"),
            Pro => {
                body = body.child(
                    col()
                        .flex_none()
                        .items_center()
                        .gap(u.p(9.))
                        .py(u.p(22.))
                        .child(
                            img(if u.light() {
                                "forge.png"
                            } else {
                                "forge-dark.png"
                            })
                            .size(u.p(104.)),
                        )
                        .child(
                            u.label("Forge", 24., u.text_primary)
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(u.sub(concat!("Version ", env!("CARGO_PKG_VERSION"))))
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
                    .child(note("The dashboard graphs use sample data."))
                    .child(item(
                        u.hit("logs", cx, |s, _| s.open(Some(Logs))),
                        "log",
                        "View logs",
                    ));
            }
            Commit | Discard => {
                body = body.child(note(
                    "These sample changes won’t modify your files or Git history.",
                ));
                for (i, file) in FILES.iter().enumerate() {
                    if self.ui.staged[i] {
                        body = body.child(
                            row()
                                .gap(u.p(9.))
                                .child(u.icon("file", 16.))
                                .child(u.sub(*file)),
                        )
                    }
                }
                if self.ui.staged.contains(&true) {
                    body = body.child(
                        item(
                            u.hit("confirm", cx, |s, cx| s.submit(cx)),
                            sheet.glyph(),
                            if sheet == Commit {
                                "Preview commit"
                            } else {
                                "Discard sample changes"
                            },
                        )
                        .bg(tint.opacity(0.12)),
                    );
                } else {
                    body = body.child(note("Select changes in the Git panel first."))
                }
            }
            Changes(i) => {
                let removed = [
                    "− window.use_defaults();",
                    "− app.run_default();",
                    "− version = 0.0.1",
                ][i];
                let added = [
                    "+ window.set_theme(Theme::System);",
                    "+ app.run()",
                    "+ version = 0.1.0",
                ][i];
                body = body.child(note("Sample diff")).child(
                    u.card()
                        .p(u.p(12.))
                        .gap(u.p(6.))
                        .font_family("JetBrains Mono")
                        .child(u.label(removed, 14., u.status_error))
                        .child(u.label(added, 14., u.status_success)),
                );
            }
            Branch => {
                body = body.child(note("Preview branch selection"));
                for (i, name) in BRANCHES.into_iter().enumerate() {
                    body = body.child(
                        item(
                            u.hit(name, cx, move |s, _| {
                                s.ui.branch = i;
                                s.open(None)
                            }),
                            "branch",
                            name,
                        )
                        .when(self.ui.branch == i, |r| {
                            r.bg(u.select()).child(space()).child(u.icon("check", 16.))
                        }),
                    );
                }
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
