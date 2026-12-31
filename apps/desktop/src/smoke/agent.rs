//! Debug-only companion to scripts/smoke_agent.py. Drive normal key events
//! after checking that the isolated fixture and loopback server match.
use super::*;
use std::{env, fs, path::PathBuf, time::Instant};

fn fixture(core: &AppCore) -> Result<()> {
    let profile = PathBuf::from(env::var_os("FORGE_SMOKE_DIR").context("Missing smoke profile")?);
    ensure!(
        profile.is_absolute() && profile.ends_with("profile"),
        "Invalid smoke profile"
    );
    let parent = profile.parent().context("Missing fixture directory")?;
    ensure!(
        parent
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|s| s.starts_with("wrenna-agent-")),
        "Unexpected smoke directory"
    );
    let project = parent.join("fixture");
    for dir in [&profile, &project] {
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "An isolated directory was expected"
        );
    }
    ensure!(
        core.paths().data_dir == profile.join("data")
            && core.paths().config_dir == profile.join("config"),
        "Profile mismatch"
    );
    let active = core.active_workspace().context("No test project open")?;
    ensure!(
        active.root_path.canonicalize()? == project.canonicalize()?,
        "Incorrect active workspace"
    );
    ensure!(
        fs::read_dir(&project)?.count() == 1,
        "Expected a pristine workspace"
    );
    let source = project.join("main.rs");
    ensure!(
        source.symlink_metadata()?.is_file()
            && fs::read(source)? == b"fn main() { println!(\"before\"); } // local-only-note\n",
        "Unexpected fixture contents"
    );
    let base = env::var("FORGE_AI_BASE_URL")?;
    let port: u16 = base
        .strip_prefix("http://127.0.0.1:")
        .and_then(|value| value.strip_suffix("/v1"))
        .context("Expected an IPv4 loopback endpoint")?
        .parse()?;
    ensure!(
        port > 0 && base == format!("http://127.0.0.1:{port}/v1"),
        "Invalid loopback port"
    );
    ensure!(
        env::var_os("FORGE_AI_API_KEY").is_none()
            && env::var("FORGE_AI_MODEL")? == "forge-agent-smoke",
        "Smoke runs require an isolated model without a key"
    );
    Ok(())
}

async fn wait_for(
    shell: &gpui::Entity<ForgeShell>,
    expected: &str,
    cx: &mut AsyncApp,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let stage = cx.read_entity(shell, |s, _| s.agent_smoke_stage());
        if stage == expected {
            return Ok(());
        }
        ensure!(
            stage == "working" && Instant::now() < deadline,
            "Expected agent stage {expected}, got {stage}"
        );
        cx.background_executor()
            .timer(Duration::from_millis(80))
            .await;
    }
}

pub(crate) async fn run(
    window: AnyWindowHandle,
    core: &Mutex<AppCore>,
    cx: &mut AsyncApp,
) -> Result<()> {
    fixture(&core.lock())?;
    let shell = workbench(window, cx)?;
    press(window, "3", cx).await?;
    for key in [
        // Tools starts with Read enabled. Enable Edit and no other tools.
        "ctrl-tab",
        "ctrl-tab",
        "home",
        "down",
        "enter",
        // Models → Launch environment. Never touch the keychain.
        "ctrl-tab",
        "home",
        "down",
        "down",
        "down",
        "down",
        "enter",
        "escape",
        // Agents → Developer → start a draft and review the request.
        "ctrl-tab",
        "home",
        "enter",
        "enter",
        "shift-enter",
        "t",
        "e",
        "s",
        "t",
        "enter",
    ] {
        send(window, key, cx).await?;
    }
    wait_for(&shell, "confirm", cx).await?;
    send(window, "ctrl-enter", cx).await?;
    for (stage, approve) in [
        ("tabs", true),
        ("tabs-result", true),
        ("selection", true),
        ("selection-result", true),
        ("read", true),
        ("read-result", false),
        ("edit", true),
        ("edit-result", true),
        ("outline", true),
        ("outline-result", true),
        ("search", true),
        ("search-result", true),
        ("decline", false),
    ] {
        wait_for(&shell, stage, cx).await?;
        if matches!(stage, "read" | "read-result") {
            // An extra Enter on the composer never decides a new ticket,
            // even if the prior ticket was just approved from the keyboard.
            send(window, "enter", cx).await?;
            wait_for(&shell, stage, cx).await?;
        }
        send(window, "alt-r", cx).await?;
        if stage == "edit" {
            for key in ["pagedown", "home", "right", "left", "escape", "alt-r"] {
                send(window, key, cx).await?;
            }
        }
        if approve {
            send(window, "tab", cx).await?;
        }
        // Check the same ticket is still visible before pressing Enter.
        wait_for(&shell, stage, cx).await?;
        send(window, "enter", cx).await?;
    }
    wait_for(&shell, "complete", cx).await?;
    tracing::info!("Wrenna agent plan, permissions, two-file edit and result review verified");
    Ok(())
}
