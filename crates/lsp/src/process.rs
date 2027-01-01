//! Owns the server process. A crash gets a few restarts, and nothing the
//! server started is left behind.
use crate::{
    Change, Event, Spec,
    session::{self, Command, Documents, End},
};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    io,
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt as _, BufReader},
    process::{Child, ChildStderr},
    runtime::Handle,
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
    task::JoinHandle,
    time::{sleep, timeout},
};

const MAX_RESTARTS: usize = 3;
/// Crashes further apart than this don't add up.
const RESTART_WINDOW: Duration = Duration::from_secs(180);
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_LOG: usize = 4096;

/// A running language server. Dropping it shuts the server down.
#[derive(Debug)]
pub struct Server {
    pub(crate) commands: UnboundedSender<Command>,
}

impl Server {
    /// Returns at once. Everything else, including a missing executable, is
    /// reported through the receiver.
    pub fn start(runtime: &Handle, spec: Spec) -> (Self, UnboundedReceiver<Event>) {
        let (commands, inbox) = mpsc::unbounded_channel();
        let (events, receiver) = mpsc::unbounded_channel();
        runtime.spawn(supervise(spec, inbox, events));
        (Self { commands }, receiver)
    }

    /// Opens a project-relative file, or replaces the text of an open one.
    /// `language` is the protocol's name for it, such as `typescriptreact`.
    pub fn update(&self, path: PathBuf, language: &'static str, text: String) {
        self.send(Command::Update(path, language, text.into()));
    }

    /// Reports a change on disk, which also reruns checks such as Cargo's.
    pub fn saved(&self, path: PathBuf) {
        self.send(Command::Saved(path));
    }

    /// Reports files that changed in any other way.
    pub fn changed(&self, files: Vec<(PathBuf, Change)>) {
        self.send(Command::Changed(files));
    }

    pub fn close(&self, path: PathBuf) {
        self.send(Command::Close(path));
    }

    pub(crate) fn send(&self, command: Command) {
        // After a failure the host hears about it through the events.
        let _ = self.commands.send(command);
    }
}

struct Process {
    child: Child,
    #[cfg(unix)]
    group: Option<rustix::process::Pid>,
    log: Arc<Mutex<Vec<u8>>>,
    logger: JoinHandle<()>,
}

impl Process {
    fn spawn(spec: &Spec) -> io::Result<Self> {
        let mut command = tokio::process::Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (name, value) in &spec.env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        // Its own group, so that stopping it also stops a running check.
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let log = Arc::new(Mutex::new(Vec::new()));
        let stderr = child.stderr.take().expect("stderr was piped");
        let logger = tokio::spawn(keep_tail(stderr, log.clone()));
        Ok(Self {
            #[cfg(unix)]
            group: child
                .id()
                .and_then(|id| rustix::process::Pid::from_raw(id as i32)),
            child,
            log,
            logger,
        })
    }

    /// Why the server stopped, from what it printed or how it ended.
    async fn explain(&mut self, ready: bool) -> String {
        let _ = timeout(Duration::from_millis(500), &mut self.logger).await;
        if let Some(line) = reason(&String::from_utf8_lossy(&self.log.lock()), ready) {
            return line;
        }
        for _ in 0..10 {
            if let Some(ending) = self.ending() {
                return ending;
            }
            sleep(Duration::from_millis(20)).await;
        }
        "It closed the connection.".into()
    }

    /// Looks without collecting the process, so that its group ID stays
    /// reserved until the rest of the group has been stopped.
    #[cfg(unix)]
    fn ending(&mut self) -> Option<String> {
        use rustix::process::{WaitId, WaitIdOptions, waitid};
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        let status = waitid(WaitId::Pid(self.group?), options).ok()??;
        if let Some(signal) = status.terminating_signal() {
            return Some(format!("It was ended by signal {signal}."));
        }
        Some(format!("It exited with code {}.", status.exit_status()?))
    }

    #[cfg(not(unix))]
    fn ending(&mut self) -> Option<String> {
        let code = self.child.try_wait().ok()??.code()?;
        Some(format!("It exited with code {code}."))
    }

    async fn finish(mut self) {
        let _ = timeout(EXIT_TIMEOUT, self.child.wait()).await;
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.logger.abort();
        // A crashed server can leave a check running. Its group ID is only
        // safe to signal until the server itself has been waited for.
        #[cfg(unix)]
        if let Some(group) = self.group.filter(|_| self.child.id().is_some()) {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
    }
}

/// Servers log all kinds of unrelated warnings. Once one is running, only an
/// error or a panic explains why it stopped.
fn reason(log: &str, ready: bool) -> Option<String> {
    let mut lines = log.lines().map(str::trim).filter(|line| !line.is_empty());
    let line = lines
        .clone()
        .find(|line| line.to_ascii_lowercase().starts_with("error") || line.contains("panicked"))
        .or_else(|| lines.next_back().filter(|_| !ready))?;
    Some(line.chars().take(300).collect())
}

async fn keep_tail(stderr: ChildStderr, log: Arc<Mutex<Vec<u8>>>) {
    let mut stderr = BufReader::new(stderr);
    let mut chunk = [0; 1024];
    while let Ok(n @ 1..) = stderr.read(&mut chunk).await {
        let mut log = log.lock();
        log.extend_from_slice(&chunk[..n]);
        let excess = log.len().saturating_sub(MAX_LOG);
        log.drain(..excess);
    }
}

async fn supervise(
    spec: Spec,
    mut commands: UnboundedReceiver<Command>,
    events: UnboundedSender<Event>,
) {
    let mut documents = Documents::default();
    let mut restarts = VecDeque::new();
    loop {
        let reason = match Process::spawn(&spec) {
            Ok(mut process) => {
                let (Some(input), Some(output)) =
                    (process.child.stdin.take(), process.child.stdout.take())
                else {
                    return;
                };
                let end =
                    session::run(output, input, &spec, &mut documents, &mut commands, &events)
                        .await;
                match end {
                    End::Stopped => {
                        process.finish().await;
                        return;
                    }
                    End::Lost { ready, reason } => {
                        let reason = match reason {
                            Some(reason) => reason,
                            None => process.explain(ready).await,
                        };
                        // Nothing suggests that a second attempt would do
                        // better if it never got through the handshake.
                        if !ready && restarts.is_empty() {
                            let _ = events.send(Event::Failed { reason });
                            return;
                        }
                        reason
                    }
                }
            }
            Err(error) => {
                let reason = format!("Could not start {}: {error}", spec.program.display());
                let _ = events.send(Event::Failed { reason });
                return;
            }
        };
        let now = Instant::now();
        restarts.retain(|at| now.duration_since(*at) < RESTART_WINDOW);
        if restarts.len() == MAX_RESTARTS {
            let _ = events.send(Event::Failed { reason });
            return;
        }
        let delay = spec.restart_delay * (1 << restarts.len());
        restarts.push_back(now);
        let _ = events.send(Event::Restarting { reason });
        let pause = sleep(delay);
        tokio::pin!(pause);
        loop {
            tokio::select! {
                () = &mut pause => break,
                command = commands.recv() => match command {
                    Some(command) => documents.apply(command),
                    None => return,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::reason;

    #[test]
    fn unrelated_log_lines_do_not_explain_a_crash() {
        let log = "WARN notify error: No path was found.\n\n";
        assert_eq!(reason(log, true), None);
        assert_eq!(reason(log, false).unwrap(), log.trim());
        let log = "INFO start\nthread 'main' panicked at a.rs:1\nnote: run with\n";
        assert_eq!(
            reason(log, true).unwrap(),
            "thread 'main' panicked at a.rs:1"
        );
        let log = "info: syncing\nerror: missing component\nhelp: install it";
        assert_eq!(reason(log, false).unwrap(), "error: missing component");
        assert_eq!(reason("", false), None);
    }
}
