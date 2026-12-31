//! Exercise the actual packaged window in a disposable Sierra profile.
//! Only transient edits. No save, account or network commands.

#[cfg(debug_assertions)]
pub(super) mod agent;

use anyhow::{Context as _, Result, ensure};
use forge_app_core::AppCore;
use forge_common::EnvironmentView as View;
use forge_ui::{ForgeShell, Root};
use gpui::{AnyWindowHandle, AppContext, AsyncApp, Keystroke};
use parking_lot::Mutex;
use std::time::Duration;

async fn press(window: AnyWindowHandle, key: &str, cx: &mut AsyncApp) -> Result<()> {
    send(window, &format!("secondary-{key}"), cx).await
}

async fn send(window: AnyWindowHandle, chord: &str, cx: &mut AsyncApp) -> Result<()> {
    let os = cx.update(|cx| cx.platform_info().os);
    let stroke = Keystroke::parse_with_os(chord, os)?;
    window.update(cx, |_, window, cx| window.dispatch_keystroke(stroke, cx))?;
    // Let deferred actions and focus changes finish before the next key.
    cx.background_executor()
        .timer(Duration::from_millis(150))
        .await;
    Ok(())
}

fn workbench(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<gpui::Entity<ForgeShell>> {
    let root = window
        .downcast::<Root>()
        .context("Missing Wrenna window root")?;
    root.update(cx, |root, _, _| {
        root.view().clone().downcast::<ForgeShell>().ok()
    })?
    .context("Missing Wrenna workbench")
}

async fn assistant(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    let shell = workbench(window, cx)?;
    for (key, mode, remember) in [
        ("ctrl-tab", "Agents", None),
        ("home", "Agents", None),
        ("enter", "Role", None),
        ("escape", "Agents", None),
        ("ctrl-tab", "Tools", None),
        ("end", "Tools", None),
        ("ctrl-tab", "Models", None),
        ("home", "Models", None),
        ("down", "Models", None),
        ("enter", "Models", Some(false)),
        // The model ID is focused first. Exercise both API presets without
        // entering a key, contacting a provider or saving a connection.
        ("shift-tab", "Models", Some(false)),
        ("space", "Models", Some(false)),
        ("shift-tab", "Models", Some(false)),
        ("enter", "Models", Some(false)),
        ("tab", "Models", Some(false)),
        ("tab", "Models", Some(false)),
        ("tab", "Models", Some(false)),
        ("tab", "Models", Some(false)),
        ("space", "Models", Some(true)),
        ("enter", "Models", Some(false)),
        ("tab", "Models", Some(false)),
        ("tab", "Models", Some(false)),
        ("shift-tab", "Models", Some(false)),
        ("enter", "Models", None),
        ("escape", "Chat", None),
    ] {
        send(window, key, cx).await?;
        let actual = cx.read_entity(&shell, |shell, _| shell.assistant_selection());
        ensure!(
            actual == (mode, remember),
            "After {key}, expected {mode} {remember:?}, found {actual:?}"
        );
    }
    tracing::info!("Wrenna assistant navigation and model setup verified");
    Ok(())
}

async fn html(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    let shell = workbench(window, cx)?;
    press(window, "n", cx).await?;
    for chord in ["a", ".", "h", "t", "m", "l", "enter", "!"] {
        send(window, chord, cx).await?;
    }
    for (key, expected) in [
        ("tab", "en"),
        ("f", ""),
        ("r", ""),
        ("tab", "Document"),
        ("shift-tab", "fr"),
        ("tab", "Document"),
        ("tab", ""),
    ] {
        send(window, key, cx).await?;
        let (lang, text, selection) = cx
            .read_entity(&shell, |shell, app| shell.scratch_selection(app))
            .context("Missing HTML scratch tab")?;
        ensure!(
            lang == "HTML" && text.starts_with("<!doctype html>"),
            "HTML template failed to expand"
        );
        ensure!(
            text.get(selection.clone()) == Some(expected),
            "Unexpected HTML selection after {key} at {selection:?}"
        );
        if key == "tab" && expected.is_empty() {
            ensure!(
                text[..selection.start].ends_with("<body>\n  ")
                    && text.contains("<html lang=\"fr\">"),
                "Template edit or final body position is incorrect"
            );
        }
    }
    tracing::info!("Wrenna HTML expansion and field navigation verified");
    send(window, "escape", cx).await?;
    send(window, "x", cx).await?;
    press(window, "l", cx).await?;
    let (_, original, selected) = cx
        .read_entity(&shell, |shell, app| shell.scratch_selection(app))
        .context("Missing scratch tab after selecting a line")?;
    ensure!(
        original.get(selected) == Some("  x\n"),
        "Select line missed the HTML body"
    );
    send(window, "alt-up", cx).await?;
    let (_, moved, _) = cx
        .read_entity(&shell, |shell, app| shell.scratch_selection(app))
        .context("Missing scratch tab after moving a line")?;
    ensure!(
        moved.contains("  x\n<body>"),
        "Move line did not update the HTML buffer"
    );
    press(window, "z", cx).await?;
    let (_, restored, _) = cx
        .read_entity(&shell, |shell, app| shell.scratch_selection(app))
        .context("Missing scratch tab after undo")?;
    ensure!(
        restored == original,
        "One undo did not restore the moved line"
    );
    tracing::info!("Wrenna line selection, movement and undo verified");
    Ok(())
}

async fn extensions(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    let shell = workbench(window, cx)?;
    for (key, id, section) in [
        ("end", "forge.typescript-models", "Overview"),
        ("up", "forge.rust-tools", "Overview"),
        ("ctrl-tab", "forge.rust-tools", "Contents"),
        ("ctrl-tab", "forge.rust-tools", "Changelog"),
        ("ctrl-shift-tab", "forge.rust-tools", "Contents"),
    ] {
        send(window, key, cx).await?;
        cx.read_entity(&shell, |shell, _| {
            let observed = shell.selected_extension();
            ensure!(
                observed == (id, section),
                "Expected {id} in {section} after {key}, found {observed:?}"
            );
            Ok(())
        })?;
    }
    tracing::info!("Wrenna extension catalog and detail navigation verified");
    Ok(())
}

pub(super) async fn shortcuts(
    window: AnyWindowHandle,
    core: &Mutex<AppCore>,
    cx: &mut AsyncApp,
) -> Result<()> {
    for (key, expected) in [
        ("1", View::MissionControl),
        ("3", View::Ai),
        ("5", View::ModelCockpit),
        ("4", View::Collaboration),
        ("6", View::Extensions),
        (",", View::Settings),
        ("2", View::Editor),
    ] {
        press(window, key, cx).await?;
        let active = core.lock().layout().active_environment;
        ensure!(
            active == expected,
            "Expected {expected:?} after {key}, found {active:?}"
        );
        if expected == View::Extensions {
            extensions(window, cx).await?;
        }
        if expected == View::Ai {
            assistant(window, cx).await?;
        }
    }

    let initial_theme = core.lock().config().theme.clone();
    let terminal_open = core.lock().layout().bottom_dock_open;
    for restored in [false, true] {
        press(window, "shift-t", cx).await?;
        ensure!(
            (core.lock().config().theme == initial_theme) == restored,
            "Theme shortcut did not switch the palette"
        );
        press(window, "j", cx).await?;
        ensure!(
            (core.lock().layout().bottom_dock_open == terminal_open) == restored,
            "Terminal shortcut did not toggle the panel"
        );
    }
    if cx.update(|cx| cx.platform_info().os) == gpui::OperatingSystem::Mac {
        ensure!(
            cx.update(|cx| cx.get_menus().is_some_and(|menus| menus.len() == 6)),
            "Native menu bar was not installed"
        );
    }

    html(window, cx).await?;
    // The quit guard must consume the next workspace shortcut. Escape
    // dismisses it without discarding the edit. This runs in Sierra only.
    send(window, "x", cx).await?;
    press(window, "q", cx).await?;
    press(window, "1", cx).await?;
    ensure!(
        core.lock().layout().active_environment == View::Editor,
        "Quit did not present the unsaved changes dialog"
    );
    send(window, "escape", cx).await?;
    press(window, "1", cx).await?;
    ensure!(
        core.lock().layout().active_environment == View::MissionControl,
        "Could not cancel Quit"
    );
    press(window, "2", cx).await?;
    tracing::info!("Wrenna workspace, palette and terminal shortcuts verified");
    tracing::info!("Wrenna unsaved changes guard verified");
    Ok(())
}
