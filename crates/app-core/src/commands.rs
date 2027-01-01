use forge_storage::KeybindingEntry;
use std::collections::HashMap;

/// Static metadata for an executable application command shown in the Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandDescriptor {
    pub id: String,
    pub title: String,
    pub category: String,
    pub description: String,
    pub shortcut: Option<String>,
}

/// Registry of commands with token filtering for the Command Palette.
#[derive(Debug, Clone, Default)]
pub struct CommandRegistry {
    commands: Vec<CommandDescriptor>,
}

impl CommandRegistry {
    pub fn with_builtin_commands(keybindings: &[KeybindingEntry]) -> Self {
        let mut shortcuts = HashMap::new();
        for kb in keybindings {
            shortcuts.insert(kb.command_id.as_str(), kb.chord.clone());
        }

        let defs = [
            (
                "palette.toggle",
                "Toggle Command Palette",
                "Navigation",
                "Open or close the global command palette",
            ),
            (
                "env.mission_control",
                "Switch to Mission Control",
                "Workspace",
                "View project drafts and workspace health",
            ),
            (
                "env.editor",
                "Switch to Editor Workspace",
                "Workspace",
                "Open the native code editor environment",
            ),
            (
                "env.ai",
                "Switch to Assistant",
                "Workspace",
                "Open conversations, agent sessions, and context tools",
            ),
            (
                "env.collaboration",
                "Switch to Collaboration Workspace",
                "Workspace",
                "Manage shared workspaces, presence, and team workflows",
            ),
            (
                "env.model_cockpit",
                "Switch to Model Cockpit",
                "Workspace",
                "Choose the model provider and available models",
            ),
            (
                "env.extensions",
                "Open Extensions",
                "Workspace",
                "Explore and manage language tools, themes, and integrations",
            ),
            (
                "env.settings",
                "Open Settings",
                "Workspace",
                "Configure appearance, workspace and keyboard preferences",
            ),
            (
                "theme.toggle",
                "Toggle Dark / Light Theme",
                "Appearance",
                "Switch between Charcoal and Ivory",
            ),
            (
                "theme.toggle_glass",
                "Toggle Glass Mode (On / Off)",
                "Appearance",
                "Switch between translucent Glass surfaces and solid opaque panels",
            ),
            (
                "dock.toggle_left",
                "Toggle Sidebar",
                "Layout",
                "Show or hide the left dock and project explorer",
            ),
            (
                "dock.toggle_right",
                "Toggle Inspector",
                "Layout",
                "Show or hide the right dock with preview and assistant tools",
            ),
            (
                "dock.toggle_bottom",
                "Toggle Terminal",
                "Layout",
                "Show or hide the bottom dock with terminal, problems and changes",
            ),
            (
                "language.support",
                "Language Support",
                "Editor",
                "Start, restart or turn off language servers for this project",
            ),
            (
                "layout.toggle_split",
                "Toggle Split Editor",
                "Layout",
                "Split or unsplit the editor panel",
            ),
            (
                "layout.preset.editor",
                "Apply Layout Preset: Editor & Preview",
                "Layout",
                "Show the editor, project navigator, preview and terminal",
            ),
            (
                "layout.preset.mission",
                "Apply Layout Preset: Mission Focus",
                "Layout",
                "Balanced left/right docks focused on Mission Control",
            ),
            (
                "layout.preset.code",
                "Apply Layout Preset: Code Focus",
                "Layout",
                "Left explorer + bottom panel for focused coding",
            ),
            (
                "layout.preset.split",
                "Apply Layout Preset: Split Review",
                "Layout",
                "Edit two files side by side",
            ),
            (
                "layout.preset.zen",
                "Apply Layout Preset: Zen Mode",
                "Layout",
                "Hide all docks for distraction-free focus",
            ),
            (
                "workspace.open_current",
                "Open Current Working Directory as Workspace",
                "Project",
                "Open the current folder in Wrenna and save it to recent projects",
            ),
            (
                "diagnostics.ping_task",
                "Run Background Health Check",
                "Diagnostics",
                "Check the background runtime and view the result in logs",
            ),
        ];

        let commands = defs
            .into_iter()
            .map(|(id, title, category, description)| CommandDescriptor {
                id: id.to_string(),
                title: title.to_string(),
                category: category.to_string(),
                description: description.to_string(),
                shortcut: shortcuts.get(id).cloned(),
            })
            .collect();

        Self { commands }
    }

    pub fn all(&self) -> &[CommandDescriptor] {
        &self.commands
    }

    /// Match all case-insensitive tokens in any order.
    pub fn filter(&self, query: &str) -> Vec<&CommandDescriptor> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.commands.iter().collect();
        }
        let tokens: Vec<&str> = q.split_whitespace().collect();
        self.commands
            .iter()
            .filter(|cmd| {
                let haystack = format!(
                    "{} {} {} {}",
                    cmd.category, cmd.title, cmd.id, cmd.description
                )
                .to_lowercase();
                tokens.iter().all(|tok| haystack.contains(tok))
            })
            .collect()
    }
}

/// Maps normalized key chords (e.g. `ctrl-shift-p`) to command IDs.
#[derive(Debug, Clone, Default)]
pub struct KeymapRegistry {
    bindings: HashMap<String, String>,
}

impl KeymapRegistry {
    pub fn from_entries(entries: &[KeybindingEntry]) -> Self {
        let mut bindings = HashMap::new();
        for entry in entries {
            bindings.insert(entry.chord.to_lowercase(), entry.command_id.clone());
        }
        Self { bindings }
    }

    pub fn resolve(&self, chord: &str) -> Option<&str> {
        self.bindings.get(&chord.to_lowercase()).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_storage::ForgeConfig;

    #[test]
    fn command_palette_filtering_matches_tokens() {
        let cfg = ForgeConfig::default();
        let reg = CommandRegistry::with_builtin_commands(&cfg.keybindings);
        let hits = reg.filter("mission");
        assert!(hits.iter().any(|c| c.id == "env.mission_control"));
        assert!(hits.iter().any(|c| c.id == "layout.preset.mission"));
    }

    #[test]
    fn command_search_accepts_sidebar_and_legacy_dock_names() {
        let reg = CommandRegistry::with_builtin_commands(&[]);
        for (id, query) in [
            ("dock.toggle_left", "toggle sidebar"),
            ("dock.toggle_left", "toggle left dock"),
            ("dock.toggle_right", "inspector"),
            ("dock.toggle_right", "right dock"),
            ("dock.toggle_bottom", "terminal toggle"),
            ("dock.toggle_bottom", "toggle bottom dock"),
            ("layout.toggle_split", "split editor"),
            ("layout.toggle_split", "toggle split panel"),
            ("env.settings", "preferences"),
            ("workspace.open_current", "open current folder"),
        ] {
            assert!(reg.filter(query).iter().any(|c| c.id == id), "{query}");
        }
    }

    #[test]
    fn keymap_resolves_case_insensitively() {
        let cfg = ForgeConfig::default();
        let km = KeymapRegistry::from_entries(&cfg.keybindings);
        assert_eq!(km.resolve("CTRL-SHIFT-P"), Some("palette.toggle"));
        assert_eq!(km.resolve("ctrl-2"), Some("env.editor"));
    }
}
