//! Language servers for the open project. Wrenna uses the ones that are
//! already installed, and starts them only after the user allows it for this
//! project, because most of them run code from the project, such as build
//! scripts. Syntax checks and local suggestions keep working without them.
mod config;
mod providers;
mod refactor;
mod store;
mod suggest;
mod view;
mod watch;

use super::*;
use config::{Kind, Setup};
use editor::{Surface, Tab};
use forge_lsp::{Answer, Change, Event, Features, Hue, Server, Spec};
use gpui_component::{
    ActiveTheme,
    highlighter::Diagnostic as Mark,
    input::{
        EditorState, InputEditsEvent, RopeExt, TextDecoration, TextDecorationCollection,
        default_context_menu,
    },
    native_menu::NativeMenu,
};
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};
use store::{Row, Store, counts};
use uuid::Uuid;

const SYNC_DELAY: Duration = Duration::from_millis(150);
/// Colours are worth less than an answer, so they wait for a longer pause.
const COLOR_DELAY: Duration = Duration::from_millis(400);
/// Servers don't announce that they're done with an edit. This long without
/// any traffic or background work counts as done.
const QUIET: Duration = Duration::from_millis(1200);
const AGENT_WAIT: Duration = Duration::from_secs(20);
const AGENT_ITEMS: usize = 100;

#[derive(Default, PartialEq, Eq)]
enum State {
    /// Not started, or turned off.
    #[default]
    Stopped,
    Starting,
    Running,
    Failed(String),
}

pub(super) enum Checked {
    Waiting,
    Done(String),
}

#[derive(Default)]
struct Syntax {
    revision: u64,
    stamp: u64,
    marks: Vec<Mark>,
}

/// The server for one language.
struct Host {
    kind: Kind,
    setup: Setup,
    state: State,
    /// Differs for every start, so that events and answers from a server
    /// that has been replaced can be told apart.
    session: u64,
    server: Option<Server>,
    version: Option<String>,
    features: Features,
    /// The project loaded at least once, so silence means "no problems".
    loaded: bool,
    settled: bool,
    work: Option<String>,
    healthy: bool,
    note: Option<String>,
    activity: Option<Instant>,
    last_file: Option<PathBuf>,
}

/// What an editor currently gets from its server.
struct Link {
    session: u64,
    colors: TextDecorationCollection,
    coloring: Option<gpui::Task<()>>,
    /// The colours and hints are out of date, but nobody sees them yet.
    stale: bool,
}

#[derive(Default)]
pub(super) struct Language {
    /// The user's answer for this project. Loaded once a server is useful.
    allowed: Option<bool>,
    hosts: Vec<Host>,
    sessions: u64,
    store: Store,
    /// Edits waiting for a pause in typing, by tab and revision.
    scheduled: HashMap<Uuid, u64>,
    links: HashMap<Uuid, Link>,
    /// The theme that the colours were made for.
    theme: String,
    /// Whether the window was active in the last frame.
    focused: bool,
    disk: Option<Arc<watch::Files>>,
    scan: Option<gpui::Task<()>>,
    suggestions: suggest::Suggestions,
    /// Belongs to the suggestion that was accepted last.
    import: Option<gpui::Task<()>>,
    /// The rename, search or fix that is waiting for the server.
    request: Option<gpui::Task<()>>,
    rename: Option<refactor::Target>,
    review: Option<refactor::Review>,
    syntax: HashMap<Uuid, Syntax>,
    /// The text revision and results that each editor currently shows.
    applied: HashMap<Uuid, (u64, u64)>,
    rows: Vec<Row>,
    rows_for: Option<(u64, Option<Uuid>, bool, bool)>,
    errors: usize,
    warnings: usize,
    scroll: gpui::UniformListScrollHandle,
}

/// The language of a file that a server could take care of.
fn served(tab: &Tab) -> Option<Kind> {
    let source = (!tab.scratch || tab.outside) && matches!(tab.surface, Surface::Text);
    source.then(|| Kind::of(&tab.path)).flatten()
}

impl Host {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            setup: Setup::Unneeded,
            state: State::Stopped,
            session: 0,
            server: None,
            version: None,
            features: Features::default(),
            loaded: false,
            settled: false,
            work: None,
            healthy: true,
            note: None,
            activity: None,
            last_file: None,
        }
    }

    fn active(&self) -> bool {
        matches!(self.state, State::Starting | State::Running)
    }

    fn busy(&self) -> bool {
        self.active() && (self.work.is_some() || (self.healthy && !self.loaded))
    }

    /// Nothing is running and the last edit has had time to be checked.
    fn quiet(&self) -> bool {
        self.state == State::Running
            && (self.loaded || !self.healthy)
            && self.settled
            && self.work.is_none()
            && self.activity.is_none_or(|at| at.elapsed() >= QUIET)
    }

    fn forget_results(&mut self) {
        self.loaded = false;
        self.settled = false;
        self.healthy = true;
        self.work = None;
    }

    fn stop(&mut self) {
        self.server = None;
        self.version = None;
        self.note = None;
        self.state = State::Stopped;
        self.forget_results();
    }

    fn start(
        &mut self,
        root: &Path,
        session: u64,
        runtime: &tokio::runtime::Handle,
    ) -> Option<tokio::sync::mpsc::UnboundedReceiver<Event>> {
        let Setup::Ready(launch) = &self.setup else {
            return None;
        };
        let mut env = vec![
            ("FORGE_AI_API_KEY".into(), None),
            // A project can pin a toolchain. Never download one for it.
            ("RUSTUP_AUTO_INSTALL".into(), Some("0".into())),
            ("GOTOOLCHAIN".into(), Some("local".into())),
        ];
        // A compiler from the project needs Node, which isn't next to it.
        let beside = if launch.program.starts_with(root) {
            project_tools::language_server(root, "node")
        } else {
            Some(launch.program.clone())
        };
        if let Some(path) = beside.and_then(|tool| project_tools::tool_path(root, &tool)) {
            env.push(("PATH".into(), Some(path)));
        }
        // Canonical Windows paths have a prefix that many tools can't read.
        #[cfg(windows)]
        let root = dunce::simplified(root);
        let spec = Spec {
            program: launch.program.clone(),
            args: launch.args.iter().map(Into::into).collect(),
            env,
            root: root.to_owned(),
            options: launch.options.clone(),
            settings: launch.settings.clone(),
            pull: launch.pull,
            watched: launch.watched,
            restart_delay: Duration::from_secs(1),
        };
        self.stop();
        self.state = State::Starting;
        self.activity = Some(Instant::now());
        self.session = session;
        let (server, events) = Server::start(runtime, spec);
        self.server = Some(server);
        Some(events)
    }
}

impl Language {
    fn host(&self, kind: Kind) -> Option<&Host> {
        self.hosts.iter().find(|host| host.kind == kind)
    }

    fn host_mut(&mut self, kind: Kind) -> Option<&mut Host> {
        self.hosts.iter_mut().find(|host| host.kind == kind)
    }

    /// The server for a file, once it has loaded enough to take questions.
    fn running(&self, tab: &Tab) -> Option<&Host> {
        let host = self.host(served(tab)?)?;
        (host.state == State::Running).then_some(host)
    }

    fn active(&self) -> bool {
        self.hosts.iter().any(Host::active)
    }

    /// Whether the server's results replace the syntax check for this file.
    fn covers(&self, tab: &Tab) -> bool {
        self.running(tab)
            .is_some_and(|host| host.loaded || self.store.has_results(&tab.path))
            && self.store.is_open(&tab.path)
    }

    /// Called for every edit of a buffer, before the next frame.
    pub fn edited(&mut self, tab: &Tab, event: &InputEditsEvent) {
        self.store.edited(tab.id, tab.revision, event);
    }

    /// Results of the built-in syntax check for the text at this revision.
    pub fn set_syntax(&mut self, tab: &Tab, marks: Vec<Mark>) {
        let stamp = self.store.stamp();
        let revision = tab.revision;
        self.syntax.insert(
            tab.id,
            Syntax {
                revision,
                stamp,
                marks,
            },
        );
    }

    /// Forget what a sheet was about.
    pub fn close_sheet(&mut self) {
        self.rename = None;
        self.review = None;
    }

    /// The component's menu, with the commands that it doesn't have.
    pub fn context_menu(
        &self,
        tab: &Tab,
        state: &gpui::Entity<EditorState>,
    ) -> Option<impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static> {
        let features = &self.running(tab)?.features;
        let (references, rename) = (features.references, features.rename && !tab.outside);
        let state = state.downgrade();
        Some(move |menu: NativeMenu, _: &mut Window, cx: &mut App| {
            let menu = menu
                .menu_with_disabled("Find References", !references, Box::new(FindReferences))
                .menu_with_disabled("Rename Symbol", !rename, Box::new(RenameSymbol));
            match state.upgrade() {
                Some(state) => {
                    default_context_menu(menu, state.read(cx).context_menu_capabilities())
                }
                None => menu,
            }
        })
    }

    /// The text changed in a way that no suggestion can follow.
    pub fn drop_suggestions(&mut self) {
        self.suggestions = Default::default();
    }

    /// The editor component drops its marks when the language changes.
    pub fn marks_dropped(&mut self, tab: Uuid) {
        self.applied.remove(&tab);
    }
}

impl ForgeShell {
    /// Match the servers and the editors to the open tabs. This runs on every
    /// frame, so each step returns early when nothing changed.
    pub(super) fn prepare_language(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Another program may have changed files in the meantime.
        let focused = window.is_window_active();
        if std::mem::replace(&mut self.language.focused, focused) != focused && focused {
            self.scan_disk(cx);
        }
        self.track_documents(cx);
        self.start_servers(cx);
        self.sync_documents(cx);
        self.link_editors(cx);
        self.show_marks(cx);
        self.refresh_problems();
    }

    fn track_documents(&mut self, cx: &mut Context<Self>) {
        if self.workspace.root.is_none() {
            return;
        }
        let tabs = &self.workspace.tabs;
        let lang = &mut self.language;
        for path in lang.store.retain(|id, path| {
            tabs.iter()
                .any(|t| t.id == id && t.path == path && served(t).is_some())
        }) {
            let host = Kind::of(&path).and_then(|kind| lang.host(kind));
            if let Some(server) = host.and_then(|host| host.server.as_ref()) {
                server.close(path);
            }
        }
        lang.syntax.retain(|id, _| tabs.iter().any(|t| t.id == *id));
        lang.links.retain(|id, _| tabs.iter().any(|t| t.id == *id));
        lang.applied
            .retain(|id, _| tabs.iter().any(|t| t.id == *id));
        let mut opened = vec![];
        for tab in tabs {
            let Some(kind) = served(tab) else {
                continue;
            };
            if !tab.dirty {
                lang.store.clean(tab.id);
            }
            if let Some(state) = &tab.state
                && !lang.store.contains(tab.id)
            {
                let text = state.read(cx).text().clone();
                let saved = tab.saved.clone().unwrap_or_else(|| text.clone());
                lang.store
                    .open(tab.id, tab.path.clone(), tab.revision, text, saved);
                if lang.host(kind).is_none() {
                    lang.hosts.push(Host::new(kind));
                }
                let host = lang.host_mut(kind).expect("just added");
                if !tab.outside {
                    host.last_file = Some(tab.path.clone());
                }
                if !matches!(host.setup, Setup::Ready(_)) {
                    opened.push(kind);
                }
            }
        }
        for kind in opened {
            self.find_server(kind);
        }
    }

    fn find_server(&mut self, kind: Kind) {
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        let tabs = self.workspace.tabs.iter();
        let files: Vec<_> = tabs
            .filter(|tab| !tab.outside && served(tab) == Some(kind))
            .map(|tab| tab.path.as_path())
            .collect();
        let setup = kind.find(&root, &files);
        if setup != Setup::Unneeded && self.language.allowed.is_none() {
            let core = self.core.lock();
            let saved = self.workspace.project_id(&core);
            match saved.map(|id| core.language_choice(id)) {
                Some(Ok(choice)) => self.language.allowed = choice,
                Some(Err(error)) => {
                    tracing::warn!(%error, "Could not load the language support setting");
                }
                None => {}
            }
        }
        if let Some(host) = self.language.host_mut(kind) {
            host.setup = setup;
        }
    }

    fn start_servers(&mut self, cx: &mut Context<Self>) {
        let lang = &mut self.language;
        let Some(root) = self.workspace.root.as_deref() else {
            return;
        };
        if lang.allowed != Some(true) {
            return;
        }
        for host in &mut lang.hosts {
            if host.state != State::Stopped || !matches!(host.setup, Setup::Ready(_)) {
                continue;
            }
            lang.sessions += 1;
            let Some(mut events) = host.start(root, lang.sessions, &self.runtime.handle()) else {
                continue;
            };
            let (kind, session) = (host.kind, host.session);
            lang.store.unsent(kind);
            cx.spawn(async move |this, cx| {
                while let Some(event) = events.recv().await {
                    let current =
                        this.update(cx, |s, cx| s.language_event(kind, session, event, cx));
                    if !current.unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    /// Returns whether this server is still the current one.
    fn language_event(
        &mut self,
        kind: Kind,
        session: u64,
        event: Event,
        cx: &mut Context<Self>,
    ) -> bool {
        let lang = &mut self.language;
        let hosts = &mut lang.hosts;
        let Some(host) = hosts.iter_mut().find(|host| host.session == session) else {
            return false;
        };
        host.activity = Some(Instant::now());
        match event {
            Event::Ready { version, features } => {
                host.version = version;
                host.features = features;
                host.state = State::Running;
                host.note = None;
                // Only rust-analyzer says when it's done loading.
                host.settled = kind != Kind::Rust;
                // Changes from now on are compared with this.
                if lang.disk.is_none() {
                    self.scan_disk(cx);
                }
            }
            Event::Stale => self.refresh_editors(Some(kind), cx),
            Event::Working(work) => host.work = work,
            Event::Health {
                ok,
                settled,
                message,
            } => {
                host.healthy = ok;
                host.note = message;
                host.settled = settled;
                host.loaded |= settled && ok;
            }
            Event::Diagnostics { path, items } => {
                host.loaded |= kind != Kind::Rust;
                lang.store.publish(kind, path, items);
            }
            Event::Restarting { reason } => {
                tracing::warn!(%reason, server = kind.server(), "Language server stopped and will restart");
                host.forget_results();
                host.state = State::Starting;
                host.note = Some(reason);
                lang.store.clear_results(kind);
            }
            Event::Failed { reason } => {
                tracing::warn!(%reason, server = kind.server(), "Language server failed");
                // The version tells a crash from a server that never started.
                let version = host.version.take();
                host.stop();
                host.version = version;
                host.state = State::Failed(reason);
                lang.store.clear_results(kind);
                lang.store.unsent(kind);
            }
        }
        cx.notify();
        true
    }

    /// Send the current text of a tab, if its server has an older one.
    fn send_text(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = &self.workspace.tabs[index];
        let lang = &mut self.language;
        let Some(sent) = lang.store.sent_revision(tab.id) else {
            return;
        };
        let (Some(state), Some((kind, language))) = (&tab.state, Kind::named(&tab.path)) else {
            return;
        };
        if sent == Some(tab.revision) {
            return;
        }
        let text = state.read(cx).text();
        let (id, revision) = (tab.id, tab.revision);
        let host = lang.hosts.iter_mut().find(|host| host.kind == kind);
        if let Some(host) = host
            && let Some(server) = &host.server
            && let Some(path) = lang.store.sent(id, revision, text)
        {
            server.update(path, language, text.to_string());
            host.activity = Some(Instant::now());
            lang.scheduled.remove(&id);
            self.color_soon(index, cx);
        }
    }

    fn sync_documents(&mut self, cx: &mut Context<Self>) {
        let written = std::mem::take(&mut self.workspace.written);
        let refreshed = std::mem::take(&mut self.workspace.refreshed);
        if self.language.hosts.iter().all(|host| host.server.is_none()) {
            return;
        }
        for index in 0..self.workspace.tabs.len() {
            let tab = &self.workspace.tabs[index];
            let lang = &mut self.language;
            let first = match lang.store.sent_revision(tab.id) {
                Some(Some(sent)) if sent == tab.revision => continue,
                Some(sent) => sent.is_none(),
                None => continue,
            };
            // A save has to follow the text that was saved.
            if first || written.contains(&tab.path) {
                self.send_text(index, cx);
            } else if lang.scheduled.get(&tab.id) != Some(&tab.revision) {
                let (id, revision) = (tab.id, tab.revision);
                lang.scheduled.insert(id, revision);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SYNC_DELAY).await;
                    let _ = this.update(cx, |s, cx| {
                        // Otherwise it was sent early, or there's a newer edit.
                        if s.language.scheduled.get(&id) == Some(&revision)
                            && let Some(i) = s.workspace.tabs.iter().position(|t| t.id == id)
                        {
                            s.send_text(i, cx);
                        }
                    });
                })
                .detach();
            }
        }
        if written.is_empty() && !refreshed {
            return;
        }
        let lang = &mut self.language;
        let mut scan = false;
        for host in &mut lang.hosts {
            let (Some(server), Setup::Ready(launch)) = (&host.server, &host.setup) else {
                continue;
            };
            let mut saved: Vec<_> = written.iter().filter(|p| host.kind.reads(p)).collect();
            if launch.watched {
                scan |= refreshed;
                let known = lang.disk.as_deref();
                let changes = saved.iter().map(|path| {
                    let new = known.is_some_and(|files| !files.contains(path));
                    let change = if new {
                        Change::Created
                    } else {
                        Change::Changed
                    };
                    (path.to_path_buf(), change)
                });
                server.changed(changes.collect());
            }
            if host.kind == Kind::Rust {
                // rust-analyzer watches nothing until it has loaded the project,
                // and ignores saves of files it doesn't know. Start over instead.
                if !host.healthy && !host.loaded && (refreshed || !saved.is_empty()) {
                    host.stop();
                    lang.store.clear_results(Kind::Rust);
                    lang.store.unsent(Kind::Rust);
                    continue;
                }
                // Git, a task or the agent changed files. The server notices those
                // by itself, but only a save makes it run Cargo again.
                if saved.is_empty() && refreshed {
                    saved.extend(&host.last_file);
                }
            }
            for path in saved {
                server.saved(path.clone());
                host.activity = Some(Instant::now());
            }
        }
        if scan {
            self.scan_disk(cx);
        }
    }

    /// Tell the servers what changed on disk since the last time. A newer
    /// scan replaces one that is still running, and finds the same changes.
    fn scan_disk(&mut self, cx: &mut Context<Self>) {
        let mut packages = vec![];
        let mut watched = false;
        for host in &self.language.hosts {
            if let (Setup::Ready(launch), Some(_)) = (&host.setup, &host.server) {
                packages.extend(launch.packages.iter().cloned());
                watched |= launch.watched;
            }
        }
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        if !watched && packages.is_empty() {
            return;
        }
        let before = self.language.disk.clone();
        self.language.scan = Some(cx.spawn(async move |this, cx| {
            let work = async move {
                let files = watch::Files::scan(&root, &packages);
                let changes = before.as_ref().map(|before| before.changes(&files));
                (files, changes.unwrap_or_default())
            };
            let (files, changes) = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |s, cx| s.disk_changed(files, &changes, cx));
        }));
    }

    fn disk_changed(
        &mut self,
        files: watch::Files,
        changes: &[(PathBuf, Change)],
        cx: &mut Context<Self>,
    ) {
        let lang = &mut self.language;
        let before = lang.disk.replace(Arc::new(files));
        let (Some(before), Some(now)) = (before, &lang.disk) else {
            return;
        };
        let mut restart = vec![];
        for host in &mut lang.hosts {
            let (Some(server), Setup::Ready(launch)) = (&host.server, &host.setup) else {
                continue;
            };
            if before.reinstalled(now, &launch.packages) {
                restart.push(host.kind);
            } else if launch.watched {
                let mine = changes.iter().filter(|(path, _)| host.kind.reads(path));
                let mine: Vec<_> = mine.cloned().collect();
                if !mine.is_empty() {
                    host.activity = Some(Instant::now());
                    server.changed(mine);
                }
            }
        }
        for kind in restart {
            self.find_server(kind);
            self.restart_server(kind, cx);
        }
    }

    /// Ask the server for this tab about its current text.
    fn ask<T>(
        &mut self,
        id: Uuid,
        question: impl FnOnce(&Server, PathBuf) -> Answer<T>,
        cx: &mut Context<Self>,
    ) -> Option<Answer<T>> {
        let index = self.workspace.tabs.iter().position(|t| t.id == id)?;
        self.send_text(index, cx);
        let tab = &self.workspace.tabs[index];
        let server = self.language.running(tab)?.server.as_ref()?;
        Some(question(server, tab.path.clone()))
    }

    /// Give each editor what its server offers, and take it away with it.
    fn link_editors(&mut self, cx: &mut Context<Self>) {
        let theme = &cx.theme().highlight_theme.name;
        if self.language.theme != *theme {
            self.language.theme.clone_from(theme);
            for index in 0..self.workspace.tabs.len() {
                self.color_soon(index, cx);
            }
        }
        for index in 0..self.workspace.tabs.len() {
            let tab = &self.workspace.tabs[index];
            let Some(state) = &tab.state else {
                continue;
            };
            let host = self.language.running(tab);
            let session = host.map_or(0, |host| host.session);
            let linked = self.language.links.get(&tab.id);
            if linked.map_or(0, |link| link.session) == session {
                if self.workspace.visible(index)
                    && let Some(link) = self.language.links.get_mut(&tab.id)
                    && std::mem::take(&mut link.stale)
                {
                    state.update(cx, |v, cx| v.refresh(cx));
                    self.color_soon(index, cx);
                }
                continue;
            }
            let features = host.map(|host| host.features.clone()).unwrap_or_default();
            let shell = cx.weak_entity();
            let colors = linked.map(|link| link.colors.clone());
            let colors = state.update(cx, |v, cx| {
                providers::install(v, shell, tab.id, &features);
                v.refresh(cx);
                colors.unwrap_or_else(|| v.create_decorations_collection(vec![], cx))
            });
            if session == 0 {
                colors.clear(cx);
            }
            let link = Link {
                session,
                colors,
                coloring: None,
                stale: false,
            };
            self.language.links.insert(tab.id, link);
            self.color_soon(index, cx);
        }
    }

    /// Ask again for everything that is drawn into the text.
    fn refresh_editors(&mut self, kind: Option<Kind>, cx: &mut Context<Self>) {
        for tab in &self.workspace.tabs {
            if let Some(link) = self.language.links.get_mut(&tab.id)
                && let Some(own) = served(tab)
                && kind.is_none_or(|kind| kind == own)
            {
                // The next frame takes care of those that are visible.
                link.stale = true;
            }
        }
        cx.notify();
    }

    /// Replaces an earlier request for the same tab. The colours that are
    /// already there move with the text until the new ones arrive.
    fn color_soon(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = &self.workspace.tabs[index];
        let lang = &mut self.language;
        if !lang.running(tab).is_some_and(|host| host.features.colors) {
            return;
        }
        let (id, revision) = (tab.id, tab.revision);
        let Some(link) = lang.links.get_mut(&id) else {
            return;
        };
        link.stale = !self.workspace.visible(index);
        if link.stale {
            link.coloring = None;
            return;
        }
        link.coloring = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COLOR_DELAY).await;
            let asked = this.update(cx, |s, cx| {
                let tab = s.workspace.tabs.iter().find(|t| t.id == id)?;
                let state = tab.state.as_ref().filter(|_| tab.revision == revision)?;
                let text = state.read(cx).text().clone();
                let scheme = &cx.theme().highlight_theme.style.syntax;
                let styles = [
                    (Hue::Type, scheme.style("type")?),
                    (Hue::Function, scheme.style("function")?),
                    (Hue::Constant, scheme.style("constant")?),
                    (Hue::Variable, scheme.style("variable")?),
                    (Hue::Property, scheme.style("property")?),
                ];
                let answer = s.ask(id, |server, path| server.colors(path), cx)?;
                Some((text, styles, answer))
            });
            let Ok(Some((text, styles, answer))) = asked else {
                return;
            };
            let Ok(found) = answer.await else {
                return;
            };
            let work = async move {
                let style = |hue| styles.iter().find(|(known, _)| *known == hue).unwrap().1;
                let colors = found.into_iter().map(|(range, hue)| {
                    let start = text.position_to_offset(&range.start);
                    let end = text.position_to_offset(&range.end);
                    TextDecoration::new(start..end, style(hue))
                });
                colors.collect::<Vec<_>>()
            };
            let colors = cx.background_executor().spawn(work).await;
            let _ = this.update(cx, |s, cx| {
                let tab = s.workspace.tabs.iter().find(|t| t.id == id);
                if tab.is_some_and(|tab| tab.revision == revision)
                    && let Some(link) = s.language.links.get(&id)
                {
                    link.colors.set(colors, cx);
                }
            });
        }));
    }

    /// The editor forgets its marks on every edit, so they're put back here.
    fn show_marks(&mut self, cx: &mut Context<Self>) {
        let lang = &mut self.language;
        for tab in &self.workspace.tabs {
            let Some(state) = &tab.state else {
                continue;
            };
            let server = lang.covers(tab);
            let syntax = lang
                .syntax
                .get(&tab.id)
                .filter(|s| !server && s.revision == tab.revision);
            let stamp = if server {
                lang.store.results_stamp(&tab.path)
            } else {
                syntax.map_or(0, |s| s.stamp)
            };
            let key = (tab.revision, stamp);
            if lang.applied.insert(tab.id, key) == Some(key) {
                continue;
            }
            let marks = match syntax {
                Some(syntax) => syntax.marks.clone(),
                None if server => lang.store.marks(&tab.path, state.read(cx).text()),
                None => vec![],
            };
            set_marks(state, marks, cx);
        }
    }

    fn refresh_problems(&mut self) {
        let tab = self.workspace.current();
        let covered = tab.is_some_and(|t| self.language.covers(t));
        let key = Some((
            self.language.store.latest(),
            tab.map(|t| t.id),
            covered,
            self.ui.outline.pending,
        ));
        if self.language.rows_for == key {
            return;
        }
        let mut rows = Vec::new();
        let syntax = self.ui.outline.problems().count();
        if let Some(tab) = tab.filter(|_| !covered && syntax > 0) {
            rows.push(Row::File {
                path: tab.path.clone(),
                errors: syntax,
                warnings: 0,
            });
            rows.extend(
                self.ui
                    .outline
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| entry.problem)
                    .map(|(index, _)| Row::Syntax(index)),
            );
        }
        let lang = &mut self.language;
        // Without a server there's one file at most, which needs no heading.
        if !lang.active() {
            rows.retain(|row| !matches!(row, Row::File { .. }));
        }
        let (errors, warnings) = lang.store.rows(&mut rows);
        lang.errors = errors + if covered { 0 } else { syntax };
        lang.warnings = warnings;
        lang.rows = rows;
        lang.rows_for = key;
    }

    /// The number of problems for the Problems tab.
    pub(super) fn problem_count(&self) -> usize {
        self.language.errors + self.language.warnings
    }

    fn allow_language(&mut self, allowed: bool, cx: &mut Context<Self>) {
        let result = {
            let core = self.core.lock();
            match self.workspace.project_id(&core) {
                Some(id) => core.set_language_choice(id, allowed),
                None => Ok(()),
            }
        };
        if let Err(error) = result {
            // It still applies until the project is closed.
            self.file_error(format!("Could not remember this choice: {error}"));
        }
        self.language.allowed = Some(allowed);
        self.restart_servers(cx);
    }

    /// Stop a server. The next frame starts it again if it's allowed.
    fn restart_server(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let lang = &mut self.language;
        if let Some(host) = lang.host_mut(kind) {
            host.stop();
            lang.store.clear_results(kind);
            lang.store.unsent(kind);
        }
        cx.notify();
    }

    /// Something may have been installed in the meantime.
    fn restart_servers(&mut self, cx: &mut Context<Self>) {
        let kinds: Vec<_> = self.language.hosts.iter().map(|host| host.kind).collect();
        for kind in kinds {
            self.find_server(kind);
            self.restart_server(kind, cx);
        }
    }

    /// Diagnostics for the assistant. `None` means the syntax check of the
    /// active file is all there is.
    pub(super) fn agent_diagnostics(
        &self,
        waited: Duration,
        visible: impl Fn(&Path) -> bool,
    ) -> Option<Checked> {
        let lang = &self.language;
        if !lang.active() {
            return None;
        }
        // A change from the assistant's last step may not have been sent yet.
        let active = || lang.hosts.iter().filter(|host| host.active());
        let quiet = active().all(Host::quiet)
            && active().all(|host| lang.store.synced(host.kind))
            && lang.scan.as_ref().is_none_or(|scan| scan.is_ready())
            && !self.workspace.refreshed
            && self.workspace.written.is_empty();
        if !quiet && waited < AGENT_WAIT {
            return Some(Checked::Waiting);
        }
        let mut text = lang.store.report(AGENT_ITEMS, visible);
        for host in active() {
            if !host.healthy
                && let Some(note) = &host.note
            {
                let server = host.kind.server();
                text.insert_str(0, &format!("{server} could not load the project: {note}\n"));
            } else if !host.kind.whole_project() {
                let name = host.kind.name();
                text.push_str(&format!(
                    "\n{name} files are only checked while they're open."
                ));
            }
        }
        if !quiet {
            text.insert_str(
                0,
                "Still checking the project. These results may be incomplete.\n",
            );
        }
        Some(Checked::Done(text))
    }
}

fn set_marks(state: &gpui::Entity<EditorState>, marks: Vec<Mark>, cx: &mut Context<ForgeShell>) {
    state.update(cx, |v, cx| {
        let text = v.text().clone();
        if let Some(set) = v.diagnostics_mut() {
            if set.is_empty() && marks.is_empty() {
                return;
            }
            set.reset(&text);
            set.extend(marks);
            cx.notify();
        }
    });
}
