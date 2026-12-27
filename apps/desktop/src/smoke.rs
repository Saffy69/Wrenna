//! Exercise the actual packaged window in a disposable Sierra profile.
//! Keep input fixed and local. No editing, account or network commands.

use anyhow::{Result, ensure};
use forge_app_core::AppCore;
use forge_common::EnvironmentView as View;
use gpui::{AnyWindowHandle, AsyncApp, Keystroke};
use parking_lot::Mutex;
use std::time::Duration;

async fn press(window: AnyWindowHandle, key: &str, cx: &mut AsyncApp) -> Result<()> {
    let os = cx.update(|cx| cx.platform_info().os);
    let stroke = Keystroke::parse_with_os(&format!("secondary-{key}"), os)?;
    window.update(cx, |_, window, cx| window.dispatch_keystroke(stroke, cx))?;
    // Let deferred actions and focus changes finish before the next key.
    cx.background_executor()
        .timer(Duration::from_millis(150))
        .await;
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
    tracing::info!("FORGE workspace, palette and terminal shortcuts verified");
    Ok(())
}
