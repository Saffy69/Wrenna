//! Session sheets are short-lived. Discard parsed invites on navigation,
//! keep only the user-supplied nickname between visits to the manager.
use super::*;
use forge_live::{Invite, Mode};
use forge_sessions::Summary;
use std::cell::RefCell;

mod attachments;
mod controls;
pub(super) mod files;
mod panel;
use attachments::Transfer;
use files::{Archive, FileForm, FileOp};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
enum Page {
    #[default]
    Saved,
    New,
    Join,
    Current,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Show(Page),
    Previous,
    Close,
    Done,
    Create,
    Resume,
    Pick(Uuid),
    More,
    Name,
    Title,
    Mode(Option<Mode>),
    Open,
    Paste,
    Join,
    Copy,
    Stop,
    Local,
    Import,
    Export,
    Path,
    Browse,
    Confirm,
    Back,
}

struct Invitation {
    invite: Invite,
    saved: Option<String>,
}

impl Invitation {
    fn start(&self) -> session::Start {
        session::Start::Join {
            invite: self.invite.clone(),
            share: self.saved.as_ref().map(|_| self.invite.session()),
        }
    }
}

#[derive(Default)]
pub(in crate::shell) struct Manager {
    page: Page,
    file: Option<FileForm>,
    notice: String,
    saved: Vec<Summary>,
    more: bool,
    selected: Option<(Uuid, String)>,
    origin: Page,
    invitation: Option<Invitation>,
    mode: Option<Mode>,
    name: Option<Entity<InputState>>,
    title: Option<Entity<InputState>>,
    pub(super) busy: bool,
    request: Uuid,
    pub(super) error: String,
    focus: Option<Action>,
    refocus: bool,
    controls: RefCell<Vec<(Action, Option<usize>)>>,
    scroll: ScrollHandle,
}

fn valid_label(value: &str, limit: usize) -> bool {
    !value.is_empty()
        && value.len() <= limit
        && !value.contains("forge://")
        && !value.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl Manager {
    pub(in crate::shell) fn dismiss(&mut self) {
        *self = Self {
            name: self.name.take(),
            ..Self::default()
        };
    }

    pub(super) fn begin(&mut self) -> Uuid {
        self.error.clear();
        self.request = Uuid::new_v4();
        self.busy = true;
        self.request
    }

    // session_db already guards the project/connection. This additionally
    // rejects results from a dismissed sheet, even when reopened immediately.
    pub(super) fn finish(&mut self, request: Uuid) -> bool {
        if !self.busy || self.request != request {
            return false;
        }
        self.busy = false;
        true
    }

    fn transferring(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| matches!(f.op, FileOp::Transfer(..)))
    }

    fn focus(&mut self, action: Option<Action>) {
        self.focus = action;
        self.refocus = true;
    }

    fn navigate(&mut self, page: Page) {
        *self = Self {
            page,
            name: self.name.take(),
            title: self.title.take(),
            ..Self::default()
        };
        self.focus(match page {
            Page::New => Some(Action::Title),
            Page::Join => Some(Action::Name),
            _ => None,
        });
    }

    fn field(&self, action: Action) -> Option<&Entity<InputState>> {
        match action {
            Action::Name => self.name.as_ref(),
            Action::Title => self.title.as_ref(),
            Action::Path => self.file.as_ref()?.input.as_ref(),
            _ => None,
        }
    }

    fn value(&self, action: Action, cx: &App) -> String {
        self.field(action)
            .map(|f| f.read(cx).value().trim().to_owned())
            .unwrap_or_default()
    }

    fn typing(&self, window: &Window, cx: &App) -> Option<Action> {
        [Action::Name, Action::Title, Action::Path]
            .into_iter()
            .find(|a| {
                self.field(*a)
                    .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(window))
            })
    }

    fn cycle(&mut self, reverse: bool) {
        let controls = self.controls.borrow();
        let n = controls.len();
        if n == 0 {
            return;
        }
        let i = controls
            .iter()
            .position(|(a, _)| Some(*a) == self.focus)
            .map_or(if reverse { n - 1 } else { 0 }, |i| {
                (i + if reverse { n - 1 } else { 1 }) % n
            });
        let (action, row) = controls[i];
        drop(controls);
        if let Some(row) = row {
            self.scroll.scroll_to_item(row);
        }
        self.focus(Some(action));
    }

    fn handle_return(&self, field: Option<Action>) -> Option<Action> {
        match field {
            Some(Action::Path) => Some(Action::Confirm),
            Some(Action::Title) => Some(Action::Name),
            Some(Action::Name) if self.page == Page::Join => None,
            Some(Action::Name) if self.mode.is_some() => None,
            Some(Action::Name) => Some(Action::Open),
            _ => self.focus.or_else(|| {
                self.controls.borrow().iter().find_map(|(action, _)| {
                    matches!(action, Action::Create | Action::Done).then_some(*action)
                })
            }),
        }
    }

    fn adjacent(&self, reverse: bool) -> Option<Action> {
        let controls = self.controls.borrow();
        let group = controls.iter().map(|(action, _)| *action).filter(|action| {
            matches!(
                (self.focus, action),
                (Some(Action::Show(_)), Action::Show(_)) | (Some(Action::Mode(_)), Action::Mode(_))
            )
        });
        let mut choices: Vec<_> = group.collect();
        if reverse {
            choices.reverse();
        }
        let index = choices.iter().position(|a| Some(*a) == self.focus)?;
        Some(choices[(index + 1) % choices.len()])
    }
}

impl ForgeShell {
    pub(in crate::shell) fn show_sessions(&mut self, cx: &mut Context<Self>) {
        if self.team.location.path.as_os_str().is_empty() {
            self.change_chat_workspace();
        }
        self.team.more = false;
        self.team.meeting = None;
        self.open(Some(Sheet::LiveSessions));
        self.show_session_page(
            if self.team.location.session.is_some() {
                Page::Current
            } else {
                Page::Saved
            },
            cx,
        );
    }

    fn show_session_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.manager.navigate(page);
        if page == Page::Saved {
            self.list_sessions(cx);
        }
    }

    fn list_sessions(&mut self, cx: &mut Context<Self>) {
        let count = self.manager.saved.len() + 20;
        let request = self.manager.begin();
        self.session_db(
            cx,
            move |db| db.recent(count + 1),
            move |s, result, _| {
                if !s.manager.finish(request) {
                    return;
                }
                match result {
                    Ok(mut rows) => {
                        s.manager.more = rows.len() > count;
                        rows.truncate(count);
                        if s.manager.focus == Some(Action::More)
                            && let Some(first) = rows.get(s.manager.saved.len())
                        {
                            s.manager.scroll.scroll_to_item(s.manager.saved.len() + 1);
                            s.manager.focus(Some(Action::Pick(first.id)));
                        }
                        s.manager.saved = rows;
                    }
                    Err(e) => s.manager.error = e.to_string(),
                }
            },
        );
    }

    pub(super) fn prepare_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let m = &mut self.manager;
        for (input, label) in [
            (&mut m.name, "Choose a nickname"),
            (&mut m.title, "Name this session"),
        ] {
            input.get_or_insert_with(|| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(label)
                        .validate(|v, _| v.len() <= 512 && !v.contains("forge://"))
                })
            });
        }
        if let Some(file) = &mut m.file {
            file.prepare(window, cx);
        }
        if std::mem::take(&mut m.refocus) {
            if let Some(field) = m.focus.and_then(|a| m.field(a)) {
                field.update(cx, |v, cx| v.focus(window, cx));
            } else {
                self.focus_handle.focus(window, cx);
            }
        } else if let Some(field) = m.typing(window, cx) {
            m.focus = Some(field);
        }
    }

    pub(in crate::shell) fn session_tab(
        &mut self,
        reverse: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = &mut self.manager;
        if let Some(field) = m.typing(window, cx) {
            m.focus = Some(field);
        }
        m.cycle(reverse);
        cx.notify();
    }

    pub(in crate::shell) fn session_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = &mut self.manager;
        let typing = m.typing(window, cx);
        match key.key.as_str() {
            "escape" if m.file.is_some() && !m.busy && !m.transferring() => m.back(),
            "escape" if m.file.is_none() && m.selected.is_some() && !m.busy => {
                self.session_action(Action::Previous, cx)
            }
            "escape" => self.open(None),
            "tab" | "up" | "down" => {
                self.session_tab(key.modifiers.shift || key.key == "up", window, cx);
            }
            "left" | "right" if typing.is_none() => {
                let Some(action) = m.adjacent(key.key == "left") else {
                    return false;
                };
                self.session_action(action, cx);
                if matches!(action, Action::Show(_)) {
                    self.manager.focus(Some(action));
                }
            }
            "enter" => {
                if let Some(action) = m.handle_return(typing) {
                    self.session_action(action, cx);
                } else if typing == Some(Action::Name) {
                    // Never connect, share history or read the clipboard while
                    // finishing a name. Put focus on the actual consent button.
                    m.focus(Some(match m.page {
                        Page::Join if m.invitation.is_some() => Action::Join,
                        Page::Join => Action::Paste,
                        _ => Action::Open,
                    }));
                }
            }
            "space" if typing.is_none() => {
                if let Some(action) = m.focus {
                    self.session_action(action, cx);
                }
            }
            "pageup" | "pagedown" => {
                let mut offset = m.scroll.offset();
                let page = m.scroll.bounds().size.height * 0.85;
                offset.y = (offset.y + if key.key == "pageup" { page } else { -page })
                    .clamp(-m.scroll.max_offset().y, px(0.));
                m.scroll.set_offset(offset);
            }
            _ => return false,
        }
        true
    }

    fn session_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let m = &mut self.manager;
        if self.ui.sheet != Some(Sheet::LiveSessions)
            || !m.controls.borrow().iter().any(|(a, _)| *a == action)
        {
            return;
        }
        if !matches!(
            action,
            Action::Close
                | Action::Done
                | Action::Local
                | Action::Stop
                | Action::Show(_)
                | Action::Copy
        ) {
            if m.busy {
                return;
            }
            if self.team.sending && !m.transferring() {
                m.error = "A message is still saving. Try again in a moment.".into();
                return;
            }
        }
        m.error.clear();
        m.notice.clear();
        match action {
            Action::Close | Action::Done => self.open(None),
            Action::Create => self.show_session_page(Page::New, cx),
            Action::Resume => {
                if let Some(id) = self.team.location.session {
                    m.navigate(Page::Saved);
                    m.origin = Page::Current;
                    m.selected = Some((id, self.team.session.title.clone()));
                    m.mode = Some(Mode::Lan);
                    m.focus(Some(Action::Name));
                }
            }
            Action::Show(page) => self.show_session_page(page, cx),
            Action::Previous => {
                if let Some((id, _)) = m.selected.take()
                    && let Some(index) = m.saved.iter().position(|r| r.id == id)
                {
                    m.mode = None;
                    m.scroll = Default::default();
                    m.scroll.scroll_to_item(index + 1);
                    m.focus(Some(Action::Pick(id)));
                } else {
                    let origin = m.origin;
                    self.show_session_page(origin, cx);
                }
            }
            Action::Pick(id) => {
                m.selected = m
                    .saved
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| (id, r.title.clone()));
                m.scroll = Default::default();
                m.focus(Some(Action::Name));
            }
            Action::More => self.list_sessions(cx),
            Action::Mode(mode) => {
                m.mode = mode;
                m.focus(Some(action));
            }
            Action::Open | Action::Join => {
                let name = m.value(Action::Name, cx);
                if !valid_label(&name, 80) {
                    m.error = forge_live::Error::Name.to_string();
                    m.focus(Some(Action::Name));
                    return;
                }
                if action == Action::Join {
                    if let Some(review) = &m.invitation {
                        let id = review.invite.session();
                        let start = review.start();
                        self.open_session(id, name, Some(start), cx);
                    }
                } else if let Some(row) = &m.selected {
                    let id = row.0;
                    let start = m.mode.map(session::Start::Host);
                    self.open_session(id, name, start, cx);
                } else if m.page == Page::New {
                    let title = m.value(Action::Title, cx);
                    if !valid_label(&title, 120) {
                        m.error =
                            "Enter a session name of 1 to 120 bytes without control characters."
                                .into();
                        m.focus(Some(Action::Title));
                        return;
                    }
                    let mode = m.mode;
                    self.create_session(title, name, mode, cx);
                }
            }
            Action::Paste => self.paste_invite(cx),
            Action::Copy => self.copy_session_invite(cx),
            Action::Stop => {
                self.disconnect_session(cx);
                self.open(None);
            }
            Action::Local => self.change_chat_workspace(),
            Action::Import => m.file_form(FileOp::Archive(Archive::Import)),
            Action::Export => {
                if let Some(id) = m
                    .selected
                    .as_ref()
                    .map(|r| r.0)
                    .or(self.team.location.session)
                {
                    m.file_form(FileOp::Archive(Archive::Export(id)));
                }
            }
            Action::Back if m.transferring() => self.open(None),
            Action::Back => m.back(),
            Action::Browse => self.browse_file(cx),
            Action::Confirm => self.confirm_file(cx),
            Action::Path | Action::Title | Action::Name => m.focus(Some(action)),
        }
    }

    fn paste_invite(&mut self, cx: &mut Context<Self>) {
        self.manager.invitation = None;
        self.manager.focus(None);
        let request = self.manager.begin();
        let epoch = self.team.session.epoch;
        let clipboard = cx.read_from_clipboard_async();
        cx.spawn(async move |this, cx| {
            let invite = clipboard
                .await
                .ok()
                .flatten()
                .and_then(|item| item.text())
                .and_then(|text| Invite::parse(text.trim()).ok());
            let _ = this.update(cx, |s, cx| {
                if s.team.session.epoch != epoch || !s.manager.finish(request) {
                    return;
                }
                if let Some(invite) = invite {
                    s.inspect_invite(invite, cx, |s, invite, saved, _| {
                        s.manager.invitation = Some(Invitation { invite, saved });
                        s.manager.focus(Some(Action::Name));
                    });
                } else {
                    s.manager.error =
                        "No valid invite on the clipboard. Copy a fresh invite from the host."
                            .into();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn copy_session_invite(&mut self, cx: &mut Context<Self>) {
        if let Some(invite) = &self.team.session.invite {
            cx.write_to_clipboard(ClipboardItem::new_string(invite.expose()));
            self.team.copied_call = None;
            self.team.copied = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissed_and_replaced_operations_cannot_complete() {
        let mut manager = Manager::default();
        let pasted = manager.begin();
        manager.dismiss();
        let new = manager.begin();
        assert!(!manager.finish(pasted));
        assert!(manager.finish(new));
        assert!(!manager.finish(new));
        let create = manager.begin();
        manager.navigate(Page::Join);
        assert!(!manager.finish(create));
        assert!(!manager.busy);
    }

    #[test]
    fn labels_observe_byte_limits_and_reject_credentials_and_controls() {
        assert!(valid_label(&"é".repeat(40), 80));
        assert!(!valid_label(&"é".repeat(41), 80));
        assert!(valid_label(&"é".repeat(60), 120));
        assert!(!valid_label("name\u{202e}", 80));
        assert!(!valid_label("nick\nname", 80));
        assert!(!valid_label("forge://join/example", 120));
        assert!(!valid_label("", 80));
    }

    #[test]
    fn sheet_keyboard_cycle_is_scoped_to_visible_controls_and_wraps() {
        let mut manager = Manager::default();
        manager
            .controls
            .borrow_mut()
            .extend([(Action::Close, None), (Action::Paste, Some(0))]);
        manager.cycle(true);
        assert_eq!(manager.focus, Some(Action::Paste));
        manager.cycle(false);
        assert_eq!(manager.focus, Some(Action::Close));
        manager.navigate(Page::New);
        assert!(manager.controls.borrow().is_empty());
        assert_eq!(manager.focus, Some(Action::Title));
        assert_eq!(manager.mode, None);
    }

    #[test]
    fn finishing_a_name_never_hosts_or_joins_a_session() {
        let mut manager = Manager::default();
        manager.navigate(Page::New);
        assert_eq!(
            manager.handle_return(Some(Action::Title)),
            Some(Action::Name)
        );
        assert_eq!(
            manager.handle_return(Some(Action::Name)),
            Some(Action::Open)
        );
        for mode in [Mode::Lan, Mode::Internet] {
            manager.mode = Some(mode);
            assert_eq!(manager.handle_return(Some(Action::Name)), None);
        }
        manager.navigate(Page::Join);
        assert_eq!(manager.handle_return(Some(Action::Name)), None);
        manager.focus(Some(Action::Join));
        assert_eq!(manager.handle_return(None), Some(Action::Join));
    }

    #[test]
    fn arrow_keys_wrap_inside_the_selected_group() {
        let mut manager = Manager::default();
        let saved = Action::Show(Page::Saved);
        let join = Action::Show(Page::Join);
        let offline = Action::Mode(None);
        let lan = Action::Mode(Some(Mode::Lan));
        manager.controls.borrow_mut().extend(
            [saved, join, Action::Title, offline, lan, Action::Close].map(|action| (action, None)),
        );
        manager.focus(Some(saved));
        assert_eq!(manager.adjacent(true), Some(join));
        manager.focus(Some(lan));
        assert_eq!(manager.adjacent(false), Some(offline));
        manager.focus(Some(Action::Close));
        assert_eq!(manager.adjacent(false), None);
    }
}
