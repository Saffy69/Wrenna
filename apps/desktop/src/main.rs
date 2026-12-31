#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod smoke;

use anyhow::Result;
use forge_app_core::{AppCore, AsyncRuntimeBridge};
use forge_storage::ForgePaths;
use forge_telemetry::StartupMetrics;
use forge_ui::ForgeShell;
use gpui::{
    AppContext, Bounds, Focusable, Size, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    px,
};
use parking_lot::Mutex;
use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

fn startup_paths(smoke: bool, profile: Option<PathBuf>) -> Result<ForgePaths> {
    if smoke && let Some(dir) = profile {
        anyhow::ensure!(
            dir.is_absolute(),
            "FORGE_SMOKE_DIR must be an absolute path"
        );
        return Ok(ForgePaths::from_dirs(dir.join("config"), dir.join("data")));
    }
    Ok(ForgePaths::resolve()?)
}

// App launchers can set the working directory to the user's home, a
// filesystem root or the unpacked application folder. Don't index any of
// these by accident. An explicit path (including ".") always takes priority.
fn implicit_project(cwd: &Path, home: Option<&Path>, executable: Option<&Path>) -> bool {
    cwd.parent().is_some() && home != Some(cwd) && executable.and_then(Path::parent) != Some(cwd)
}

fn main() -> Result<()> {
    // The release executable launches without a second window in Explorer.
    // Keep inherited output pipes intact for scripts and the startup checks.
    #[cfg(all(windows, not(debug_assertions)))]
    {
        use windows_sys::Win32::System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
        };
        // SAFETY: both calls take only predefined Win32 constants. No handle
        // ownership is transferred, and a parent console is optional.
        unsafe {
            if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
    let options = match cli::parse(env::args_os().skip(1))? {
        cli::Launch::Version => {
            println!("Wrenna {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        cli::Launch::Help => {
            print!("{}", cli::HELP);
            return Ok(());
        }
        cli::Launch::Desktop(options) => options,
    };
    let metrics = Arc::new(Mutex::new(StartupMetrics::start()));
    forge_telemetry::init_logging();

    let smoke_mode = options.smoke;
    let sierra = options.sierra;
    let check_shortcuts = smoke_mode
        && sierra
        && env::var_os("FORGE_SMOKE_DIR").is_some()
        && env::var("FORGE_SMOKE_KEYS").as_deref() == Ok("1");
    let mut paths = startup_paths(
        smoke_mode,
        env::var_os("FORGE_SMOKE_DIR").map(PathBuf::from),
    )?;
    // Give the example its own session so recording or experimenting never changes
    // the user's startup project, theme, panel sizes or open files.
    if sierra {
        paths = ForgePaths::from_dirs(
            paths.config_dir.join("example"),
            paths.data_dir.join("example"),
        );
    }
    let mut initial_core = AppCore::initialize(paths)?;
    if smoke_mode || sierra {
        initial_core.disable_agent_activity();
    }
    if sierra {
        let path = forge_ui::sample::install(&initial_core.paths().data_dir)?;
        initial_core.open_workspace(path)?;
    } else if let Some(project) = options.project {
        initial_core.open_workspace(project)?;
        initial_core.set_environment(forge_common::EnvironmentView::Editor)?;
    } else if initial_core.active_workspace().is_none()
        && let Ok(current_directory) = std::env::current_dir()
        && implicit_project(
            &current_directory,
            env::home_dir().as_deref(),
            env::current_exe().ok().as_deref(),
        )
        && let Err(error) = initial_core.open_workspace(current_directory)
    {
        tracing::warn!(%error, "Could not open the current directory as a workspace");
    }
    let core = Arc::new(Mutex::new(initial_core));
    let runtime = Arc::new(AsyncRuntimeBridge::new()?);

    let (win_w, win_h, glass_mode) = {
        let guard = core.lock();
        let l = guard.layout();
        (l.window_width_px, l.window_height_px, guard.is_glass_mode())
    };

    let app = gpui_platform::application().with_assets(forge_ui::shell::Artwork);
    let initialized = Arc::new(AtomicBool::new(false));
    let window_ready = initialized.clone();
    app.run(move |cx| {
        if let Err(error) = forge_ui::shell::register_fonts(cx) {
            tracing::warn!(%error, "Could not register bundled typefaces");
        }
        forge_ui::init_components(cx);
        forge_ui::shell::bind_default_keys(cx);

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let mut dimensions = Size::new(px(win_w), px(win_h));
        if let Some(screen) = cx.primary_display() {
            let available = screen.bounds().size;
            dimensions.width = dimensions.width.min(available.width);
            dimensions.height = dimensions.height.min(available.height - px(40.));
        }
        let bounds = Bounds::centered(None, dimensions, cx);
        let core_clone = Arc::clone(&core);
        let runtime_clone = Arc::clone(&runtime);
        let metrics_clone = Arc::clone(&metrics);
        let bg_appearance = if glass_mode {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Transparent
        };

        let open_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: bg_appearance,
                window_min_size: Some(Size::new(px(820.), px(580.))),
                titlebar: None,
                app_id: Some(env!("CARGO_BIN_NAME").into()),
                icon: image::load_from_memory(include_bytes!(
                    "../../../assets/appearance/wrenna.png"
                ))
                .ok()
                .map(|icon| Arc::new(icon.into_rgba8())),
                window_decorations: Some(gpui::WindowDecorations::Client),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Wrenna");
                let view = cx.new(|cx| {
                    let mut shell = ForgeShell::new(
                        Arc::clone(&core_clone),
                        Arc::clone(&runtime_clone),
                        Arc::clone(&metrics_clone),
                        cx,
                    );
                    if let Some(path) = options.file {
                        shell.open_startup_file(&path);
                    }
                    shell
                });
                let focus = view.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                let layout_store = Arc::clone(&core_clone);
                let observer = view.update(cx, |_, cx| {
                    cx.observe_window_bounds(window, move |_, window, _| {
                        if window.is_maximized() || window.is_fullscreen() {
                            return;
                        }
                        let size = window.viewport_size();
                        if let Err(error) = layout_store
                            .lock()
                            .set_window_size(size.width.into(), size.height.into())
                        {
                            tracing::warn!(%error, "Could not persist window size");
                        }
                    })
                });
                observer.detach();
                let shell = view.downgrade();
                forge_ui::shell::install_desktop_menus(shell.clone(), cx);
                window.on_window_should_close(cx, move |_, cx| {
                    shell.update(cx, |s, cx| s.allow_close(cx)).unwrap_or(true)
                });
                cx.new(|cx| forge_ui::Root::new(view, window, cx))
            },
        );

        cx.spawn(async move |cx| {
            let window = match open_task.await {
                Ok(window) => window,
                Err(err) => {
                    tracing::error!(error = %err, "Failed to open Wrenna desktop window");
                    cx.update(|cx| cx.quit());
                    return;
                }
            };
            cx.update(|cx| cx.activate(true));

            if smoke_mode {
                let metrics_ref = Arc::clone(&metrics);
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1100))
                    .await;
                let snap = metrics_ref.lock().snapshot();
                if snap.startup_ms.is_none() {
                    tracing::error!("Wrenna closed before rendering a frame");
                    cx.update(|cx| cx.quit());
                    return;
                }
                #[cfg(debug_assertions)]
                if !sierra
                    && env::var_os("FORGE_SMOKE_DIR").is_some()
                    && env::var("FORGE_SMOKE_AGENT").as_deref() == Ok("1")
                    && let Err(error) = smoke::agent::run(window.into(), &core, cx).await
                {
                    tracing::error!(%error, "Wrenna agent smoke failed");
                    cx.update(|cx| cx.quit());
                    return;
                }
                if check_shortcuts
                    && let Err(error) = smoke::shortcuts(window.into(), &core, cx).await
                {
                    tracing::error!(%error, "Wrenna desktop shortcuts failed");
                    cx.update(|cx| cx.quit());
                    return;
                }
                tracing::info!(
                    startup_ms = ?snap.startup_ms,
                    rss_kib = ?snap.rss_kib,
                    "Wrenna smoke test exiting cleanly"
                );
                window_ready.store(true, Ordering::Release);
                cx.update(|cx| cx.quit());
            } else {
                window_ready.store(true, Ordering::Release);
            }
        })
        .detach();
    });

    anyhow::ensure!(
        initialized.load(Ordering::Acquire),
        "Could not start the Wrenna desktop"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_launch_avoids_indexing_launcher_directories() {
        let home = env::temp_dir().join("forge-user");
        let package = home.join("Wrenna");
        let binary = package.join("wrenna");
        let eligible = |dir: &Path| implicit_project(dir, Some(&home), Some(&binary));
        assert!(!eligible(&home));
        assert!(!eligible(&package));
        assert!(!eligible(home.ancestors().last().unwrap()));
        assert!(eligible(&home.join("project")));
    }

    #[test]
    fn isolated_profile_only_applies_to_smoke_runs() {
        let root = env::temp_dir().join("forge-test-profile");
        let test = startup_paths(true, Some(root.clone())).unwrap();
        assert_eq!(test.config_dir, root.join("config"));
        assert_eq!(test.data_dir, root.join("data"));
        assert!(startup_paths(true, Some("relative".into())).is_err());
        let normal = startup_paths(false, Some(root)).unwrap();
        assert_eq!(normal.config_dir, ForgePaths::resolve().unwrap().config_dir);
    }
}
