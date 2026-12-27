//! A window-local account. Project and collaboration identities are independent.
mod activity;
mod github;
mod view;

use super::*;
use activity::History;
use forge_app_core::github::{self as api, GitHubError, Source};
use gpui::{ClipboardItem, ScrollHandle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Page {
    #[default]
    Workspace,
    GitHub,
    Lookup,
    Setup,
    Account,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Request {
    Code,
    Authorize,
    Lookup,
    Refresh,
    Restore,
}

struct Prompt {
    code: String,
    expires: Instant,
    copied: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Storage {
    Save,
    Restore,
    Forget,
}

struct Snapshot {
    data: api::Profile,
    avatar: Option<Arc<gpui::RenderImage>>,
    session: Option<api::Session>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Close,
    Back,
    Show(Page),
    Status,
    About,
    Settings,
    Projects,
    Project(usize),
    Tab(usize),
    AllTabs,
    Input,
    Submit,
    SignIn,
    AppSettings,
    Cancel,
    Verify,
    Copy,
    Save,
    Restore,
    Forget,
    SignOut,
    Refresh,
    OpenProfile,
    DismissPreview,
    History(History),
    Event(usize),
    Repo(usize),
}

struct Control {
    action: Action,
    bounds: Rc<Cell<gpui::Bounds<Pixels>>>,
}

#[derive(Default)]
pub(super) struct Profile {
    page: Page,
    back: Page,
    snapshot: Option<Snapshot>,
    retired: Vec<Arc<gpui::RenderImage>>,
    store: api::SessionStore,
    saved: bool,
    storage: Option<Storage>,
    forget_after_save: bool,
    storage_notice: Option<&'static str>,
    removal_failed: bool,
    error: Option<GitHubError>,
    request: Option<Request>,
    generation: u64,
    token: Option<api::CancellationToken>,
    prompt: Option<Prompt>,
    history: History,
    scroll: ScrollHandle,
    controls: RefCell<Vec<Control>>,
    selected: Option<Action>,
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Profile {
    fn signed_in(&self) -> Option<&Snapshot> {
        self.snapshot
            .as_ref()
            .filter(|s| s.data.source == Source::SignedIn && s.session.is_some())
    }

    fn replace(&mut self, snapshot: Option<Snapshot>) {
        if let Some(old) = self.snapshot.take().and_then(|s| s.avatar) {
            self.retired.push(old);
        }
        self.snapshot = snapshot;
    }

    fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(token) = self.token.take() {
            token.cancel();
        }
        self.request = None;
        self.prompt = None;
    }

    fn navigate(&mut self, page: Page) {
        self.cancel();
        if !self.removal_failed {
            self.storage_notice = None;
        }
        if matches!(self.page, Page::Workspace | Page::GitHub) {
            self.back = self.page;
        }
        if page == Page::Workspace && self.signed_in().is_none() {
            self.replace(None);
        }
        self.page = page;
        self.error = None;
        self.selected = None;
        self.history = History::default();
        self.scroll = ScrollHandle::new();
    }

    pub(super) fn reset(&mut self) {
        self.navigate(if self.signed_in().is_some() {
            Page::GitHub
        } else {
            Page::Workspace
        });
        self.controls.borrow_mut().clear();
    }

    pub(super) fn placeholder(&self) -> Option<&'static str> {
        if self.request.is_some() {
            return None;
        }
        match self.page {
            Page::Lookup => Some("GitHub username"),
            Page::Setup => Some("Public client ID"),
            _ => None,
        }
    }

    fn cycle(&mut self, reverse: bool) -> Option<Action> {
        let controls = self.controls.borrow();
        let n = controls.len();
        if n == 0 {
            return None;
        }
        let index = controls
            .iter()
            .position(|c| self.selected == Some(c.action))
            .map_or(if reverse { n - 1 } else { 0 }, |i| {
                (i + if reverse { n - 1 } else { 1 }) % n
            });
        let control = &controls[index];
        self.selected = Some(control.action);
        let b = control.bounds.get();
        if b.size.height > px(0.) {
            let viewport = self.scroll.bounds();
            let mut offset = self.scroll.offset();
            let margin = px(6.);
            let delta = (viewport.top() - b.top() + margin).max(px(0.))
                + (viewport.bottom() - b.bottom() - margin).min(px(0.));
            offset.y = (offset.y + delta).clamp(-self.scroll.max_offset().y, px(0.));
            self.scroll.set_offset(offset);
        }
        self.selected
    }
}

impl ForgeShell {
    pub(super) fn release_profile_images(&mut self, window: &mut Window) {
        for old in self.profile.retired.drain(..) {
            let _ = window.drop_image(old);
        }
    }

    fn profile_page(&mut self, page: Page) {
        self.ui.field = None;
        self.ui.draft.clear();
        self.profile.navigate(page);
    }

    pub(super) fn profile_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let field = self.ui.field.as_ref().map(|f| f.read(cx).focus_handle(cx));
        let typing = field.as_ref().is_some_and(|f| f.is_focused(window));
        let p = &mut self.profile;
        match key.key.as_str() {
            "escape" => {
                if p.request.is_some() {
                    self.profile_action(Action::Cancel, cx);
                } else if matches!(p.page, Page::Lookup | Page::Setup | Page::Account) {
                    self.profile_action(Action::Back, cx);
                } else {
                    self.open(None);
                }
            }
            "tab" | "up" | "down" => {
                if typing {
                    p.selected = Some(Action::Input);
                }
                if p.cycle(key.modifiers.shift || key.key == "up") == Some(Action::Input) {
                    if let Some(field) = field {
                        field.focus(window, cx);
                    }
                    p.scroll.set_offset(Default::default());
                } else {
                    self.focus_handle.focus(window, cx);
                }
            }
            "enter" if typing => self.profile_action(Action::Submit, cx),
            "enter" | "space" if !typing => {
                let active = p
                    .selected
                    .filter(|action| p.controls.borrow().iter().any(|c| c.action == *action));
                if let Some(action) = active {
                    self.profile_action(action, cx);
                }
            }
            "pageup" | "pagedown" | "home" | "end" if !typing => {
                p.selected = None;
                let scroll = &p.scroll;
                let page = scroll.bounds().size.height * 0.88;
                let mut offset = scroll.offset();
                let bottom = -scroll.max_offset().y;
                offset.y = match key.key.as_str() {
                    "pageup" => offset.y + page,
                    "pagedown" => offset.y - page,
                    "home" => px(0.),
                    _ => bottom,
                }
                .clamp(bottom, px(0.));
                scroll.set_offset(offset);
            }
            _ => return false,
        }
        true
    }

    fn profile_action(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.ui.sheet != Some(Sheet::Profile) {
            return;
        }
        let p = &mut self.profile;
        p.selected = None;
        match action {
            Action::Close => self.open(None),
            Action::Back => {
                let page = p.back;
                self.profile_page(page);
            }
            Action::Show(page) => self.profile_page(page),
            Action::Status => self.ui.offline = !self.ui.offline,
            Action::About => self.open(Some(Sheet::Pro)),
            Action::Settings => self.run_command("env.settings", cx),
            Action::Projects => self.open(Some(Sheet::Projects)),
            Action::Project(i) => {
                let path = self
                    .core
                    .lock()
                    .recent_workspaces()
                    .get(i)
                    .map(|w| w.root_path.clone());
                if let Some(path) = path {
                    if self.workspace.root.as_ref() == Some(&path) {
                        self.run_command("env.editor", cx);
                    } else {
                        self.load_workspace(path, cx);
                    }
                }
            }
            Action::AllTabs => self.open(Some(Sheet::Tabs)),
            Action::Tab(i) => {
                self.workspace.select_tab(i);
                self.run_command("env.editor", cx);
            }
            Action::Input => (),
            Action::Submit => {
                if let Some(field) = &self.ui.field {
                    let text = field.read(cx).text().to_string();
                    match p.page {
                        Page::Lookup => self.lookup_github(text, cx),
                        Page::Setup => self.start_device_flow(text, cx),
                        _ => (),
                    }
                }
            }
            Action::AppSettings => cx.open_url("https://github.com/settings/developers"),
            Action::SignIn => {
                if let Some(id) = api::configured_client_id() {
                    self.profile_page(Page::GitHub);
                    self.start_device_flow(id, cx);
                } else {
                    self.profile_page(Page::Setup);
                }
            }
            Action::Cancel => {
                let page = p.page;
                self.profile_page(page);
            }
            Action::Verify => {
                if p.prompt
                    .as_ref()
                    .is_some_and(|c| c.expires > Instant::now())
                {
                    cx.open_url(api::VERIFICATION_URL);
                }
            }
            Action::Copy => {
                if let Some(prompt) = &mut p.prompt
                    && prompt.expires > Instant::now()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(prompt.code.clone()));
                    prompt.copied = true;
                }
            }
            Action::Save => self.change_saved_login(Storage::Save, cx),
            Action::Forget => self.change_saved_login(Storage::Forget, cx),
            Action::Restore => self.restore_github(cx),
            Action::SignOut => self.sign_out(cx),
            Action::Refresh => self.refresh_github(cx),
            Action::DismissPreview => {
                if p.signed_in().is_none() {
                    self.profile_page(Page::Workspace);
                }
            }
            Action::History(history) => p.history = history,
            Action::OpenProfile | Action::Event(_) | Action::Repo(_) => {
                if let Some(profile) = p.snapshot.as_ref().map(|s| &s.data) {
                    let url = match action {
                        Action::Event(i) => profile
                            .events
                            .as_ref()
                            .ok()
                            .and_then(|e| e.get(i))
                            .map(|e| e.url.clone()),
                        Action::Repo(i) => profile
                            .repositories
                            .as_ref()
                            .ok()
                            .and_then(|r| r.get(i))
                            .map(|r| r.url.clone()),
                        _ => Some(profile.url()),
                    };
                    if let Some(url) = url {
                        cx.open_url(&url);
                    }
                }
            }
        }
    }
}
