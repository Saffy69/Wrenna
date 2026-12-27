//! Bridge between the Team view, the local session database and a disposable
//! Tokio connection. All callbacks are scoped to one visit and connection.
//! Only explicit user actions can start a supervisor or release an invite.
use super::*;
use forge_live::{Event, Invite, Live, Member, Mode, Profile, Publisher};
use forge_sessions::{Attachment, Error, Post as Record, Snapshot, Store};
use tokio::{sync::mpsc, task::AbortHandle};

#[derive(Default, PartialEq, Eq, Copy, Clone)]
pub(super) enum Status {
    #[default]
    Offline,
    Connecting,
    Hosting,
    Joined,
    Disconnected,
    Cancelled,
    Failed,
}

struct Connection(AbortHandle);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A new composer can be edited while waiting for durable acceptance. Keep
/// the original entity AND the immutable wire record, even on disconnect.
pub(super) struct Review {
    pub target: Target,
    pub post: Arc<Record>,
    draft: Option<Draft>,
}

#[derive(Default)]
pub(super) struct Session {
    pub epoch: Uuid,
    pub title: String,
    pub name: String,
    pub participant: Option<Uuid>,
    pub members: Vec<Member>,
    pub status: Status,
    pub mode: Option<Mode>,
    pub invite: Option<Invite>,
    pub review: Option<Review>,
    pub files: HashMap<Uuid, Arc<[Attachment]>>,
    pub calls: HashMap<Uuid, Call>,
    // A reload may already be in flight when the event arrives. Match IDs
    // against durable snapshots, never a history diff or the sender's clock.
    received: HashSet<Uuid>,
    pub activity: HashMap<Target, Uuid>,
    dirty: bool,
    connection: Option<Connection>,
    publisher: Option<Publisher>,
}

impl Session {
    pub fn label(&self) -> String {
        let mode = if self.mode == Some(Mode::Internet) {
            "Internet"
        } else {
            "LAN"
        };
        match self.status {
            Status::Offline => "Saved session · Offline".into(),
            Status::Connecting => format!("Connecting · {mode}"),
            Status::Hosting => format!("Hosting · {mode} · {} online", self.members.len()),
            Status::Joined => format!("Live · {mode} · {} online", self.members.len()),
            Status::Disconnected => "Disconnected · Offline".into(),
            Status::Cancelled => "Connection cancelled".into(),
            Status::Failed => "Connection failed".into(),
        }
    }

    pub fn connected(&self) -> bool {
        self.connection.is_some()
    }

    fn reset(&mut self, status: Status) {
        self.epoch = Uuid::new_v4();
        self.connection = None;
        self.publisher = None;
        self.invite = None;
        self.mode = None;
        self.members.clear();
        self.received.clear();
        self.activity.clear();
        self.status = status;
        self.dirty = false;
    }
}

struct History {
    title: String,
    participant: Uuid,
    posts: Vec<Post>,
    files: HashMap<Uuid, Arc<[Attachment]>>,
    calls: HashMap<Uuid, Call>,
    reconciled: Option<Uuid>,
}

impl History {
    fn new(snapshot: Snapshot, participant: Uuid, review: Option<&Record>) -> Self {
        let mut history = Self {
            title: snapshot.title,
            participant,
            posts: Vec::with_capacity(snapshot.posts.len()),
            files: HashMap::new(),
            calls: HashMap::new(),
            reconciled: None,
        };
        for p in snapshot.posts {
            if review == Some(&p) {
                history.reconciled = Some(p.id);
            }
            if !p.files.is_empty() {
                history.files.insert(p.id, p.files.into());
            }
            if let Some(call) = p.call {
                history.calls.insert(p.id, call);
            }
            history.posts.push(Post {
                id: p.id,
                at: p.at,
                author: p.author,
                participant: Some(p.participant),
                room: p.room,
                text: p.text,
                quote: p.quote,
                parent: p.parent,
                reply_to: p.reply_to,
                reaction: p.reaction,
                // Session filenames never enter the project path machinery.
                files: Vec::new(),
            });
        }
        history
    }
}

impl Team {
    fn stop_session(&mut self, status: Status) {
        // A live send loses its acknowledgement channel on disconnect. An
        // offline write still has a worker and must settle even while parked.
        if self.session.connected() {
            self.sending = false;
        }
        self.session.reset(status);
        if self.location.session.is_some() {
            self.pending = false;
            self.loaded = false;
            self.copied = false;
        }
    }

    pub(super) fn leave_session(&mut self) {
        self.stop_session(Status::Offline);
        if self.location.session.is_some() {
            self.posts.clear();
            self.session.files.clear();
            self.session.calls.clear();
            self.session.participant = None;
            self.error.clear();
        }
    }

    fn settle(&mut self, id: Uuid, error: Option<String>) {
        let Some(review) = self.session.review.as_ref().filter(|r| r.post.id == id) else {
            return;
        };
        self.sending = false;
        if let Some(error) = error {
            self.error = error;
            return;
        }
        let target = review.target;
        if review.post.reaction.is_none() && self.visible(target) {
            if target.parent.is_some() {
                self.latest(true);
            } else if !self.searching && self.filter == Filter::All {
                self.latest(false);
            }
        }
        self.session.review = None;
        self.error.clear();
    }

    pub(super) fn edit_review(&mut self, cx: &App) {
        if self.sending || !self.loaded {
            return;
        }
        if let Some(Review {
            target,
            draft: Some(mut draft),
            post,
        }) = self.session.review.take()
        {
            draft.attachments = Arc::unwrap_or_clone(post).files;
            let keep = self.drafts.get(&target).is_some_and(|d| d.has_content(cx));
            self.unsent.entry(target).or_default().push(draft);
            self.switch(target.room);
            self.show_thread(target.parent);
            self.restore_unsent(target, keep);
        }
        self.error.clear();
    }

    fn apply_history(&mut self, history: History) {
        if self.session.status == Status::Cancelled {
            self.session.status = Status::Offline;
        }
        self.session.title = history.title;
        self.session.participant = Some(history.participant);
        if !self.session.received.is_empty() {
            for post in &history.posts {
                if self.session.received.remove(&post.id)
                    && post.participant != self.session.participant
                    && post.reaction.is_none()
                {
                    self.session.activity.insert(
                        Target {
                            room: post.room,
                            parent: post.parent,
                        },
                        post.id,
                    );
                }
            }
        }
        self.keep_reading_position();
        self.posts = history.posts;
        self.session.files = history.files;
        self.session.calls = history.calls;
        self.loaded = true;
        if !self.sending
            && let Some(id) = history.reconciled
        {
            self.settle(id, None);
        }
        self.follow_latest();
    }
}

pub(super) enum Start {
    Host(Mode),
    Join { invite: Invite, share: Option<Uuid> },
}

impl ForgeShell {
    fn session_profile(&self) -> Profile {
        Profile {
            data_dir: self.core.lock().paths().data_dir.clone(),
            project: self.team.location.project,
        }
    }

    /// Run database work on a worker, ignoring late results, including those
    /// from a previous visit to the very same session in the same project.
    pub(super) fn session_db<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&mut Store) -> forge_sessions::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, forge_sessions::Result<T>, &mut Context<Self>) + 'static,
    ) {
        let profile = self.session_profile();
        let epoch = self.team.session.epoch;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { work(&mut Store::open(profile.data_dir, profile.project)?) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.team.session.epoch == epoch {
                    done(s, result, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn create_session(
        &mut self,
        title: String,
        name: String,
        mode: Option<Mode>,
        cx: &mut Context<Self>,
    ) {
        if self.manager.busy || self.team.session.connected() || self.team.sending {
            return;
        }
        let request = self.manager.begin();
        self.session_db(
            cx,
            move |db| db.create(title),
            move |s, result, cx| {
                if !s.manager.finish(request) {
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        s.open_session(snapshot.id, name, mode.map(Start::Host), cx);
                        s.team.session.title = snapshot.title;
                    }
                    Err(e) => s.manager.error = e.to_string(),
                }
            },
        );
    }

    /// Check before presenting a consent prompt. The engine checks again
    /// against the exact session ID immediately before making its offer.
    pub(super) fn inspect_invite(
        &mut self,
        invite: Invite,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Invite, Option<String>, &mut Context<Self>) + 'static,
    ) {
        if self.team.session.connected() || self.manager.busy || self.team.sending {
            return;
        }
        let request = self.manager.begin();
        let id = invite.session();
        self.session_db(
            cx,
            move |db| match db.participant(id) {
                Ok(_) => db.load(id).map(|session| Some(session.title)),
                Err(Error::Missing) => Ok(None),
                Err(e) => Err(e),
            },
            move |s, result, cx| {
                if !s.manager.finish(request) {
                    return;
                }
                match result {
                    Ok(title) => done(s, invite, title, cx),
                    Err(e) => s.manager.error = e.to_string(),
                }
            },
        );
    }

    pub(super) fn open_session(
        &mut self,
        id: Uuid,
        name: String,
        start: Option<Start>,
        cx: &mut Context<Self>,
    ) {
        if self.team.session.connected() || self.team.sending || self.manager.busy {
            return;
        }
        if let Some(Start::Join { invite, share }) = &start
            && (invite.session() != id || share.is_some_and(|share| share != id))
        {
            self.team.error = forge_live::Error::Consent.to_string();
            return;
        }
        let profile = self.session_profile();
        let location = Location {
            project: profile.project,
            path: profile.data_dir.clone(),
            session: Some(id),
            ..Default::default()
        };
        // Don't offer or host a snapshot that may omit an offline addition
        // still committing from the previous visit.
        if self.parked_teams.get(&location).is_some_and(|t| t.sending) {
            self.manager.error = "A message is still saving. Try again in a moment.".into();
            return;
        }
        self.open(None);
        self.ui.sheet_origin = None;
        self.team.connect(&mut self.parked_teams, location, false);
        self.team.stop_session(Status::Offline);
        self.team.error.clear();
        self.team.more = false;
        self.team.session.name = name.clone();
        self.team.focus = Some(self.team.preferred_composer());
        let Some(start) = start else {
            self.reload_session(cx);
            return;
        };
        let session = &mut self.team.session;
        session.status = Status::Connecting;
        session.mode = Some(match &start {
            Start::Host(mode) => *mode,
            Start::Join { invite, .. } => invite.mode(),
        });
        let epoch = session.epoch;
        let (tx, mut rx) = mpsc::channel(64);
        let token = self.runtime.child_token();
        let task = self.runtime.spawn(async move {
            let mut live = match start {
                Start::Host(mode) => Live::host(profile, id, mode, name),
                Start::Join { invite, share } => Live::join(profile, invite, name, share),
            };
            loop {
                let event = tokio::select! {
                    _ = token.cancelled() => break,
                    event = live.next() => event,
                };
                let terminal = event.is_err();
                if tx.send(event).await.is_err() || terminal {
                    break;
                }
            }
        });
        session.connection = Some(Connection(task.abort_handle()));
        cx.spawn(async move |this, cx| {
            loop {
                let event = rx.recv().await.unwrap_or(Err(forge_live::Error::Closed));
                let terminal = event.is_err();
                let active = this.update(cx, |s, cx| {
                    if s.team.session.epoch != epoch {
                        return false;
                    }
                    s.session_event(event, cx);
                    cx.notify();
                    true
                });
                if terminal || !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn session_event(&mut self, event: forge_live::Result<Event>, cx: &mut Context<Self>) {
        let session = &mut self.team.session;
        match event {
            Ok(Event::Ready {
                me,
                members,
                invite,
                publisher,
            }) => {
                session.status = if invite.is_some() {
                    Status::Hosting
                } else {
                    Status::Joined
                };
                session.participant = Some(me.id);
                session.members = members;
                session.invite = invite;
                session.publisher = Some(publisher);
            }
            Ok(Event::Changed) => {}
            Ok(Event::Received(id)) => {
                session.received.insert(id);
            }
            Ok(Event::Accepted(id)) => self.team.settle(id, None),
            Ok(Event::Rejected(id, error)) => {
                self.team.settle(id, Some(error.to_string()));
                return;
            }
            Ok(Event::Presence(members)) => {
                session.members = members;
                return;
            }
            Err(e) => {
                let status = if session.status == Status::Connecting {
                    Status::Failed
                } else {
                    Status::Disconnected
                };
                self.team.stop_session(status);
                self.team.error = e.to_string();
            }
        }
        self.reload_session(cx);
    }

    pub(super) fn disconnect_session(&mut self, cx: &mut Context<Self>) {
        if self.team.session.connected() {
            let status = if self.team.session.status == Status::Connecting {
                Status::Cancelled
            } else {
                Status::Offline
            };
            self.team.stop_session(status);
            self.team.error.clear();
            self.reload_session(cx);
        }
    }

    pub(super) fn reload_session(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.team.location.session else {
            return;
        };
        if self.team.pending {
            self.team.session.dirty = true;
            return;
        }
        self.team.pending = true;
        let review = self.team.session.review.as_ref().map(|r| r.post.clone());
        self.session_db(
            cx,
            move |db| {
                Ok(History::new(
                    db.load(id)?,
                    db.participant(id)?,
                    review.as_deref(),
                ))
            },
            |s, result, cx| {
                s.team.pending = false;
                match result {
                    Ok(history) => s.team.apply_history(history),
                    Err(Error::Missing)
                        if s.team.session.status == Status::Cancelled
                            || !s.team.error.is_empty() => {}
                    Err(e) => s.team.error = e.to_string(),
                }
                if std::mem::take(&mut s.team.session.dirty) {
                    s.reload_session(cx);
                }
            },
        );
    }

    pub(super) fn send_session(
        &mut self,
        target: Target,
        post: Post,
        mut draft: Option<Draft>,
        call: Option<Call>,
        cx: &mut Context<Self>,
    ) {
        let session = &mut self.team.session;
        let record = Record {
            id: post.id,
            at: post.at,
            participant: session.participant.unwrap_or_default(),
            author: session.name.clone(),
            room: target.room,
            text: post.text,
            quote: post.quote,
            parent: target.parent,
            reply_to: post.reply_to,
            reaction: post.reaction,
            files: draft
                .as_mut()
                .map(|d| std::mem::take(&mut d.attachments))
                .unwrap_or_default(),
            call,
        };
        session.review = Some(Review {
            target,
            post: Arc::new(record),
            draft,
        });
        self.publish_review(cx);
    }

    pub(super) fn publish_review(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.team.location.session else {
            return;
        };
        let session = &self.team.session;
        let Some(review) = &session.review else {
            return;
        };
        if self.team.sending || !self.team.loaded || session.status == Status::Connecting {
            return;
        }
        let post = review.post.clone();
        if Some(post.participant) != session.participant || post.author != session.name {
            self.team.error = "Use the original display name to retry.".into();
            return;
        }
        self.team.sending = true;
        self.team.error.clear();
        if let Some(publisher) = session.publisher.clone() {
            // The live queue takes ownership. Copy up to 16 MiB off the UI
            // thread, then check the visit again before releasing the record.
            let epoch = session.epoch;
            cx.spawn(async move |this, cx| {
                let copy = cx
                    .background_executor()
                    .spawn(async move { (*post).clone() })
                    .await;
                let id = copy.id;
                let _ = this.update(cx, |s, cx| {
                    if s.team.session.epoch == epoch
                        && let Err(e) = publisher.send(copy)
                    {
                        s.team.settle(id, Some(e.to_string()));
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            let location = self.team.location.clone();
            let post_id = post.id;
            cx.spawn(async move |this, cx| {
                let path = location.path.clone();
                let project = location.project;
                let result = cx
                    .background_executor()
                    .spawn(async move { Store::open(path, project)?.append(id, &post) })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    let Some(t) = s.team.at(&mut s.parked_teams, &location) else {
                        return;
                    };
                    let saved = result.is_ok();
                    t.settle(post_id, result.err().map(|e| e.to_string()));
                    if saved && s.team.location == location {
                        s.reload_session(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_session(project: Uuid, id: Uuid) -> Location {
        Location {
            path: PathBuf::from("test-data"),
            project: Some(project),
            session: Some(id),
            ..Default::default()
        }
    }

    fn message(participant: Uuid) -> Record {
        Record {
            id: Uuid::new_v4(),
            participant,
            author: "Member".into(),
            at: 123,
            text: "A note\n```code\nlet x = 1;\n```".into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_live_peer_messages_survive_coalesced_reloads_as_activity() {
        let me = Uuid::new_v4();
        let peer = Uuid::new_v4();
        let mut t = Team::default();
        let data = tempfile::tempdir().unwrap();
        let mut db = Store::open(data.path(), None).unwrap();
        let mut snapshot = db.create("Review").unwrap();
        let old = message(peer);
        let own = message(me);
        let mut reaction = message(peer);
        reaction.parent = Some(old.id);
        reaction.reaction = Some(Reaction::Heart);
        let mut reply = message(peer);
        reply.parent = Some(old.id);
        t.session.received.extend([own.id, reaction.id, reply.id]);
        snapshot.posts.extend([old.clone(), own, reaction]);
        t.apply_history(History::new(snapshot.clone(), me, None));
        assert!(!t.has_activity());
        assert_eq!(t.session.received, HashSet::from([reply.id]));
        snapshot.posts.push(reply.clone());
        t.apply_history(History::new(snapshot, me, None));
        assert_eq!(t.session.activity[&t.target(Some(old.id))], reply.id);
        t.session.received.insert(Uuid::new_v4());
        t.leave_session();
        assert!(!t.has_activity());
        assert!(t.session.received.is_empty());
    }

    #[test]
    fn session_history_preserves_references_but_never_project_paths() {
        let data = tempfile::tempdir().unwrap();
        let mut db = Store::open(data.path(), None).unwrap();
        let session = db.create("Notes").unwrap();
        let me = db.participant(session.id).unwrap();
        let mut first = message(me);
        first.files.push(Attachment {
            name: "picture.png".into(),
            bytes: vec![1, 2, 3],
        });
        first.call = Some(Call {
            id: Uuid::new_v4(),
            audio_only: true,
        });
        let mut quote = message(me);
        quote.reply_to = Some(first.id);
        quote.at += 1;
        let mut thread = message(me);
        thread.parent = Some(quote.id);
        thread.at += 2;
        for record in [&first, &quote, &thread] {
            db.append(session.id, record).unwrap();
        }
        let history = History::new(db.load(session.id).unwrap(), me, None);
        assert_eq!(&*history.files[&first.id], first.files);
        assert_eq!(history.calls.get(&first.id), first.call.as_ref());
        assert!(history.posts.iter().all(|p| p.files.is_empty()));
        assert_eq!(history.posts[0].text, first.text);
        assert_eq!(history.posts[1].reply_to, Some(first.id));
        assert!(history.posts[1].timeline());
        assert_eq!(history.posts[2].parent, Some(quote.id));
        assert!(!history.posts[2].timeline());
        let legacy: Post = serde_json::from_value(serde_json::json!({
            "id": first.id, "at": 0, "author": "Member", "room": 0, "text": "a", "participant": me
        }))
        .unwrap();
        assert_eq!(legacy.participant, None);
    }

    #[test]
    fn uncertain_draft_survives_switch_until_exact_durable_post_is_found() {
        let me = Uuid::new_v4();
        let mut snapshot = Snapshot::new("Talk").unwrap();
        let location = local_session(Uuid::new_v4(), snapshot.id);
        let mut parked = Parked::default();
        let mut team = Team::default();
        team.connect(&mut parked, location.clone(), false);
        let epoch = team.session.epoch;
        team.session.name = "Alias".into();
        assert_eq!(team.author(), "Alias");
        assert!(!team.sample && team.members().is_empty());
        let post = Arc::new(message(me));
        let target = team.target(None);
        team.insert(target, post.text.clone());
        let draft = team.take_draft(target, None);
        team.session.review = Some(Review {
            target,
            post: post.clone(),
            draft,
        });
        team.sending = true;
        team.insert(target, "next draft".into());
        team.settle(Uuid::new_v4(), None);
        assert!(team.sending);
        team.settle(post.id, Some("busy".into()));
        assert!(!team.sending);
        assert!(Arc::ptr_eq(
            &team.session.review.as_ref().unwrap().post,
            &post
        ));
        team.connect(
            &mut parked,
            local_session(Uuid::new_v4(), snapshot.id),
            false,
        );
        assert!(team.drafts.is_empty() && team.session.review.is_none());
        team.connect(
            &mut parked,
            local_session(location.project.unwrap(), Uuid::new_v4()),
            false,
        );
        assert!(team.drafts.is_empty() && team.session.review.is_none());
        team.connect(&mut parked, location, false);
        assert_ne!(epoch, team.session.epoch);
        let kept = team.session.review.as_ref().unwrap();
        assert_eq!(
            kept.draft.as_ref().unwrap().insert.as_ref(),
            Some(&post.text)
        );
        snapshot.posts.push(Record {
            text: "Conflict".into(),
            ..(*post).clone()
        });
        team.apply_history(History::new(snapshot.clone(), me, Some(&post)));
        assert!(team.session.review.is_some());
        snapshot.posts[0] = (*post).clone();
        team.apply_history(History::new(snapshot, me, Some(&post)));
        assert!(team.session.review.is_none());
        assert_eq!(team.drafts[&target].insert.as_deref(), Some("next draft"));
    }

    #[test]
    fn offline_write_settles_in_parked_session_and_keeps_new_attachment_private() {
        let data = tempfile::tempdir().unwrap();
        let project = Uuid::new_v4();
        let mut store = Store::open(data.path(), Some(project)).unwrap();
        let id = store.create("Notes").unwrap().id;
        let me = store.participant(id).unwrap();
        let location = local_session(project, id);
        let folder = Location {
            shared: true,
            project: Some(project),
            path: PathBuf::from("folder"),
            ..Default::default()
        };
        let mut team = Team::default();
        let mut parked = Parked::default();
        team.connect(&mut parked, folder.clone(), false);
        let target = team.target(None);
        team.insert(target, "Local only".into());
        team.drafts
            .get_mut(&target)
            .unwrap()
            .files
            .push("local.txt".into());
        team.connect(&mut parked, location.clone(), false);
        assert!(team.drafts.is_empty() && team.posts.is_empty());

        let mut post = message(me);
        post.files.push(Attachment {
            name: "notes.txt".into(),
            bytes: vec![1],
        });
        let post = Arc::new(post);
        team.session.review = Some(Review {
            target,
            post: post.clone(),
            draft: Some(Draft::default()),
        });
        team.sending = true;
        team.settle(post.id, Some("busy".into()));
        let retry = team.session.review.as_ref().unwrap().post.clone();
        assert!(Arc::ptr_eq(&retry, &post));
        team.sending = true;
        team.insert(target, "Next".into());
        team.drafts
            .get_mut(&target)
            .unwrap()
            .attachments
            .push(Attachment {
                name: "later.txt".into(),
                bytes: vec![2],
            });
        team.connect(&mut parked, folder, false);
        assert!(parked[&location].sending);
        assert!(team.drafts[&target].attachments.is_empty());
        assert_eq!(team.drafts[&target].files, [PathBuf::from("local.txt")]);
        assert!(store.append(id, &post).unwrap());
        assert!(!store.append(id, &retry).unwrap());
        team.at(&mut parked, &location)
            .unwrap()
            .settle(retry.id, None);
        assert!(!parked[&location].sending);
        assert_eq!(team.drafts[&target].insert.as_deref(), Some("Local only"));
        team.connect(&mut parked, location, false);
        assert!(team.session.review.is_none() && !team.sending);
        assert_eq!(team.drafts[&target].attachments[0].bytes, [2]);
        assert!(team.drafts[&target].files.is_empty());
        assert_eq!(store.load(id).unwrap().posts, [(*post).clone()]);
    }

    #[test]
    fn cancellation_only_shows_saved_after_loading_history() {
        let mut team = Team::default();
        let snapshot = Snapshot::new("Notes").unwrap();
        team.location = local_session(Uuid::new_v4(), snapshot.id);
        let epoch = team.session.epoch;
        team.stop_session(Status::Cancelled);
        assert_ne!(team.session.epoch, epoch);
        assert!(!team.loaded && team.session.label() == "Connection cancelled");
        team.apply_history(History::new(snapshot, Uuid::new_v4(), None));
        assert!(team.loaded && team.session.status == Status::Offline);
    }

    #[test]
    fn switching_away_aborts_the_supervisor_even_before_ready() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            for status in [Status::Connecting, Status::Hosting, Status::Joined] {
                let task = tokio::spawn(std::future::pending::<()>());
                let mut team = Team::default();
                let mut parked = Parked::default();
                let location = local_session(Uuid::new_v4(), Uuid::new_v4());
                team.connect(&mut parked, location.clone(), false);
                team.session.connection = Some(Connection(task.abort_handle()));
                let epoch = team.session.epoch;
                team.session.status = status;
                team.loaded = status != Status::Connecting;
                team.pending = team.loaded;
                team.sending = team.loaded;
                team.session.members.push(Member {
                    id: Uuid::new_v4(),
                    name: "Test".into(),
                });
                team.connect(
                    &mut parked,
                    local_session(Uuid::new_v4(), location.session.unwrap()),
                    false,
                );
                assert!(task.await.unwrap_err().is_cancelled());
                let old = &parked[&location];
                assert!(old.session.members.is_empty() && !old.session.connected());
                assert!(!old.pending && !old.loaded && !old.sending);
                assert_ne!(old.session.epoch, epoch);
                assert_ne!(team.session.epoch, epoch);
            }
        });
    }
}
