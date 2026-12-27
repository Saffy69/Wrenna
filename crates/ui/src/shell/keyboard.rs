//! The native component keymap is shared by all text inputs. Intercept only
//! explicit additions and editor-local Vim keys before GPUI resolves actions.
mod vim;
use super::*;
use forge_storage::{KeybindingEntry, KeyboardPreferences, Keymap};
use gpui::{InputPreference, Keystroke, KeystrokeEvent, OperatingSystem};
use gpui_component::input::{Redo, Replace, Search, Undo};

#[derive(Default)]
pub(super) struct Keyboard {
    pub prefs: KeyboardPreferences,
    pub customize: bool,
    pub recording: bool,
    pub error: Option<String>,
    pub vim: vim::Vim,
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

    fn alias(
        &self,
        key: &Keystroke,
        os: OperatingSystem,
        editor: bool,
    ) -> Option<(&'static str, &'static str)> {
        if self.prefs.custom.is_empty() || !supported(key) {
            return None;
        }
        let chord = key.unparse(os);
        let entry = self.prefs.custom.iter().find(|e| e.chord == chord)?;
        let &(id, _, default) = ACTIONS.iter().find(|a| a.0 == entry.command_id)?;
        // Saved aliases can predate a new workbench shortcut. Keep them
        // editable, but give built-in shortcuts the same priority as in Record.
        if (!editor && id.starts_with("editor.")) || conflict(&self.prefs, id, key, os).is_some() {
            return None;
        }
        Some((id, default))
    }
}

// Stable identifier, human label, and the built-in shortcut. Custom bindings
// are aliases, so switching presets or removing one never loses the original.
pub(super) const ACTIONS: &[(&str, &str, &str)] = &[
    ("editor.save", "Save", "ctrl-s"),
    ("editor.save_as", "Save as", "ctrl-shift-s"),
    ("editor.new", "New scratch tab", "ctrl-n"),
    ("editor.close", "Close tab", "ctrl-w"),
    ("editor.find", "Find", "ctrl-f"),
    ("editor.replace", "Replace", "ctrl-h"),
    ("editor.goto", "Go to line", "ctrl-g"),
    ("editor.format", "Format document", "alt-shift-f"),
    ("editor.comment", "Toggle comment", "ctrl-/"),
    ("editor.duplicate", "Duplicate line", "ctrl-shift-d"),
    ("editor.delete_line", "Delete line", "ctrl-shift-k"),
    ("editor.match", "Select next match", "ctrl-d"),
    ("editor.suggest", "Suggestions", "ctrl-space"),
    ("editor.wrap", "Wrap long lines", "alt-z"),
    ("editor.undo", "Undo", "ctrl-z"),
    ("editor.redo", "Redo", "ctrl-y"),
    ("editor.next", "Next tab", "ctrl-tab"),
    ("editor.previous", "Previous tab", "ctrl-shift-tab"),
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
                label.push_str("Super ");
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

fn supported(key: &Keystroke) -> bool {
    let modifiers = &key.modifiers;
    let function = key
        .key
        .strip_prefix('f')
        .and_then(|s| s.parse::<u8>().ok())
        .is_some_and(|n| (2..=24).contains(&n) && n != 11);
    function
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
    let chord = key.unparse(os);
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
    // Both Control and the platform command modifier route to shell actions.
    let mut common = key.clone();
    if common.modifiers.platform {
        common.modifiers.platform = false;
        common.modifiers.control = true;
    }
    let normalized = common.unparse(os);
    if let Some((_, label, _)) = ACTIONS.iter().find(|a| a.2 == normalized) {
        return Some(format!("Already used for {label}."));
    }
    if matches!(
        normalized.as_str(),
        "ctrl-shift-p"
            | "ctrl-shift-["
            | "ctrl-shift-]"
            | "ctrl-0"
            | "ctrl-+"
            | "ctrl-="
            | "ctrl--"
            | "ctrl-r"
            | "ctrl-shift-r"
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
        if self.ui.sheet == Some(Sheet::Profile) {
            if !self.profile_key(&e.keystroke, window, cx) {
                return;
            }
        } else if self.ui.sheet == Some(Sheet::Shortcuts) {
            if self.ui.keyboard.recording {
                self.record_key(&e.keystroke, cx);
            } else if !self.shortcuts_key(&e.keystroke.key) {
                return;
            }
        } else if self.ui.sheet.is_some()
            || e.input_preference == InputPreference::CharacterInput
            || !self.handle_binding(&e.keystroke, window, cx)
        {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn handle_binding(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The interceptor runs before the shell's capture_key_down handler.
        // Let team_key handle session shortcuts there. Unlike global bindings,
        // these chords remain available as aliases outside session chat.
        if self.ui.last_view == Some(View::Collaboration) && self.team.session_shortcut(key) {
            return false;
        }
        let editor = self.ui.last_view == Some(View::Editor)
            && self.ui.browser.is_none()
            && !self.ui.preview_expanded
            && self
                .workspace
                .current()
                .and_then(|t| t.state.as_ref())
                .is_some_and(|v| v.read(cx).focus_handle(cx).is_focused(window));
        let keyboard = &self.ui.keyboard;
        if let Some((id, default)) = keyboard.alias(key, cx.platform_info().os, editor)
            && !native_binding(key, cx)
        {
            match id {
                "project.open" => self.open(Some(Sheet::Projects)),
                "project.files" => self.open(Some(Sheet::Files)),
                "project.tabs" => self.open(Some(Sheet::Tabs)),
                "project.symbols" => self.open(Some(Sheet::Symbols)),
                "project.search" => self.open(Some(Sheet::SearchProject)),
                "editor.delete_line" => self.edit_action("delete_line", window, cx),
                "editor.find" => window.dispatch_action(Box::new(Search), cx),
                "editor.replace" => window.dispatch_action(Box::new(Replace), cx),
                "editor.undo" => window.dispatch_action(Box::new(Undo), cx),
                "editor.redo" => window.dispatch_action(Box::new(Redo), cx),
                _ if id.starts_with("editor.") => {
                    let original = Keystroke::parse(default).expect("built-in shortcut");
                    self.input_key(&original, false, window, cx);
                }
                _ => self.run_command(id, cx),
            }
            return true;
        }
        if !editor {
            return false;
        }
        // Preserve the original FORGE aliases alongside VS Code's common
        // line actions. The native text control otherwise owns Alt Shift ↓.
        let m = key.modifiers;
        if m.control && !m.alt && !m.shift && key.key == "`" {
            self.run_command("dock.toggle_bottom", cx);
            return true;
        }
        match (m.control || m.platform, m.alt, m.shift, key.key.as_str()) {
            (true, false, true, "k") => self.edit_action("delete_line", window, cx),
            (true, false, true, "z") => window.dispatch_action(Box::new(Redo), cx),
            _ if keyboard.prefs.preset == Keymap::Vim => return self.vim_key(key, window, cx),
            (false, true, true, "down") => self.edit_action("duplicate", window, cx),
            (false, true, true, "up") => self.edit_action("duplicate_up", window, cx),
            _ => return false,
        }
        true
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
            let resolve = |chord, editor| {
                keys.alias(
                    &Keystroke::parse(chord).unwrap(),
                    OperatingSystem::Mac,
                    editor,
                )
            };
            for entry in &keys.prefs.custom[2..] {
                let key = Keystroke::parse_with_os(&entry.chord, OperatingSystem::Mac).unwrap();
                assert_eq!(
                    keys.alias(&key, OperatingSystem::Mac, false),
                    None,
                    "{key:?}"
                );
            }
            assert_eq!(resolve("f7", false), None);
            assert_eq!(resolve("f7", true), Some(("editor.save", "ctrl-s")));
            assert_eq!(resolve("f8", false), Some(("env.editor", "ctrl-2")));
        }
    }
}
