//! Each terminal owns one PTY. Blocking reads, writes and process reaping
//! stay off GPUI. Both queues apply backpressure instead of growing forever.
use portable_pty::{CommandBuilder, PtySize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, SyncSender},
    thread,
    time::Duration,
};
use tokio::sync::mpsc::{Receiver, Sender};

pub(super) enum Input {
    Keys(Vec<u8>),
    Resize(PtySize),
}
pub(super) enum Output {
    Data(Vec<u8>),
    Exit(u32),
    Error(String),
}

fn shell() -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32/cmd.exe")
    }
    #[cfg(unix)]
    {
        std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute() && path.is_file())
            .unwrap_or_else(|| PathBuf::from("/bin/sh"))
    }
}

pub(super) fn open(
    root: PathBuf,
    size: PtySize,
    cli: Option<PathBuf>,
) -> std::io::Result<(SyncSender<Input>, Receiver<Output>, String)> {
    let interactive = cli.is_none();
    let program = cli.unwrap_or_else(shell);
    let label = program
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let (tx, input) = mpsc::sync_channel(256);
    let (output, rx) = tokio::sync::mpsc::channel(32);
    thread::Builder::new()
        .name("forge-pty".into())
        .spawn(move || {
            if let Err(error) = serve(&root, &program, size, input, &output, interactive) {
                let _ = output.blocking_send(Output::Error(error.to_string()));
            }
        })?;
    Ok((tx, rx, label))
}

fn serve(
    root: &Path,
    program: &Path,
    size: PtySize,
    input: mpsc::Receiver<Input>,
    output: &Sender<Output>,
    interactive: bool,
) -> anyhow::Result<()> {
    let pair = portable_pty::native_pty_system().openpty(size)?;
    let mut command = CommandBuilder::new(program);
    #[cfg(windows)]
    let root = dunce::simplified(root);
    #[cfg(windows)]
    if interactive {
        command.arg("/D");
    }
    #[cfg(unix)]
    if interactive {
        command.arg("-i");
    }
    command.cwd(root);
    command.env_remove("FORGE_AI_API_KEY");
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "Wrenna");
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let target = output.clone();
    let exit = (|| -> anyhow::Result<_> {
        thread::Builder::new()
            .name("forge-pty-read".into())
            .spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if target
                                .blocking_send(Output::Data(buf[..n].to_vec()))
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break, // EOF is EIO on a closed Linux PTY.
                    }
                }
            })?;
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Some(status.exit_code()));
            }
            if output.is_closed() {
                return Ok(None);
            }
            match input.recv_timeout(Duration::from_millis(100)) {
                Ok(Input::Keys(data)) => {
                    writer.write_all(&data)?;
                    writer.flush()?;
                }
                Ok(Input::Resize(size)) => pair.master.resize(size)?,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            }
        }
    })();
    if let Ok(Some(code)) = exit {
        let _ = output.blocking_send(Output::Exit(code));
    } else {
        // Dropping the tab or changing project closes the channel. Hang up
        // the foreground job too, even if the interactive shell is waiting.
        #[cfg(unix)]
        if let Some(group) = pair
            .master
            .process_group_leader()
            .and_then(rustix::process::Pid::from_raw)
            && group != rustix::process::getpgrp()
        {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::HUP);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    exit.map(|_| ())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn real_pty_is_interactive_resizes_and_keeps_shell_state() {
        let root = tempfile::tempdir().unwrap();
        let (tx, input) = mpsc::sync_channel(5);
        let (out, mut rx) = tokio::sync::mpsc::channel(32);
        let dir = root.path().to_path_buf();
        let worker = thread::spawn(move || {
            serve(
                &dir,
                Path::new("/bin/sh"),
                PtySize::default(),
                input,
                &out,
                true,
            )
        });
        tx.send(Input::Resize(PtySize {
            rows: 19,
            cols: 67,
            ..Default::default()
        }))
        .unwrap();
        tx.send(Input::Keys(b"export HELLO=forge\r".to_vec()))
            .unwrap();
        tx.send(Input::Keys(
            b"test -t 0 && echo ok-$HELLO; stty size; exit 7\r".to_vec(),
        ))
        .unwrap();
        let mut data = vec![];
        let mut code = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            match rx.try_recv() {
                Ok(Output::Data(chunk)) => data.extend_from_slice(&chunk),
                Ok(Output::Exit(status)) => code = Some(status),
                Ok(Output::Error(message)) => panic!("{message}"),
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        }
        drop(tx);
        worker.join().unwrap().unwrap();
        let text = String::from_utf8_lossy(&data);
        assert!(
            text.contains("ok-forge") && text.contains("19 67"),
            "{text}"
        );
        assert_eq!(code, Some(7));
    }
}
