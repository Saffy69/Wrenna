//! A language server client without any UI. It runs one server process, keeps
//! the server's copy of open files current, reports diagnostics and answers
//! questions about the code.
//!
//! Columns in this API count characters, like the editor. The encoding agreed
//! with the server never leaves this crate.
mod client;
mod position;
mod process;
mod query;
mod session;
#[cfg(test)]
mod tests;
mod uri;
mod wire;

pub use process::Server;
pub use query::Answer;
pub use uri::locate;

use lsp_types::{CompletionItem, Range, TextEdit};
use std::{ffi::OsString, path::PathBuf, time::Duration};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    /// It may also have been too early, or about a file that isn't open.
    #[error("The language server is not available")]
    Closed,
    #[error("The language server sent an unexpected reply")]
    Protocol,
    #[error("There is nothing to rename here")]
    NoName,
    #[error("{0}")]
    Unsupported(&'static str),
    #[error("{0}")]
    Server(String),
}

/// How to start a server. Starting one can run code from the project, for
/// example a Cargo build script, so the host has to ask the user first.
#[derive(Clone, Debug)]
pub struct Spec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Applied on top of the inherited environment. `None` removes a name.
    pub env: Vec<(OsString, Option<OsString>)>,
    /// Canonical project folder. Results are matched against this path.
    pub root: PathBuf,
    /// Sent once, when the server starts.
    pub options: serde_json::Value,
    /// Answers to the sections that the server asks for, nested by name.
    pub settings: serde_json::Value,
    /// Ask for the problems of open files, for servers that don't send them.
    pub pull: bool,
    /// The host reports changes on disk with [`Server::changed`]. Without it
    /// the server watches the project by itself, if it can.
    pub watched: bool,
    /// Wait before the first restart. Doubles for each one after that.
    pub restart_delay: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: Severity,
    pub message: String,
    pub code: Option<String>,
    pub source: Option<String>,
}

/// The questions that this server has answers to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Features {
    pub hover: bool,
    pub definition: bool,
    pub references: bool,
    pub rename: bool,
    pub actions: bool,
    pub hints: bool,
    pub colors: bool,
    pub format: bool,
    /// `None` without any suggestions. Otherwise the characters after which
    /// they make sense before a word has been started.
    pub completion: Option<Vec<char>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Completions {
    pub items: Vec<CompletionItem>,
    /// A longer word can have results that aren't in this list.
    pub incomplete: bool,
}

/// What a name refers to, where that can change its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hue {
    Type,
    Function,
    Constant,
    Variable,
    Property,
}

impl Hue {
    fn of(kind: &str) -> Option<Self> {
        Some(match kind {
            "type" | "class" | "enum" | "interface" | "struct" | "typeParameter" | "enumMember"
            | "typeAlias" | "union" | "builtinType" | "selfTypeKeyword" => Self::Type,
            "function" | "method" | "macro" => Self::Function,
            "const" | "constParameter" | "static" => Self::Constant,
            "variable" | "parameter" => Self::Variable,
            "property" => Self::Property,
            _ => return None,
        })
    }
}

/// One use of a name. The path is relative inside the project and absolute
/// outside of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub path: PathBuf,
    pub range: Range,
    pub line: String,
}

/// Changes to one file of the project, which doesn't have to be open. The
/// edits are in order, don't overlap and all describe the unchanged text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEdit {
    pub path: PathBuf,
    pub edits: Vec<TextEdit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Created,
    Changed,
    Deleted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The server accepted the project and has every open document.
    Ready {
        version: Option<String>,
        features: Features,
    },
    /// Hints and colours may be different now, even in unchanged files.
    Stale,
    /// A short description of the current background work, if there is any.
    Working(Option<String>),
    /// The server's own account of its state, such as a manifest error.
    Health {
        ok: bool,
        settled: bool,
        message: Option<String>,
    },
    /// Replaces everything known about one file. The path is relative to the
    /// project. Files outside of it are left out.
    Diagnostics {
        path: PathBuf,
        items: Vec<Diagnostic>,
    },
    /// The server stopped by itself. Previous diagnostics no longer apply.
    Restarting { reason: String },
    /// The server is gone and won't be restarted. This is the last event.
    Failed { reason: String },
}
