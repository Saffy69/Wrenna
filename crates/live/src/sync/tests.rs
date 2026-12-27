use std::time::Duration;

use forge_sessions::{Attachment, Reaction, Snapshot};
use tempfile::TempDir;
use tokio::time::timeout;

use super::{wire::*, *};
use crate::{Host, Peer};

mod capacity;

const LIMIT: Duration = Duration::from_secs(12);

struct Local {
    profile: Profile,
    _dir: TempDir,
}

impl Local {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile {
            data_dir: dir.path().to_owned(),
            project: None,
        };
        Self { profile, _dir: dir }
    }

    fn store(&self) -> Store {
        Store::open(&self.profile.data_dir, None).unwrap()
    }

    fn host(&self, id: Uuid) -> Live {
        Live::host(self.profile.clone(), id, Mode::Lan, "First".into())
    }

    fn join(&self, invite: &Invite, name: &str, share: Option<Uuid>) -> Live {
        Live::join(self.profile.clone(), invite.clone(), name.into(), share)
    }
}

impl Live {
    async fn event(&mut self) -> Event {
        timeout(LIMIT, self.next()).await.unwrap().unwrap()
    }

    async fn error(&mut self) -> Error {
        timeout(LIMIT, self.next()).await.unwrap().err().unwrap()
    }

    async fn opened(&mut self, count: usize) -> (Publisher, Option<Invite>) {
        let Event::Ready {
            me,
            members,
            invite,
            publisher,
        } = self.event().await
        else {
            panic!("not ready")
        };
        assert_eq!(members.len(), count);
        assert_eq!(members.last(), Some(&me));
        (publisher, invite)
    }

    async fn presence(&mut self, count: usize) {
        assert!(matches!(self.event().await, Event::Presence(m) if m.len() == count));
    }

    async fn received(&mut self, id: Uuid) {
        assert!(matches!(self.event().await, Event::Received(post) if post == id));
    }

    async fn changed(&mut self) {
        assert!(matches!(self.event().await, Event::Changed));
    }

    async fn accepted(&mut self, id: Uuid) {
        assert!(matches!(self.event().await, Event::Accepted(ack) if ack == id));
    }
}

fn message(me: &Member, text: &str) -> Post {
    Post {
        id: Uuid::new_v4(),
        participant: me.id,
        author: me.name.clone(),
        text: text.into(),
        ..Post::default()
    }
}

#[tokio::test]
async fn durable_three_way_sync_and_divergent_rejoin() {
    let (a, b, c) = (Local::new(), Local::new(), Local::new());
    let id = a.store().create("Shared").unwrap().id;
    let private = b.store().create("Unrelated").unwrap().id;
    let mut host = a.host(id);
    let (first, invite) = host.opened(1).await;
    let invite = invite.unwrap();
    let mut main = message(&first.me, "Original");
    main.files.push(Attachment {
        name: "example.txt".into(),
        bytes: vec![33; 131072],
    });
    first.send(main.clone()).unwrap();
    host.accepted(main.id).await;

    let mut second = b.join(&invite, "Second", None);
    let (writer, _) = second.opened(2).await;
    host.presence(2).await;
    assert_eq!(b.store().load(id).unwrap().posts, vec![main.clone()]);
    let mut third = c.join(&invite, "Third", None);
    let (other, _) = third.opened(3).await;
    host.presence(3).await;
    second.presence(3).await;

    let mut reply = message(&writer.me, "Quoted");
    reply.quote = Some(main.text.clone());
    reply.reply_to = Some(main.id);
    writer.send(reply.clone()).unwrap();
    second.accepted(reply.id).await;
    host.received(reply.id).await;
    third.received(reply.id).await;
    writer.send(reply.clone()).unwrap();
    second.accepted(reply.id).await;
    reply.text.push('!');
    writer.send(reply.clone()).unwrap();
    assert!(matches!(
        second.event().await,
        Event::Rejected(_, Error::Conflict)
    ));
    assert_eq!(writer.send(main.clone()), Err(Error::Protocol));

    drop(second);
    host.presence(2).await;
    third.presence(2).await;
    let mut thread = message(&writer.me, "Offline");
    thread.parent = Some(main.id);
    b.store().append(id, &thread).unwrap();
    let mut reaction = message(&writer.me, "");
    reaction.parent = Some(thread.id);
    reaction.reaction = Some(Reaction::Heart);
    b.store().append(id, &reaction).unwrap();
    let update = message(&other.me, "While away");
    other.send(update.clone()).unwrap();
    third.accepted(update.id).await;
    host.received(update.id).await;
    for share in [None, Some(private)] {
        assert_eq!(
            b.join(&invite, "Second", share).error().await,
            Error::Consent
        );
    }
    assert_eq!(a.store().load(id).unwrap().posts.len(), 3);

    let mut resumed = b.join(&invite, "Second", Some(id));
    let (new_writer, _) = resumed.opened(3).await;
    assert_eq!(new_writer.me, writer.me);
    host.changed().await;
    third.changed().await;
    host.presence(3).await;
    third.presence(3).await;
    let canonical = a.store().load(id).unwrap();
    assert_eq!(canonical.posts.len(), 5);
    for local in [&b, &c] {
        assert_eq!(local.store().load(id).unwrap(), canonical);
    }
    assert!(a.store().load(private).is_err());
    drop(host);
    assert_eq!(resumed.error().await, Error::Closed);
    assert_eq!(third.error().await, Error::Closed);
    assert_eq!(other.send(update), Err(Error::Closed));

    // A different participant can now become host with a fresh invite.
    let mut next = c.host(id);
    let (_, new_invite) = next.opened(1).await;
    let mut returning = a.join(&new_invite.unwrap(), "Returning", Some(id));
    returning.opened(2).await;
    assert_eq!(a.store().load(id).unwrap(), canonical);
}

#[tokio::test]
async fn isolated_conflict_foreign_archive_and_bad_live_metadata() {
    let (a, b) = (Local::new(), Local::new());
    let id = a.store().create("Shared").unwrap().id;
    let mut host = a.host(id);
    let (first, invite) = host.opened(1).await;
    let invite = invite.unwrap();
    let original = message(&first.me, "One");
    first.send(original.clone()).unwrap();
    host.accepted(original.id).await;
    let mut divergent = a.store().load(id).unwrap();
    divergent.posts[0].text = "Two".into();
    b.store().merge(&divergent).unwrap();
    let mut conflict = b.join(&invite, "Second", Some(id));
    assert_eq!(conflict.error().await, Error::Conflict);
    assert_eq!(b.store().load(id).unwrap(), divergent);

    // Even a credentialed peer stalled before an offer cannot block others.
    let _stalled = Peer::connect(&invite).await.unwrap();
    let unrelated = Snapshot::new("Unrelated").unwrap();
    let mut bad = vec![OFFER, 1, b'A'];
    bad.extend(unrelated.encode().unwrap());
    for bytes in [bad, vec![OFFER, 1, b'\n'], vec![REGISTER], vec![OFFER, 99]] {
        let (mut tx, mut rx) = Peer::connect(&invite).await.unwrap().split();
        tx.send(&bytes).await.unwrap();
        assert_eq!(
            timeout(LIMIT, rx.recv()).await.unwrap().unwrap()[0],
            REFUSED
        );
    }
    assert!(a.store().load(unrelated.id).is_err());

    let (mut tx, mut rx) = Peer::connect(&invite).await.unwrap().split();
    tx.send(&[OFFER, 1, b'X']).await.unwrap();
    assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap().unwrap()[0], UNION);
    tx.send(&frame(REGISTER, Uuid::new_v4().as_bytes().to_vec()))
        .await
        .unwrap();
    host.presence(2).await;
    assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap().unwrap()[0], ROSTER);
    let forged = message(&first.me, "Spoof");
    tx.send(&frame(POST, forged.encode().unwrap()))
        .await
        .unwrap();
    host.presence(1).await;
    assert_eq!(a.store().load(id).unwrap().posts, vec![original]);
}

#[tokio::test]
async fn guest_rejects_wrong_session_and_abort_closes_pending_join() {
    let a = Local::new();
    let mut server = Host::bind(Uuid::new_v4(), Mode::Lan).await.unwrap();
    let mut guest = a.join(server.invite(), "Second", None);
    let (mut tx, mut rx) = timeout(LIMIT, server.accept())
        .await
        .unwrap()
        .unwrap()
        .split();
    assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap().unwrap()[0], OFFER);
    let wrong = Snapshot::new("Other").unwrap();
    tx.send(&frame(UNION, wrong.encode().unwrap()))
        .await
        .unwrap();
    assert_eq!(guest.error().await, Error::Protocol);
    assert!(a.store().recent(10).unwrap().is_empty());

    let waiting = a.join(server.invite(), "Third", None);
    let (_tx, mut rx) = timeout(LIMIT, server.accept())
        .await
        .unwrap()
        .unwrap()
        .split();
    assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap().unwrap()[0], OFFER);
    drop(waiting);
    assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap(), Err(Error::Closed));
}

#[test]
fn roster_validation() {
    let member = Member {
        name: "X".into(),
        id: Uuid::new_v4(),
    };
    let duplicate = roster(&[member.clone(), member.clone()]);
    assert!(parse_roster(&duplicate[1..], &member).is_err());
    for bad in ["", " Y", "x\u{202e}", &"x".repeat(81)] {
        assert!(valid(bad).is_err());
    }
}

#[tokio::test]
async fn unconfirmed_send_never_reports_success_or_writes_an_echo() {
    let local = Local::new();
    let session = Snapshot::new("Test").unwrap();
    let mut server = Host::bind(session.id, Mode::Lan).await.unwrap();
    let mut guest = local.join(server.invite(), "Second", None);
    let (mut tx, mut rx) = timeout(LIMIT, server.accept())
        .await
        .unwrap()
        .unwrap()
        .split();
    assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap().unwrap()[0], OFFER);
    tx.send(&frame(UNION, session.encode().unwrap()))
        .await
        .unwrap();
    let register = timeout(LIMIT, rx.recv()).await.unwrap().unwrap();
    let second = Member {
        id: identifier(&register[1..]).unwrap(),
        name: "Second".into(),
    };
    let first = Member {
        id: Uuid::new_v4(),
        name: "First".into(),
    };
    tx.send(&roster(&[first, second])).await.unwrap();
    let (publisher, _) = guest.opened(2).await;
    let post = message(&publisher.me, "Keep draft");
    publisher.send(post.clone()).unwrap();
    let bytes = timeout(LIMIT, rx.recv()).await.unwrap().unwrap();
    assert_eq!(Post::decode(&bytes[1..]).unwrap(), post);
    drop(server);
    assert_eq!(guest.error().await, Error::Closed);
    assert_eq!(local.store().load(session.id).unwrap(), session);
}
