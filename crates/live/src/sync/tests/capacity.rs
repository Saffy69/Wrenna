use super::*;
use crate::MAX_GUESTS;
use forge_sessions::{MAX_FILE_BYTES, MAX_POSTS};

async fn check_rosters(peers: &mut [Live], members: &[Member]) {
    for peer in peers {
        assert!(matches!(peer.event().await, Event::Presence(list) if list == members));
    }
}

async fn expect_full(peer: &mut Live, writer: &Publisher, post: Post) {
    let id = post.id;
    writer.send(post).unwrap();
    assert!(matches!(peer.event().await, Event::Rejected(key, Error::Full) if key == id));
}

#[tokio::test]
async fn resync_at_post_limit_and_retry_without_duplicates() {
    let (a, b) = (Local::new(), Local::new());
    let mut history = a.store().create("Shared").unwrap();
    let id = history.id;
    let author = Member {
        id: a.store().participant(id).unwrap(),
        name: "First".into(),
    };
    for i in 0..MAX_POSTS - 2 {
        let mut post = message(&author, "History");
        post.at = i as i64;
        history.posts.push(post);
    }
    a.store().merge(&history).unwrap();
    let mut host = a.host(id);
    let (first, invite) = host.opened(1).await;
    let invite = invite.unwrap();
    let mut guest = b.join(&invite, "Guest", None);
    let (writer, _) = guest.opened(2).await;
    host.presence(2).await;
    let mut previous = message(&writer.me, "Previous");
    previous.at = MAX_POSTS as i64 - 1;
    let mut last = message(&writer.me, "Last");
    last.at = MAX_POSTS as i64;
    // No yield on this current-thread runtime, so the first command still
    // occupies the one waiting slot. Retry before draining its acknowledgement.
    writer.send(previous.clone()).unwrap();
    assert_eq!(writer.send(last.clone()), Err(Error::Busy));
    host.received(previous.id).await;
    writer.send(last.clone()).unwrap();
    guest.accepted(previous.id).await;
    guest.accepted(last.id).await;
    host.received(last.id).await;
    history.posts.push(previous);
    history.posts.push(last.clone());
    expect_full(&mut guest, &writer, message(&writer.me, "Extra")).await;
    expect_full(&mut host, &first, message(&first.me, "Extra")).await;
    // Replays are still valid and acknowledged at the limit.
    writer.send(last.clone()).unwrap();
    guest.accepted(last.id).await;
    drop(guest);
    host.presence(1).await;
    let mut resumed = b.join(&invite, "Guest", Some(id));
    resumed.opened(2).await;
    host.presence(2).await;
    for local in [&a, &b] {
        assert!(local.store().load(id).unwrap() == history);
    }
}

fn with_file(mut post: Post, index: u8) -> Post {
    post.files.push(Attachment {
        name: format!("data-{index}.bin"),
        bytes: vec![index; MAX_FILE_BYTES],
    });
    post
}

#[tokio::test]
#[ignore = "sends five 4 MiB files to cross the 24 MiB encoded session limit"]
async fn large_guest_attachments_then_byte_limit_then_small_post() {
    let (a, b) = (Local::new(), Local::new());
    let id = a.store().create("Shared").unwrap().id;
    let mut host = a.host(id);
    let (_, invite) = host.opened(1).await;
    let mut guest = b.join(&invite.unwrap(), "Guest", None);
    let (writer, _) = guest.opened(2).await;
    host.presence(2).await;
    let mut expected = vec![];
    for i in 0..4 {
        let post = with_file(message(&writer.me, "File"), i);
        writer.send(post.clone()).unwrap();
        guest.accepted(post.id).await;
        host.received(post.id).await;
        expected.push(post);
    }
    expect_full(
        &mut guest,
        &writer,
        with_file(message(&writer.me, "Extra"), 4),
    )
    .await;
    let small = message(&writer.me, "Still connected");
    writer.send(small.clone()).unwrap();
    guest.accepted(small.id).await;
    host.received(small.id).await;
    expected.push(small);
    expected.sort_unstable_by_key(|p| p.id);
    for local in [&a, &b] {
        assert!(local.store().load(id).unwrap().posts == expected);
    }
}

#[tokio::test]
async fn full_room_refuses_overflow_replaces_a_guest_and_delivers_concurrent_posts() {
    let locals: Vec<_> = (0..MAX_GUESTS + 2).map(|_| Local::new()).collect();
    let id = locals[0].store().create("Shared").unwrap().id;
    let mut host = locals[0].host(id);
    let (first, invite) = host.opened(1).await;
    let invite = invite.unwrap();
    let mut peers = vec![host];
    let mut members = vec![first.me.clone()];
    let mut writers = vec![first];
    for (i, local) in locals.iter().enumerate().skip(1) {
        if i > MAX_GUESTS {
            let mut overflow = local.join(&invite, "Overflow", None);
            assert_eq!(overflow.error().await, Error::Connect);
            assert!(local.store().recent(1).unwrap().is_empty());
            peers.remove(1);
            members.remove(1);
            writers.remove(1);
            check_rosters(&mut peers, &members).await;
        }
        let mut guest = local.join(&invite, &format!("Guest {i}"), None);
        let Event::Ready {
            me,
            members: list,
            publisher,
            ..
        } = guest.event().await
        else {
            panic!("not ready")
        };
        members.push(me);
        assert_eq!(list, members);
        check_rosters(&mut peers, &members).await;
        peers.push(guest);
        writers.push(publisher);
    }

    // Start every send before waiting for even the first acknowledgement.
    let mut expected = Vec::new();
    for writer in writers {
        let post = message(&writer.me, "Concurrent");
        writer.send(post.clone()).unwrap();
        expected.push(post);
    }
    for (peer, post) in peers.iter_mut().zip(&expected) {
        let mut ack = None;
        for _ in 0..expected.len() {
            match peer.event().await {
                Event::Received(_) => (),
                Event::Accepted(id) if ack.is_none() => ack = Some(id),
                _ => panic!("unexpected post event"),
            }
        }
        assert_eq!(ack, Some(post.id));
    }
    expected.sort_unstable_by_key(|post| post.id);
    for (i, local) in locals.iter().enumerate() {
        let posts = local.store().load(id).unwrap().posts;
        if i == 1 {
            assert!(posts.is_empty());
        } else {
            assert_eq!(posts, expected);
        }
    }
}
