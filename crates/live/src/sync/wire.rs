//! One tag per transport frame. Offers optionally include an archive. The
//! return union is durable before registration. Only then does the host add
//! the guest to the roster. Posts and further unions are ordered on this same
//! stream, including updates made between the first union and registration.
use forge_sessions::Snapshot;
use uuid::Uuid;

use super::Member;
use crate::{Error, MAX_GUESTS, Result};

pub(super) const OFFER: u8 = 1;
pub(super) const UNION: u8 = 2;
pub(super) const REGISTER: u8 = 3;
pub(super) const ROSTER: u8 = 4;
pub(super) const POST: u8 = 5;
pub(super) const REFUSED: u8 = 6;

pub(super) fn frame(tag: u8, mut payload: Vec<u8>) -> Vec<u8> {
    payload.insert(0, tag);
    payload
}

pub(super) fn archive(id: Uuid, bytes: &[u8]) -> Result<Snapshot> {
    let session = Snapshot::decode(bytes)?;
    if session.id != id {
        return Err(Error::Protocol);
    }
    Ok(session)
}

pub(super) fn valid(name: &str) -> Result<()> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 80
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(Error::Name);
    }
    Ok(())
}

pub(super) fn parse_name(bytes: &[u8]) -> Result<(String, &[u8])> {
    let (&len, bytes) = bytes.split_first().ok_or(Error::Protocol)?;
    let (label, rest) = bytes
        .split_at_checked(len as usize)
        .ok_or(Error::Protocol)?;
    let name = std::str::from_utf8(label).map_err(|_| Error::Name)?;
    valid(name)?;
    Ok((name.to_owned(), rest))
}

pub(super) fn roster(members: &[Member]) -> Vec<u8> {
    let mut bytes = vec![ROSTER];
    for member in members {
        bytes.extend(member.id.as_bytes());
        bytes.push(member.name.len() as u8);
        bytes.extend(member.name.as_bytes());
    }
    bytes
}

pub(super) fn parse_roster(mut bytes: &[u8], me: &Member) -> Result<Vec<Member>> {
    let mut members: Vec<Member> = vec![];
    while !bytes.is_empty() {
        let (raw, rest) = bytes.split_at_checked(16).ok_or(Error::Protocol)?;
        let id = identifier(raw)?;
        let (name, rest) = parse_name(rest)?;
        if members.len() > MAX_GUESTS
            || members
                .iter()
                .any(|m| m.id == id || m.name.to_lowercase() == name.to_lowercase())
        {
            return Err(Error::Protocol);
        }
        members.push(Member { id, name });
        bytes = rest;
    }
    if !members.get(1..).is_some_and(|guests| guests.contains(me)) {
        return Err(Error::Protocol);
    }
    Ok(members)
}

pub(super) fn identifier(bytes: &[u8]) -> Result<Uuid> {
    Uuid::from_slice(bytes)
        .ok()
        .filter(|id| !id.is_nil())
        .ok_or(Error::Protocol)
}

// No remote diagnostic strings, even for join failures.
pub(super) fn refusal(error: &Error) -> Vec<u8> {
    vec![
        REFUSED,
        match error {
            Error::Duplicate => 1,
            Error::Conflict => 2,
            Error::Full => 3,
            _ => 0,
        },
    ]
}

pub(super) fn reason(bytes: &[u8]) -> Error {
    match bytes {
        [1] => Error::Duplicate,
        [2] => Error::Conflict,
        [3] => Error::Full,
        _ => Error::Protocol,
    }
}
