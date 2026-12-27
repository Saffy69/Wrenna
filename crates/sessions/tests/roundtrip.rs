use forge_sessions::*;
use std::fs;
use tempfile::tempdir;
use uuid::Uuid;

fn post(n: u128) -> Post {
    Post {
        id: Uuid::from_u128(n),
        author: "Member".into(),
        participant: Uuid::new_v4(),
        at: 10,
        room: 3,
        text: format!("Item {n}"),
        ..Default::default()
    }
}

#[test]
fn portable_roundtrip_and_profile_isolation() -> Result<()> {
    let root = tempdir()?;
    let profile = Some(Uuid::new_v4());
    let mut db = Store::open(&root, profile)?;
    let id = db.create("Session 🦀")?.id;
    let author = db.participant(id)?;
    let main = Post {
        participant: author,
        text: "Snippet\n```rust\nlet value = 42;\n```".into(),
        files: vec![Attachment {
            name: "图.png".into(),
            bytes: vec![0, 255, 2],
        }],
        ..post(1)
    };
    let reply = Post {
        reply_to: Some(main.id),
        ..post(2)
    };
    let thread = Post {
        parent: Some(reply.id),
        quote: Some("Take two".into()),
        ..post(3)
    };
    let heart = Post {
        parent: Some(thread.id),
        reaction: Some(Reaction::Heart),
        text: String::new(),
        ..post(4)
    };
    let call = Post {
        text: String::new(),
        call: Some(Call {
            id: Uuid::new_v4(),
            audio_only: true,
        }),
        ..post(5)
    };
    for p in [&main, &call, &reply, &thread, &heart] {
        let wire = p.encode()?;
        assert_eq!(Post::decode(&wire)?, *p);
        assert!(db.append(id, p)?);
        assert!(!db.append(id, p)?);
    }
    drop(db);

    let mut db = Store::open(&root, profile)?;
    assert_eq!(author, db.participant(id)?);
    let session = db.load(id)?;
    assert_eq!(session.posts, [main, reply, thread, heart, call]);
    let path = root.path().join("first.forge-session");
    db.export(id, &path)?;
    let data = fs::read(&path)?;
    assert_eq!(session.encode()?, data);
    assert_eq!(db.recent(1)?[0].bytes, data.len());
    assert_eq!(Snapshot::decode(&data)?, session);
    let other = db.create("Another session")?;
    assert_eq!(db.recent(1)?[0].id, other.id);
    assert!(matches!(other.write(&path), Err(Error::Exists)));
    assert_eq!(Snapshot::read(&path)?, session);

    let mut second = Store::open(&root, None)?;
    assert!(second.recent(1)?.is_empty());
    assert!(matches!(second.load(id), Err(Error::Missing)));
    assert_eq!(second.import(&path)?, session);
    assert_ne!(second.participant(id)?, author);
    assert_eq!(second.recent(1)?[0].count, 5);
    assert_eq!(second.import(&path)?, session);
    Ok(())
}

#[test]
fn offline_union_replay_and_atomic_conflict() -> Result<()> {
    let dir = tempdir()?;
    let mut db = Store::open(&dir, None)?;
    let mut first = db.create("One")?;
    let id = first.id;
    let main = post(1);
    let mut remote = first.clone();
    remote.posts = vec![
        Post {
            reply_to: Some(main.id),
            ..post(2)
        },
        main.clone(),
    ];
    first.posts = vec![main.clone(), post(3)];
    assert_eq!(db.merge(&first)?, 2);
    let path = dir.path().join("second.forge-session");
    remote.write(&path)?;
    let union = db.import(&path)?;
    assert_eq!(
        union.posts,
        [main, remote.posts[0].clone(), first.posts[1].clone()]
    );
    assert_eq!(db.merge(&remote)?, 0);
    let mut conflicting = remote.clone();
    conflicting.posts[0].text = "Changed".into();
    assert!(matches!(
        db.append(id, &conflicting.posts[0]),
        Err(Error::Conflict)
    ));
    conflicting.posts.insert(0, post(4));
    assert!(matches!(db.merge(&conflicting), Err(Error::Conflict)));
    remote.title.push('!');
    assert!(matches!(db.merge(&remote), Err(Error::Conflict)));
    assert_eq!(db.load(id)?, union);
    Ok(())
}

#[test]
fn rejects_dms_malformed_content_and_nonportable_names() {
    for p in [
        Post { room: 4, ..post(1) },
        Post {
            text: "x".repeat(8193),
            ..post(1)
        },
        Post {
            author: " ".into(),
            ..post(1)
        },
        Post {
            participant: Uuid::nil(),
            ..post(1)
        },
        Post {
            reaction: Some(Reaction::Like),
            parent: Some(post(2).id),
            ..post(1)
        },
        Post {
            reaction: Some(Reaction::Like),
            text: String::new(),
            ..post(1)
        },
        Post {
            reply_to: Some(post(2).id),
            parent: Some(post(3).id),
            ..post(1)
        },
        Post {
            parent: Some(post(1).id),
            ..post(1)
        },
        Post {
            call: Some(Call {
                id: Uuid::from_u128(1),
                audio_only: true,
            }),
            ..post(1)
        },
        Post {
            call: Some(Call {
                id: Uuid::nil(),
                audio_only: false,
            }),
            ..post(1)
        },
    ] {
        assert!(Post::decode(&serde_json::to_vec(&p).unwrap()).is_err());
    }
    for name in [
        "",
        ".",
        "..",
        ".hidden",
        "a/b",
        "a\\b",
        "C:x",
        "a\nb",
        "COM1",
        "image\u{202e}.txt",
        "x.",
    ] {
        assert!(
            Attachment {
                name: name.into(),
                bytes: vec![]
            }
            .validate()
            .is_err()
        );
    }
    let mut raw = serde_json::to_value(post(1)).unwrap();
    raw["files"] = serde_json::json!(vec![
        serde_json::json!({"name":"a","bytes":"AA=="});
        MAX_FILES + 1
    ]);
    assert!(Post::decode(&serde_json::to_vec(&raw).unwrap()).is_err());
    raw["files"] = serde_json::json!([]);
    raw["call"] = serde_json::json!({"id":Uuid::new_v4(),"audio_only":true,"url":"invalid"});
    assert!(Post::decode(&serde_json::to_vec(&raw).unwrap()).is_err());
}

#[test]
fn rejects_missing_cyclic_nested_and_cross_room_targets() -> Result<()> {
    let dir = tempdir()?;
    let mut db = Store::open(&dir, None)?;
    let mut session = db.create("Two")?;
    let main = post(1);
    let thread = Post {
        parent: Some(main.id),
        ..post(2)
    };
    let like = Post {
        parent: Some(main.id),
        text: String::new(),
        reaction: Some(Reaction::Like),
        ..post(3)
    };
    for invalid in [
        Post {
            parent: Some(post(10).id),
            ..post(4)
        },
        Post {
            parent: Some(thread.id),
            ..post(4)
        },
        Post {
            reply_to: Some(thread.id),
            ..post(4)
        },
        Post {
            reply_to: Some(main.id),
            room: 2,
            ..post(4)
        },
        Post {
            parent: Some(like.id),
            ..like.clone()
        },
        Post {
            parent: Some(like.id),
            id: post(5).id,
            ..like.clone()
        },
    ] {
        session.posts = vec![main.clone(), thread.clone(), like.clone(), invalid];
        assert!(db.merge(&session).is_err());
    }
    session.posts = vec![main.clone(), main.clone()];
    assert!(db.merge(&session).is_err());
    session.posts = vec![
        Post {
            reply_to: Some(thread.id),
            ..main.clone()
        },
        Post {
            reply_to: Some(main.id),
            ..post(2)
        },
    ];
    assert!(db.merge(&session).is_err());
    assert!(db.append(session.id, &thread).is_err());
    assert!(db.load(session.id)?.posts.is_empty());
    Ok(())
}

#[test]
fn bounded_and_versioned_input() -> Result<()> {
    let dir = tempdir()?;
    let mut db = Store::open(&dir, None)?;
    let mut session = Snapshot::new("Three")?;
    let path = dir.path().join("broken.forge-session");
    let mut data = session.encode()?;
    data.pop();
    fs::write(&path, data)?;
    assert!(db.import(&path).is_err());
    fs::File::create(&path)?.set_len(MAX_BYTES as u64 + 1)?;
    assert!(matches!(db.import(&path), Err(Error::Full)));
    session.version += 1;
    fs::write(&path, serde_json::to_vec(&session)?)?;
    assert!(matches!(db.import(&path), Err(Error::Version)));
    assert!(db.recent(1)?.is_empty());
    Ok(())
}

#[test]
fn union_limit_rolls_back_earlier_records() -> Result<()> {
    let dir = tempdir()?;
    let mut db = Store::open(&dir, None)?;
    let mut session = db.create("Four")?;
    let mut file = Attachment {
        name: "test.bin".into(),
        bytes: vec![1; MAX_FILE_BYTES + 1],
    };
    assert!(file.validate().is_err());
    file.bytes.pop();
    let heavy = Post {
        files: vec![file.clone(); 4],
        ..post(1)
    };
    assert!(db.append(session.id, &heavy)?);
    session.posts = vec![
        post(2),
        Post {
            files: vec![file],
            ..post(3)
        },
    ];
    assert!(session.encode()?.len() < MAX_BYTES);
    assert!(matches!(db.merge(&session), Err(Error::Full)));
    session.posts.push(heavy);
    assert!(matches!(session.encode(), Err(Error::Full)));
    assert_eq!(db.recent(1)?[0].count, 1);
    assert!(db.append(session.id, &session.posts[0])?);
    Ok(())
}

#[test]
fn long_chains_are_iterative_and_post_count_is_bounded() -> Result<()> {
    let mut session = Snapshot::new("Chain")?;
    for i in (1..=MAX_POSTS as u128).rev() {
        let mut item = post(i);
        if i > 1 {
            item.reply_to = Some(Uuid::from_u128(i - 1));
        }
        session.posts.push(item);
    }
    let bytes = session.encode()?;
    assert_eq!(Snapshot::decode(&bytes)?.posts.len(), MAX_POSTS);
    session.posts.push(post(MAX_POSTS as u128 + 1));
    assert!(matches!(session.encode(), Err(Error::Full)));
    assert!(Snapshot::decode(&serde_json::to_vec(&session)?).is_err());
    Ok(())
}
