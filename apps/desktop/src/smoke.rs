//! Exercise the actual packaged window in a disposable Sierra profile.
//! Only transient edits. No save, account or network commands.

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

async fn extensions(window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    let root = window
        .downcast::<Root>()
        .context("Missing Wrenna window root")?;
    let shell = root
        .update(cx, |root, _, _| {
            root.view().clone().downcast::<ForgeShell>().ok()
        })?
        .context("Missing Wrenna workbench")?;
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
