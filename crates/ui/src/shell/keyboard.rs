//! GPUI resolves native actions before key-down listeners. Route modal keys,
//! workspace navigation and focused editor commands at that earlier point.
//! All other keystrokes stay with the active text control.
mod vim;
use super::*;
use forge_app_core::KeymapRegistry;
use forge_storage::{KeybindingEntry, KeyboardPreferences, Keymap};
use gpui::{InputPreference, Keystroke, KeystrokeEvent, OperatingSystem};
use gpui_component::input::{Copy as CopyText, Cut, Paste, Redo, Replace, Search, SelectAll, Undo};

#[derive(Default)]
pub(super) struct Keyboard {
    pub prefs: KeyboardPreferences,
    pub customize: bool,
    pub recording: bool,
    pub error: Option<String>,
    pub vim: vim::Vim,
    pub pending: Option<(&'static str, uuid::Uuid)>,
}

impl Keyboard {
    pub fn reset_sheet(&mut self) {
        self.customize = false;
        self.recording = false;
        self.error = None;
    }

    pub fn shortcut(&self, id: &str) -> Option<&str> {
        self.prefs
            .custom
            .iter()
            .find(|entry| entry.command_id == id)
            .map(|entry| entry.chord.as_str())
    }

    fn alias<'a>(
        &self,
        key: &Keystroke,
        os: OperatingSystem,
        editor: bool,
        bindings: &'a KeymapRegistry,
    ) -> Option<&'a str> {
        let id = bindings.resolve(&key.unparse(os))?;
        // Saved aliases can predate a new workbench shortcut. Keep them
        // editable, but give built-in shortcuts the same priority as in Record.
        if (!editor && id.starts_with("editor.")) || conflict(&self.prefs, id, key, os).is_some() {
            return None;
        }
        Some(id)
    }

    pub(super) fn palette_shortcut(&self, default: &str, cx: &App) -> String {
        let os = cx.platform_info().os;
        if let Some(&(id, _, _)) = ACTIONS.iter().find(|a| a.2 == default)
            && let Some(chord) = self.shortcut(id)
            && let Ok(key) = Keystroke::parse_with_os(chord, os)
            && conflict(&self.prefs, id, &key, os).is_none()
            && !native_binding(&key, cx)
        {
            return display(chord, os);
        }
        default_display(default, os)
    }
}

// Stable identifier, human label, and the built-in shortcut. Custom bindings
// are aliases, so switching presets or removing one never loses the original.
pub(super) const ACTIONS: &[(&str, &str, &str)] = &[
    ("editor.cut", "Cut", "ctrl-x"),
    ("editor.copy", "Copy", "ctrl-c"),
    ("editor.paste", "Paste", "ctrl-v"),
    ("editor.select_all", "Select all", "ctrl-a"),
    (
        "editor.all_matches",
        "Select all occurrences",
        "ctrl-shift-l",
    ),
    ("editor.save", "Save", "ctrl-s"),
    ("editor.save_as", "Save as", "ctrl-shift-s"),
    ("editor.new", "New scratch tab", "ctrl-n"),
    ("editor.close", "Close tab", "ctrl-w"),
    ("editor.find", "Find", "ctrl-f"),
    ("editor.replace", "Replace", "ctrl-h"),
    ("editor.goto", "Go to line", "ctrl-g"),
    ("editor.format", "Format document", "alt-shift-f"),
    ("editor.comment", "Toggle comment", "ctrl-/"),
    ("editor.select_line", "Select line", "ctrl-l"),
    ("editor.move_up", "Move line up", "alt-up"),
    ("editor.move_down", "Move line down", "alt-down"),
    ("editor.duplicate", "Duplicate line", "ctrl-shift-d"),
    ("editor.delete_line", "Delete line", "ctrl-shift-k"),
    ("editor.match", "Select next match", "ctrl-d"),
    ("editor.suggest", "Suggestions", "ctrl-space"),
    ("editor.definition", "Go to definition", "f12"),
    ("editor.references", "Find references", "shift-f12"),
    ("editor.rename", "Rename symbol", "f2"),
    ("editor.fix", "Quick fix", "ctrl-."),
    ("editor.hover", "Show documentation", "ctrl-i"),
    ("editor.hints", "Toggle inlay hints", "ctrl-alt-i"),
    ("editor.wrap", "Wrap long lines", "alt-z"),
    ("editor.undo", "Undo", "ctrl-z"),
    ("editor.redo", "Redo", "ctrl-y"),
    ("editor.next", "Next tab", "ctrl-tab"),
    ("editor.previous", "Previous tab", "ctrl-shift-tab"),
    ("editor.reload", "Reload clean file", "ctrl-r"),
    ("editor.fold_region", "Fold current region", "ctrl-alt-["),
    (
        "editor.unfold_region",
        "Unfold current region",
        "ctrl-alt-]",
    ),
    ("editor.fold", "Fold all", "ctrl-shift-["),
    ("editor.unfold", "Unfold all", "ctrl-shift-]"),
    ("editor.cursor_above", "Add cursor above", "ctrl-alt-up"),
    ("editor.cursor_below", "Add cursor below", "ctrl-alt-down"),
    ("palette.toggle", "Commands and files", "ctrl-k"),
    ("project.open", "Open project", "ctrl-o"),
    ("project.files", "Find a file", "ctrl-p"),
    ("project.tabs", "Open tabs", "ctrl-shift-e"),
    ("project.symbols", "Find a symbol", "ctrl-shift-o"),
    ("project.search", "Search saved files", "ctrl-shift-f"),
    ("dock.toggle_left", "Toggle sidebar", "ctrl-b"),
    ("dock.toggle_right", "Toggle inspector", "ctrl-shift-b"),
    ("dock.toggle_bottom", "Toggle terminal", "ctrl-j"),
    ("layout.toggle_split", "Split editor", "ctrl-\\"),
    ("env.mission_control", "Mission Control", "ctrl-1"),
    ("env.editor", "Editor", "ctrl-2"),
    ("env.ai", "Assistant", "ctrl-3"),
    ("env.collaboration", "Collaboration", "ctrl-4"),
    ("env.model_cockpit", "Model Cockpit", "ctrl-5"),
    ("env.extensions", "Extensions", "ctrl-6"),
    ("env.settings", "Settings", "ctrl-,"),
    ("theme.toggle", "Switch theme", "ctrl-shift-t"),
    ("theme.toggle_glass", "Toggle glass", "ctrl-shift-g"),
];

pub(super) fn default_display(chord: &str, os: OperatingSystem) -> String {
    if os != OperatingSystem::Mac {
        return display(chord, os);
    }
    // Keep the system's app switcher, Spotlight and Hide application keys.
    let chord = match chord {
        "ctrl-tab" | "ctrl-shift-tab" | "ctrl-space" | "ctrl-`" => chord.to_owned(),
        "ctrl-h" => "cmd-alt-f".into(),
        "ctrl-y" => "cmd-shift-z".into(),
        _ => chord.replacen("ctrl-", "cmd-", 1),
    };
    display(&chord, os)
}

pub(super) fn display(chord: &str, os: OperatingSystem) -> String {
    Keystroke::parse_with_os(chord, os)
        .map(|key| {
            if os == OperatingSystem::Mac {
                return key.display(os).to_string();
            }
            let mut label = String::new();
            if key.modifiers.control {
                label.push_str("Ctrl ");
            }
            if key.modifiers.alt {
                label.push_str("Alt ");
            }
            if key.modifiers.platform {
                label.push_str(if os == OperatingSystem::Windows {
                    "Win "
                } else {
                    "Super "
                });
            }
            if key.modifiers.shift {
                label.push_str("Shift ");
            }
            let mut chars = key.key.chars();
            if let Some(c) = chars.next() {
                label.push(c.to_ascii_uppercase());
            }
            label.push_str(chars.as_str());
            label
        })
        .unwrap_or_else(|_| chord.to_owned())
}

fn function_key(key: &Keystroke) -> Option<u8> {
    key.key.strip_prefix('f')?.parse().ok()
}

fn supported(key: &Keystroke) -> bool {
    let modifiers = &key.modifiers;
    function_key(key).is_some_and(|n| (2..=24).contains(&n) && n != 11)
        || ((modifiers.control || modifiers.platform || (modifiers.alt && modifiers.shift))
            && (key.key.chars().count() == 1
                || matches!(
                    key.key.as_str(),
                    "space" | "enter" | "left" | "right" | "up" | "down"
                )))
}

fn conflict(
    prefs: &KeyboardPreferences,
    id: &str,
    key: &Keystroke,
    os: OperatingSystem,
) -> Option<String> {
    if !supported(key) {
        return Some("Use Ctrl, Command, Alt Shift or a function key.".into());
    }
    if os == OperatingSystem::Mac && native_modifier(key, os) {
        return Some("Reserved by macOS.".into());
    }
    let chord = key.unparse(os);
    if os == OperatingSystem::Windows && chord == "alt-f4" {
        return Some("Reserved by Windows.".into());
    }
    if let Some(other) = prefs
        .custom
        .iter()
        .find(|e| e.command_id != id && e.chord == chord)
    {
        let name = ACTIONS
            .iter()
            .find(|a| a.0 == other.command_id)
            .map_or("another command", |a| a.1);
        return Some(format!("Already assigned to {name}."));
    }
    let normalized = normalized_chord(key, os);
    if let Some((_, label, _)) = ACTIONS.iter().find(|a| a.2 == normalized) {
        return Some(format!("Already used for {label}."));
    }
    if matches!(
        normalized.as_str(),
        "ctrl-shift-p"
            | "ctrl-shift-="
            | "ctrl-shift-+"
            | "ctrl-0"
            | "ctrl-+"
            | "ctrl-="
            | "ctrl--"
            | "ctrl-shift-r"
            | "ctrl-enter"
            | "ctrl-alt-f"
            | "ctrl-alt-left"
            | "ctrl-alt-right"
            | "ctrl-q"
            | "ctrl-alt-a"
            | "ctrl-alt-z"
            | "ctrl-alt-d"
            | "ctrl-alt-r"
            | "ctrl-alt-c"
            | "ctrl-alt-o"
            | "alt-shift-down"
            | "alt-shift-up"
            | "ctrl-shift-z"
            | "ctrl-`"
    ) {
        return Some("Already used by the workbench.".into());
    }
    None
}

// Only macOS mirrors Control shortcuts on its platform modifier. Preserve
// system window switching, Spotlight, Hide, Minimize and Quit there.
pub(super) fn native_modifier(key: &Keystroke, os: OperatingSystem) -> bool {
    key.modifiers.platform
        && (os != OperatingSystem::Mac
            || matches!(key.key.as_str(), "tab" | "space" | "`" | "h" | "m" | "q"))
}

// Pressing Shift+[ may produce either a shifted bracket or a brace,
// depending on the platform's keyboard layout mapper.
fn normalized_chord(key: &Keystroke, os: OperatingSystem) -> String {
    let mut key = key.clone();
    if key.modifiers.platform {
        key.modifiers.platform = false;
        key.modifiers.control = true;
    }
    if key.modifiers.control && matches!(key.key.as_str(), "{" | "}") {
        key.modifiers.shift = true;
        key.key = if key.key == "{" { "[" } else { "]" }.into();
    }
    key.unparse(os)
}

fn editor_binding(key: &Keystroke, os: OperatingSystem, preset: Keymap) -> Option<&'static str> {
    let m = key.modifiers;
    if !m.control && !m.platform && !m.alt && function_key(key).is_none() {
        return None;
    }
    if native_modifier(key, os) {
        return None;
    }
    let chord = normalized_chord(key, os);
    match chord.as_str() {
        "ctrl-shift-z" => Some("editor.redo"),
        "ctrl-alt-f" if os == OperatingSystem::Mac && m.platform => Some("editor.replace"),
        "alt-shift-down" if preset == Keymap::VsCode => Some("editor.duplicate"),
        "alt-shift-up" if preset == Keymap::VsCode => Some("editor.duplicate_up"),
        _ => ACTIONS
            .iter()
            .find(|(id, _, binding)| id.starts_with("editor.") && *binding == chord)
            .map(|a| a.0),
    }
}

fn native_binding(key: &Keystroke, cx: &App) -> bool {
    cx.key_bindings().borrow().bindings().any(|binding| {
        binding
            .keystrokes()
            .first()
            .is_some_and(|first| key.should_match(first))
    })
}

impl ForgeShell {
    pub(super) fn save_keyboard(&mut self, prefs: KeyboardPreferences) {
        let result = self.core.lock().set_keyboard_preferences(prefs.clone());
        match result {
            Ok(()) => {
                self.ui.keyboard.prefs = prefs;
                self.ui.keyboard.vim = Default::default();
                self.ui.keyboard.recording = false;
                self.ui.keyboard.error = None;
            }
            Err(err) => {
                self.core.lock().push_notification(
                    NotificationLevel::Error,
                    "Cannot save keyboard shortcuts",
                    Some(err.to_string()),
                );
                self.open(Some(Sheet::Notifications));
            }
        }
    }

    pub(super) fn customize_shortcuts(&mut self, customize: bool) {
        self.open(Some(Sheet::Shortcuts));
        self.ui.keyboard.customize = customize;
    }

    pub(super) fn assign_shortcut(&mut self, index: usize, chord: Option<String>) {
        let (id, _, _) = ACTIONS[index];
        let mut prefs = self.ui.keyboard.prefs.clone();
        prefs.custom.retain(|entry| entry.command_id != id);
        if let Some(chord) = chord {
            prefs.custom.push(KeybindingEntry {
                command_id: id.to_owned(),
                chord,
            });
        }
        self.save_keyboard(prefs);
    }

    pub(super) fn begin_recording(&mut self, index: usize) {
        self.ui.selected = index;
        self.ui.keyboard.recording = true;
        self.ui.keyboard.error = None;
        self.ui.shortcut_scroll.scroll_to_item(index);
    }

    fn record_key(&mut self, key: &Keystroke, cx: &App) {
        if key.key == "escape" {
            self.ui.keyboard.recording = false;
            self.ui.keyboard.error = None;
            return;
        }
        if key.is_modifier_key() {
            return;
        }
        let index = self.ui.selected;
        let os = cx.platform_info().os;
        let error = conflict(&self.ui.keyboard.prefs, ACTIONS[index].0, key, os).or_else(|| {
            native_binding(key, cx).then(|| "Reserved by a native control.".to_owned())
        });
        if let Some(error) = error {
            self.ui.keyboard.error = Some(error);
        } else {
            self.assign_shortcut(index, Some(key.unparse(os)));
        }
    }

    pub(super) fn shortcuts_key(&mut self, key: &str) -> bool {
        if key == "tab" {
            self.customize_shortcuts(!self.ui.keyboard.customize);
            return true;
        }
        if !self.ui.keyboard.customize {
            return false;
        }
        let current = self.ui.selected;
        let last = ACTIONS.len() - 1;
        self.ui.selected = match key {
            "up" => current.saturating_sub(1),
            "down" => (current + 1).min(last),
            "pageup" => current.saturating_sub(6),
            "pagedown" => (current + 6).min(last),
            "home" => 0,
            "end" => last,
            "backspace" | "delete" => {
                if self.ui.keyboard.shortcut(ACTIONS[current].0).is_some() {
                    self.assign_shortcut(current, None);
                }
                return true;
            }
            "enter" | "space" => {
                self.begin_recording(current);
                return true;
            }
            _ => return false,
        };
        self.ui.shortcut_scroll.scroll_to_item(self.ui.selected);
        true
    }

    pub(super) fn intercept_keyboard(
        &mut self,
        e: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.contains_focused(window, cx) {
            return;
        }
        let key = &e.keystroke;
        if self.ui.sheet == Some(Sheet::Shortcuts) && self.ui.keyboard.recording {
            self.record_key(key, cx);
        } else if self.pty_key(key, window, cx) {
            // An interactive shell owns its control keys, including Ctrl+C.
        } else if e.input_preference == InputPreference::CharacterInput {
            // In particular, AltGr can arrive as Ctrl+Alt on Windows.
            return;
        } else if !self.priority_key(key, window, cx)
            && (self.ui.sheet.is_some() || !self.handle_binding(key, window, cx))
        {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.ui.last_view == Some(View::Editor)
            && self.ui.browser.is_none()
            && !self.ui.preview_expanded
            && self
                .workspace
                .current()
                .and_then(|t| t.state.as_ref())
                .is_some_and(|v| v.read(cx).focus_handle(cx).is_focused(window))
    }

    fn handle_binding(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Session-specific chords can still be aliases outside session chat.
        if self.ui.last_view == Some(View::Collaboration) && self.team.session_shortcut(key) {
            return false;
        }
        let editor = self.editor_focused(window, cx);
        let os = cx.platform_info().os;
        if supported(key)
            && let Some(id) = self.configured_command(key, os, editor)
            && !native_binding(key, cx)
        {
            match id.as_str() {
                "project.open" => self.open(Some(Sheet::Projects)),
                "project.files" => self.switch_picker(Sheet::Files),
                "project.tabs" => self.switch_picker(Sheet::Tabs),
                "project.symbols" => self.switch_picker(Sheet::Symbols),
                "project.search" => self.switch_picker(Sheet::SearchProject),
                _ if id.starts_with("editor.") => self.editor_command(&id, window, cx),
                _ => self.run_command(&id, cx),
            }
            return true;
        }
        if !editor {
            return false;
        }
        if self.snippet_key(key, window, cx) {
            return true;
        }
        let preset = self.ui.keyboard.prefs.preset;
        if preset == Keymap::Vim && self.vim_key(key, window, cx) {
            return true;
        }
        if let Some(id) = editor_binding(key, os, preset) {
            self.editor_command(id, window, cx);
            return true;
        }
        false
    }

    fn configured_command(
        &self,
        key: &Keystroke,
        os: OperatingSystem,
        editor: bool,
    ) -> Option<String> {
        // AppCore merges the user's old [[keybindings]] entries with recorded
        // shortcuts in priority order. Only dispatch registered commands.
        let core = self.core.lock();
        let id = self.ui.keyboard.alias(key, os, editor, core.keymaps())?;
        (ACTIONS.iter().any(|a| a.0 == id) || core.commands().all().iter().any(|c| c.id == id))
            .then(|| id.to_owned())
    }

    // A picker input has focus while its selection is made. Wait until the
    // editor is focused again before dispatching a native edit action. Drop a
    // stale request if a different tab or a new modal has taken its place.
    pub(super) fn dispatch_pending_editor_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((id, tab)) = self.ui.keyboard.pending.take() {
            cx.on_next_frame(window, move |s, window, cx| {
                if s.ui.sheet.is_none()
                    && s.workspace.current().is_some_and(|t| t.id == tab)
                    && s.editor_focused(window, cx)
                {
                    s.editor_command(id, window, cx);
                    cx.notify();
                }
            });
        }
    }

    pub(super) fn editor_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "editor.cut" => window.dispatch_action(Box::new(Cut), cx),
            "editor.copy" => window.dispatch_action(Box::new(CopyText), cx),
            "editor.paste" => window.dispatch_action(Box::new(Paste), cx),
            "editor.select_all" => window.dispatch_action(Box::new(SelectAll), cx),
            "editor.all_matches" => self.edit_action("all_matches", window, cx),
            "editor.save" => self.save_file(None, cx),
            "editor.save_as" => self.prompt_save_as(),
            "editor.new" => self.open(Some(Sheet::NewFile)),
            "editor.close" => self.close_tab(self.workspace.current_index()),
            "editor.find" => window.dispatch_action(Box::new(Search), cx),
            "editor.replace" => window.dispatch_action(Box::new(Replace), cx),
            "editor.goto" => self.open(Some(Sheet::GoTo)),
            "editor.format" => self.format_document(window, cx),
            "editor.comment" => self.edit_action("/", window, cx),
            "editor.match" => self.edit_action("d", window, cx),
            "editor.suggest" => self.edit_action("space", window, cx),
            "editor.definition" | "editor.references" | "editor.rename" | "editor.fix"
            | "editor.hover" | "editor.hints" => self.language_command(id, window, cx),
            "editor.wrap" => self.toggle_wrap(),
            "editor.undo" => window.dispatch_action(Box::new(Undo), cx),
            "editor.redo" => window.dispatch_action(Box::new(Redo), cx),
            "editor.reload" => self.reload_file(window, cx),
            "editor.cursor_above" | "editor.cursor_below" => {
                // gpui-component registers these actions but does not re-export
                // their types. Reuse native wrapped-line and column handling.
                let action = if id == "editor.cursor_above" {
                    "input::AddCursorAbove"
                } else {
                    "input::AddCursorBelow"
                };
                match cx.build_action(action, None) {
                    Ok(action) => window.dispatch_action(action, cx),
                    Err(error) => self.file_error(error),
                }
            }
            "editor.next" | "editor.previous" => {
                let n = self.workspace.tabs.len();
                if n != 0 {
                    let step = if id == "editor.previous" { n - 1 } else { 1 };
                    self.workspace
                        .select_tab((self.workspace.current_index() + step) % n);
                }
            }
            "editor.fold"
            | "editor.unfold"
            | "editor.fold_region"
            | "editor.unfold_region"
            | "editor.select_line"
            | "editor.move_up"
            | "editor.move_down"
            | "editor.delete_line"
            | "editor.duplicate"
            | "editor.duplicate_up" => {
                self.edit_action(id.trim_start_matches("editor."), window, cx)
            }
            _ => debug_assert!(false, "Unknown editor command {id}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_actions_have_distinct_bindings_and_stable_names() {
        for (i, &(id, _, key)) in ACTIONS.iter().enumerate() {
            assert!(ACTIONS[..i].iter().all(|a| a.0 != id && a.2 != key));
            Keystroke::parse(key).unwrap();
        }
    }

    #[test]
    fn editor_shortcuts_keep_control_and_respect_native_modifiers() {
        use OperatingSystem::{Linux, Mac, Windows};
        for os in [Linux, Windows, Mac] {
            for &(id, _, chord) in ACTIONS.iter().filter(|a| a.0.starts_with("editor.")) {
                let key = Keystroke::parse_with_os(chord, os).unwrap();
                assert_eq!(
                    editor_binding(&key, os, Keymap::VsCode),
                    Some(id),
                    "{chord}"
                );
            }
            for (chord, expected) in [
                ("ctrl-{", "editor.fold"),
                ("ctrl-}", "editor.unfold"),
                ("ctrl-shift-z", "editor.redo"),
                ("ctrl-alt-down", "editor.cursor_below"),
                ("ctrl-alt-up", "editor.cursor_above"),
            ] {
                let key = Keystroke::parse_with_os(chord, os).unwrap();
                assert_eq!(editor_binding(&key, os, Keymap::VsCode), Some(expected));
                assert!(
                    conflict(&KeyboardPreferences::default(), "editor.save", &key, os).is_some()
                );
            }
        }
        for chord in [
            "cmd-q",
            "cmd-tab",
            "cmd-shift-tab",
            "cmd-space",
            "cmd-h",
            "cmd-m",
            "cmd-`",
        ] {
            let key = Keystroke::parse(chord).unwrap();
            assert_eq!(editor_binding(&key, Mac, Keymap::VsCode), None);
            assert!(conflict(&KeyboardPreferences::default(), "editor.save", &key, Mac).is_some());
        }
        for (chord, id) in [
            ("cmd-s", "editor.save"),
            ("cmd-shift-z", "editor.redo"),
            ("cmd-alt-f", "editor.replace"),
            ("cmd-alt-up", "editor.cursor_above"),
        ] {
            let key = Keystroke::parse(chord).unwrap();
            assert_eq!(editor_binding(&key, Mac, Keymap::VsCode), Some(id));
            assert_eq!(editor_binding(&key, Windows, Keymap::VsCode), None);
            assert_eq!(editor_binding(&key, Linux, Keymap::VsCode), None);
        }
    }

    #[test]
    fn windows_close_is_reserved_even_for_legacy_shortcuts() {
        let os = OperatingSystem::Windows;
        let blocked = |key| {
            let stroke = Keystroke::parse_with_os(key, os).unwrap();
            conflict(&KeyboardPreferences::default(), "editor.save", &stroke, os).is_some()
        };
        assert!(blocked("alt-f4"));
        assert!(!blocked("f4"));
        assert!(!blocked("ctrl-f4"));
    }

    #[test]
    fn duplicate_line_alternatives_are_specific_to_vs_code() {
        for (chord, id) in [
            ("alt-shift-down", "editor.duplicate"),
            ("alt-shift-up", "editor.duplicate_up"),
        ] {
            let key = Keystroke::parse(chord).unwrap();
            assert_eq!(
                editor_binding(&key, OperatingSystem::Linux, Keymap::VsCode),
                Some(id)
            );
            assert_eq!(
                editor_binding(&key, OperatingSystem::Linux, Keymap::Vim),
                None
            );
        }
    }

    #[test]
    fn recording_preserves_typing_native_commands_and_other_aliases() {
        let mut settings = KeyboardPreferences::default();
        settings.custom.push(KeybindingEntry {
            command_id: "editor.save".into(),
            chord: "f7".into(),
        });
        let check = |id, key| {
            conflict(
                &settings,
                id,
                &Keystroke::parse(key).unwrap(),
                OperatingSystem::Linux,
            )
        };
        for reserved in [
            "a",
            "shift-c",
            "space",
            "escape",
            "ctrl-s",
            "cmd-s",
            "ctrl-shift-r",
            "cmd-shift-r",
            "ctrl-alt-a",
            "f1",
            "f11",
            "f7",
        ] {
            assert!(check("editor.format", reserved).is_some(), "{reserved}");
        }
        assert!(check("editor.save", "f7").is_none());
        for chord in ["ctrl-m", "ctrl-shift-m", "ctrl-u", "ctrl-shift-u"] {
            assert!(check("editor.save", chord).is_none(), "{chord}");
        }
    }

    #[test]
    fn saved_aliases_respect_chat_keys_and_editor_focus_in_both_presets() {
        for preset in [Keymap::VsCode, Keymap::Vim] {
            let mut keys = Keyboard::default();
            keys.prefs.preset = preset;
            for (command, chord) in [
                ("editor.save", "f7"),
                ("env.editor", "f8"),
                ("env.ai", "ctrl-shift-r"),
                ("theme.toggle", "ctrl-r"),
                ("project.files", "ctrl-n"),
                ("env.settings", "ctrl-f"),
                ("project.tabs", "a"),
                ("project.open", "shift-enter"),
                ("env.extensions", "cmd-shift-r"),
            ] {
                keys.prefs.custom.push(KeybindingEntry {
                    command_id: command.into(),
                    chord: chord.into(),
                });
            }
            let bindings = KeymapRegistry::from_entries(&keys.prefs.custom);
            let resolve = |chord, editor| {
                keys.alias(
                    &Keystroke::parse(chord).unwrap(),
                    OperatingSystem::Mac,
                    editor,
                    &bindings,
                )
            };
            for entry in &keys.prefs.custom[2..] {
                let key = Keystroke::parse_with_os(&entry.chord, OperatingSystem::Mac).unwrap();
                assert_eq!(
                    keys.alias(&key, OperatingSystem::Mac, false, &bindings),
                    None,
                    "{key:?}"
                );
            }
            assert_eq!(resolve("f7", false), None);
            assert_eq!(resolve("f7", true), Some("editor.save"));
            assert_eq!(resolve("f8", false), Some("env.editor"));
        }
    }

    #[test]
    fn legacy_configuration_can_add_aliases_without_stealing_reserved_keys() {
        let mut keys = Keyboard::default();
        let binding = |chord: &str, command_id: &str| KeybindingEntry {
            chord: chord.into(),
            command_id: command_id.into(),
        };
        let mut entries = vec![
            binding("F7", "layout.preset.zen"),
            binding("f8", "env.ai"),
            binding("ctrl-s", "env.ai"),
            binding("a", "env.ai"),
            binding("f9", "editor.save"),
        ];
        keys.prefs.custom.push(binding("f8", "env.settings"));
        entries.extend_from_slice(&keys.prefs.custom);
        let registry = KeymapRegistry::from_entries(&entries);
        let resolve = |chord, editor| {
            keys.alias(
                &Keystroke::parse(chord).unwrap(),
                OperatingSystem::Linux,
                editor,
                &registry,
            )
        };
        assert_eq!(resolve("f7", false), Some("layout.preset.zen"));
        assert_eq!(resolve("f8", false), Some("env.settings"));
        assert_eq!(resolve("ctrl-s", true), None);
        assert_eq!(resolve("a", true), None);
        assert_eq!(resolve("f9", false), None);
        assert_eq!(resolve("f9", true), Some("editor.save"));
    }
}
