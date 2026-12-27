use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};
use uuid::Uuid;

pub const MAX_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_FILES: usize = 4;
pub const MAX_POSTS: usize = 10_000;
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub version: u32,
    pub id: Uuid,
    pub title: String,
    #[serde(deserialize_with = "limited::<_, _, MAX_POSTS>")]
    pub posts: Vec<Post>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Post {
    pub id: Uuid,
    /// Unix milliseconds. Display order uses (at, id), independent of references.
    pub at: i64,
    /// Public, self-asserted identifier, scoped to this session.
    pub participant: Uuid,
    pub author: String,
    pub room: usize,
    /// Includes inline code and fenced snippets.
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<Uuid>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "limited::<_, _, MAX_FILES>"
    )]
    pub files: Vec<Attachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reaction: Option<Reaction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<Call>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Reaction {
    Heart,
    Like,
}

/// Construct an external URL only at the point of an explicit user action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: Uuid,
    pub audio_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    pub name: String,
    #[serde(serialize_with = "encode_bytes", deserialize_with = "decode_bytes")]
    pub bytes: Vec<u8>,
}

fn encode_bytes<S: Serializer>(data: &[u8], s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_str(&STANDARD.encode(data))
}

fn decode_bytes<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<u8>, D::Error> {
    let data = String::deserialize(d)?;
    if data.len() > MAX_FILE_BYTES.div_ceil(3) * 4 {
        return Err(de::Error::custom("Attachment too large"));
    }
    STANDARD.decode(data).map_err(de::Error::custom)
}

// Check array lengths during parsing. Even a bounded file can contain millions
// of short records. Never preallocate from an untrusted length hint.
fn limited<'de, D: Deserializer<'de>, T: Deserialize<'de>, const N: usize>(
    d: D,
) -> std::result::Result<Vec<T>, D::Error> {
    struct Items<T, const N: usize>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const N: usize> de::Visitor<'de> for Items<T, N> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "an array of at most {N} items")
        }
        fn visit_seq<A: de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Vec<T>, A::Error> {
            let mut items = Vec::new();
            while items.len() < N {
                match seq.next_element()? {
                    None => return Ok(items),
                    Some(item) => items.push(item),
                }
            }
            if seq.next_element::<de::IgnoredAny>()?.is_some() {
                return Err(de::Error::custom("Too many items"));
            }
            Ok(items)
        }
    }
    d.deserialize_seq(Items::<T, N>(std::marker::PhantomData))
}

fn label(value: &str, limit: usize) -> bool {
    value.len() <= limit
        && !value.trim().is_empty()
        && !value.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl Attachment {
    pub fn validate(&self) -> Result<()> {
        let name = &self.name;
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || (stem.starts_with("COM") || stem.starts_with("LPT"))
            && (matches!(&stem[3..], "¹" | "²" | "³")
                || stem.len() == 4 && stem.as_bytes()[3].is_ascii_digit());
        if device
            || !label(name, 255)
            || name.starts_with('.')
            || name.ends_with('.')
            || name.trim() != name
            || name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        {
            return Err(Error::Invalid("expected a portable file name"));
        }
        if self.bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Invalid("attachment exceeds 4 MiB"));
        }
        Ok(())
    }
}

impl Post {
    /// Check one record. The store additionally checks the referenced message.
    pub fn validate(&self) -> Result<()> {
        if self.id.is_nil()
            || self.participant.is_nil()
            || self.room > 3
            || !label(&self.author, 80)
            || !(0..=253_402_300_799_999).contains(&self.at)
            || self.text.len() > 8192
            || self.quote.as_ref().is_some_and(|q| q.len() > 400)
            || self.files.len() > MAX_FILES
            || self.call.is_some_and(|call| {
                call.id.get_version() != Some(uuid::Version::Random)
                    || call.id.get_variant() != uuid::Variant::RFC4122
            })
        {
            return Err(Error::Invalid("invalid message fields"));
        }
        if self.reply_to.is_some() && self.parent.is_some()
            || self.target().is_some_and(|id| id.is_nil() || id == self.id)
        {
            return Err(Error::Invalid("invalid message reference"));
        }
        if self.reaction.is_some() {
            if self.parent.is_none()
                || !self.text.is_empty()
                || self.quote.is_some()
                || !self.files.is_empty()
                || self.call.is_some()
            {
                return Err(Error::Invalid("invalid reaction"));
            }
        } else if self.text.trim().is_empty() && self.files.is_empty() && self.call.is_none() {
            return Err(Error::Invalid("empty message"));
        }
        self.files.iter().try_for_each(Attachment::validate)
    }

    pub(crate) fn target(&self) -> Option<Uuid> {
        self.parent.or(self.reply_to)
    }

    pub(crate) fn check_target(
        &self,
        room: usize,
        is_reaction: bool,
        has_parent: bool,
    ) -> Result<()> {
        if room != self.room || is_reaction || self.reaction.is_none() && has_parent {
            return Err(Error::Invalid("invalid thread, reply or reaction target"));
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        Ok(serde_json::to_vec(self)?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Full);
        }
        let post: Self = serde_json::from_slice(bytes)?;
        post.validate()?;
        Ok(post)
    }
}

impl Snapshot {
    pub fn new(title: impl Into<String>) -> Result<Self> {
        let session = Self {
            version: VERSION,
            id: Uuid::new_v4(),
            title: title.into(),
            posts: Vec::new(),
        };
        session.check_graph()?;
        Ok(session)
    }

    pub(crate) fn check_graph(&self) -> Result<()> {
        if self.version != VERSION {
            return Err(Error::Version);
        }
        if self.id.is_nil() || !label(&self.title, 120) {
            return Err(Error::Invalid("invalid session ID or title"));
        }
        if self.posts.len() > MAX_POSTS {
            return Err(Error::Full);
        }
        let mut index = HashMap::with_capacity(self.posts.len());
        for post in &self.posts {
            post.validate()?;
            if index.insert(post.id, post).is_some() {
                return Err(Error::Conflict);
            }
        }
        // Each record has at most one outgoing reference. Walk iteratively so
        // a long chain of main replies cannot exhaust the stack.
        let mut visited = HashMap::new();
        for root in &self.posts {
            let mut post = root;
            loop {
                if let Some(previous) = visited.insert(post.id, root.id) {
                    if previous == root.id {
                        return Err(Error::Invalid("cyclic message reference"));
                    }
                    break;
                }
                let Some(id) = post.target() else { break };
                let target = index
                    .get(&id)
                    .ok_or(Error::Invalid("missing referenced message"))?;
                post.check_target(
                    target.room,
                    target.reaction.is_some(),
                    target.parent.is_some(),
                )?;
                post = target;
            }
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        self.check_graph()?;
        let mut out = Bounded(Vec::new());
        serde_json::to_writer(&mut out, self).map_err(|_| Error::Full)?;
        Ok(out.0)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::Full);
        }
        let mut snapshot: Self = serde_json::from_slice(bytes)?;
        snapshot.check_graph()?;
        snapshot.posts.sort_unstable_by_key(|p| (p.at, p.id));
        Ok(snapshot)
    }

    /// Read only the explicitly selected file. Never resolve attachment names.
    pub fn read(path: impl AsRef<Path>) -> Result<Self> {
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() {
            return Err(Error::Invalid("select a regular session file"));
        }
        if metadata.len() > MAX_BYTES as u64 {
            return Err(Error::Full);
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        File::open(path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Self::decode(&bytes)
    }

    /// Publish to a new, explicitly selected file. Existing files are never replaced.
    pub fn write(&self, path: impl AsRef<Path>) -> Result<()> {
        save_new(path, &self.encode()?)
    }
}

struct Bounded(Vec<u8>);

impl Write for Bounded {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + buf.len() > MAX_BYTES {
            return Err(std::io::Error::other("Session too large"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Atomic, no-clobber save for an archive or an explicitly downloaded attachment.
/// Use only a user-selected destination, never an incoming file name as a path.
pub fn save_new(path: impl AsRef<Path>, bytes: &[u8]) -> Result<()> {
    let path = path.as_ref();
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::Exists
        } else {
            Error::Io(e.error)
        }
    })?;
    Ok(())
}
