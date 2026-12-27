use std::{collections::BTreeMap, sync::Arc};

use forge_sessions::Post;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    Db, Event, Events, Member, Profile, emit,
    pipe::{Input, Pipe},
    ready,
    wire::*,
};
use crate::{Error, Host, Mode, Result};

enum State {
    Joining,
    Registering(String),
    Active(Member),
    Leaving,
}

struct Guest {
    state: State,
    pipe: Pipe,
}

struct Room {
    me: Member,
    guests: BTreeMap<usize, Guest>,
    events: Events,
    db: Db,
}

pub(super) async fn run(
    profile: Profile,
    id: Uuid,
    mode: Mode,
    name: String,
    events: Events,
) -> Result<()> {
    valid(&name)?;
    let mut db = Db::open(profile, id).await?;
    let participant = db
        .run(|store, id| {
            store.load(id)?;
            Ok(store.participant(id)?)
        })
        .await?;
    let me = Member {
        id: participant,
        name,
    };
    let mut host = Host::bind(id, mode).await?;
    let mut commands = ready(
        &events,
        me.clone(),
        vec![me.clone()],
        Some(host.invite().clone()),
    )?;
    let (input, mut incoming) = mpsc::channel(1);
    let mut room = Room {
        me,
        guests: BTreeMap::new(),
        events,
        db,
    };
    let mut key = 0;
    loop {
        tokio::select! {
            // Host counts active and pending links. Keep polling it even at
            // capacity so it can refuse new connections instead of queuing them.
            peer = host.accept() => {
                key += 1;
                let pipe = Pipe::new(peer?, key, input.clone());
                room.guests.insert(key, Guest { state: State::Joining, pipe });
            }
            Some(post) = commands.recv() => {
                let post_id = post.id;
                let result = room.db.run(move |store, id| {
                    let bytes = frame(POST, post.encode()?);
                    Ok((store.append(id, &post)?, bytes))
                }).await;
                match result {
                    Ok((added, bytes)) => {
                        if added {
                            room.broadcast(bytes)?;
                        }
                        emit(&room.events, Event::Accepted(post_id))?;
                    }
                    Err(error) => emit(&room.events, Event::Rejected(post_id, error))?,
                }
            }
            Some(Input { key, frame }) = incoming.recv() => {
                let Some(bytes) = frame else {
                    room.remove(key)?;
                    continue;
                };
                if let Err(error) = room.handle(key, bytes).await {
                    match error {
                        Error::Storage | Error::Busy => return Err(error),
                        _ => room.reject(key, error)?,
                    }
                }
            }
        }
    }
}

impl Room {
    async fn handle(&mut self, key: usize, bytes: Vec<u8>) -> Result<()> {
        let Some(guest) = self.guests.get(&key) else {
            return Ok(());
        };
        match (&guest.state, &bytes[..]) {
            (State::Joining, [OFFER, data @ ..]) => {
                let (name, payload) = parse_name(data)?;
                let same = |other: &str| other.to_lowercase() == name.to_lowercase();
                if same(&self.me.name)
                    || self.guests.values().any(|g| match &g.state {
                        State::Registering(label) => same(label),
                        State::Active(m) => same(&m.name),
                        _ => false,
                    })
                {
                    return Err(Error::Duplicate);
                }
                let start = bytes.len() - payload.len();
                let (changed, union) = self
                    .db
                    .run(move |store, id| {
                        let added =
                            start < bytes.len() && store.merge(&archive(id, &bytes[start..])?)? > 0;
                        Ok((added, frame(UNION, store.load(id)?.encode()?)))
                    })
                    .await?;
                self.guests.get_mut(&key).unwrap().state = State::Registering(name);
                if changed {
                    emit(&self.events, Event::Changed)?;
                    self.broadcast(union)
                } else {
                    self.send(key, union, false)
                }
            }
            (State::Registering(name), [REGISTER, data @ ..]) => {
                let id = identifier(data)?;
                if self.members().iter().any(|m| m.id == id) {
                    return Err(Error::Duplicate);
                }
                let member = Member {
                    id,
                    name: name.clone(),
                };
                self.guests.get_mut(&key).unwrap().state = State::Active(member);
                self.presence()
            }
            (State::Active(member), [POST, ..]) => {
                let member = member.clone();
                let result = self
                    .db
                    .run(move |store, id| {
                        let post = Post::decode(&bytes[1..])?;
                        if !member.matches(&post) {
                            return Err(Error::Protocol);
                        }
                        Ok((store.append(id, &post)?, post.id, bytes))
                    })
                    .await;
                match result {
                    Ok((true, id, bytes)) => {
                        emit(&self.events, Event::Received(id))?;
                        self.broadcast(bytes)
                    }
                    // Replays get an acknowledgement but no fan-out.
                    Ok((false, _, bytes)) => self.send(key, bytes, false),
                    Err(e @ (Error::Full | Error::Conflict)) => self.send(key, refusal(&e), false),
                    Err(e) => Err(e),
                }
            }
            _ => Err(Error::Protocol),
        }
    }

    fn members(&self) -> Vec<Member> {
        let mut members = vec![self.me.clone()];
        for guest in self.guests.values() {
            if let State::Active(member) = &guest.state {
                members.push(member.clone());
            }
        }
        members
    }

    fn reject(&mut self, key: usize, error: Error) -> Result<()> {
        let guest = self.guests.get_mut(&key).unwrap();
        let active = matches!(guest.state, State::Active(_));
        guest.state = State::Leaving;
        self.send(key, refusal(&error), true)?;
        if active {
            self.presence()?;
        }
        Ok(())
    }

    fn send(&mut self, key: usize, bytes: Vec<u8>, close: bool) -> Result<()> {
        if !self.guests[&key].pipe.queue(Arc::new(bytes), close) {
            self.remove(key)?;
        }
        Ok(())
    }

    fn remove(&mut self, key: usize) -> Result<()> {
        if let Some(Guest {
            state: State::Active(_),
            ..
        }) = self.guests.remove(&key)
        {
            self.presence()?;
        }
        Ok(())
    }

    fn broadcast(&mut self, bytes: Vec<u8>) -> Result<()> {
        let bytes = Arc::new(bytes);
        let before = self.guests.len();
        self.guests.retain(|_, guest| {
            !matches!(guest.state, State::Active(_) | State::Registering(_))
                || guest.pipe.queue(bytes.clone(), false)
        });
        if before != self.guests.len() {
            self.presence()?;
        }
        Ok(())
    }

    fn presence(&mut self) -> Result<()> {
        // If a queue overflows, publish a corrected list to survivors.
        loop {
            let members = self.members();
            let bytes = Arc::new(roster(&members));
            let before = self.guests.len();
            self.guests.retain(|_, guest| {
                !matches!(guest.state, State::Active(_)) || guest.pipe.queue(bytes.clone(), false)
            });
            if before == self.guests.len() {
                return emit(&self.events, Event::Presence(members));
            }
        }
    }
}
