use std::time::Duration;

use forge_sessions::Post;
use tokio::time::{Instant, sleep_until, timeout};
use uuid::Uuid;

use super::{Db, Event, Events, Member, Profile, emit, ready, wire::*};
use crate::{Error, Invite, Peer, Result};

const WAIT: Duration = Duration::from_secs(150);

pub(super) async fn run(
    profile: Profile,
    invite: Invite,
    name: String,
    share: Option<Uuid>,
    events: Events,
) -> Result<()> {
    valid(&name)?;
    let mut db = Db::open(profile, invite.session()).await?;
    let label = name.clone();
    let offer = db
        .run(move |store, id| {
            let mut offer = vec![OFFER, label.len() as u8];
            offer.extend(label.as_bytes());
            match store.participant(id) {
                Ok(_) if share == Some(id) => offer.extend(store.load(id)?.encode()?),
                Err(forge_sessions::Error::Missing) if share.is_none() => {}
                Ok(_) | Err(forge_sessions::Error::Missing) => return Err(Error::Consent),
                Err(e) => return Err(e.into()),
            }
            Ok(offer)
        })
        .await?;
    let (mut writer, mut reader) = Peer::connect(&invite).await?.split();
    writer.send(&offer).await?;
    drop(offer);
    let union = timeout(WAIT, reader.recv())
        .await
        .map_err(|_| Error::Timeout)??;
    let (id, _) = merge(&mut db, union).await?;
    let me = Member { id, name };
    writer
        .send(&frame(REGISTER, id.as_bytes().to_vec()))
        .await?;

    let mut commands: Option<tokio::sync::mpsc::Receiver<Post>> = None;
    let mut members = vec![];
    let mut pending: Option<Post> = None;
    let mut deadline = Instant::now() + WAIT;
    loop {
        // Accept a single in-flight post, plus one waiting in the UI queue.
        tokio::select! {
            _ = sleep_until(deadline), if commands.is_none() || pending.is_some() => {
                return Err(Error::Timeout);
            }
            Some(post) = async { commands.as_mut().unwrap().recv().await },
                if commands.is_some() && pending.is_none() => {
                let (post, bytes) = db.run(move |_, _| {
                    let bytes = frame(POST, post.encode()?);
                    Ok((post, bytes))
                }).await?;
                writer.send(&bytes).await?;
                pending = Some(post);
                deadline = Instant::now() + WAIT;
            }
            bytes = reader.recv() => {
                let bytes = bytes?;
                match bytes[..] {
                    [ROSTER, ref data @ ..] => {
                        members = parse_roster(data, &me)?;
                        if commands.is_none() {
                            commands = Some(ready(&events, me.clone(), members.clone(), None)?);
                        } else {
                            emit(&events, Event::Presence(members.clone()))?;
                        }
                    }
                    [POST, ..] => {
                        let active = members.clone();
                        let (added, received, accepted, remaining) = db.run(move |store, id| {
                            let post = Post::decode(&bytes[1..])?;
                            // While catching up, the initial roster hasn't arrived yet.
                            if !active.is_empty() && !active.iter().any(|m| m.matches(&post)) {
                                return Err(Error::Protocol);
                            }
                            let mut pending = pending;
                            let mut accepted = None;
                            if pending.as_ref().is_some_and(|p| p.id == post.id) {
                                if pending.take().as_ref() != Some(&post) {
                                    return Err(Error::Conflict);
                                }
                                accepted = Some(post.id);
                            }
                            Ok((store.append(id, &post)?, post.id, accepted, pending))
                        }).await?;
                        pending = remaining;
                        if let Some(id) = accepted {
                            emit(&events, Event::Accepted(id))?;
                        } else if added && commands.is_some() {
                            emit(&events, Event::Received(received))?;
                        }
                    }
                    [UNION, ..] => {
                        let (_, added) = merge(&mut db, bytes).await?;
                        if added && commands.is_some() {
                            emit(&events, Event::Changed)?;
                        }
                    }
                    [REFUSED, ref data @ ..] => {
                        let Some(post) = pending.take() else { return Err(reason(data)); };
                        emit(&events, Event::Rejected(post.id, reason(data)))?;
                    }
                    _ => return Err(Error::Protocol),
                }
            }
        }
    }
}

async fn merge(db: &mut Db, bytes: Vec<u8>) -> Result<(Uuid, bool)> {
    db.run(move |store, id| {
        match bytes[..] {
            [UNION, ..] => (),
            [REFUSED, ref data @ ..] => return Err(reason(data)),
            _ => return Err(Error::Protocol),
        }
        let session = archive(id, &bytes[1..])?;
        let added = store.merge(&session)?;
        // An acknowledgement must include every offered record. After a
        // conflict-checked union, equal counts imply equal sets.
        if store.load(id)?.posts.len() != session.posts.len() {
            return Err(Error::Conflict);
        }
        Ok((store.participant(id)?, added != 0))
    })
    .await
}
