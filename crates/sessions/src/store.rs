use crate::{Error, MAX_BYTES, MAX_POSTS, Post, Result, Snapshot, VERSION};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{fs, path::Path};
use uuid::Uuid;

/// One profile. No history is read on open or when listing session titles.
pub struct Store(Connection);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub id: Uuid,
    pub title: String,
    pub count: usize,
    /// Encoded size including the snapshot envelope.
    pub bytes: usize,
    /// Local time of creation or last new message in Unix milliseconds.
    pub updated_at: i64,
}

impl Store {
    pub fn open(data_dir: impl AsRef<Path>, project: Option<Uuid>) -> Result<Self> {
        let dir = data_dir.as_ref().join("live-sessions");
        fs::create_dir_all(&dir)?;
        let profile = project.map_or_else(|| "local".to_owned(), |id| id.to_string());
        let db = Connection::open(dir.join(format!("{profile}.sqlite3")))?;
        db.pragma_update(None, "foreign_keys", true)?;
        match db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? {
            0 => db.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS sessions(
                    id BLOB PRIMARY KEY, title TEXT NOT NULL, local_id BLOB NOT NULL,
                    count INTEGER NOT NULL, bytes INTEGER NOT NULL, updated INTEGER NOT NULL,
                    recency INTEGER NOT NULL
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS recent ON sessions(recency DESC);
                 CREATE TABLE IF NOT EXISTS posts(
                    session BLOB NOT NULL REFERENCES sessions(id),
                    id BLOB NOT NULL, room INTEGER NOT NULL, is_reaction INTEGER NOT NULL,
                    has_parent INTEGER NOT NULL, payload BLOB NOT NULL, PRIMARY KEY(session, id)
                 ) STRICT;
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?,
            1 => (),
            _ => return Err(Error::Version),
        }
        Ok(Self(db))
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<Summary>> {
        let mut query = self.0.prepare(
            "SELECT id,title,count,bytes,updated FROM sessions ORDER BY recency DESC LIMIT ?",
        )?;
        let rows = query.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
            Ok(Summary {
                id: Uuid::from_bytes(row.get(0)?),
                title: row.get(1)?,
                count: row.get::<_, u32>(2)? as usize,
                bytes: row.get::<_, u32>(3)? as usize,
                updated_at: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Stable across reopens, independent of the display name. Imported profiles
    /// receive a fresh ID. This is metadata, never proof of identity.
    pub fn participant(&self, id: Uuid) -> Result<Uuid> {
        self.0
            .query_row(
                "SELECT local_id FROM sessions WHERE id=?",
                [id.as_bytes()],
                |row| Ok(Uuid::from_bytes(row.get(0)?)),
            )
            .optional()?
            .ok_or(Error::Missing)
    }

    pub fn create(&mut self, title: impl Into<String>) -> Result<Snapshot> {
        let session = Snapshot::new(title)?;
        self.merge(&session)?;
        Ok(session)
    }

    pub fn load(&self, id: Uuid) -> Result<Snapshot> {
        let tx = self.0.unchecked_transaction()?;
        let (title, count, bytes) = metadata(&tx, id)?.ok_or(Error::Missing)?;
        let mut query = tx.prepare("SELECT id,payload FROM posts WHERE session=?")?;
        let mut rows = query.query([id.as_bytes()])?;
        let mut session = Snapshot {
            version: VERSION,
            id,
            title,
            posts: Vec::new(),
        };
        let mut size = session.encode()?.len();
        while let Some(row) = rows.next()? {
            let payload: Vec<u8> = row.get(1)?;
            size += payload.len() + usize::from(!session.posts.is_empty());
            if size > bytes || session.posts.len() >= count {
                return Err(Error::Invalid("inconsistent session size"));
            }
            let post = Post::decode(&payload)?;
            if post.id != Uuid::from_bytes(row.get(0)?) {
                return Err(Error::Conflict);
            }
            session.posts.push(post);
        }
        if size != bytes || session.posts.len() != count {
            return Err(Error::Invalid("incomplete session"));
        }
        session.check_graph()?;
        session.posts.sort_unstable_by_key(|p| (p.at, p.id));
        Ok(session)
    }

    /// Accept one local or remote record without loading history. References
    /// must already exist. Returns false for an identical retransmission.
    pub fn append(&mut self, id: Uuid, post: &Post) -> Result<bool> {
        post.validate()?;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (_, count, bytes) = metadata(&tx, id)?.ok_or(Error::Missing)?;
        if let Some(target) = post.target() {
            // A reaction to a large file should never read or decode its bytes.
            let (room, is_reaction, has_parent) = tx
                .query_row(
                    "SELECT room,is_reaction,has_parent FROM posts WHERE session=? AND id=?",
                    params![id.as_bytes(), target.as_bytes()],
                    |row| Ok((row.get::<_, u8>(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .ok_or(Error::Invalid("missing referenced message"))?;
            post.check_target(room as usize, is_reaction, has_parent)?;
        }
        let added = insert(&tx, id, count, bytes, std::slice::from_ref(post))?;
        tx.commit()?;
        Ok(added != 0)
    }

    /// Merge a complete graph as one transaction. Keep offline additions.
    /// Returns the number of newly stored posts, including zero on replay.
    pub fn merge(&mut self, incoming: &Snapshot) -> Result<usize> {
        incoming.check_graph()?;
        let id = incoming.id;
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (count, bytes) = match metadata(&tx, id)? {
            Some((title, count, bytes)) if title == incoming.title => (count, bytes),
            Some(_) => return Err(Error::Conflict),
            None => {
                let header = Snapshot {
                    version: VERSION,
                    id,
                    title: incoming.title.clone(),
                    posts: Vec::new(),
                };
                let bytes = header.encode()?.len();
                let sql =
                    "INSERT INTO sessions VALUES(?,?,?,0,?,CAST(unixepoch('subsec')*1000 AS INT),
                        (SELECT coalesce(max(recency),0)+1 FROM sessions))";
                tx.execute(
                    sql,
                    params![
                        id.as_bytes(),
                        incoming.title,
                        Uuid::new_v4().as_bytes(),
                        bytes as i64
                    ],
                )?;
                (0, bytes)
            }
        };
        let added = insert(&tx, id, count, bytes, &incoming.posts)?;
        tx.commit()?;
        Ok(added)
    }

    pub fn import(&mut self, path: impl AsRef<Path>) -> Result<Snapshot> {
        let session = Snapshot::read(path)?;
        self.merge(&session)?;
        self.load(session.id)
    }

    pub fn export(&self, id: Uuid, path: impl AsRef<Path>) -> Result<()> {
        self.load(id)?.write(path)
    }
}

fn metadata(db: &Connection, id: Uuid) -> Result<Option<(String, usize, usize)>> {
    let meta = db
        .query_row(
            "SELECT title,count,bytes FROM sessions WHERE id=?",
            [id.as_bytes()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, u32>(1)? as usize,
                    row.get::<_, u32>(2)? as usize,
                ))
            },
        )
        .optional()?;
    if meta
        .as_ref()
        .is_some_and(|(_, count, bytes)| *count > MAX_POSTS || *bytes > MAX_BYTES)
    {
        return Err(Error::Full);
    }
    Ok(meta)
}

// v1 canonical JSON byte size = empty envelope + records + commas. Enforce it
// on the union, not just each incoming snapshot, before committing any change.
fn insert(
    db: &Connection,
    id: Uuid,
    count: usize,
    mut bytes: usize,
    posts: &[Post],
) -> Result<usize> {
    let mut compare = db.prepare("SELECT payload=?3 FROM posts WHERE session=?1 AND id=?2")?;
    let mut write = db.prepare(
        "INSERT INTO posts(session,id,payload,room,is_reaction,has_parent) VALUES(?,?,?,?,?,?)",
    )?;
    let mut added = 0;
    for post in posts {
        let data = serde_json::to_vec(post)?;
        let values = params![id.as_bytes(), post.id.as_bytes(), data];
        match compare.query_row(values, |row| row.get(0)).optional()? {
            Some(true) => continue,
            Some(false) => return Err(Error::Conflict),
            None => (),
        }
        bytes += data.len() + usize::from(count + added > 0);
        if bytes > MAX_BYTES || count + added >= MAX_POSTS {
            return Err(Error::Full);
        }
        write.execute(params![
            id.as_bytes(),
            post.id.as_bytes(),
            data,
            post.room as u8,
            post.reaction.is_some(),
            post.parent.is_some()
        ])?;
        added += 1;
    }
    if added > 0 {
        db.execute(
            "UPDATE sessions SET count=?,bytes=?,updated=CAST(unixepoch('subsec')*1000 AS INT),
                recency=(SELECT max(recency)+1 FROM sessions) WHERE id=?",
            params![(count + added) as i64, bytes as i64, id.as_bytes()],
        )?;
    }
    Ok(added)
}
