//! Offline collaboration. All I/O is blocking. Run outside the UI thread.
//! Archives and participant labels are untrusted, unsigned, and unencrypted.

mod archive;
mod store;

pub use archive::*;
pub use store::*;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("Invalid session data: {0}")]
    Invalid(&'static str),
    #[error("Unsupported session version")]
    Version,
    #[error("Session exceeds 24 MiB or 10,000 messages")]
    Full,
    #[error("A session or message with this ID has different content")]
    Conflict,
    #[error("Session does not exist")]
    Missing,
    #[error("Invalid session format")]
    Format(#[from] serde_json::Error),
    #[error("Session database error")]
    Database(#[from] rusqlite::Error),
    #[error("File already exists. Choose a new name.")]
    Exists,
    #[error("File operation failed: {0}")]
    Io(#[from] std::io::Error),
}
