//! Desktop actions shared by keyboard dispatch and the native macOS menu.
use super::*;
use gpui::{Menu, MenuItem, OperatingSystem, OsAction, SystemMenuType, WeakEntity};
use gpui_component::input;

actions!(
    forge,
    [
        QuitForge,
        HideForge,
        HideOthers,
        ShowAll,
        MinimizeForge,
        ShowSettings,
        OpenProject,
        FindProjectFile,
        ShowShortcuts,
    ]
);

/// Wrenna has one workbench window. Keep Quit available from the app menu
/// when the window is minimized and run the same guard as the close button.
pub fn install_desktop_menus(shell: WeakEntity<ForgeShell>, cx: &mut App) {
    cx.on_action(move |_: &QuitForge, cx| {
        if shell.update(cx, |s, cx| s.allow_close(cx)).unwrap_or(true) {
            cx.quit();
        } else {
            // Keyboard actions can run while the active window is borrowed.
            cx.defer(|cx| {
                cx.activate(true);
                if let Some(window) = cx.windows().first() {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                }
            });
        }
    });
    cx.bind_keys([KeyBinding::new("ctrl-q", QuitForge, None)]);
    if cx.platform_info().os != OperatingSystem::Mac {
        return;
    }
    cx.bind_keys([
        KeyBinding::new("cmd-q", QuitForge, None),
        KeyBinding::new("cmd-h", HideForge, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", MinimizeForge, None),
        KeyBinding::new("cmd-,", ShowSettings, None),
        KeyBinding::new("cmd-o", OpenProject, None),
        KeyBinding::new("cmd-p", FindProjectFile, None),
        KeyBinding::new("f1", ShowShortcuts, None),
    ]);
    cx.on_action(|_: &HideForge, cx| cx.hide())
        .on_action(|_: &HideOthers, cx| cx.hide_other_apps())
        .on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.set_menus(macos_menus());
}

fn macos_menus() -> [Menu; 6] {
    use MenuItem as Item;
    [
        Menu::new("Wrenna").items([
            Item::action("Settings…", ShowSettings),
            Item::separator(),
            Item::os_submenu("Services", SystemMenuType::Services),
            Item::separator(),
            Item::action("Hide Wrenna", HideForge),
            Item::action("Hide Others", HideOthers),
            Item::action("Show All", ShowAll),
            Item::separator(),
            Item::action("Quit Wrenna", QuitForge),
        ]),
        Menu::new("File").items([
            Item::action("Open Project…", OpenProject),
            Item::action("Find File…", FindProjectFile),
        ]),
        Menu::new("Edit").items([
            Item::os_action("Undo", input::Undo, OsAction::Undo),
            Item::os_action("Redo", input::Redo, OsAction::Redo),
            Item::separator(),
            Item::os_action("Cut", input::Cut, OsAction::Cut),
            Item::os_action("Copy", input::Copy, OsAction::Copy),
            Item::os_action("Paste", input::Paste, OsAction::Paste),
            Item::os_action("Select All", input::SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            Item::action("Command Palette…", ToggleCommandPalette),
            Item::separator(),
            Item::action("Mission Control", SwitchMissionControl),
            Item::action("Editor", SwitchEditor),
            Item::action("Assistant", SwitchAi),
            Item::action("Collaboration", SwitchCollaboration),
            Item::action("Model Cockpit", SwitchModelCockpit),
            Item::action("Extensions", SwitchExtensions),
            Item::separator(),
            Item::action("Toggle Sidebar", ToggleLeftDock),
            Item::action("Toggle Inspector", ToggleRightDock),
            Item::action("Toggle Terminal", ToggleBottomDock),
            Item::action("Toggle Split Editor", ToggleSplitPanel),
            Item::action("Switch Theme", ToggleTheme),
        ]),
        Menu::new("Window").items([Item::action("Minimize", MinimizeForge)]),
        Menu::new("Help").items([Item::action("Keyboard Shortcuts", ShowShortcuts)]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_quit_uses_the_guarded_action() {
        let menus = macos_menus();
        assert!(matches!(
            menus[0].items.last(),
            Some(MenuItem::Action { action, disabled: false, .. })
                if action.as_any().is::<QuitForge>()
        ));
    }
}
