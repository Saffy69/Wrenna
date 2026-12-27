//! One private SQLite file per profile. Reads are lazy on a fresh install.
//! A write compares the snapshot generation *inside* an immediate transaction.
//! No network call can hold a file lock.
use crate::{
    Error, Installed, Listing, Result,
    manifest::{MAX_CATALOG, MAX_ENTRIES, MAX_PACKAGE, identifier},
};
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::{collections::BTreeMap, fs, io, path::Path, time::Duration};

#[derive(Default)]
pub(crate) struct State {
    pub generation: i64,
    pub cache: Option<Vec<u8>>,
    pub installed: BTreeMap<String, Installed>,
    pub unreadable: Vec<String>,
}

pub(crate) enum Change<'a> {
    Catalog(&'a [u8]),
    Install(&'a Listing, &'a [u8]),
    Enabled(&'a str, bool),
    Remove(&'a str),
}

fn file_metadata(path: &Path) -> io::Result<fs::Metadata> {
    // A concurrent Windows writer can hold the rollback journal exclusively
    // or mark it for deletion. This check runs before SQLite's busy timeout.
    // Recheck the path after a short wait, never treat an error as permission
    // to follow a link, and never replay a transaction.
    #[cfg(windows)]
    for millis in [5, 10, 20, 40, 80, 160] {
        match fs::symlink_metadata(path) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33 | 303)) => {
                std::thread::sleep(Duration::from_millis(millis));
            }
            result => return result,
        }
    }
    fs::symlink_metadata(path)
}

fn database(path: &Path, write: bool) -> Result<Option<Connection>> {
    for suffix in ["", "-journal", "-shm", "-wal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match file_metadata(Path::new(&file)) {
            Ok(meta) if !meta.is_file() => {
                return Err(Error::Invalid("unsafe extension storage path"));
            }
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if suffix.is_empty() && !write {
                    return Ok(None);
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    let access = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
    } else {
        // Allow SQLite to recover an interrupted transaction's journal on
        // first read. Without CREATE a missing profile remains untouched.
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let db = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.pragma_update(None, "trusted_schema", false)?;
    Ok(Some(db))
}

fn version(db: &Connection) -> Result<i64> {
    match db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? {
        n @ (0 | 1) => Ok(n),
        _ => Err(Error::Invalid("unsupported extension profile version")),
    }
}

pub(crate) fn load(path: &Path) -> Result<State> {
    let Some(mut db) = database(path, false)? else {
        return Ok(State::default());
    };
    let tx = db.transaction()?;
    if version(&tx)? == 0 {
        // The first write can be interrupted before committing the schema.
        return Ok(State::default());
    }
    snapshot(&tx)
}

fn snapshot(db: &Connection) -> Result<State> {
    let (generation, cache) = db.query_row(
        "SELECT generation, substr(catalog, 1, ?) FROM registry WHERE id = 1",
        [MAX_CATALOG as i64 + 1],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut state = State {
        generation,
        cache,
        ..State::default()
    };
    let mut statement = db.prepare(
        "SELECT id, substr(pin, 1, ?1), substr(package, 1, ?1), enabled
         FROM installed ORDER BY id LIMIT ?2",
    )?;
    let mut rows = statement.query(params![MAX_PACKAGE as i64 + 1, MAX_ENTRIES as i64 + 1])?;
    while let Some(row) = rows.next()? {
        if state.installed.len() + state.unreadable.len() >= MAX_ENTRIES {
            return Err(Error::Invalid("extension profile is too large"));
        }
        let id: String = row.get(0)?;
        if !identifier(&id) {
            return Err(Error::Invalid("invalid ID in extension profile"));
        }
        let pin = row.get::<_, Vec<u8>>(1)?;
        let listing = serde_json::from_slice::<Listing>(&pin)
            .ok()
            .filter(|l| l.metadata.id == id && l.validate().is_ok());
        let Some(listing) = listing else {
            // Never use a damaged row as a source of actions. Keep it on disk
            // and allow explicit removal without hiding other installations.
            state.unreadable.push(id);
            continue;
        };
        let bytes = row.get::<_, Vec<u8>>(2)?;
        let data = listing.verify(&bytes).ok();
        state.installed.insert(
            id,
            Installed {
                listing,
                enabled: row.get(3)?,
                data,
            },
        );
    }
    Ok(state)
}

pub(crate) fn save(
    path: &Path,
    generation: i64,
    change: Change<'_>,
    cancelled: impl Fn() -> bool,
) -> Result<State> {
    let mut db = database(path, true)?.expect("write always opens a connection");
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if version(&tx)? == 0 {
        tx.execute_batch(
            "CREATE TABLE registry(
                id INTEGER PRIMARY KEY CHECK (id=1),
                generation INTEGER NOT NULL, catalog BLOB
             ) STRICT;
             INSERT INTO registry VALUES (1, 0, NULL);
             CREATE TABLE installed(
                id TEXT PRIMARY KEY, pin BLOB NOT NULL, package BLOB NOT NULL,
                enabled INTEGER NOT NULL CHECK (enabled IN (0,1))
             ) STRICT;
             PRAGMA user_version = 1;",
        )?;
    }
    if tx.execute(
        "UPDATE registry SET generation = generation + 1 WHERE generation = ?",
        [generation],
    )? != 1
    {
        return Err(Error::Stale);
    }
    let changed = match change {
        Change::Catalog(bytes) => tx.execute("UPDATE registry SET catalog = ?", [bytes])?,
        Change::Install(listing, bytes) => {
            let pin = serde_json::to_vec(listing)
                .map_err(|_| Error::Invalid("invalid installed listing"))?;
            tx.execute(
                "INSERT INTO installed(id, pin, package, enabled) VALUES (?, ?, ?, 1)
                 ON CONFLICT(id) DO UPDATE SET pin=excluded.pin, package=excluded.package",
                params![listing.metadata.id, pin, bytes],
            )?
        }
        Change::Enabled(id, value) => tx.execute(
            "UPDATE installed SET enabled = ? WHERE id = ?",
            params![value, id],
        )?,
        Change::Remove(id) => tx.execute("DELETE FROM installed WHERE id = ?", [id])?,
    };
    if changed != 1 {
        return Err(Error::Unavailable);
    }
    let next = snapshot(&tx)?;
    if cancelled() {
        return Err(Error::Cancelled);
    }
    tx.commit()?;
    Ok(next)
}
