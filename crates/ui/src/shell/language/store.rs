//! What the server knows about each open file, and what it reported.
//!
//! Results describe the text that the server was last sent. Those that
//! rust-analyzer passes on from the compiler describe the saved file, and keep
//! the position they had there however often they're repeated. Both have to
//! follow every edit made since then.
use super::{Mark, config::Kind};
use forge_lsp::{Diagnostic, Severity};
use gpui_component::input::{InputEditsEvent, Position, Rope, RopeExt};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Row {
    File {
        path: PathBuf,
        errors: usize,
        warnings: usize,
    },
    Found {
        path: Arc<Path>,
        index: usize,
    },
    /// An entry of the active file's outline.
    Syntax(usize),
}

/// One replacement, with the bytes that it left alone at both ends removed.
#[derive(Clone)]
struct Edit {
    before: Rope,
    after: Rope,
    start: usize,
    old_end: usize,
    new_end: usize,
}

struct Document {
    path: PathBuf,
    kind: Option<Kind>,
    revision: u64,
    sent: Option<u64>,
    text: Rope,
    saved: Rope,
    synced: Rope,
    /// Made after `synced`.
    edits: Vec<Edit>,
}

struct Found {
    reported: Diagnostic,
    /// The text that `reported` describes, if the file is open.
    base: Option<Arc<Rope>>,
    /// Where it is now. `None` once its text was deleted.
    current: Option<Diagnostic>,
}

struct Results {
    /// Whose results these are. Servers also report on other files, such as
    /// a manifest.
    kind: Kind,
    found: Vec<Found>,
    stamp: u64,
}

impl Results {
    fn current(&self) -> impl Iterator<Item = (usize, &Diagnostic)> {
        let items = self.found.iter().enumerate();
        items.filter_map(|(i, found)| Some((i, found.current.as_ref()?)))
    }
}

fn from_compiler(kind: Kind, item: &Diagnostic) -> bool {
    kind == Kind::Rust && item.source.as_deref() != Some("rust-analyzer")
}

#[derive(Default)]
pub(super) struct Store {
    documents: HashMap<Uuid, Document>,
    results: BTreeMap<PathBuf, Results>,
    stamp: u64,
}

impl Edit {
    fn new(before: Rope, after: Rope, start: usize, old_end: usize, new_end: usize) -> Self {
        let mut edit = Self {
            before,
            after,
            start,
            old_end,
            new_end,
        };
        // Reloading or formatting replaces the whole text. Most of it is
        // usually the same, and results there shouldn't move.
        if start < old_end && start < new_end {
            let old = edit.before.slice(start..old_end).to_string();
            let new = edit.after.slice(start..new_end).to_string();
            let same = |(a, b): &(u8, u8)| a == b;
            let front = old.bytes().zip(new.bytes()).take_while(same).count();
            let rest = old.len().min(new.len()) - front;
            let back = old
                .bytes()
                .rev()
                .zip(new.bytes().rev())
                .take(rest)
                .take_while(same)
                .count();
            edit.start += front;
            edit.old_end -= back;
            edit.new_end -= back;
        }
        edit
    }

    fn between(before: &Rope, after: &Rope) -> Self {
        Self::new(before.clone(), after.clone(), 0, before.len(), after.len())
    }

    fn apply(&self, current: &mut Option<Diagnostic>) {
        let Some(item) = current else {
            return;
        };
        let start = self.before.position_to_offset(&item.range.start);
        let end = self.before.position_to_offset(&item.range.end);
        if end < self.start {
            return;
        }
        if self.start <= start && end <= self.old_end && self.start < self.old_end {
            // Rewritten text often still has the same problem in the same
            // place, and then the server won't repeat it.
            if self.start == self.new_end {
                *current = None;
            }
            return;
        }
        let moved = |offset: usize| offset - self.old_end + self.new_end;
        let start = if start >= self.old_end {
            moved(start)
        } else if start > self.start {
            self.new_end
        } else {
            start
        };
        let end = if end <= self.start {
            end
        } else if end >= self.old_end {
            moved(end)
        } else {
            self.start
        };
        item.range.start = self.after.offset_to_position(start);
        item.range.end = self.after.offset_to_position(end.max(start));
    }
}

impl Store {
    /// Identifies a new set of results, so that views know when to refresh.
    pub fn stamp(&mut self) -> u64 {
        self.stamp += 1;
        self.stamp
    }

    pub fn latest(&self) -> u64 {
        self.stamp
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.documents.contains_key(&id)
    }

    pub fn is_open(&self, path: &Path) -> bool {
        self.documents.values().any(|d| d.path == path)
    }

    /// `saved` is the text on disk, which differs in a modified buffer.
    pub fn open(&mut self, id: Uuid, path: PathBuf, revision: u64, text: Rope, saved: Rope) {
        if let Some(results) = self.results.get_mut(&path) {
            let base = Arc::new(saved.clone());
            let edit = Edit::between(&saved, &text);
            for found in &mut results.found {
                found.base = Some(base.clone());
                edit.apply(&mut found.current);
            }
            self.stamp += 1;
            results.stamp = self.stamp;
        }
        self.documents.insert(
            id,
            Document {
                kind: Kind::of(&path),
                path,
                revision,
                sent: None,
                synced: text.clone(),
                saved,
                text,
                edits: vec![],
            },
        );
    }

    /// The buffer has no unsaved edits.
    pub fn clean(&mut self, id: Uuid) {
        if let Some(document) = self.documents.get_mut(&id) {
            document.saved = document.text.clone();
        }
    }

    /// Returns the closed files that the server had open.
    pub fn retain(&mut self, keep: impl Fn(Uuid, &Path) -> bool) -> Vec<PathBuf> {
        let mut closed = Vec::new();
        self.documents.retain(|id, document| {
            let keep = keep(*id, &document.path);
            if !keep {
                // Unsaved edits are gone.
                if let Some(results) = self.results.get_mut(&document.path) {
                    for found in &mut results.found {
                        found.base = None;
                        found.current = Some(found.reported.clone());
                    }
                    self.stamp += 1;
                    results.stamp = self.stamp;
                }
                if document.sent.is_some() {
                    closed.push(document.path.clone());
                }
            }
            keep
        });
        closed
    }

    pub fn edited(&mut self, id: Uuid, revision: u64, event: &InputEditsEvent) {
        self.replace(
            id,
            revision,
            event.edits().iter().map(|(edit, after)| {
                let range = (edit.start_byte, edit.old_end_byte, edit.new_end_byte);
                (range, after.clone())
            }),
        );
    }

    fn replace(
        &mut self,
        id: Uuid,
        revision: u64,
        edits: impl Iterator<Item = ((usize, usize, usize), Rope)>,
    ) {
        let Some(document) = self.documents.get_mut(&id) else {
            return;
        };
        document.revision = revision;
        let first = document.edits.len();
        for ((start, old_end, new_end), after) in edits {
            let before = std::mem::replace(&mut document.text, after.clone());
            let edit = Edit::new(before, after, start, old_end, new_end);
            document.edits.push(edit);
        }
        if let Some(results) = self.results.get_mut(&document.path) {
            let mut last: Option<(Arc<Rope>, bool)> = None;
            for found in &mut results.found {
                // Undo brings back what a deletion removed. Most results
                // share their base, so it's only compared once.
                let restored = found.base.as_ref().is_some_and(|base| match &last {
                    Some((known, same)) if Arc::ptr_eq(known, base) => *same,
                    _ => {
                        let same = **base == document.text;
                        last = Some((base.clone(), same));
                        same
                    }
                });
                if restored {
                    found.current = Some(found.reported.clone());
                } else {
                    for edit in &document.edits[first..] {
                        edit.apply(&mut found.current);
                    }
                }
            }
            self.stamp += 1;
            results.stamp = self.stamp;
        }
        if document.sent.is_none() {
            document.edits.clear();
        }
    }

    /// `None` for an unknown file, `Some(None)` for one the server lacks.
    pub fn sent_revision(&self, id: Uuid) -> Option<Option<u64>> {
        self.documents.get(&id).map(|d| d.sent)
    }

    pub fn sent(&mut self, id: Uuid, revision: u64, text: &Rope) -> Option<PathBuf> {
        let document = self.documents.get_mut(&id)?;
        document.revision = revision;
        document.sent = Some(revision);
        document.synced = text.clone();
        document.text = text.clone();
        document.edits.clear();
        Some(document.path.clone())
    }

    /// The next server starts without any open files.
    pub fn unsent(&mut self, kind: Kind) {
        for document in self.documents.values_mut() {
            if document.kind == Some(kind) {
                document.sent = None;
                document.edits.clear();
            }
        }
    }

    pub fn synced(&self, kind: Kind) -> bool {
        let mut documents = self.documents.values();
        documents.all(|d| d.kind != Some(kind) || d.sent == Some(d.revision))
    }

    pub fn publish(&mut self, kind: Kind, path: PathBuf, items: Vec<Diagnostic>) {
        let stamp = self.stamp();
        let document = self.documents.values().find(|d| d.path == path);
        if items.is_empty() && document.is_none() {
            self.results.remove(&path);
            return;
        }
        let known = self.results.remove(&path).map_or(vec![], |r| r.found);
        let bases = document.map(|document| {
            let unsaved = Edit::between(&document.saved, &document.text);
            let synced = Arc::new(document.synced.clone());
            let saved = Arc::new(document.saved.clone());
            (document, unsaved, synced, saved)
        });
        let mut found: Vec<Found> = Vec::with_capacity(items.len());
        for reported in items {
            let compiler = from_compiler(kind, &reported);
            let mut current = Some(reported.clone());
            let base = match &bases {
                None => None,
                // Repeated, not checked again. Keep following it.
                Some(_)
                    if compiler
                        && let Some(old) = known.iter().find(|f| f.reported == reported) =>
                {
                    current.clone_from(&old.current);
                    old.base.clone()
                }
                Some((_, unsaved, _, saved)) if compiler => {
                    unsaved.apply(&mut current);
                    Some(saved.clone())
                }
                Some((document, _, synced, _)) => {
                    for edit in &document.edits {
                        edit.apply(&mut current);
                    }
                    Some(synced.clone())
                }
            };
            found.push(Found {
                reported,
                base,
                current,
            });
        }
        self.results.insert(path, Results { kind, found, stamp });
    }

    pub fn clear_results(&mut self, kind: Kind) {
        self.results.retain(|_, results| results.kind != kind);
        self.stamp += 1;
    }

    pub fn has_results(&self, path: &Path) -> bool {
        self.results.contains_key(path)
    }

    /// Zero until the server reports something about this file.
    pub fn results_stamp(&self, path: &Path) -> u64 {
        self.results.get(path).map_or(0, |r| r.stamp)
    }

    pub fn get(&self, path: &Path, index: usize) -> Option<&Diagnostic> {
        self.results.get(path)?.found.get(index)?.current.as_ref()
    }

    /// In the order that the editor component needs.
    pub fn marks(&self, path: &Path, text: &Rope) -> Vec<Mark> {
        let Some(results) = self.results.get(path) else {
            return vec![];
        };
        let mut items: Vec<_> = results.current().map(|(_, item)| item).collect();
        items.sort_by_key(|item| (item.range.start, item.range.end));
        items.into_iter().map(|item| mark(item, text)).collect()
    }

    /// Adds every problem, with the files that have errors first. Returns the
    /// number of errors and of everything else.
    pub fn rows(&self, rows: &mut Vec<Row>) -> (usize, usize) {
        let mut files: Vec<_> = self
            .results
            .iter()
            .filter_map(|(path, results)| {
                let mut items: Vec<_> = results.current().collect();
                items.sort_by_key(|(_, item)| (item.severity, item.range.start));
                let errors = items
                    .iter()
                    .filter(|(_, item)| item.severity == Severity::Error)
                    .count();
                (!items.is_empty()).then_some((path, items, errors))
            })
            .collect();
        files.sort_by_key(|(_, _, errors)| *errors == 0);
        let mut total = (0, 0);
        for (path, items, errors) in files {
            let warnings = items.len() - errors;
            total.0 += errors;
            total.1 += warnings;
            rows.push(Row::File {
                path: path.clone(),
                errors,
                warnings,
            });
            let shared: Arc<Path> = path.as_path().into();
            rows.extend(items.into_iter().map(|(index, _)| Row::Found {
                path: shared.clone(),
                index,
            }));
        }
        total
    }

    /// Plain text for the assistant. Other files are left out entirely,
    /// including from the totals.
    pub fn report(&self, limit: usize, visible: impl Fn(&Path) -> bool) -> String {
        let mut rows = Vec::new();
        self.rows(&mut rows);
        let mut items: Vec<_> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Found { path, index } if visible(path) => {
                    Some((path, self.get(path, *index)?))
                }
                _ => None,
            })
            .collect();
        if items.is_empty() {
            return "No problems reported.".into();
        }
        items.sort_by_key(|(_, item)| item.severity);
        let errors = items
            .iter()
            .filter(|(_, item)| item.severity == Severity::Error)
            .count();
        let mut text = counts(errors, items.len() - errors);
        for (path, item) in items.iter().take(limit) {
            let path = path
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let start = item.range.start;
            let _ = write!(
                text,
                "\n{path}:{}:{} {}",
                start.line + 1,
                start.character + 1,
                match item.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Info => "info",
                },
            );
            if let Some(code) = &item.code {
                let _ = write!(text, "[{code}]");
            }
            // The compiler explains itself over several lines.
            let words: Vec<_> = item.message.split_whitespace().collect();
            let message: String = words.join(" ").chars().take(400).collect();
            let _ = write!(text, " {message}");
        }
        if items.len() > limit {
            let _ = write!(text, "\n{} more not shown.", items.len() - limit);
        }
        text
    }
}

pub(super) fn counts(errors: usize, warnings: usize) -> String {
    let count = |n: usize, word: &str| match n {
        1 => format!("1 {word}"),
        n => format!("{n} {word}s"),
    };
    match (errors, warnings) {
        (0, 0) => "No problems".into(),
        (0, n) => count(n, "warning"),
        (n, 0) => count(n, "error"),
        (e, w) => format!("{}, {}", count(e, "error"), count(w, "warning")),
    }
}

fn mark(item: &Diagnostic, text: &Rope) -> Mark {
    let mut range = item.range;
    // "Expected a semicolon" has no width. Underline the character before
    // it, or the one after it at the start of a line.
    if range.start == range.end {
        if range.start.character > 0 {
            range.start.character -= 1;
        } else if text.slice_line(range.start.line as usize).len() > 0 {
            range.end.character += 1;
        }
    }
    lsp_types::Diagnostic {
        range: lsp_types::Range::new(
            Position::new(range.start.line, range.start.character),
            Position::new(range.end.line, range.end.character),
        ),
        severity: Some(match item.severity {
            Severity::Error => lsp_types::DiagnosticSeverity::ERROR,
            Severity::Warning => lsp_types::DiagnosticSeverity::WARNING,
            Severity::Info => lsp_types::DiagnosticSeverity::INFORMATION,
        }),
        code: item.code.clone().map(lsp_types::NumberOrString::String),
        source: item.source.clone(),
        message: item.message.clone(),
        ..Default::default()
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::Range;

    fn item(line: u32, columns: std::ops::Range<u32>, severity: Severity) -> Diagnostic {
        Diagnostic {
            range: Range::new(
                Position::new(line, columns.start),
                Position::new(line, columns.end),
            ),
            severity,
            message: "expected `u8`,\n   found `&str`".into(),
            code: Some("E0308".into()),
            source: Some("rust-analyzer".into()),
        }
    }

    fn compiled(line: u32, columns: std::ops::Range<u32>) -> Diagnostic {
        Diagnostic {
            source: Some("rustc".into()),
            ..item(line, columns, Severity::Error)
        }
    }

    struct Buffer {
        store: Store,
        id: Uuid,
        text: String,
        revision: u64,
    }

    impl Buffer {
        fn new(text: &str) -> Self {
            let mut store = Store::default();
            let id = Uuid::new_v4();
            store.open(id, "a.rs".into(), 0, text.into(), text.into());
            store.sent(id, 0, &text.into());
            Self {
                store,
                id,
                text: text.into(),
                revision: 0,
            }
        }

        fn edit(&mut self, old: &str, new: &str) {
            let start = self.text.find(old).unwrap();
            self.text.replace_range(start..start + old.len(), new);
            self.revision += 1;
            let edit = (
                (start, start + old.len(), start + new.len()),
                self.text.as_str().into(),
            );
            self.store
                .replace(self.id, self.revision, std::iter::once(edit));
        }

        fn sync(&mut self) {
            let text = self.text.as_str().into();
            self.store.sent(self.id, self.revision, &text);
        }

        /// The text that each result is attached to.
        fn marked(&self) -> Vec<String> {
            let rope = Rope::from(self.text.as_str());
            self.store.results[Path::new("a.rs")]
                .current()
                .map(|(_, item)| {
                    let start = rope.position_to_offset(&item.range.start);
                    let end = rope.position_to_offset(&item.range.end);
                    self.text[start..end].to_owned()
                })
                .collect()
        }
    }

    const TEXT: &str = "let é = 1;\nlet bad: u8 = \"🦀\";\nlet z = 2;\n";

    #[test]
    fn results_follow_the_text_while_typing() {
        let mut b = Buffer::new(TEXT);
        b.store.publish(
            Kind::Rust,
            "a.rs".into(),
            vec![item(1, 14..17, Severity::Error)],
        );
        assert_eq!(b.marked(), ["\"🦀\""]);
        b.edit("let é", "// 🦀\n\nlet é");
        b.edit("bad", "é🦀");
        b.edit("z = 2", "z = 20");
        assert_eq!(b.marked(), ["\"🦀\""]);
        // Typing at either edge or inside keeps the rest marked.
        b.edit("\"🦀\"", "&\"🦀\"");
        assert_eq!(b.marked(), ["\"🦀\""]);
        b.edit("🦀\";", "🦀🦀\";");
        assert_eq!(b.marked(), ["\"🦀🦀\""]);
        b.edit("= &\"", "= ");
        assert_eq!(b.marked(), ["🦀🦀\""]);
    }

    #[test]
    fn deleted_results_disappear_and_undo_restores_them() {
        let mut b = Buffer::new(TEXT);
        b.store.publish(
            Kind::Rust,
            "a.rs".into(),
            vec![item(1, 14..17, Severity::Error)],
        );
        b.edit("let bad: u8 = \"🦀\";\n", "");
        assert!(b.marked().is_empty());
        b.edit("let z", "let bad: u8 = \"🦀\";\nlet z");
        assert_eq!(b.text, TEXT);
        assert_eq!(b.marked(), ["\"🦀\""]);
    }

    #[test]
    fn replacing_the_whole_text_only_affects_what_changed() {
        let mut b = Buffer::new(TEXT);
        b.store.publish(
            Kind::Rust,
            "a.rs".into(),
            vec![item(1, 14..17, Severity::Error)],
        );
        let formatted = TEXT.replace("let é = 1;", "let é   =   1;\n");
        b.edit(TEXT, &formatted);
        assert_eq!(b.marked(), ["\"🦀\""]);
        // Changes on both sides leave the server to decide.
        let text = b.text.clone();
        b.edit(&text, TEXT);
        b.edit(TEXT, "LET é = 1;\nlet bad: u8 = \"🦀\";\nlet z = 3;\n");
        assert_eq!(b.marked(), ["\"🦀\""]);
    }

    #[test]
    fn late_results_are_moved_by_the_edits_the_server_has_not_seen() {
        let mut b = Buffer::new(TEXT);
        b.edit("let é", "\n\nlet é");
        assert!(!b.store.synced(Kind::Rust));
        b.store.publish(
            Kind::Rust,
            "a.rs".into(),
            vec![item(1, 14..17, Severity::Error)],
        );
        assert_eq!(b.marked(), ["\"🦀\""]);
        b.sync();
        assert!(b.store.synced(Kind::Rust));
        b.store.publish(
            Kind::Rust,
            "a.rs".into(),
            vec![item(3, 14..17, Severity::Error)],
        );
        assert_eq!(b.marked(), ["\"🦀\""]);
    }

    #[test]
    fn compiler_results_stay_put_when_the_server_repeats_their_saved_position() {
        let mut b = Buffer::new(TEXT);
        let error = || vec![compiled(1, 14..17)];
        b.store.publish(Kind::Rust, "a.rs".into(), error());
        b.edit("let é", "\n\nlet é");
        b.sync();
        b.store.publish(Kind::Rust, "a.rs".into(), error());
        assert_eq!(b.marked(), ["\"🦀\""]);
        // Another change at the top, and one that removes it altogether.
        b.edit("let é", "\nlet é");
        b.edit("let bad: u8 = \"🦀\";\n", "");
        b.sync();
        b.store.publish(Kind::Rust, "a.rs".into(), error());
        assert!(b.marked().is_empty());

        // A check can also start while the buffer has unsaved edits.
        let mut b = Buffer::new(TEXT);
        b.edit("let é", "\n\nlet é");
        b.sync();
        b.store.publish(Kind::Rust, "a.rs".into(), error());
        assert_eq!(b.marked(), ["\"🦀\""]);
        // After a save the same check reports the new position.
        b.store.clean(b.id);
        b.store.publish(Kind::Rust, "a.rs".into(), vec![]);
        b.store
            .publish(Kind::Rust, "a.rs".into(), vec![compiled(3, 14..17)]);
        assert_eq!(b.marked(), ["\"🦀\""]);
    }

    #[test]
    fn results_from_before_a_file_was_opened_follow_it_and_closing_resets_them() {
        let mut b = Buffer::new(TEXT);
        b.store
            .publish(Kind::Rust, "b.rs".into(), vec![compiled(0, 4..5)]);
        let id = Uuid::new_v4();
        let edited = format!("// note\n{TEXT}");
        b.store
            .open(id, "b.rs".into(), 3, edited.as_str().into(), TEXT.into());
        let line = |store: &Store| store.get(Path::new("b.rs"), 0).unwrap().range.start.line;
        assert_eq!(line(&b.store), 1);
        b.store.sent(id, 3, &edited.as_str().into());
        let own = b.id;
        assert_eq!(b.store.retain(|id, _| id == own), [PathBuf::from("b.rs")]);
        assert_eq!(line(&b.store), 0);
    }

    #[test]
    fn rows_and_the_report_put_errors_first_and_hide_private_files() {
        let mut b = Buffer::new(TEXT);
        let warning = || item(0, 4..5, Severity::Warning);
        b.store.publish(Kind::Rust, "a.rs".into(), vec![warning()]);
        b.store.publish(
            Kind::Rust,
            "z.rs".into(),
            vec![warning(), item(8, 2..3, Severity::Error)],
        );
        b.store.publish(
            Kind::Rust,
            ".hidden.rs".into(),
            vec![item(0, 0..1, Severity::Error)],
        );
        let mut rows = Vec::new();
        assert_eq!(b.store.rows(&mut rows), (2, 2));
        let found = |path: &str, index| Row::Found {
            path: Path::new(path).into(),
            index,
        };
        let file = |path: &str, errors, warnings| Row::File {
            path: path.into(),
            errors,
            warnings,
        };
        let expected = [
            file(".hidden.rs", 1, 0),
            found(".hidden.rs", 0),
            file("z.rs", 1, 1),
            found("z.rs", 1),
            found("z.rs", 0),
            file("a.rs", 0, 1),
            found("a.rs", 0),
        ];
        assert_eq!(rows, expected);

        let visible = |path: &Path| !path.starts_with(".hidden.rs");
        let expected = "1 error, 2 warnings\n\
            z.rs:9:3 error[E0308] expected `u8`, found `&str`\n\
            z.rs:1:5 warning[E0308] expected `u8`, found `&str`\n\
            1 more not shown.";
        assert_eq!(b.store.report(2, visible), expected);

        // An empty list removes a file, and keeps an open one covered.
        for path in ["a.rs", "z.rs", ".hidden.rs"] {
            b.store.publish(Kind::Rust, path.into(), vec![]);
        }
        rows.clear();
        assert_eq!(b.store.rows(&mut rows), (0, 0));
        assert!(rows.is_empty());
        assert!(b.store.has_results(Path::new("a.rs")));
        assert!(!b.store.has_results(Path::new("z.rs")));
        let none = "No problems reported.";
        assert_eq!(b.store.report(2, visible), none);
    }

    #[test]
    fn empty_ranges_get_a_visible_mark() {
        let text = Rope::from("let a = 1\n\nb");
        for (line, column, expected) in [(0, 9, 8..9), (1, 0, 0..0), (2, 0, 0..1)] {
            let mark = mark(&item(line, column..column, Severity::Error), &text);
            let (start, end) = (mark.range.start, mark.range.end);
            assert_eq!(start.character..end.character, expected, "line {line}");
        }
    }
}
