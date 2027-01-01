//! Interactive PTYs are independent of one-shot tasks. A provider can never
//! type into the user's active shell or observe its screen.
mod keys;
mod pointer;
mod process;
mod search;
mod view;
pub(in crate::shell) use process::{language_server, tool_path};

use super::*;
use gpui::{AppContext, Entity, Keystroke};
use gpui_component::input::{InputEvent, InputState};
use portable_pty::PtySize;
use process::{Input, Output};
use std::sync::mpsc::TrySendError;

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
    sender: Input,
    status: Option<String>,
    selection: Option<(Pos, Pos)>,
    mouse_pressed: bool,
    last_motion: Option<Pos>,
    wheel_fraction: f32,
    query: String,
    search_dirty: bool,
    matches: Vec<search::Hit>,
    found: usize,
}

impl Tab {
    fn send(&self, bytes: Vec<u8>) -> Result<(), &'static str> {
        if self.status.is_some() {
            return Err("This shell has exited");
        }
        self.sender.send(bytes).map_err(|error| match error {
            TrySendError::Full(_) => "Terminal input is busy. Try again in a moment.",
            TrySendError::Disconnected(_) => "This shell is no longer accepting input",
        })
    }
    fn process(&mut self, event: Output) {
        match event {
            Output::Data(chunk) => {
                self.parser.process(&chunk);
                self.search_dirty = !self.query.is_empty();
                let replies = std::mem::take(&mut self.parser.callbacks_mut().0);
                if !replies.is_empty() {
                    let _ = self.send(replies);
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
    fn mouse(&self, action: pointer::Action, pos: Pos) -> bool {
        if self.status.is_none()
            && let Some(bytes) = pointer::report(self.parser.screen(), action, pos)
        {
            let _ = self.send(bytes);
            return true;
        }
        false
    }
    fn release(&mut self, pos: Pos) {
        if std::mem::take(&mut self.mouse_pressed) {
            self.mouse(pointer::Action::Release, pos);
        }
        self.last_motion = None;
    }
    fn wheel(&mut self, delta: f32, pos: Pos, local: bool) {
        // High-resolution trackpads often deliver a fraction of one row.
        // Rounding each event up makes a short swipe fly past the target.
        self.wheel_fraction += delta;
        let steps = self.wheel_fraction.trunc() as isize;
        self.wheel_fraction = self.wheel_fraction.fract();
        if steps == 0 {
            return;
        }
        let action = if steps > 0 {
            pointer::Action::WheelUp
        } else {
            pointer::Action::WheelDown
        };
        if !local
            && self.status.is_none()
            && let Some(bytes) = pointer::report(self.parser.screen(), action, pos)
        {
            let _ = self.send(bytes.repeat(steps.unsigned_abs().min(32)));
        } else {
            self.scroll(steps);
        }
    }
    fn resize(&mut self, rows: u16, cols: u16) {
        if self.parser.screen().size() == (rows, cols) || self.status.is_some() {
            return;
        }
        self.sender.resize(PtySize {
            rows,
            cols,
            ..Default::default()
        });
        self.parser.screen_mut().set_size(rows, cols);
        self.search_dirty = !self.query.is_empty();
        self.selection = None;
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
    fn search(&mut self, query: String) {
        self.query = query;
        self.found = 0;
        self.search_dirty = true;
        self.jump(0);
    }
    fn jump(&mut self, step: isize) {
        if std::mem::take(&mut self.search_dirty) {
            self.matches = search::find(self.parser.screen_mut(), &self.query);
        }
        if self.matches.is_empty() {
            self.selection = None;
            self.found = 0;
            return;
        }
        let count = self.matches.len().min(search::LIMIT);
        self.found = (self.found as isize + step).rem_euclid(count as isize) as usize;
        self.selection = Some(self.matches[self.found].reveal(self.parser.screen_mut()));
    }
}

#[derive(Default)]
pub(super) struct Terminals {
    tabs: Vec<Tab>,
    tab_scroll: gpui::ScrollHandle,
    index: usize,
    split: Option<usize>,
    focus: Option<FocusHandle>,
    request_focus: bool,
    searching: bool,
    search_pending: bool,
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
        self.tab_scroll.scroll_to_item(index);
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
        if self.request_focus {
            self.tab_scroll.scroll_to_item(self.index);
        }
        self.message = None;
    }
    fn copy(&mut self, cx: &mut App) {
        if let Some(tab) = self.current() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(tab.selected_text()));
        }
    }
    fn send(&mut self, bytes: Vec<u8>) {
        let error = self.current().and_then(|tab| tab.send(bytes).err());
        self.message = error.map(str::to_owned);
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
                self.send(keys::paste(&text, bracketed));
            }
        }
        self.request_focus = true;
    }
}

impl ForgeShell {
    fn terminal_width(&self) -> f32 {
        let docks = self.ui.docks;
        docks.available - docks.right.map_or(0., |width| width + GUTTER)
    }

    // Use the same widths for the native PTY, the VT grid and the pointer
    // targets. Focus changes must never swap the two panes' geometry.
    fn terminal_split(&self) -> (SplitArea, f32) {
        let area = SplitArea((self.terminal_width() - GUTTER).max(1.));
        let ratio = match &self.ui.drag {
            Some(Drag {
                edge: Edge::Terminal(_),
                current,
                ..
            }) => *current,
            _ => self.ui.terminal_ratio.unwrap_or(0.5),
        };
        (area, area.terminal_ratio(ratio))
    }

    fn toggle_terminal_split(&mut self, cx: &mut Context<Self>) {
        if self.project.terminals.split.take().is_some() {
            self.project.terminals.request_focus = true;
        } else {
            self.start_terminal(true, cx);
        }
    }

    /// The terminal shortcut always targets a shell, even if a task or
    /// source-control view last occupied the bottom dock. Ctrl J still toggles
    /// the whole dock without starting a process.
    pub(in crate::shell) fn toggle_shell(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.workspace.root.is_none() {
            self.open(Some(Sheet::Projects));
            return;
        }
        if self.ui.dock == Dock::Terminal && self.project.terminals.focused(window, cx) {
            self.run_command("dock.toggle_bottom", cx);
            return;
        }
        self.show_tools(Dock::Terminal, cx);
        let t = &mut self.project.terminals;
        if t.tabs.is_empty() {
            self.start_terminal(false, cx);
        } else {
            t.select(t.index);
        }
    }

    pub(in crate::shell) fn launch_subscription(&mut self, claude: bool, cx: &mut Context<Self>) {
        let Some(root) = self.workspace.root.as_ref() else {
            self.ui.models.issue = Some("Open a project first to launch a provider CLI.".into());
            return;
        };
        let name = if claude { "claude" } else { "codex" };
        let Some(path) = process::provider_cli(root, name) else {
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
            mouse_pressed: false,
            last_motion: None,
            wheel_fraction: 0.,
            query: String::new(),
            search_dirty: false,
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
        let width = self.terminal_width();
        let (area, ratio) = self.terminal_split();
        let t = &mut self.project.terminals;
        let focus = t.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        if t.tabs.is_empty() && t.focused(window, cx) {
            self.focus_handle.focus(window, cx);
            self.ui.focus_request = Some(FocusTarget::Editor);
        }
        if t.searching && t.search.is_none() {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Find in scrollback")
                    .validate(|text, _| text.len() <= 4096)
            });
            cx.subscribe(&input, |s, field, event: &InputEvent, cx| {
                let t = &mut s.project.terminals;
                if t.search.as_ref() != Some(&field) {
                    return;
                }
                if let Some(tab) = t.current() {
                    match event {
                        InputEvent::Change => tab.search(field.read(cx).text().to_string()),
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
            if t.search.take().is_some() {
                for tab in &mut t.tabs {
                    tab.query.clear();
                    tab.search_dirty = false;
                    tab.matches.clear();
                }
            }
            if std::mem::take(&mut t.request_focus) && !t.tabs.is_empty() {
                focus.focus(window, cx);
                // Switching to the editor environment to launch a CLI also
                // requested the editor. The terminal is the intended target.
                self.ui.focus_request = None;
            }
        }
        let advance = view::cell_advance(u, cx);
        for i in [Some(t.index), t.split].into_iter().flatten() {
            if let Some(tab) = t.tabs.get_mut(i) {
                let width = match t.split {
                    None => width,
                    Some(other) if i == t.index.min(other) => area.0 * ratio,
                    Some(_) => area.0 * (1. - ratio),
                };
                let (rows, cols) = view::dimensions(u, width, h, advance);
                tab.resize(rows, cols);
            }
        }
        // Coalesce output bursts. Never rescan the entire scrollback per
        // chunk, but keep a live query current when output pauses or exits.
        if t.searching
            && !t.search_pending
            && t.tabs.get(t.index).is_some_and(|tab| tab.search_dirty)
        {
            t.search_pending = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let _ = this.update(cx, |s, cx| {
                    let t = &mut s.project.terminals;
                    t.search_pending = false;
                    if t.searching
                        && let Some(tab) = t.current()
                        && tab.search_dirty
                    {
                        tab.jump(0);
                        cx.notify();
                    }
                });
            })
            .detach();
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
        if t.tabs.is_empty() || !t.focused(window, cx) {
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
            if k == "c" && m.control && m.shift && !m.alt && !m.platform {
                t.copy(cx);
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
        if (m.control
            && m.shift
            && !m.alt
            && !matches!(k, "left" | "right" | "up" | "down" | "home" | "end"))
            || m.platform
        {
            match k {
                "c" => t.copy(cx),
                "v" => t.paste(cx),
                "f" => t.searching = true,
                "t" if !m.platform => self.start_terminal(false, cx),
                "w" if !m.platform => t.close(),
                "d" if !m.platform => self.toggle_terminal_split(cx),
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
                t.send(bytes);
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
        let hits = search::find(parser.screen_mut(), "needle");
        assert_eq!(hits.len(), 2);
        assert_eq!(parser.screen().scrollback(), 1);
        assert_eq!(hits[0].reveal(parser.screen_mut()), ((1, 0), (1, 6)));
        assert_eq!(hits[1].reveal(parser.screen_mut()), ((0, 0), (0, 6)));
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
