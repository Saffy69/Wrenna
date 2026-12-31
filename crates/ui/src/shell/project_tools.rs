//! Local project actions. Only explicit UI actions start a command.
use super::*;
use std::{
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

mod agent;
pub(super) use agent::{GitReview, git_tool};
mod history;
mod repository;
mod source_control;
mod terminal;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

pub(super) const SHELL_NAME: &str = if cfg!(windows) { "cmd.exe" } else { "sh" };

/// Console tools in the workbench should not open separate Windows consoles.
pub(super) fn quiet_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_remove("FORGE_AI_API_KEY");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    cmd
}

#[derive(Copy, Clone, Default, PartialEq, Eq)]
pub(super) enum Dock {
    #[default]
    Terminal,
    Tasks,
    Problems,
    Changes,
}

#[derive(Default)]
pub(super) struct ProjectTools {
    root: Option<PathBuf>,
    pub branch: String,
    pub revision: u64,
    pub rows: Vec<(String, String)>,
    change_index: std::collections::HashMap<PathBuf, usize>,
    reading: Option<Arc<()>>,
    pub status: String,
    output: Option<CommandOutput>,
    terminals: terminal::Terminals,
    pub running: Option<Arc<AtomicBool>>,
    scroll: gpui::UniformListScrollHandle,
    focus_input: bool,
    pub last_command: String,
    history: history::History,
    pub input: Option<gpui::Entity<gpui_component::input::InputState>>,
    diff: String,
    diff_path: String,
    diff_id: usize,
    source: source_control::SourceControl,
    // A cancelled agent can still be finishing an approved atomic save
    // or local Git operation. The worker, not the chat, owns the lifetime.
    agent_write: std::sync::Weak<()>,
    changes_scroll: gpui::UniformListScrollHandle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandState {
    Running,
    Exited(i32),
    Stopped,
    Failed,
}

/// Keep the original text for copying. The view skips only outer newlines,
/// and indexes lines once per update so long logs can be drawn lazily.
struct CommandOutput {
    text: String,
    lines: Vec<std::ops::Range<usize>>,
    widest: Option<usize>,
    state: CommandState,
}

impl CommandOutput {
    fn new(text: String, state: CommandState) -> Self {
        let body = text.trim_matches(['\n', '\r']);
        let mut offset = text.len() - text.trim_start_matches(['\n', '\r']).len();
        let mut lines = Vec::new();
        let mut widest = None;
        let mut columns = 0;
        for row in body.split_terminator('\n') {
            let line = row.strip_suffix('\r').unwrap_or(row);
            let width = line.chars().count();
            if width > columns {
                widest = Some(lines.len());
                columns = width;
            }
            lines.push(offset..offset + line.len());
            offset += row.len() + 1;
        }
        Self {
            text,
            lines,
            widest,
            state,
        }
    }

    fn error(error: io::Error) -> Self {
        Self::new(error.to_string(), CommandState::Failed)
    }

    fn status(&self, u: &Ui) -> (String, Hsla) {
        match self.state {
            CommandState::Running => ("Running".into(), u.accent_primary),
            CommandState::Stopped => ("Stopped".into(), u.status_warning),
            CommandState::Failed => ("Failed".into(), u.status_error),
            CommandState::Exited(0) => ("Exit 0".into(), u.status_success),
            CommandState::Exited(code) => (format!("Exit {code}"), u.status_error),
        }
    }

    fn line(&self, i: usize, u: &Ui) -> gpui::StyledText {
        let line = &self.text[self.lines[i].clone()];
        let text = gpui::StyledText::new(line.to_owned());
        let prefix = [
            ("test result: ok.", u.status_success),
            ("test result: FAILED.", u.status_error),
            ("error:", u.status_error),
            ("warning:", u.status_warning),
        ]
        .into_iter()
        .find(|(label, _)| line.starts_with(label));
        if let Some((label, color)) = prefix {
            text.with_highlights([(
                0..label.len(),
                gpui::HighlightStyle {
                    color: Some(color),
                    ..Default::default()
                },
            )])
        } else {
            text
        }
    }
}

fn git_command(root: &Path) -> Command {
    let mut cmd = quiet_command("git");
    // Launching Wrenna from a hook or another Git process must not direct
    // reads or writes at a different checkout, worktree or index.
    for name in [
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
        "GIT_NAMESPACE",
        "GIT_SHALLOW_FILE",
    ] {
        cmd.env_remove(name);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .current_dir(root)
        .args([
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
        ]);
    cmd
}

fn git(root: &Path, args: &[&str]) -> io::Result<String> {
    let result = git_command(root).args(args).output()?;
    if !result.status.success() {
        let detail = String::from_utf8_lossy(&result.stderr);
        return Err(io::Error::other(if detail.trim().is_empty() {
            "Git rejected this operation. Review the repository and try again.".into()
        } else {
            detail.trim().chars().take(1024).collect::<String>()
        }));
    }
    String::from_utf8(result.stdout).map_err(io::Error::other)
}

fn changes(root: &Path) -> io::Result<(String, Vec<(String, String)>)> {
    let branch = git(root, &["branch", "--show-current"])?;
    let prefix = git(root, &["rev-parse", "--show-prefix"])?;
    let prefix = prefix.trim_end_matches(['\n', '\r']);
    let status = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignore-submodules=all",
            "--",
            ".",
        ],
    )?;
    let rows = status
        .split('\0')
        .filter_map(|l| {
            Some((
                l.get(..2)?.to_owned(),
                l.get(3..)?.strip_prefix(prefix)?.to_owned(),
            ))
        })
        .collect();
    Ok((branch.trim().into(), rows))
}

fn diff(root: &Path, file: &str) -> io::Result<String> {
    let mut out = String::new();
    for staged in [false, true] {
        let mut cmd = git_command(root);
        cmd.args([
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--relative",
        ]);
        if staged {
            cmd.arg("--cached");
        }
        let mut child = cmd
            .args(["--", file])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut bytes = vec![];
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(65537)
            .read_to_end(&mut bytes);
        let status = child.wait()?;
        read?;
        if !status.success() && bytes.len() <= 65536 {
            return Err(io::Error::other("Git could not read this diff."));
        }
        if bytes.is_empty() {
            continue;
        }
        out.push_str(if staged {
            "Staged changes\n"
        } else {
            "Working tree\n"
        });
        out.push_str(&String::from_utf8_lossy(&bytes[..bytes.len().min(65536)]));
        if bytes.len() > 65536 {
            out.push_str("\n… Diff truncated at 64 KiB\n");
        }
    }
    if out.is_empty() {
        out.push_str("No changes on disk. Refresh Git status.");
    }
    Ok(out)
}

/// Use a single pipe so stdout and stderr stay in order. Dropping the
/// builder after spawn closes both of the parent's copies of the writer.
fn shell(root: &Path, program: &Path) -> io::Result<(Command, io::PipeReader)> {
    let (reader, writer) = io::pipe()?;
    let mut cmd = Command::new(program);
    cmd.env_remove("FORGE_AI_API_KEY")
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer);
    Ok((cmd, reader))
}

/// Drain output independently of the frame rate and retain only the newest 64 KiB.
fn run(
    root: &Path,
    command: &str,
    stop: &AtomicBool,
    mut publish: impl FnMut(CommandOutput),
) -> io::Result<CommandOutput> {
    const LIMIT: usize = 65536;
    if stop.load(Ordering::Relaxed) {
        return Ok(CommandOutput::new(String::new(), CommandState::Stopped));
    }
    let (mut child, group, mut reader) = platform::start(root, command)?;
    let mut tail = std::collections::VecDeque::<u8>::with_capacity(LIMIT);
    let mut chunk = [0; 16384];
    let mut last = Instant::now();
    let mut pending = false;
    let mut truncated = false;
    let mut status: Option<std::process::ExitStatus> = None;
    let mut stopped = false;
    loop {
        // Only signal the process group while its original leader is unreaped.
        if !stopped && status.is_none() && stop.load(Ordering::Relaxed) {
            if let Err(e) = group.stop() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
            stopped = true;
        }
        let mut idle = false;
        for _ in 0..64 {
            match platform::read_available(&mut reader, &mut chunk) {
                Ok(0) => {
                    idle = true;
                    break;
                }
                Ok(n) => {
                    let excess = (tail.len() + n).saturating_sub(LIMIT);
                    truncated |= excess > 0;
                    tail.drain(..excess);
                    tail.extend(&chunk[..n]);
                    pending = true;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    idle = true;
                    break;
                }
                Err(e) => {
                    if status.is_none() {
                        let _ = group.stop();
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    return Err(e);
                }
            }
        }
        let render = |bytes: &[u8], state| {
            let mut text = String::new();
            if truncated {
                text.push_str("… earlier output omitted …\n");
            }
            text.push_str(&String::from_utf8_lossy(bytes));
            CommandOutput::new(text, state)
        };
        if let Some(exit) = status {
            let state = if stopped {
                CommandState::Stopped
            } else {
                exit.code()
                    .map_or(CommandState::Failed, CommandState::Exited)
            };
            return Ok(render(tail.make_contiguous(), state));
        }
        status = child.try_wait()?;
        if pending && last.elapsed() >= Duration::from_millis(150) {
            publish(render(tail.make_contiguous(), CommandState::Running));
            last = Instant::now();
            pending = false;
        }
        if idle && status.is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl ProjectTools {
    pub fn reading_git(&self) -> bool {
        self.reading.is_some()
    }

    pub fn marker(&self, path: &Path) -> Option<&'static str> {
        let (code, _) = self.rows.get(*self.change_index.get(path)?)?;
        Some(if code == "??" {
            "U"
        } else if code.contains('A') {
            "A"
        } else {
            "M"
        })
    }
}

impl Drop for ProjectTools {
    fn drop(&mut self) {
        if let Some(stop) = &self.running {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

impl ForgeShell {
    pub(super) fn reset_tools(&mut self, cx: &mut Context<Self>) {
        if self.project.root != self.workspace.root {
            self.change_chat_workspace();
            self.ui
                .switch_chat_project(self.project.root.take(), &self.workspace.root);
            self.project = ProjectTools::default();
            self.project.root = self.workspace.root.clone();
            self.ui.search = Default::default();
            self.ui.slide = 0;
            self.ui.dock = Dock::Terminal;
            self.ui.hub = Default::default();
            self.ui.map = Default::default();
            self.ui.tool_access = [false; 8];
            self.ui.permissions[1] = false;
            self.ui.outline = Default::default();
            self.refresh_git(cx);
        }
    }
    pub(super) fn project_command(&mut self, cmd: String, cx: &mut Context<Self>) {
        self.start_project_task(cmd, true, cx);
    }

    // Agent output still streams into Tasks, but keep its approval conversation
    // visible. Switching workspaces here can strand the next sharing decision.
    pub(super) fn start_project_task(&mut self, cmd: String, reveal: bool, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        if self.project.writing_git() {
            self.file_error(
                "Wait for the current project change to finish before running a command.",
            );
            return;
        }
        if self.project.running.is_some() {
            return;
        }
        if reveal {
            self.open(None);
            self.show_tools(Dock::Tasks, cx);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let latest = Arc::new(Mutex::new(None));
        let producer = latest.clone();
        self.project.history.push(&cmd);
        self.project.last_command = cmd.clone();
        self.project.scroll = Default::default();
        self.project.output = Some(CommandOutput::new(String::new(), CommandState::Running));
        // A long-lived subprocess must not occupy a GPUI executor worker.
        if let Err(err) = std::thread::Builder::new()
            .name("forge-command".into())
            .spawn(move || {
                let result = run(&root, &cmd, &cancel, |line| *producer.lock() = Some(line));
                *producer.lock() = Some(result.unwrap_or_else(CommandOutput::error));
            })
        {
            self.project.output = Some(CommandOutput::error(err));
            cx.notify();
            return;
        }
        self.project.running = Some(stop.clone());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let update = latest.lock().take();
                if this
                    .update(cx, |s, cx| {
                        if !s
                            .project
                            .running
                            .as_ref()
                            .is_some_and(|c| Arc::ptr_eq(c, &stop))
                        {
                            return true;
                        }
                        let Some(output) = update else {
                            return false;
                        };
                        let done = output.state != CommandState::Running;
                        s.project.output = Some(output);
                        if s.project.scroll.is_scrolled_to_end() != Some(false) {
                            s.project.scroll.scroll_to_bottom();
                        }
                        if done {
                            s.project.running = None;
                            if let Some(log) = &s.project.output {
                                let result = format!("{:?}\n{}", log.state, log.text);
                                s.agent_command_complete(&stop, result, cx);
                            }
                            s.workspace.refresh_after_git();
                            s.refresh_git(cx);
                        }
                        cx.notify();
                        done
                    })
                    .unwrap_or(true)
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        self.project.status = "Reading repository…".into();
        let request = Arc::new(());
        self.project.reading = Some(request.clone());
        cx.spawn(async move |this, cx| {
            let path = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move { changes(&path) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.workspace.root.as_ref() != Some(&root)
                    || !s
                        .project
                        .reading
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &request))
                {
                    return;
                }
                let t = &mut s.project;
                t.reading = None;
                t.revision = t.revision.wrapping_add(1);
                t.change_index.clear();
                match result {
                    Ok((branch, rows)) => {
                        t.branch = if branch.is_empty() {
                            "Detached".into()
                        } else {
                            branch
                        };
                        t.status = match rows.len() {
                            0 => "Working tree clean".into(),
                            1 => "1 change".into(),
                            n => format!("{n} changes"),
                        };
                        t.change_index = rows
                            .iter()
                            .enumerate()
                            .map(|(i, (_, path))| (PathBuf::from(path), i))
                            .collect();
                        t.rows = rows;
                        if s.ui.sheet == Some(Sheet::GitStatus) {
                            s.ui.selected = s.ui.selected.min(t.rows.len().saturating_sub(1));
                        }
                    }
                    Err(e) => {
                        t.status = if e.to_string().contains("not a git repository") {
                            "This project isn’t in a Git repository.".into()
                        } else {
                            e.to_string().trim().to_owned()
                        };
                        t.rows.clear();
                        t.branch.clear();
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn show_diff(&mut self, file: String, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        self.project.diff_path = file.clone();
        self.project.diff = "Reading changes…".into();
        self.project.diff_id += 1;
        let id = self.project.diff_id;
        self.open(Some(Sheet::Diff));
        cx.spawn(async move |this, cx| {
            let path = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move { diff(&path, &file) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.workspace.root.as_ref() == Some(&root) && s.project.diff_id == id {
                    s.project.diff = result.unwrap_or_else(|e| e.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn diff_panel(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let file = PathBuf::from(&self.project.diff_path);
        let mut panel = col().flex_none().gap(u.p(3.)).child(
            u.hit("diff-open", cx, move |s, cx| {
                s.workspace.select(&file, false);
                s.run_command("env.editor", cx);
            })
            .h(u.p(35.))
            .gap(u.p(10.))
            .px(u.p(9.))
            .child(u.mark("open", 17., u.accent_primary))
            .child(u.text(self.project.diff_path.clone()))
            .child(space())
            .child(u.sub("Open in editor")),
        );
        for line in self.project.diff.lines().take(300) {
            let tint = if line.starts_with('+') {
                u.status_success
            } else if line.starts_with('-') {
                u.status_error
            } else if line.starts_with("@@") {
                u.accent_secondary
            } else if matches!(line, "Staged changes" | "Working tree") {
                u.accent_primary
            } else {
                u.text_secondary
            };
            panel = panel.child(
                u.label(line.to_owned(), 13., tint)
                    .font_family("JetBrains Mono")
                    .bg(tint.opacity(0.065))
                    .px(u.p(9.))
                    .py(u.p(3.))
                    .flex_none(),
            );
        }
        if self.project.diff.lines().nth(300).is_some() {
            panel = panel.child(u.sub("Showing first 300 lines"));
        }
        panel
    }
    pub(super) fn project_git(&self, u: &Ui, cx: &mut Context<Self>, modal: bool) -> Div {
        let style = u.clone();
        let list = gpui::uniform_list(
            if modal {
                "git-status-list"
            } else {
                "git-files"
            },
            self.project.rows.len(),
            cx.processor(move |shell, range: std::ops::Range<usize>, _, cx| {
                let u = &style;
                range
                    .filter_map(|i| {
                        let (code, file) = shell.project.rows.get(i)?;
                        let tint = if code.contains('D') {
                            u.status_error
                        } else if code == "??" || code.contains('A') {
                            u.status_success
                        } else {
                            u.accent_primary
                        };
                        let path = PathBuf::from(file);
                        let image = u.document(&path, 18.);
                        let name = file.clone();
                        let tracked = code != "??";
                        Some(
                            u.hit(format!("git-path-{i}"), cx, move |s, cx| {
                                if tracked {
                                    s.show_diff(name.clone(), cx)
                                } else {
                                    s.workspace.select(&path, false);
                                    s.run_command("env.editor", cx)
                                }
                            })
                            .tooltip(u.hint(if tracked {
                                "Review changes on disk"
                            } else {
                                "Open new file"
                            }))
                            .px(u.p(6.))
                            .h(u.p(32.))
                            .w_full()
                            .gap(u.p(9.))
                            .when(modal && shell.ui.selected == i, |d| d.bg(u.select()))
                            .child(image)
                            .child(u.sub(file.clone()).flex_1().text_ellipsis_start())
                            .child(
                                u.label(
                                    if code == "??" {
                                        "New"
                                    } else if repository::staged(code) && repository::unstaged(code)
                                    {
                                        "Both"
                                    } else if repository::staged(code) {
                                        "Staged"
                                    } else {
                                        code.trim()
                                    }
                                    .to_owned(),
                                    12.,
                                    tint,
                                ),
                            )
                            .when(modal, |d| d.child(shell.file_controls(u, file, code, cx))),
                        )
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0()
        .w_full()
        .when(modal, |list| {
            list.track_scroll(&self.project.changes_scroll)
        });
        col()
            .flex_1()
            .h_full()
            .px(u.p(14.))
            .pb(u.p(6.))
            .gap(u.p(6.))
            .when(modal, |d| {
                d.child(
                    row()
                        .gap(u.p(8.))
                        .child(u.icon("branch", 17.))
                        .child(u.title(self.branch_name()).text_ellipsis_middle())
                        .child(space())
                        .child(
                            u.hit("repository-hub",cx,Self::show_hub).px(u.p(9.)).h(u.p(28.)).bg(u.select()).child(u.label("GitHub · History",13.,u.active())),
                        )
                        .child(
                            u.button("git-refresh", "refresh", cx, Self::refresh_git)
                                .tooltip(u.hint("Refresh Git status")),
                        ),
                )
            })
            .when(modal || self.project.rows.is_empty(), |d| {
                d.child(u.sub(self.project.status.clone()).px(u.p(6.)))
            })
            .when(modal, |d| d.child(self.git_notice(u)))
            .child(list)
            .when(modal && !self.project.branch.is_empty(), |d| d
                .child(self.git_controls(u, cx))
                .child(u.sub("↑ ↓ Select   ·   Space Stage or unstage   ·   Enter Review   ·   Ctrl B Branches")))
    }
    pub(super) fn show_tools(&mut self, dock: Dock, cx: &mut Context<Self>) {
        let (view, visible) = {
            let core = self.core.lock();
            (
                core.layout().active_environment,
                core.layout().bottom_dock_open,
            )
        };
        if view != View::Editor || self.ui.browser.is_some() {
            self.run_command("env.editor", cx);
        }
        if !visible {
            self.run_command("dock.toggle_bottom", cx);
        }
        self.ui.preview_expanded = false;
        self.ui.dock = dock;
        if dock == Dock::Changes {
            self.refresh_git(cx);
        }
    }

    pub(super) fn terminal_focused(&self, window: &Window, cx: &App) -> bool {
        self.project.terminals.focused(window, cx)
            || self
                .project
                .input
                .as_ref()
                .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    pub(super) fn prepare_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::AppContext;
        use gpui_component::input::{InputEvent, InputState};
        if self.project.input.is_some() {
            return;
        }
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Enter a shell command"));
        cx.subscribe(&field, |s, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. })
                && s.ui.sheet.is_none()
                && s.project.input.as_ref() == Some(&input)
                && s.project.running.is_none()
            {
                let command = input.read(cx).text().to_string();
                if !command.trim().is_empty() {
                    s.project.input = None;
                    s.project.focus_input = true;
                    s.project_command(command.trim().to_owned(), cx);
                }
            }
        })
        .detach();
        if std::mem::take(&mut self.project.focus_input) {
            field.update(cx, |v, cx| v.focus(window, cx));
        }
        self.project.input = Some(field);
    }

    fn command_output(&self, u: &Ui, h: f32, cx: &mut Context<Self>) -> Div {
        use gpui_component::input::Input;
        let t = &self.project;
        let line_h = u.p(if h < 130. {
            16.
        } else if h < 150. {
            18.
        } else {
            20.
        });
        let font = u.p(13. * u.type_scale).min(line_h * 0.85);
        let prefix = || {
            row()
                .gap(u.p(8.))
                .flex_none()
                .child(u.mark("right", 11., u.status_success))
                .child(
                    u.sub(self.workspace.name().to_lowercase())
                        .text_size(font)
                        .max_w(u.p(132.)),
                )
        };
        let mut pane = col()
            .flex_1()
            .font_family("JetBrains Mono")
            .text_size(font)
            .px(u.p(21.))
            .pb(u.p(if h < 150. { 3. } else { 6. }));
        if let Some(log) = &t.output {
            let style = u.clone();
            let output = gpui::uniform_list(
                "project-output",
                log.lines.len(),
                cx.processor(move |shell, range: std::ops::Range<usize>, _, _| {
                    let Some(log) = shell.project.output.as_ref() else {
                        return vec![];
                    };
                    range
                        .map(|i| {
                            div()
                                .h(line_h)
                                .line_height(line_h)
                                .text_size(font)
                                .text_color(style.ink())
                                .font_family("JetBrains Mono")
                                .whitespace_nowrap()
                                .child(log.line(i, &style))
                        })
                        .collect()
                }),
            )
            .with_width_from_item(log.widest)
            .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained)
            .track_scroll(&t.scroll)
            .w_full()
            .min_h_0()
            .flex_1();
            pane = pane
                .child(
                    row()
                        .flex_none()
                        .gap(u.p(12.))
                        .h(line_h)
                        .child(prefix())
                        .child(
                            u.label(t.last_command.clone(), 13., u.ink())
                                .text_size(font)
                                .flex_1(),
                        ),
                )
                .child(output);
        }
        if let Some(field) = &t.input {
            pane = pane.child(
                row()
                    .h(u.p(if h < 150. { 25. } else { 29. }))
                    .gap(u.p(9.))
                    .flex_none()
                    .child(prefix())
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(field)
                                .appearance(false)
                                .bordered(false)
                                .aria_label("Run a shell command"),
                        ),
                    ),
            );
        }
        pane
    }

    fn problems(&self, u: &Ui, cx: &mut Context<Self>) -> Div {
        let outline = &self.ui.outline;
        let mut list = col()
            .flex_1()
            .id("problems")
            .overflow_y_scroll()
            .px(u.p(14.));
        for (i, entry) in outline.problems().enumerate() {
            let navigation::Destination::Code(pos) = entry.target else {
                continue;
            };
            list = list.child(
                u.hit(format!("problem-{i}"), cx, move |s, _| {
                    s.ui.jump = Some((pos.line, pos.character));
                    s.ui.last_editor = None;
                })
                .gap(u.p(8.))
                .px(u.p(7.))
                .h(u.p(28.))
                .flex_none()
                .child(u.icon("error", 16.))
                .child(u.text(entry.label.clone()).flex_1())
                .child(u.sub(format!(
                    "Ln {}, Col {}",
                    pos.line + 1,
                    pos.character + 1
                ))),
            );
        }
        if outline.problems().next().is_none() {
            let msg = if outline.pending {
                "Checking syntax…"
            } else if let Some(msg) = &outline.message {
                msg.as_str()
            } else if self.workspace.current().is_none_or(|t| t.state.is_none()) {
                "Open a source file to check its syntax."
            } else {
                "No syntax errors in this file."
            };
            list = list.child(u.sub(msg.to_owned()).p(u.p(7.)));
        }
        col().flex_1().child(list)
    }

    pub(super) fn project_dock(&self, u: &Ui, h: f32, cx: &mut Context<Self>) -> Div {
        let t = &self.project;
        let selected = self.ui.dock;
        let docks = self.ui.docks;
        let width = docks.available - docks.right.unwrap_or_default();
        let compact = width < 570. * u.type_scale;
        let mut controls = row()
            .flex_none()
            .h(u.p(if h < 150. { 33. } else { 38. }))
            .pl(u.p(if compact { 7. } else { 16. }))
            .pr(u.p(9.))
            .gap(u.p(3.));
        for (tab, label, count) in [
            (Dock::Terminal, "Terminal", 0),
            (Dock::Tasks, "Tasks", usize::from(t.running.is_some())),
            (
                Dock::Problems,
                "Problems",
                self.ui.outline.problems().count(),
            ),
            (Dock::Changes, "Changes", t.rows.len()),
        ] {
            let on = selected == tab;
            controls = controls.child(
                u.hit(label, cx, move |s, cx| s.show_tools(tab, cx))
                    .h(u.p(26.))
                    .px(u.p(if compact { 5. } else { 8. }))
                    .gap(u.p(6.))
                    .aria_selected(on)
                    .aria_label(label)
                    .when(on, |d| d.bg(u.hover()))
                    .when(!compact && tab == Dock::Terminal, |d| {
                        d.child(u.icon("log", 15.))
                    })
                    .child(
                        u.label(
                            label,
                            12.6,
                            if on { u.text_primary } else { u.text_secondary },
                        )
                        .font_weight(if on {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                    )
                    .when(count > 0 && !compact, |d| d.child(u.sub(count.to_string()))),
            );
        }
        controls = controls.child(space());
        let body = match selected {
            Dock::Terminal => self.terminal_view(u, cx),
            Dock::Tasks => {
                let running = t.running.is_some();
                if let Some(log) = &t.output {
                    let (label, tint) = log.status(u);
                    controls = controls
                        .child(
                            u.label(label, 12., tint)
                                .font_weight(FontWeight::MEDIUM)
                                .mr(u.p(5.)),
                        )
                        .when(!log.text.is_empty(), |d| {
                            d.child(
                                u.button("copy-output", "copy", cx, |s, cx| {
                                    if let Some(log) = &s.project.output {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            log.text.clone(),
                                        ));
                                    }
                                })
                                .size(u.p(26.))
                                .aria_label("Copy output")
                                .tooltip(u.hint("Copy output")),
                            )
                        })
                        .when(!running, |d| {
                            d.child(
                                u.button("clear-output", "delete", cx, |s, _| {
                                    s.project.output = None
                                })
                                .size(u.p(26.))
                                .aria_label("Clear output")
                                .tooltip(u.hint("Clear output")),
                            )
                        });
                } else if !compact {
                    controls =
                        controls.child(u.sub(SHELL_NAME).font_family("JetBrains Mono").mr(u.p(4.)));
                }
                controls = controls.child(
                    u.button(
                        "command",
                        if running { "stop" } else { "log" },
                        cx,
                        Self::run_or_stop,
                    )
                    .size(u.p(26.))
                    .tooltip(u.hint(if running {
                        "Stop command"
                    } else {
                        "Run shell command"
                    })),
                );
                self.command_output(u, h, cx)
            }
            Dock::Problems => self.problems(u, cx),
            Dock::Changes => {
                controls = controls
                    .child(
                        u.button("manage-changes", "branch", cx, Self::git_status)
                            .size(u.p(26.))
                            .tooltip(u.hint("Stage, commit or switch branches")),
                    )
                    .child(
                        u.button("refresh-changes", "refresh", cx, Self::refresh_git)
                            .size(u.p(26.))
                            .tooltip(u.hint("Refresh Git status")),
                    );
                self.project_git(u, cx, false)
            }
        };
        col()
            .flex_1()
            .h_full()
            .bg(u.bg_canvas)
            .overflow_hidden()
            .child(
                controls.child(
                    u.button("close-output", "close", cx, |s, cx| {
                        s.run_command("dock.toggle_bottom", cx)
                    })
                    .size(u.p(26.))
                    .aria_label("Close bottom panel")
                    .tooltip(u.hint("Close panel  ·  Ctrl J")),
                ),
            )
            .child(body)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_targets_the_open_project_even_when_launched_from_a_git_hook() {
        let cmd = git_command(Path::new("open-project"));
        assert_eq!(cmd.get_current_dir(), Some(Path::new("open-project")));
        for name in [
            "GIT_DIR",
            "GIT_COMMON_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
        ] {
            assert!(cmd.get_envs().any(|(k, v)| k == name && v.is_none()));
        }
    }

    #[test]
    fn project_processes_do_not_inherit_the_assistant_key() {
        let (shell, _reader) = shell(Path::new("."), Path::new(SHELL_NAME)).unwrap();
        for command in [shell, quiet_command("git"), quiet_command("rustfmt")] {
            assert!(
                command
                    .get_envs()
                    .any(|(key, value)| key == "FORGE_AI_API_KEY" && value.is_none())
            );
        }
    }

    #[test]
    fn large_repositories_keep_the_full_count_and_last_file() {
        let temp = tempfile::tempdir().unwrap();
        git(temp.path(), &["init", "-q"]).unwrap();
        for n in 0..257 {
            std::fs::write(temp.path().join(format!("item-{n:03}.rs")), "").unwrap();
        }
        let (_, rows) = changes(temp.path()).unwrap();
        assert_eq!(rows.len(), 257);
        assert_eq!(rows[256], ("??".into(), "item-256.rs".into()));
    }

    #[test]
    fn diff_separates_staged_and_working_tree_in_nested_projects() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("src");
        std::fs::create_dir(&root).unwrap();
        git(temp.path(), &["init", "-q"]).unwrap();
        std::fs::write(root.join("draft file"), "first\n").unwrap();
        git(&root, &["add", "draft file"]).unwrap();
        std::fs::write(root.join("draft file"), "second\n").unwrap();
        assert_eq!(
            changes(&root).unwrap().1,
            vec![("AM".into(), "draft file".into())]
        );
        let text = diff(&root, "draft file").unwrap();
        assert!(
            text.contains("+second") && text.contains("Staged changes") && text.contains("+first")
        );
    }

    #[test]
    fn verbose_commands_have_bounded_ordered_output() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("verbose"), vec![b'a'; 150_000]).unwrap();
        #[cfg(unix)]
        let command = "cat verbose && echo finished >&2";
        #[cfg(windows)]
        let command = "type verbose && echo finished>&2";
        let log = run(tmp.path(), command, &AtomicBool::new(false), |_| {}).unwrap();
        assert_eq!(log.state, CommandState::Exited(0));
        assert!(
            log.text.len() < 66000
                && log.text.starts_with("… earlier output omitted …\naaaa")
                && log.text.trim_end().ends_with("aaaafinished")
        );
    }

    #[test]
    fn command_state_is_separate_from_the_original_output() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("out"), "\r\n  value  \r\n\r\n").unwrap();
        std::fs::write(tmp.path().join("err"), "oops\r\n").unwrap();
        #[cfg(unix)]
        let (command, silent_command) = ("cat out; cat err >&2; exit 17", "true");
        #[cfg(windows)]
        let (command, silent_command) = ("type out & type err >&2 & exit /b 17", "exit /b 0");
        let log = run(tmp.path(), command, &AtomicBool::new(false), |_| {}).unwrap();
        assert_eq!(log.text, "\r\n  value  \r\n\r\noops\r\n");
        assert_eq!(log.state, CommandState::Exited(17));
        assert_eq!(
            log.lines
                .iter()
                .map(|r| &log.text[r.clone()])
                .collect::<Vec<_>>(),
            ["  value  ", "", "oops"]
        );
        let silent = run(tmp.path(), silent_command, &AtomicBool::new(false), |_| {}).unwrap();
        assert!(silent.lines.is_empty());
        assert_eq!(silent.state, CommandState::Exited(0));
    }

    #[test]
    fn stop_before_launch_skips_the_command() {
        let tmp = tempfile::tempdir().unwrap();
        let log = run(
            tmp.path(),
            "echo ran > marker",
            &AtomicBool::new(true),
            |_| {},
        )
        .unwrap();
        assert_eq!(log.state, CommandState::Stopped);
        assert!(!tmp.path().join("marker").exists());
    }

    #[test]
    fn stop_during_the_command_keeps_the_published_output() {
        let tmp = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let command = "echo running; sleep 5";
        #[cfg(windows)]
        let command = "for /l %i in (1,1,1000000) do @echo running";
        let stop = AtomicBool::new(false);
        let log = run(tmp.path(), command, &stop, |output| {
            assert_eq!(output.state, CommandState::Running);
            assert!(output.text.contains("running"));
            stop.store(true, Ordering::Relaxed);
        })
        .unwrap();
        assert_eq!(log.state, CommandState::Stopped);
        assert!(log.text.contains("running"));
    }

    #[test]
    fn stop_terminates_the_command_group() {
        // Keep a child of the shell blocked on a full output pipe until Stop.
        // Killing just the shell would leave the child writing the entire file.
        let tmp = tempfile::tempdir().unwrap();
        let size = 4 * 1024 * 1024;
        std::fs::write(tmp.path().join("large"), vec![b'x'; size]).unwrap();
        #[cfg(unix)]
        let command = "cat large && echo done";
        #[cfg(windows)]
        let command = "cmd.exe /D /C type large && echo done";
        let (mut child, group, mut reader) = platform::start(tmp.path(), command).unwrap();
        let mut buffer = [0; 8192];
        let mut received = 0;
        let start = Instant::now();
        loop {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "pipe stayed open"
            );
            match platform::read_available(&mut reader, &mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    if received == 0 {
                        group.stop().unwrap();
                        child.wait().unwrap();
                    }
                    received += n;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => panic!("{e}"),
            }
        }
        assert!(received > 0 && received < size, "read {received} bytes");
    }

    #[test]
    fn command_runs_in_the_chosen_project() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("test & café");
        std::fs::create_dir(&project).unwrap();
        let root = project.canonicalize().unwrap();
        std::fs::write(root.join("sample & file"), "sample").unwrap();
        #[cfg(unix)]
        let command = r#"cat "sample & file""#;
        #[cfg(windows)]
        let command = r#"type "sample & file""#;
        let log = run(&root, command, &AtomicBool::new(false), |_| {}).unwrap();
        assert_eq!(log.state, CommandState::Exited(0));
        assert_eq!(log.text, "sample");
    }
}
