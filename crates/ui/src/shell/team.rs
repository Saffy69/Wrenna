//! Channel and thread drafts stay separate. Only an explicit send writes to
//! the selected folder. Session records never contain project references.
use super::*;
use forge_sessions::Call;
use gpui::{AppContext, ClipboardItem, Entity, PathPromptOptions, ScrollHandle};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;
mod manager;
pub(super) use manager::Manager;
mod records;
mod session;
mod view;
use records::*;

fn file_size(file: &forge_sessions::Attachment) -> String {
    let n = file.bytes.len();
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.1} KiB", n as f64 / 1024.),
        _ => format!("{:.1} MiB", n as f64 / 1_048_576.),
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Hash, Debug)]
struct Target {
    room: usize,
    parent: Option<Uuid>,
}

#[derive(Default)]
struct Draft {
    input: Option<Entity<TextareaState>>,
    reply_to: Option<Uuid>,
    files: Vec<PathBuf>,
    attachments: Vec<forge_sessions::Attachment>,
    insert: Option<String>,
    format: Option<(&'static str, &'static str)>,
}
impl Draft {
    fn has_content(&self, cx: &App) -> bool {
        self.reply_to.is_some() || self.insert.is_some() || self.format.is_some() || self.ready(cx)
    }
    fn ready(&self, cx: &App) -> bool {
        !self.files.is_empty()
            || !self.attachments.is_empty()
            || self
                .input
                .as_ref()
                .is_some_and(|i| !i.read(cx).value().trim().is_empty())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Picker {
    Mention,
    Emoji,
    Format,
    Attach,
}

#[derive(Default, Copy, Clone, PartialEq)]
enum Filter {
    #[default]
    All,
    Threads,
    Pinned,
}

/// A shared folder may be connected to more than one checkout. Drafts and
/// relative references always belong to the checkout that created them.
#[derive(Debug, Default, Clone, Hash, Eq, PartialEq)]
pub(super) struct Location {
    project: Option<Uuid>,
    path: PathBuf,
    shared: bool,
    archive: bool,
    session: Option<Uuid>,
}

impl Location {
    fn local(data: &std::path::Path, project: Option<Uuid>, sample: bool) -> Self {
        let base = data.join("team-local");
        let path = match project {
            _ if sample && !data.ends_with("example") => data.join("sierra-team"),
            _ if sample => base,
            Some(id) => base.join(id.to_string()),
            None => base.join("sample"),
        };
        Self {
            project,
            path,
            ..Default::default()
        }
    }
}
pub(super) type Parked = HashMap<Location, Team>;

#[derive(Default)]
pub(super) struct Team {
    room: usize,
    location: Location,
    session: session::Session,
    posts: Vec<Post>,
    pins: HashSet<Uuid>,
    drafts: HashMap<Target, Draft>,
    thread: Option<Uuid>,
    filter: Filter,
    person: Option<String>,
    focus: Option<Target>,
    error: String,
    search: Option<Entity<InputState>>,
    searching: bool,
    focus_search: bool,
    scroll: ScrollHandle,
    replies: ScrollHandle,
    meeting: Option<Call>,
    copied_call: Option<Call>,
    copied: bool,
    loaded: bool,
    pending: bool,
    sending: bool,
    unsent: HashMap<Target, Vec<Draft>>,
    sample: bool,
    has_archive: bool,
    picker: Option<(Target, Picker)>,
    reacting: Option<Uuid>,
    selection: usize,
    thread_menu: bool,
    focused: Option<Target>,
    highlighted: Option<Uuid>,
    timeline_highlight: Option<Uuid>,
    more: bool,
    timeline_end: Option<Uuid>,
    thread_end: Option<Uuid>,
    thumbnails: HashMap<PathBuf, Option<Arc<gpui::RenderImage>>>,
}
impl Team {
    pub fn has_activity(&self) -> bool {
        !self.session.activity.is_empty()
    }

    pub fn in_meeting(&self) -> bool {
        self.meeting.is_some()
    }
    pub fn animated_lobby(&self) -> bool {
        self.in_meeting() && self.location.session.is_none()
    }
    fn target(&self, parent: Option<Uuid>) -> Target {
        Target {
            room: self.room,
            parent,
        }
    }
    fn switch(&mut self, room: usize) {
        self.thread_menu = false;
        self.timeline_highlight = None;
        self.room = room;
        self.thread = None;
        self.meeting = None;
        self.reacting = None;
        self.picker = None;
        self.more = false;
        self.filter = Filter::All;
        self.person = None;
        self.close_search();
        self.focus = Some(self.target(None));
        self.scroll.scroll_to_bottom();
    }
    fn connect(&mut self, parked: &mut Parked, location: Location, sample: bool) {
        if self.location == location {
            return;
        }
        self.leave_session();
        let mut next = parked.remove(&location).unwrap_or_else(|| {
            let mut team = Self {
                location,
                sample,
                ..Default::default()
            };
            team.switch(if sample { 3 } else { 0 });
            if sample {
                team.posts = sierra(chrono::Local::now().timestamp_millis());
                team.show_thread(Some(SIERRA_ROOT));
            }
            team
        });
        next.session.epoch = Uuid::new_v4();
        next.focus = Some(next.preferred_composer());
        if !self.location.path.as_os_str().is_empty() {
            self.thumbnails.clear();
            self.meeting = None;
            self.more = false;
            self.reacting = None;
            self.picker = None;
            self.thread_menu = false;
            self.close_search();
            let old = std::mem::replace(self, next);
            parked.insert(old.location.clone(), old);
        } else {
            *self = next;
        }
    }
    // In-flight reads and writes can finish after switching away and back.
    fn at<'a>(&'a mut self, parked: &'a mut Parked, location: &Location) -> Option<&'a mut Self> {
        if &self.location == location {
            Some(self)
        } else {
            parked.get_mut(location)
        }
    }
    fn close_search(&mut self) {
        self.timeline_end = None;
        self.searching = false;
        self.search = None;
        self.focus_search = false;
        self.selection = 0;
    }
    fn visible(&self, target: Target) -> bool {
        self.room == target.room && (target.parent.is_none() || target.parent == self.thread)
    }
    fn preferred_composer(&self) -> Target {
        self.focused
            .filter(|target| self.visible(*target))
            .unwrap_or_else(|| self.target(self.thread))
    }
    fn original(&self, id: Uuid) -> Option<&Post> {
        self.posts
            .iter()
            .find(|p| p.room == self.room && p.id == id && p.timeline())
    }
    fn set_reply(&mut self, id: Option<Uuid>) {
        if self.location.archive || id.is_some_and(|id| self.original(id).is_none()) {
            return;
        }
        let target = self.target(None);
        self.drafts.entry(target).or_default().reply_to = id;
        self.timeline_highlight = None;
        self.picker = None;
        self.reacting = None;
        self.thread_menu = false;
        self.follow_timeline();
        self.focus = Some(target);
    }
    fn show_thread(&mut self, id: Option<Uuid>) {
        self.reacting = None;
        self.picker = None;
        self.thread_menu = false;
        self.thread = id;
        self.follow_timeline();
        self.latest(true);
        self.focus_search = id.is_none() && self.searching;
        self.focus = (!self.focus_search).then(|| self.target(id));
    }
    fn toggle_pin(&mut self, id: Uuid) {
        if !self.pins.remove(&id) {
            self.pins.insert(id);
        }
        self.thread_menu = false;
    }
    fn open_search(&mut self) {
        self.searching = true;
        self.timeline_highlight = None;
        self.show_thread(None);
        self.selection = 0;
        self.scroll.scroll_to_item(0);
    }
    fn toggle_picker(&mut self, target: Target, picker: Picker) {
        let new = (target, picker);
        self.reacting = None;
        self.picker = (self.picker != Some(new)).then_some(new);
        self.thread_menu = false;
        self.focus = Some(target);
    }
    fn restore_unsent(&mut self, target: Target, keep_current: bool) {
        if let Some(previous) = self.unsent.get_mut(&target)
            && let Some(original) = previous.pop()
        {
            if let Some(other) = self.drafts.insert(target, original)
                && keep_current
            {
                previous.insert(0, other);
            }
            if previous.is_empty() {
                self.unsent.remove(&target);
            }
            self.focus = Some(target);
        }
    }
    fn take_draft(&mut self, target: Target, reaction: Option<Reaction>) -> Option<Draft> {
        let mut original = None;
        if reaction.is_none() {
            original = self.drafts.remove(&target);
            self.restore_unsent(target, false);
            self.focus = Some(target);
            self.picker = None;
            if target.parent.is_none() {
                self.timeline_highlight = None;
                self.close_search();
                self.filter = Filter::All;
                self.person = None;
            }
        }
        self.reacting = None;
        original
    }
    fn members(&self) -> Vec<&str> {
        let mut people = Vec::new();
        if self.location.session.is_some() {
            people.extend(self.session.members.iter().map(|m| m.name.as_str()));
        }
        if self.sample {
            people.extend(["Maya", "Sahil", "Priya", "Aarushi"]);
        }
        self.message_authors(people)
    }

    fn message_authors<'a>(&'a self, mut people: Vec<&'a str>) -> Vec<&'a str> {
        for post in self.posts.iter().rev().filter(|p| p.room < DIRECT) {
            if !people.contains(&post.author.as_str()) {
                people.push(&post.author);
            }
            if people.len() >= 24 {
                break;
            }
        }
        people
    }
    fn author(&self) -> String {
        if self.location.session.is_some() {
            self.session.name.clone()
        } else if self.sample {
            "You".into()
        } else {
            std::env::var("USER")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Member".into())
                .chars()
                .take(20)
                .collect()
        }
    }
    fn insert(&mut self, target: Target, text: String) {
        self.drafts.entry(target).or_default().insert = Some(text);
        self.focus = Some(target);
        self.reacting = None;
        self.picker = None;
    }
    fn attach(&mut self, target: Target, root: &std::path::Path, path: &std::path::Path) {
        if self.location.session.is_some() {
            return;
        }
        let draft = self.drafts.entry(target).or_default();
        self.error.clear();
        // Windows pickers return ordinary drive paths while the project root
        // uses a verbatim prefix. Strip equivalent prefixes only for matching.
        #[cfg(windows)]
        let relative = dunce::simplified(path).strip_prefix(dunce::simplified(root));
        #[cfg(not(windows))]
        let relative = path.strip_prefix(root);
        if let Ok(relative) = relative
            && reference(relative)
            && editor::checked_file(root, relative).is_ok()
        {
            if !draft.files.iter().any(|p| p == relative) {
                if draft.files.len() == 4 {
                    self.error = "Attach up to four references per message.".into();
                } else {
                    draft.files.push(relative.to_owned());
                }
            }
        } else {
            self.error = "Choose a regular file inside the current project.".into();
        }
    }
    fn near_bottom(scroll: &ScrollHandle) -> bool {
        scroll.offset().y + scroll.max_offset().y <= px(2.)
    }
    // A quote or thread can shrink the timeline. Keep the newest message in
    // view without moving someone who's reading earlier messages.
    fn follow_timeline(&self) {
        if !self.searching
            && self.filter == Filter::All
            && self.person.is_none()
            && self.timeline_end.is_none()
            && self.timeline_highlight.is_none()
            && Self::near_bottom(&self.scroll)
        {
            self.scroll.scroll_to_bottom();
        }
    }
    fn follow_latest(&self) {
        self.follow_timeline();
        if self.thread.is_some()
            && self.thread_end.is_none()
            && self.highlighted.is_none()
            && Self::near_bottom(&self.replies)
        {
            self.replies.scroll_to_bottom();
        }
    }
    fn merge(&mut self, posts: Vec<Post>) {
        self.keep_reading_position();
        let mut known = self.posts.iter().map(|p| p.id).collect::<HashSet<_>>();
        self.posts.extend(
            posts
                .into_iter()
                .filter(|p| known.insert(p.id) && (p.room < DIRECT || self.sample)),
        );
        self.posts.sort_by_key(|p| (p.at, p.id));
    }
}

impl ForgeShell {
    fn draft_selection(&mut self, target: Target, cx: &mut Context<Self>) {
        let selection = self.workspace.current().and_then(|tab| {
            let code = tab.state.as_ref()?.read(cx).selected_text();
            (1..=7900)
                .contains(&code.len())
                .then(|| format!("\n```{}\n{}\n```\n", tab.name(), code))
        });
        if let Some(text) = selection {
            self.team.error.clear();
            self.team.insert(target, text)
        } else {
            self.team.error = "Select text in the editor first, up to 7,900 bytes.".into();
        }
    }
    pub(super) fn change_chat_workspace(&mut self) {
        if self.ui.sheet == Some(Sheet::LiveSessions) {
            self.open(None);
        }
        let sample = self.sierra_example();
        let location = {
            let core = self.core.lock();
            let project = self.workspace.project_id(&core).map(|id| id.0);
            Location::local(&core.paths().data_dir, project, sample)
        };
        self.team.connect(&mut self.parked_teams, location, sample);
    }
    fn open_chat_archive(&mut self) {
        if self.team.location.session.is_some() {
            return;
        }
        let location = Location {
            project: self.team.location.project,
            session: None,
            path: self.core.lock().paths().data_dir.join("team-local"),
            archive: true,
            shared: false,
        };
        self.team.connect(&mut self.parked_teams, location, false);
    }
    pub(super) fn sync_team(&mut self, cx: &mut Context<Self>) {
        if self.team.location.path.as_os_str().is_empty() {
            self.change_chat_workspace();
        }
        if self.team.location.session.is_some()
            || self.team.pending
            || (self.team.loaded && !self.team.location.shared)
        {
            return;
        }
        let location = self.team.location.clone();
        let archive = (!location.shared
            && !location.archive
            && !self.team.sample
            && location.project.is_some())
        .then(|| self.core.lock().paths().data_dir.clone())
        .filter(|path| !path.ends_with("example"))
        .map(|path| path.join("team-local"));
        let known = self.team.posts.iter().map(|p| p.id).collect::<HashSet<_>>();
        self.team.pending = true;
        cx.spawn(async move |this, cx| {
            let path = location.path.clone();
            let (result, has_archive) = cx
                .background_executor()
                .spawn(async move {
                    let has_archive = archive.is_some_and(|dir| has_history(&dir));
                    (history(&path, &known), has_archive)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let Some(t) = s.team.at(&mut s.parked_teams, &location) else {
                    return;
                };
                t.pending = false;
                t.has_archive = has_archive;
                let initial = !t.loaded;
                t.loaded = true;
                match result {
                    Ok(posts) if initial || !posts.is_empty() => {
                        if initial && t.sample {
                            let now = chrono::Local::now().timestamp_millis();
                            let end = posts.first().map_or(now, |p| now.min(p.at));
                            t.posts = sierra(end);
                        }
                        t.merge(posts);
                        t.follow_latest();
                        cx.notify();
                    }
                    Err(e) => {
                        t.error = e.to_string();
                        cx.notify()
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }
    fn pick_team(&mut self, cx: &mut Context<Self>) {
        if self.team.location.session.is_some() {
            return;
        }
        if self.team.location.shared || self.team.location.archive {
            self.change_chat_workspace();
            return;
        }
        let epoch = self.team.session.epoch;
        let location = self.team.location.clone();
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use shared chat folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let choice = dialog.await;
            let _ = this.update(cx, |s, cx| {
                if s.team.location != location || s.team.session.epoch != epoch {
                    return;
                }
                match choice {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        let shared = Location {
                            project: location.project,
                            path: paths[0].join("FORGE-chat"),
                            shared: true,
                            archive: false,
                            session: None,
                        };
                        s.team.connect(&mut s.parked_teams, shared, false)
                    }
                    Ok(Ok(_)) => return,
                    _ => s.team.error = "Could not open the folder picker".into(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn choose_reference(&mut self, target: Target, cx: &mut Context<Self>) {
        if self.team.location.session.is_some() {
            return;
        }
        let Some(root) = self.workspace.root.clone() else {
            self.team.error = "Open a project to attach a file reference.".into();
            return;
        };
        let location = self.team.location.clone();
        let Some(input) = self.team.drafts.get(&target).and_then(|d| d.input.clone()) else {
            return;
        };
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach project references".into()),
        });
        cx.spawn(async move |this, cx| {
            let choice = dialog.await;
            let _ = this.update(cx, |s, cx| {
                let Some(t) = s.team.at(&mut s.parked_teams, &location) else {
                    return;
                };
                // A completed send replaces the input entity. A late picker must
                // never attach to the next message, even in the same room.
                if t.drafts.get(&target).and_then(|d| d.input.as_ref()) != Some(&input) {
                    return;
                }
                match choice {
                    Ok(Ok(Some(paths))) => {
                        for path in paths {
                            t.attach(target, &root, &path);
                        }
                    }
                    Ok(Ok(None)) => return,
                    _ => t.error = "Could not open the file picker.".into(),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn send_team(&mut self, target: Target, reaction: Option<Reaction>, cx: &mut Context<Self>) {
        if self.team.sending
            || self.team.session.review.is_some()
            || !self.team.loaded
            || self.ui.sheet.is_some()
            || self.team.location.archive
            || !self.ui.chat_visible
            || target.room != self.team.room
            || (reaction.is_none() && !self.team.visible(target))
            || (target.room >= DIRECT && !self.team.sample)
            || target.parent.is_some_and(|id| {
                !self.team.posts.iter().any(|p| {
                    p.id == id
                        && p.room == target.room
                        && p.reaction.is_none()
                        && (reaction.is_some() || p.parent.is_none())
                })
            })
        {
            return;
        }
        let mut post = Post {
            id: Uuid::new_v4(),
            at: chrono::Local::now().timestamp_millis(),
            room: target.room,
            author: self.team.author(),
            parent: target.parent,
            reaction,
            ..Default::default()
        };
        if reaction.is_none() {
            let Some(draft) = self.team.drafts.get(&target) else {
                return;
            };
            if !draft.ready(cx) {
                return;
            }
            if let Some(id) = draft.reply_to {
                if target.parent.is_some() || self.team.original(id).is_none() {
                    self.team.error =
                        "Original message unavailable. Cancel the reply to send a new message."
                            .into();
                    cx.notify();
                    return;
                }
                post.reply_to = Some(id);
            }
            if let Some(input) = &draft.input {
                post.text = input.read(cx).value().trim().into()
            }
            if post.text.len() > 8192 {
                self.team.error = "Message exceeds 8 KiB".into();
                cx.notify();
                return;
            }
            post.files = draft.files.clone();
        }
        let original = self.team.take_draft(target, reaction);
        if self.team.location.session.is_some() {
            self.send_session(target, post, original, None, cx);
            return;
        }
        self.team.sending = true;
        let location = self.team.location.clone();
        let path = location.path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { append(&path, &post).map(|_| post) })
                .await;
            let _ = this.update(cx, |s, cx| {
                let Some(t) = s.team.at(&mut s.parked_teams, &location) else {
                    return;
                };
                t.sending = false;
                match result {
                    Ok(post) => {
                        t.merge(vec![post]);
                        if reaction.is_none() && t.visible(target) {
                            if target.parent.is_some() {
                                t.latest(true)
                            } else if !t.searching && t.filter == Filter::All {
                                t.latest(false)
                            }
                        }
                        t.error.clear();
                    }
                    Err(e) => {
                        t.error = format!("Could not send · {e}");
                        if let Some(draft) = original {
                            if t.drafts.get(&target).is_some_and(|d| d.has_content(cx)) {
                                t.unsent.entry(target).or_default().push(draft);
                            } else {
                                t.drafts.insert(target, draft);
                                if t.focused == Some(target) && t.visible(target) {
                                    t.focus = Some(target);
                                }
                            }
                        }
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn prepare_draft(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let d = self.team.drafts.entry(target).or_default();
        let input = d.input.get_or_insert_with(|| {
            let label = if target.parent.is_some() {
                "Add to thread".into()
            } else if target.room >= DIRECT {
                format!("Local note · {}", ROOMS[target.room])
            } else {
                format!("Message #{}", ROOMS[target.room].to_lowercase())
            };
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 4)
                    .submit_on_enter(true)
                    .placeholder(label)
            });
            cx.subscribe(&input, move |s, field, event: &InputEvent, cx| {
                if s.team.drafts.get(&target).and_then(|d| d.input.as_ref()) != Some(&field) {
                    return;
                }
                if matches!(event, InputEvent::PressEnter { shift: false, .. })
                    && s.ui.chat_visible
                    && s.team.visible(target)
                    && (target.parent.is_some()
                        || s.team.thread.is_none()
                        || s.ui.docks.available >= 796.)
                {
                    s.send_team(target, None, cx);
                }
                cx.notify()
            })
            .detach();
            input
        });
        if let Some(text) = d.insert.take() {
            input.update(cx, |v, cx| v.replace(text, window, cx));
        }
        if let Some((before, after)) = d.format.take() {
            input.update(cx, |v, cx| {
                let start = v.selected_range().start + before.len();
                let selection = v.selected_text().to_string();
                v.replace(format!("{before}{selection}{after}"), window, cx);
                v.set_selected_range(start..start + selection.len(), cx);
            });
        }
        if self.team.focus == Some(target) {
            input.update(cx, |v, cx| v.focus(window, cx));
            self.team.focus = None;
        }
    }
    pub(super) fn prepare_team(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.team.loaded {
            self.sync_team(cx)
        }
        if self.ui.sheet == Some(Sheet::LiveSessions) {
            self.prepare_sessions(window, cx);
        }
        if self.team.meeting.is_some() || self.ui.sheet.is_some() {
            return;
        }
        self.team.mark_viewed(self.ui.docks.available);
        if self.team.searching {
            let search = self.team.search.get_or_insert_with(|| {
                let input = cx
                    .new(|cx| InputState::new(window, cx).placeholder("Search this conversation"));
                cx.subscribe(&input, |s, field, event: &InputEvent, cx| {
                    if s.team.search.as_ref() != Some(&field) || !s.ui.chat_visible {
                        return;
                    }
                    match event {
                        InputEvent::Change => {
                            s.team.selection = 0;
                            s.team.scroll.scroll_to_item(0);
                            s.team.show_thread(None);
                        }
                        InputEvent::PressEnter { .. } => s.open_team_match(cx),
                        _ => {}
                    }
                    cx.notify()
                })
                .detach();
                input
            });
            if self.team.focus_search || (!self.ui.chat_visible && self.team.thread.is_none()) {
                search.update(cx, |s, cx| s.focus(window, cx));
                self.team.focus_search = false
            }
        } else if !self.ui.chat_visible && self.team.focus.is_none() {
            self.team.focus = Some(self.team.preferred_composer());
        }
        if self.team.location.archive {
            if self.team.focus.take().is_some() {
                self.focus_handle.focus(window, cx);
            }
            return;
        }
        let compact = self.team.thread.is_some() && self.ui.docks.available < 796.;
        if compact
            && (self.team.focus.is_some() || self.team.focused.is_none_or(|t| t.parent.is_none()))
        {
            self.team.focus = Some(self.team.target(self.team.thread))
        }
        if !compact {
            self.prepare_draft(self.team.target(None), window, cx);
        }
        if let Some(id) = self.team.thread {
            self.prepare_draft(self.team.target(Some(id)), window, cx)
        }
        self.team.focused = [self.team.target(None), self.team.target(self.team.thread)]
            .into_iter()
            .find(|t| {
                self.team
                    .drafts
                    .get(t)
                    .and_then(|d| d.input.as_ref())
                    .is_some_and(|i| i.read(cx).focus_handle(cx).is_focused(window))
            });
        self.team_thumbnails(cx);
    }
    fn team_thumbnails(&mut self, cx: &mut Context<Self>) {
        // Don't read files named by other participants just for rendering.
        if self.team.location.session.is_some()
            || self.team.location.shared
            || self.team.location.archive
            || self.team.thumbnails.len() >= 24
        {
            return;
        }
        let Some(root) = self.workspace.root.clone() else {
            return;
        };
        let files = self
            .team
            .posts
            .iter()
            .rev()
            .filter(|p| p.room == self.team.room)
            .flat_map(|p| p.files.iter())
            .filter(|p| {
                matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("png" | "jpg" | "jpeg" | "webp")
                )
            })
            .filter(|p| !self.team.thumbnails.contains_key(*p))
            .take(24 - self.team.thumbnails.len())
            .cloned()
            .collect::<HashSet<_>>();
        if files.is_empty() {
            return;
        }
        for f in &files {
            self.team.thumbnails.insert(f.clone(), None);
        }
        cx.spawn(async move |this, cx| {
            for file in files {
                let (folder, path) = (root.clone(), file.clone());
                let thumb = cx
                    .background_executor()
                    .spawn(
                        async move { images::thumbnail(editor::read_bytes(&folder, &path).ok()?) },
                    )
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if s.workspace.root.as_ref() == Some(&root)
                        && s.team.location.session.is_none()
                        && !s.team.location.shared
                        && !s.team.location.archive
                        && let Some(slot) = s.team.thumbnails.get_mut(&file)
                    {
                        *slot = thumb;
                        s.team.follow_latest();
                        cx.notify()
                    }
                });
            }
        })
        .detach();
    }
    fn meeting(&self, u: &Ui, call: Call, cx: &mut Context<Self>) -> Div {
        let video = !call.audio_only;
        let id = call.id;
        let tint = if video { u.violet() } else { u.status_success };
        col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(u.p(16.))
            .child(
                row()
                    .gap(u.p(18.))
                    .child(
                        div()
                            .w(u.p(72.))
                            .h(u.p(32.))
                            .child(tools::spark(3, self.ui.tick, tint)),
                    )
                    .child(u.tile(if video { "video" } else { "phone" }, 66., tint))
                    .child(div().w(u.p(72.)).h(u.p(32.)).child(tools::spark(
                        4,
                        self.ui.tick,
                        tint,
                    ))),
            )
            .child(u.sub(format!(
                "# {}    /    {}",
                ROOMS[self.team.room],
                &id.to_string()[..8]
            )))
            .child(
                u.label(
                    if video {
                        "Video meeting"
                    } else {
                        "Audio meeting"
                    },
                    24.,
                    u.text_primary,
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(u.sub("Jitsi Meet opens in your browser. Share the invite to bring others in."))
            .child(
                row()
                    .gap(u.p(10.))
                    .child(
                        u.hit("copy-link", cx, move |s, cx| s.copy_call(call, cx))
                            .p(u.p(13.))
                            .gap(u.p(8.))
                            .bg(u.bg_elevated)
                            .child(u.mark("copy", 17., tint))
                            .child(u.text(if self.team.copied_call == Some(call) {
                                "Invite copied"
                            } else {
                                "Copy invite"
                            })),
                    )
                    .child(
                        u.hit("join", cx, move |s, cx| s.join_call(call, cx))
                            .p(u.p(13.))
                            .gap(u.p(8.))
                            .bg(tint.opacity(0.18))
                            .child(u.mark("diagonal", 17., tint))
                            .child(u.text("Join in browser")),
                    ),
            )
            .child(
                u.hit("back-chat", cx, |s, _| s.team.meeting = None)
                    .p(u.p(8.))
                    .child(u.sub("Back to messages")),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parked_chat_receives_its_own_queued_work_even_after_a_return_trip() {
        let data = tempfile::tempdir().unwrap();
        let a = Location::local(data.path(), Some(Uuid::new_v4()), false);
        let b = Location::local(data.path(), Some(Uuid::new_v4()), false);
        let shared = Location {
            path: data.path().join("FORGE-chat"),
            shared: true,
            ..a.clone()
        };
        let mut active = Team::default();
        let mut parked = Parked::new();
        active.connect(&mut parked, a.clone(), false);
        let root = Uuid::new_v4();
        active.insert(active.target(Some(root)), "private reply draft".into());
        active.toggle_pin(root);
        active.pending = true;
        active.connect(&mut parked, shared.clone(), false);
        assert!(active.pins.is_empty() && active.drafts.is_empty());
        active.insert(active.target(None), "shared draft".into());
        active.sending = true;
        active.connect(&mut parked, b.clone(), false);
        assert!(active.pins.is_empty() && active.drafts.is_empty());
        let original = active.at(&mut parked, &a).unwrap();
        original.pending = false;
        original.merge(vec![Post {
            id: root,
            author: "member".into(),
            text: "local".into(),
            ..Default::default()
        }]);
        active.connect(&mut parked, a.clone(), false);
        assert!(!active.pending && active.pins.contains(&root));
        assert_eq!(active.posts[0].text, "local");
        active.set_reply(Some(root));
        active.focused = active.focus;
        active.connect(&mut parked, b.clone(), false);
        assert!(active.drafts.is_empty());
        active.connect(&mut parked, a, false);
        let main = active.target(None);
        assert_eq!(active.focus, Some(main));
        assert_eq!(active.drafts[&main].reply_to, Some(root));
        assert_eq!(
            active.drafts[&active.target(Some(root))].insert.as_deref(),
            Some("private reply draft")
        );
        let folder = active.at(&mut parked, &shared).unwrap();
        folder.sending = false;
        folder.merge(vec![Post {
            id: Uuid::new_v4(),
            author: "person".into(),
            text: "folder".into(),
            ..Default::default()
        }]);
        active.connect(&mut parked, shared.clone(), false);
        assert!(!active.sending);
        assert_eq!(active.posts[0].text, "folder");
        assert_eq!(
            active.drafts[&active.target(None)].insert.as_deref(),
            Some("shared draft")
        );
        active.connect(
            &mut parked,
            Location {
                project: b.project,
                ..shared
            },
            false,
        );
        assert!(active.drafts.is_empty() && active.posts.is_empty());
    }

    #[test]
    fn unsent_draft_and_new_input_are_recoverable_independently() {
        let mut t = Team::default();
        let target = t.target(None);
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        t.insert(target, "next draft".into());
        t.drafts.get_mut(&target).unwrap().reply_to = Some(second);
        t.unsent.insert(
            target,
            vec![Draft {
                insert: Some("failed".into()),
                reply_to: Some(first),
                ..Default::default()
            }],
        );
        t.restore_unsent(target, true);
        assert_eq!(t.drafts[&target].insert.as_deref(), Some("failed"));
        assert_eq!(t.drafts[&target].reply_to, Some(first));
        t.restore_unsent(target, false);
        assert_eq!(t.drafts[&target].insert.as_deref(), Some("next draft"));
        assert_eq!(t.drafts[&target].reply_to, Some(second));
        assert!(t.unsent.is_empty());
    }

    #[test]
    fn memory_sample_does_not_reuse_project_drafts_or_the_legacy_archive() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let disk = Location::local(data, Some(Uuid::new_v4()), false);
        let sample = Location::local(data, None, false);
        let legacy = data.join("team-local");
        let mut parked = Parked::default();
        let mut team = Team::default();
        team.connect(&mut parked, disk.clone(), false);
        let target = team.target(None);
        team.insert(target, "project draft".into());
        let post = Post {
            id: Uuid::new_v4(),
            author: "user".into(),
            text: "saved".into(),
            ..Default::default()
        };
        append(&disk.path, &post).unwrap();
        append(&legacy, &post).unwrap();
        team.connect(&mut parked, sample, false);
        assert!(team.drafts.is_empty());
        assert!(
            history(&team.location.path, &HashSet::new())
                .unwrap()
                .is_empty()
        );
        team.insert(target, "sample draft".into());
        team.connect(&mut parked, disk, false);
        assert_eq!(
            team.drafts[&target].insert.as_deref(),
            Some("project draft")
        );
    }

    #[test]
    fn local_sierra_and_shared_records_stay_separate_and_leave_files_untouched() {
        let data = tempfile::tempdir().unwrap();
        let root = data.path().canonicalize().unwrap();
        let project = root.join("Project");
        fs::create_dir(&project).unwrap();
        let file = project.join("note.md");
        fs::write(&file, "contents stay here").unwrap();
        let local = Location::local(&root, Some(Uuid::new_v4()), false);
        let second = Location::local(&root, Some(Uuid::new_v4()), false);
        let sample = Location::local(&root, Some(Uuid::new_v4()), true);
        let legacy = root.join("team-local");
        assert_eq!(sample.path, root.join("sierra-team"));
        assert_eq!(
            Location::local(&root.join("example"), Some(Uuid::new_v4()), true).path,
            root.join("example/team-local")
        );
        let mut t = Team::default();
        let target = t.target(None);
        t.attach(target, &project, &file);
        t.attach(target, &project, &file);
        t.attach(target, &project, &root.join("missing.md"));
        assert_eq!(t.drafts[&target].files, vec![PathBuf::from("note.md")]);
        assert!(!t.error.is_empty());
        let post = Post {
            id: Uuid::new_v4(),
            author: "user".into(),
            files: t.drafts[&target].files.clone(),
            ..Default::default()
        };
        append(&local.path, &post).unwrap();
        let folder = root.join("FORGE-chat");
        let mut shared = Team {
            location: Location {
                shared: true,
                path: folder.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(history(&folder, &HashSet::new()).unwrap().is_empty());
        let reaction = Post {
            id: Uuid::new_v4(),
            parent: Some(post.id),
            author: "person".into(),
            reaction: Some(Reaction::Like),
            ..Default::default()
        };
        append(&folder, &reaction).unwrap();
        append(&folder, &post).unwrap();
        let sample_dm = Post {
            id: Uuid::new_v4(),
            room: DIRECT,
            ..post.clone()
        };
        append(&folder, &sample_dm).unwrap();
        shared.merge(history(&folder, &HashSet::new()).unwrap());
        assert_eq!(shared.posts.len(), 2);
        assert!(shared.posts.iter().all(|p| p.room < DIRECT));
        assert!(history(&sample.path, &HashSet::new()).unwrap().is_empty());
        assert!(history(&second.path, &HashSet::new()).unwrap().is_empty());
        assert_eq!(
            history(&local.path, &HashSet::new()).unwrap(),
            vec![post.clone()]
        );
        assert!(!has_history(&legacy));
        append(&legacy, &post).unwrap();
        assert!(has_history(&legacy));
        assert_eq!(
            history(&legacy, &HashSet::new()).unwrap(),
            vec![post.clone()]
        );
        assert!(
            !fs::read_to_string(folder.join(format!("{}.json", post.id)))
                .unwrap()
                .contains("contents stay here")
        );
        assert_eq!(fs::read_to_string(file).unwrap(), "contents stay here");
    }

    #[cfg(unix)]
    #[test]
    fn referenced_files_and_shared_directories_must_not_be_symlinks() {
        use std::os::unix::fs::symlink;
        let data = tempfile::tempdir().unwrap();
        let root = data.path().canonicalize().unwrap();
        fs::write(root.join("real"), "source").unwrap();
        symlink(root.join("real"), root.join("link")).unwrap();
        let mut t = Team::default();
        t.attach(t.target(None), &root, &root.join("link"));
        assert!(t.drafts[&t.target(None)].files.is_empty());
        let shared = root.join("FORGE-chat");
        symlink(&root, &shared).unwrap();
        assert!(
            append(
                &shared,
                &Post {
                    id: Uuid::new_v4(),
                    author: "sample".into(),
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(history(&shared, &HashSet::new()).is_err());
        assert!(!has_history(&root));
    }

    #[test]
    fn folder_chat_accepts_picker_paths_and_writes_portable_references() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("Project");
        fs::create_dir_all(root.join("src")).unwrap();
        let relative = PathBuf::from("src").join("雪.rs");
        let file = root.join(&relative);
        fs::write(&file, "local only").unwrap();
        #[cfg(windows)]
        let picked = dunce::simplified(&file);
        #[cfg(not(windows))]
        let picked = file.as_path();
        let mut team = Team::default();
        let target = team.target(None);
        team.attach(target, &root, picked);
        assert!(team.error.is_empty());
        team.attach(target, &root, &file);
        team.attach(target, &root, &temp.path().join("outside.rs"));
        assert!(!team.error.is_empty());
        assert_eq!(team.drafts[&target].files, vec![relative]);
        let post = Post {
            id: Uuid::new_v4(),
            author: "Member".into(),
            files: team.drafts[&target].files.clone(),
            ..Default::default()
        };
        let folder = temp.path().join("FORGE-chat");
        append(&folder, &post).unwrap();
        let json = fs::read(folder.join(format!("{}.json", post.id))).unwrap();
        let json = serde_json::from_slice::<serde_json::Value>(&json).unwrap();
        assert_eq!(json["files"][0], "src/雪.rs");
        assert_eq!(history(&folder, &HashSet::new()).unwrap(), vec![post]);
    }
}
