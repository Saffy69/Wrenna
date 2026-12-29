//! Interactive PTYs are independent of one-shot tasks. A provider can never
//! type into the user's active shell or observe its screen.
mod keys;
mod process;
mod view;

use super::*;
use gpui::{AppContext, Entity, Keystroke};
use gpui_component::input::{InputEvent, InputState};
use portable_pty::PtySize;
use process::{Input, Output};
use std::sync::mpsc::SyncSender;

const MAX_TABS: usize = 8;
const SCROLLBACK: usize = 2000;
type Pos = (u16, u16);

#[derive(Default)]
struct Replies(Vec<u8>);
impl vt100::Callbacks for Replies {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        prefix: Option<u8>,
        _: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        if self.0.len() > 1024 || prefix.is_some() {
            return;
        }
        let code = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        match (c, code) {
            ('n', 6) => {
                let (r, col) = screen.cursor_position();
                self.0
                    .extend_from_slice(format!("\x1b[{};{}R", r + 1, col + 1).as_bytes());
            }
            ('n', 5) => self.0.extend_from_slice(b"\x1b[0n"),
            ('c', 0) => self.0.extend_from_slice(b"\x1b[?1;2c"),
            _ => {}
        }
    }
}

struct Tab {
    id: uuid::Uuid,
    title: String,
    parser: vt100::Parser<Replies>,
    sender: SyncSender<Input>,
    status: Option<String>,
    selection: Option<(Pos, Pos)>,
    matches: Vec<usize>,
    found: usize,
}

impl Tab {
    fn send(&mut self, bytes: Vec<u8>) {
        if self.status.is_none() && self.sender.try_send(Input::Keys(bytes)).is_err() {
            self.status = Some("Terminal input unavailable".into());
        }
    }
    fn process(&mut self, event: Output) {
        match event {
            Output::Data(chunk) => {
                self.parser.process(&chunk);
                let replies = std::mem::take(&mut self.parser.callbacks_mut().0);
                if !replies.is_empty() {
                    self.send(replies);
                }
            }
            Output::Exit(status) => self.status = Some(format!("Exit {status}")),
            Output::Error(error) => self.status = Some(error),
        }
    }
    fn scroll(&mut self, delta: isize) {
        let screen = self.parser.screen_mut();
        if !screen.alternate_screen() {
            screen.set_scrollback(screen.scrollback().saturating_add_signed(delta));
            self.selection = None;
        }
    }
    fn resize(&mut self, rows: u16, cols: u16) {
        if self.parser.screen().size() == (rows, cols) || self.status.is_some() {
            return;
        }
        if self
            .sender
            .try_send(Input::Resize(PtySize {
                rows,
                cols,
                ..Default::default()
            }))
            .is_ok()
        {
            self.parser.screen_mut().set_size(rows, cols);
            self.selection = None;
        }
    }
    fn selected_text(&self) -> String {
        let screen = self.parser.screen();
        if let Some((a, b)) = self.selection
            && a != b
        {
            let (start, end) = (a.min(b), a.max(b));
            return screen.contents_between(start.0, start.1, end.0, end.1);
        }
        screen.contents()
    }
    fn search(&mut self, query: &str) {
        self.matches = find_rows(self.parser.screen_mut(), query);
        self.found = 0;
        self.jump(0);
    }
    fn jump(&mut self, step: isize) {
        if self.matches.is_empty() {
            return;
        }
        self.found = (self.found as isize + step).rem_euclid(self.matches.len() as isize) as usize;
        let screen = self.parser.screen_mut();
        let (rows, cols) = screen.size();
        let distance = self.matches[self.found];
        let offset = distance.saturating_sub(usize::from(rows) / 2);
        screen.set_scrollback(offset);
        let row = (rows - 1).saturating_sub(distance.saturating_sub(screen.scrollback()) as u16);
        self.selection = Some(((row, 0), (row, cols)));
    }
}

// Return matching lines measured from the live bottom. Visit one screen at a
// time, without allocating a second copy of the scrollback.
fn find_rows(screen: &mut vt100::Screen, query: &str) -> Vec<usize> {
    if query.is_empty() {
        return vec![];
    }
    let needle = query.to_lowercase();
    let saved = screen.scrollback();
    let (rows, cols) = screen.size();
    let mut offset = 0;
    let mut matches = vec![];
    loop {
        screen.set_scrollback(offset);
        let actual = screen.scrollback();
        for (index, line) in screen.rows(0, cols).enumerate() {
            let distance = actual + usize::from(rows) - 1 - index;
            if distance >= offset && line.to_lowercase().contains(&needle) {
                matches.push(distance);
            }
        }
        if actual < offset {
            break;
        }
        offset += usize::from(rows);
    }
    screen.set_scrollback(saved);
    matches.sort_unstable();
    matches
}

#[derive(Default)]
pub(super) struct Terminals {
    tabs: Vec<Tab>,
    index: usize,
    split: Option<usize>,
    focus: Option<FocusHandle>,
    request_focus: bool,
    searching: bool,
    search: Option<Entity<InputState>>,
    message: Option<String>,
    number: usize,
}
impl Terminals {
    fn current(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.index)
    }
    pub(super) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.focus.as_ref().is_some_and(|f| f.is_focused(window))
            || self
                .search
                .as_ref()
                .is_some_and(|v| v.read(cx).focus_handle(cx).is_focused(window))
    }
    fn select(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self.split == Some(index) {
            self.split = Some(self.index);
        }
        self.index = index;
        self.message = None;
        self.request_focus = true;
        self.searching = false;
    }
    fn close(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        self.tabs.remove(self.index);
        self.index = self.index.min(self.tabs.len().saturating_sub(1));
        self.split = None;
        self.searching = false;
        self.request_focus = !self.tabs.is_empty();
        self.message = None;
    }
    fn copy(&mut self, cx: &mut App) {
        if let Some(tab) = self.current() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(tab.selected_text()));
        }
    }
    fn paste(&mut self, cx: &App) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            if text.len() > 128 * 1024 {
                self.message = Some("Paste limit is 128 KiB".into());
                return;
            }
            if let Some(tab) = self.current() {
                let bracketed = tab.parser.screen().bracketed_paste();
                if !bracketed && text.contains(['\n', '\r']) {
                    self.message = Some("This shell cannot safely paste multiple lines".into());
                    return;
                }
                tab.send(keys::paste(&text, bracketed));
            }
        }
        self.request_focus = true;
    }
}

impl ForgeShell {
    pub(in crate::shell) fn launch_subscription(&mut self, claude: bool, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.as_ref() else {
            self.ui.models.issue = Some("Open a project first to launch a provider CLI.".into());
            return;
        };
        let name = if claude { "claude" } else { "codex" };
        let executable = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let path = std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join(&executable))
                .find(|p| p.is_file() && p.canonicalize().is_ok_and(|v| !v.starts_with(root)))
        });
        let Some(path) = path else {
            self.ui.models.issue = Some(format!(
                "Install the official {name} CLI on your PATH to sign in."
            ));
            return;
        };
        self.show_tools(Dock::Terminal, cx);
        self.open_pty(false, Some(path), cx);
    }
    pub(in crate::shell) fn start_terminal(&mut self, split: bool, cx: &mut Context<Self>) {
        self.open_pty(split, None, cx);
    }
    fn open_pty(&mut self, split: bool, cli: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.clone() else {
            self.open(Some(Sheet::Projects));
            return;
        };
        let t = &mut self.project.terminals;
        if t.tabs.len() >= MAX_TABS {
            t.message = Some("Close a shell before opening another".into());
            return;
        }
        let size = PtySize {
            rows: 12,
            cols: 80,
            ..Default::default()
        };
        let (sender, mut output, program) = match process::open(root, size, cli) {
            Ok(channel) => channel,
            Err(err) => {
                t.message = Some(err.to_string());
                return;
            }
        };
        t.number += 1;
        let id = uuid::Uuid::new_v4();
        t.split = (split && !t.tabs.is_empty()).then_some(t.index);
        t.index = t.tabs.len();
        t.tabs.push(Tab {
            id,
            title: format!("{program} {}", t.number),
            parser: vt100::Parser::new_with_callbacks(
                size.rows,
                size.cols,
                SCROLLBACK,
                Replies::default(),
            ),
            sender,
            status: None,
            selection: None,
            matches: vec![],
            found: 0,
        });
        t.select(t.index);
        cx.spawn(async move |this, cx| {
            while let Some(first) = output.recv().await {
                let mut events = vec![first];
                while events.len() < 16 {
                    let Ok(event) = output.try_recv() else {
                        break;
                    };
                    events.push(event);
                }
                if !this
                    .update(cx, |s, cx| {
                        let Some(tab) =
                            s.project.terminals.tabs.iter_mut().find(|tab| tab.id == id)
                        else {
                            return false;
                        };
                        for event in events {
                            tab.process(event);
                        }
                        if s.ui.dock == Dock::Terminal {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(12))
                    .await;
            }
            let _ = this.update(cx, |s, cx| {
                if s.project.terminals.tabs.iter().any(|tab| tab.id == id) {
                    s.workspace.refresh();
                    s.refresh_git(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::shell) fn prepare_pty(
        &mut self,
        u: &Ui,
        h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = &mut self.project.terminals;
        let focus = t.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if t.searching && t.search.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in scrollback"));
            cx.subscribe(&input, |s, field, event: &InputEvent, cx| {
                let t = &mut s.project.terminals;
                if t.search.as_ref() != Some(&field) {
                    return;
                }
                if let Some(tab) = t.current() {
                    match event {
                        InputEvent::Change => tab.search(&field.read(cx).text().to_string()),
                        InputEvent::PressEnter { shift, .. } => {
                            tab.jump(if *shift { -1 } else { 1 })
                        }
                        _ => return,
                    }
                    cx.notify();
                }
            })
            .detach();
            input.update(cx, |v, cx| v.focus(window, cx));
            t.search = Some(input);
        } else if !t.searching {
            t.search = None;
            if std::mem::take(&mut t.request_focus) && !t.tabs.is_empty() {
                focus.focus(window, cx);
            }
        }
        let width = self.ui.docks.available - self.ui.docks.right.unwrap_or_default();
        let (rows, cols) = view::dimensions(u, width, h, t.split.is_some());
        for i in [Some(t.index), t.split].into_iter().flatten() {
            if let Some(tab) = t.tabs.get_mut(i) {
                tab.resize(rows, cols);
            }
        }
    }

    pub(in crate::shell) fn pty_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ui.sheet.is_some() || self.ui.dock != Dock::Terminal {
            return false;
        }
        let t = &mut self.project.terminals;
        if !t.focused(window, cx) {
            return false;
        }
        let k = key.key.as_str();
        let m = key.modifiers;
        if t.searching {
            if k == "escape" {
                t.searching = false;
                t.request_focus = true;
                return true;
            }
            return false;
        }
        // Leave window shortcuts to the platform and Ctrl-` as an escape
        // hatch. Ctrl-C, Ctrl-D, Ctrl-Z and job control belong to the PTY.
        if m.control && !m.alt && !m.platform && k == "tab" && !t.tabs.is_empty() {
            let n = t.tabs.len();
            t.select((t.index + if m.shift { n - 1 } else { 1 }) % n);
            return true;
        }
        if (m.control && m.shift && !m.alt) || m.platform {
            match k {
                "c" => t.copy(cx),
                "v" => t.paste(cx),
                "f" => t.searching = true,
                "t" if !m.platform => self.start_terminal(false, cx),
                "w" if !m.platform => t.close(),
                _ if m.platform => return false,
                _ => return false,
            }
            return true;
        }
        if m.control && k == "`" {
            return false;
        }
        if let Some(tab) = t.current() {
            if m.shift && matches!(k, "pageup" | "pagedown") {
                let step = tab.parser.screen().size().0 as isize;
                tab.scroll(if k == "pageup" { step } else { -step });
            } else if let Some(bytes) = keys::encode(key, tab.parser.screen().application_cursor())
            {
                tab.parser.screen_mut().set_scrollback(0);
                tab.selection = None;
                tab.send(bytes);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scrollback_search_preserves_viewport_and_finds_older_matches() {
        let mut parser = vt100::Parser::new(3, 20, 12);
        parser.process(b"needle 1\r\na\r\nb\r\nc\r\nNeedle 2\r\nd\r\ne");
        parser.screen_mut().set_scrollback(1);
        assert_eq!(find_rows(parser.screen_mut(), "needle"), [2, 6]);
        assert_eq!(parser.screen().scrollback(), 1);
    }
    #[test]
    fn streaming_ansi_unicode_application_keys_and_cursor_reports() {
        let mut parser = vt100::Parser::new_with_callbacks(4, 45, 2, Replies::default());
        for byte in "\x1b[1;38;2;7;90;140mA  界\x1b[?1h\x1b[6n".as_bytes() {
            parser.process(&[*byte]);
        }
        let cell = parser.screen().cell(0, 0).unwrap();
        assert!(cell.bold());
        assert_eq!(cell.fgcolor(), vt100::Color::Rgb(7, 90, 140));
        assert!(parser.screen().application_cursor());
        assert!(parser.screen().cell(0, 3).unwrap().is_wide());
        assert_eq!(parser.callbacks().0, b"\x1b[1;6R");
    }
}
