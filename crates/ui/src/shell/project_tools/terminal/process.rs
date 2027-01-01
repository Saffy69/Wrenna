//! Each terminal owns one PTY. Blocking reads, writes and process reaping
//! stay off GPUI. Both queues apply backpressure instead of growing forever.
use portable_pty::{CommandBuilder, MasterPty, PtySize};
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{Receiver, Sender};

const INPUT_CAPACITY: usize = 32;
const OUTPUT_CAPACITY: usize = 32;
const POLL: Duration = Duration::from_millis(8);
const CHECK_CHILD: Duration = Duration::from_millis(50);
const CHECK_STOP: Duration = Duration::from_millis(200);
const EXIT_DRAIN: Duration = Duration::from_millis(500);
const EXIT_LIMIT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    resize: Mutex<Option<PtySize>>,
    monitor: OnceLock<thread::Thread>,
}

impl Control {
    fn wake_monitor(&self) {
        if let Some(monitor) = self.monitor.get() {
            monitor.unpark();
        }
    }
}

pub(super) struct Input {
    keys: SyncSender<Vec<u8>>,
    control: Arc<Control>,
}

impl Input {
    pub(super) fn send(&self, data: Vec<u8>) -> Result<(), TrySendError<Vec<u8>>> {
        self.keys.try_send(data)
    }

    pub(super) fn resize(&self, size: PtySize) {
        // Only the latest dimensions matter. A full input queue does not delay
        // SIGWINCH or discard the resize that ended a window drag.
        *self.control.resize.lock().unwrap() = Some(size);
        self.control.wake_monitor();
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Release);
        self.control.wake_monitor();
    }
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

// A desktop app launched from Finder often has only /usr/bin and /bin on
// PATH. Look for the providers' native installations without invoking a shell
// or resolving executables from the project.
pub(super) fn provider_cli(root: &Path, name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    find_cli(root, &file, tool_dirs())
}

/// Language servers also come from `go install` and, as scripts, from npm.
pub(in crate::shell) fn language_server(root: &Path, name: &str) -> Option<PathBuf> {
    provider_cli(root, name).or_else(|| {
        let home = std::env::home_dir()?;
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let found = find_cli(root, &file, vec![home.join("go/bin")]);
        if found.is_some() || !cfg!(windows) {
            return found;
        }
        let mut dirs = tool_dirs();
        dirs.extend(std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("npm")));
        find_cli(root, &format!("{name}.cmd"), dirs)
    })
}

fn tool_dirs() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = std::env::split_paths(&path).collect();
    if let Some(home) = std::env::home_dir() {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".cargo/bin"));
    }
    #[cfg(target_os = "macos")]
    dirs.push("/opt/homebrew/bin".into());
    #[cfg(unix)]
    dirs.extend(["/usr/local/bin", "/usr/local/go/bin"].map(PathBuf::from));
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft/WinGet/Links"));
    }
    dirs
}

/// A Homebrew-installed script can use /usr/bin/env node even when the GUI
/// environment does not include the Homebrew bin directory. Language servers
/// need cargo or go in the same way.
pub(in crate::shell) fn tool_path(root: &Path, program: &Path) -> Option<std::ffi::OsString> {
    let outside =
        |dir: &PathBuf| dir.is_absolute() && dir.canonicalize().is_ok_and(|p| !p.starts_with(root));
    let dirs = tool_dirs().into_iter().filter(outside);
    let dirs = std::iter::once(program.parent()?.to_owned()).chain(dirs);
    std::env::join_paths(dirs).ok()
}

fn find_cli(root: &Path, file: &str, dirs: Vec<PathBuf>) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    dirs.into_iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(file))
        .find(|path| {
            if path.starts_with(&root) || !path.canonicalize().is_ok_and(|p| !p.starts_with(&root))
            {
                return false;
            }
            let Ok(info) = path.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if info.permissions().mode() & 0o111 == 0 {
                    return false;
                }
            }
            info.is_file()
        })
}

pub(super) fn open(
    root: PathBuf,
    size: PtySize,
    cli: Option<PathBuf>,
) -> io::Result<(Input, Receiver<Output>, String)> {
    let interactive = cli.is_none();
    start(root, size, cli.unwrap_or_else(shell), interactive)
}

fn start(
    root: PathBuf,
    size: PtySize,
    program: PathBuf,
    interactive: bool,
) -> io::Result<(Input, Receiver<Output>, String)> {
    let label = program
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let (keys, input) = mpsc::sync_channel(INPUT_CAPACITY);
    let (output, rx) = tokio::sync::mpsc::channel(OUTPUT_CAPACITY);
    let control = Arc::new(Control::default());
    let terminal = Input {
        keys,
        control: control.clone(),
    };
    thread::Builder::new()
        .name("forge-pty".into())
        .spawn(move || {
            let _ = control.monitor.set(thread::current());
            if let Err(error) = serve(&root, &program, size, input, &output, interactive, &control)
            {
                let _ = output.blocking_send(Output::Error(error.to_string()));
            }
        })?;
    Ok((terminal, rx, label))
}

fn serve(
    root: &Path,
    program: &Path,
    size: PtySize,
    keys: mpsc::Receiver<Vec<u8>>,
    output: &Sender<Output>,
    interactive: bool,
    control: &Arc<Control>,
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
    #[cfg(unix)]
    if !interactive && let Some(path) = tool_path(root, program) {
        command.env("PATH", path);
    }
    command.env_remove("FORGE_AI_API_KEY");
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "Wrenna");
    let (reader, writer) = streams(&*pair.master)?;
    if control.stop.load(Ordering::Acquire) || output.is_closed() {
        return Ok(());
    }
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let (chunks, buffer) = mpsc::sync_channel(8);
    let result = (|| -> anyhow::Result<Option<u32>> {
        let reading = control.clone();
        thread::Builder::new()
            .name("forge-pty-read".into())
            .spawn(move || {
                read_output(reader, chunks, &reading);
                reading.wake_monitor();
            })?;
        let writing = control.clone();
        thread::Builder::new()
            .name("forge-pty-write".into())
            .spawn(move || write_input(writer, keys, writing))?;
        let mut exit = None;
        loop {
            if control.stop.load(Ordering::Acquire) || output.is_closed() {
                return Ok(exit.map(|(code, _)| code));
            }
            if exit.is_none() {
                if let Some(status) = child.try_wait()? {
                    exit = Some((status.exit_code(), Instant::now()));
                } else {
                    let resize = control.resize.lock().unwrap().take();
                    if let Some(size) = resize {
                        // Some backends race with shell shutdown here. Always
                        // let the next iteration collect the child's status.
                        let _ = pair.master.resize(size);
                    }
                }
            }
            let mut transferred = 0;
            while transferred < 16 {
                let Ok(permit) = output.try_reserve() else {
                    break;
                };
                match buffer.try_recv() {
                    Ok(chunk) => permit.send(Output::Data(chunk)),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if let Some((code, _)) = exit {
                            return Ok(Some(code));
                        }
                        break;
                    }
                }
                transferred += 1;
            }
            if let Some((code, at)) = exit {
                // Descendants can retain the slave after their shell exits.
                // Give a busy UI time to drain the bounded output queue before
                // applying the idle cutoff. A noisy descendant still has a
                // hard deadline even when it keeps the queue full.
                let idle = transferred == 0 && output.capacity() != 0;
                if (idle && at.elapsed() >= EXIT_DRAIN) || at.elapsed() >= EXIT_LIMIT {
                    return Ok(Some(code));
                }
            }
            if transferred < 16 {
                thread::park_timeout(if output.capacity() == 0 {
                    POLL
                } else {
                    CHECK_CHILD
                });
            }
        }
    })();
    control.stop.store(true, Ordering::Release);
    drop(buffer);
    if !matches!(result, Ok(Some(_))) {
        hangup(&*pair.master);
        let _ = child.kill();
        let _ = child.wait();
    }
    // ConPTY may wait for a reader to consume its last output while closing.
    // The reader keeps draining the native pipe after its queue is detached.
    drop(pair.master);
    if let Ok(Some(code)) = result {
        let _ = output.blocking_send(Output::Exit(code));
    }
    result.map(|_| ())
}

#[cfg(unix)]
fn streams(master: &dyn MasterPty) -> io::Result<(std::fs::File, std::fs::File)> {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    use std::os::fd::BorrowedFd;
    let fd = master
        .as_raw_fd()
        .ok_or_else(|| io::Error::other("Terminal descriptor unavailable"))?;
    // SAFETY: The portable-pty master owns fd throughout this call.
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
    // Avoid the portable-pty writer's implicit newline and EOF on drop.
    Ok((
        fd.try_clone_to_owned()?.into(),
        fd.try_clone_to_owned()?.into(),
    ))
}

#[cfg(windows)]
fn streams(master: &dyn MasterPty) -> anyhow::Result<(PtyReader, PtyWriter)> {
    Ok((master.try_clone_reader()?, master.take_writer()?))
}

#[cfg(unix)]
type PtyReader = std::fs::File;
#[cfg(windows)]
type PtyReader = Box<dyn Read + Send>;

#[cfg(unix)]
fn wait_for_pty(fd: &std::fs::File, event: rustix::event::PollFlags) -> io::Result<()> {
    use rustix::event::{PollFd, Timespec, poll};
    let mut watches = [PollFd::new(fd, event)];
    let timeout = Timespec {
        tv_sec: 0,
        tv_nsec: CHECK_STOP.as_nanos() as _,
    };
    match poll(&mut watches, Some(&timeout)) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn read_output(mut reader: PtyReader, target: SyncSender<Vec<u8>>, control: &Control) {
    let mut buf = [0u8; 8192];
    loop {
        #[cfg(unix)]
        if control.stop.load(Ordering::Acquire) {
            break;
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if target.send(buf[..n].to_vec()).is_ok() {
                    control.wake_monitor();
                } else {
                    // ConPTY explicitly requires the output pipe to be drained
                    // during close. The Unix descriptor can close immediately.
                    #[cfg(unix)]
                    break;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            #[cfg(unix)]
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if wait_for_pty(&reader, rustix::event::PollFlags::IN).is_err() {
                    break;
                }
            }
            Err(_) => break, // EOF may be reported as EIO on Linux.
        }
    }
}

#[cfg(unix)]
type PtyWriter = std::fs::File;
#[cfg(windows)]
type PtyWriter = Box<dyn Write + Send>;

fn write_input(mut writer: PtyWriter, input: mpsc::Receiver<Vec<u8>>, control: Arc<Control>) {
    while !control.stop.load(Ordering::Acquire) {
        let data = match input.recv_timeout(CHECK_STOP) {
            Ok(data) => data,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let mut remaining = data.as_slice();
        while !remaining.is_empty() && !control.stop.load(Ordering::Acquire) {
            match writer.write(remaining) {
                Ok(0) => return,
                Ok(n) => remaining = &remaining[n..],
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                #[cfg(unix)]
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    if wait_for_pty(&writer, rustix::event::PollFlags::OUT).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }
}

fn hangup(_master: &dyn MasterPty) {
    #[cfg(unix)]
    if let Some(group) = _master
        .process_group_leader()
        .and_then(rustix::process::Pid::from_raw)
        && group != rustix::process::getpgrp()
    {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::HUP);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell(root: &Path) -> (Input, Receiver<Output>, String) {
        start(
            root.to_owned(),
            PtySize::default(),
            PathBuf::from("/bin/sh"),
            true,
        )
        .unwrap()
    }

    fn next(rx: &mut Receiver<Output>, deadline: Instant) -> Option<Output> {
        loop {
            match rx.try_recv() {
                Ok(output) => return Some(output),
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return None,
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "terminal worker timed out");
                    thread::sleep(POLL);
                }
            }
        }
    }

    fn wait_for(rx: &mut Receiver<Output>, marker: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut text = String::new();
        while let Some(event) = next(rx, deadline) {
            match event {
                Output::Data(chunk) => text.push_str(&String::from_utf8_lossy(&chunk)),
                Output::Error(error) => panic!("{error}"),
                Output::Exit(code) => panic!("shell exited {code} before {marker}: {text}"),
            }
            if text.contains(marker) {
                return;
            }
        }
        panic!("output closed before {marker}: {text}");
    }

    #[test]
    fn provider_discovery_ignores_non_executables_and_workspace_aliases() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("project");
        let elsewhere = root.path().join("outside");
        let aliases = root.path().join("aliases");
        for dir in [&workspace, &elsewhere, &aliases] {
            std::fs::create_dir(dir).unwrap();
        }
        let cli = elsewhere.join("codex");
        std::fs::write(&cli, "").unwrap();
        std::fs::write(workspace.join("codex"), "").unwrap();
        std::fs::set_permissions(
            workspace.join("codex"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        symlink(workspace.join("codex"), aliases.join("codex")).unwrap();
        let dirs = vec![".".into(), workspace.clone(), aliases, elsewhere];
        assert!(find_cli(&workspace, "codex", dirs.clone()).is_none());
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_cli(&workspace, "codex", dirs), Some(cli));
    }

    #[test]
    fn real_pty_is_interactive_resizes_and_keeps_shell_state() {
        let root = tempfile::tempdir().unwrap();
        let (tx, mut rx, _) = shell(root.path());
        tx.resize(PtySize {
            rows: 19,
            cols: 67,
            ..Default::default()
        });
        tx.send(b"export HELLO=forge; echo shell-$HELLO\r".to_vec())
            .unwrap();
        wait_for(&mut rx, "shell-forge");
        tx.send(b"test -t 0 && echo ok-$HELLO; stty size; exit 7\r".to_vec())
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut data = vec![];
        let mut code = None;
        while let Some(event) = next(&mut rx, deadline) {
            match event {
                Output::Data(chunk) => {
                    assert!(code.is_none(), "data arrived after exit status");
                    data.extend_from_slice(&chunk);
                }
                Output::Exit(status) => code = Some(status),
                Output::Error(message) => panic!("{message}"),
            }
        }
        let text = String::from_utf8_lossy(&data);
        assert!(
            text.contains("ok-forge") && text.contains("19 67"),
            "{text}"
        );
        assert_eq!(code, Some(7));
    }

    #[test]
    fn control_c_interrupts_the_foreground_job_and_keeps_the_shell() {
        let root = tempfile::tempdir().unwrap();
        let (tx, mut rx, _) = shell(root.path());
        // The marker must come from the foreground job, never the tty echo.
        tx.send(b"sh -c 'printf \"started-%s\\n\" forge; exec sleep 20'\r".to_vec())
            .unwrap();
        wait_for(&mut rx, "started-forge");
        tx.send(vec![3]).unwrap();
        tx.send(b"printf 'ready-%s\\n' forge\r".to_vec()).unwrap();
        wait_for(&mut rx, "ready-forge");
    }

    #[test]
    fn a_slow_consumer_gets_the_final_output_before_exit() {
        let root = tempfile::tempdir().unwrap();
        let (tx, mut rx, _) = shell(root.path());
        tx.send(
            b"stty -echo; awk 'BEGIN {for(i=0;i<2304;i++) printf \"%064d\", i}'; printf 'end-%s\\n' forge; exit 3\r".to_vec(),
        )
        .unwrap();
        thread::sleep(EXIT_DRAIN + Duration::from_millis(150));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut output = vec![];
        let mut code = None;
        while let Some(event) = next(&mut rx, deadline) {
            match event {
                Output::Data(data) => {
                    assert!(code.is_none());
                    output.extend(data);
                }
                Output::Exit(status) => code = Some(status),
                Output::Error(error) => panic!("{error}"),
            }
        }
        assert_eq!(code, Some(3));
        assert!(output.len() >= 2304 * 64);
        assert!(String::from_utf8_lossy(&output).contains("end-forge"));
    }

    #[test]
    fn dropping_tab_closes_pty_while_paste_is_backpressured() {
        let root = tempfile::tempdir().unwrap();
        let (tx, mut rx, _) = shell(root.path());
        tx.send(b"stty raw -echo; printf 'ready-%s\\n' forge; exec sleep 30\r".to_vec())
            .unwrap();
        wait_for(&mut rx, "ready-forge");
        let paste = vec![b'x'; 128 * 1024];
        let mut full = false;
        for _ in 0..=INPUT_CAPACITY + 1 {
            match tx.send(paste.clone()) {
                Err(TrySendError::Full(_)) => {
                    full = true;
                    break;
                }
                Err(TrySendError::Disconnected(_)) => panic!("PTY writer disconnected"),
                Ok(()) => (),
            }
        }
        assert!(full, "paste should fill the bounded queue");
        thread::sleep(Duration::from_millis(30));
        drop(tx);

        let deadline = Instant::now() + Duration::from_secs(2);
        while let Some(event) = next(&mut rx, deadline) {
            if let Output::Error(error) = event {
                panic!("{error}");
            }
        }
    }

    #[test]
    fn stopped_terminal_recovers_after_input_queue_pressure() {
        let control = Arc::new(Control::default());
        let (keys, rx) = mpsc::sync_channel(1);
        let input = Input { keys, control };
        assert!(input.send(vec![b'a']).is_ok());
        assert!(matches!(input.send(vec![b'b']), Err(TrySendError::Full(_))));
        input.resize(PtySize {
            cols: 81,
            ..Default::default()
        });
        input.resize(PtySize {
            cols: 92,
            ..Default::default()
        });
        assert_eq!(
            input.control.resize.lock().unwrap().take().unwrap().cols,
            92
        );
        assert_eq!(rx.try_recv().unwrap(), b"a");
        assert!(input.send(vec![b'c']).is_ok());
        assert_eq!(rx.try_recv().unwrap(), b"c");
    }
}
