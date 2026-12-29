//! On-demand project and syntax navigation. All disk walks and parses run off the UI thread.
use super::*;
use gpui_component::{
    highlighter::{Diagnostic, DiagnosticSeverity, LanguageRegistry},
    input::{Position, Rope, RopeExt},
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const FILE_LIMIT: usize = 30_000;
const SYMBOL_LIMIT: usize = 2_000;

/// Accept repository-style and native paths in Windows searches. Keep the
/// original path for display and opening. On Unix a backslash is a filename byte.
pub(super) fn path_key(key: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) && key.contains('\\') {
        key.replace('\\', "/").into()
    } else {
        key.into()
    }
}

#[derive(Clone)]
pub(super) enum Destination {
    File(PathBuf),
    Code(Position),
}

pub(super) struct Entry {
    pub label: String,
    pub detail: String,
    pub target: Destination,
    key: String,
    pub problem: bool,
    end_line: u32,
    pub(super) source_range: std::ops::Range<usize>,
}
impl Entry {
    fn file(path: PathBuf) -> Self {
        let label = path.display().to_string();
        Self {
            key: path_key(&label).to_lowercase(),
            label,
            detail: "File".into(),
            target: Destination::File(path),
            problem: false,
            end_line: 0,
            source_range: 0..0,
        }
    }
}

#[derive(Default)]
pub(super) struct Navigator {
    cancel: Arc<AtomicBool>,
    entries: Vec<Entry>,
    pub matches: Vec<usize>,
    pub message: String,
    query: Option<String>,
    started: bool,
    pub loading: bool,
}

impl Drop for Navigator {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Navigator {
    pub fn visible(&self) -> impl Iterator<Item = &Entry> {
        self.matches.iter().map(|i| &self.entries[*i])
    }
    pub fn filter(&mut self, draft: &str) {
        if self.query.as_deref() == Some(draft) {
            return;
        }
        self.query = Some(draft.to_owned());
        let q = draft.trim().to_lowercase();
        let file_query = path_key(&q);
        let mut groups: [Vec<usize>; 4] = Default::default();
        for (i, item) in self.entries.iter().enumerate() {
            let key = &item.key;
            let q = match item.target {
                Destination::File(_) => file_query.as_ref(),
                Destination::Code(_) => q.as_str(),
            };
            let name = key.rsplit('/').next().unwrap_or(key);
            let rank = if q.is_empty() || name == q {
                0
            } else if name.starts_with(q) {
                1
            } else if key.contains(q) {
                2
            } else {
                let mut letters = key.chars();
                if !q.chars().all(|c| letters.any(|l| l == c)) {
                    continue;
                }
                3
            };
            if groups[rank].len() < 150 {
                groups[rank].push(i);
            }
        }
        self.matches = groups.into_iter().flatten().take(150).collect();
    }
}

fn files(root: &Path, cancel: &AtomicBool) -> Vec<Entry> {
    let mut items = Vec::new();
    for file in files::walk(root).flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if file.file_type().is_some_and(|ty| ty.is_file())
            && let Ok(path) = file.path().strip_prefix(root)
        {
            items.push(Entry::file(path.to_owned()));
            if items.len() == FILE_LIMIT {
                break;
            }
        }
    }
    items.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    items
}

fn kind(node: &str) -> Option<&'static str> {
    Some(match node {
        "function_item"
        | "function_signature_item"
        | "function_declaration"
        | "function_definition"
        | "generator_function_declaration" => "Function",
        "method_definition" | "method_declaration" | "method_signature" => "Method",
        "struct_item" | "struct_specifier" => "Struct",
        "enum_item" | "enum_declaration" | "enum_specifier" => "Enum",
        "trait_item" => "Trait",
        "class_definition" | "class_declaration" | "class_specifier" => "Class",
        "interface_declaration" => "Interface",
        "mod_item" | "module" => "Module",
        "type_item" | "type_alias_declaration" | "type_spec" => "Type",
        "const_item" | "const_spec" | "static_item" => "Constant",
        "variable_declarator" => "Variable",
        "macro_definition" => "Macro",
        _ => return None,
    })
}

fn symbols(
    lang: &str,
    text: &Rope,
    cancel: &AtomicBool,
) -> Result<(Vec<Entry>, Vec<Diagnostic>), String> {
    if text.len() > 1024 * 1024 {
        return Err("Symbol navigation is limited to files up to 1 MiB.".into());
    }
    let grammar = LanguageRegistry::singleton()
        .language(&lang.to_lowercase())
        .and_then(|c| c.language)
        .ok_or_else(|| format!("No syntax parser for {lang}"))?;
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&grammar).map_err(|e| e.to_string())?;
    let source = text.to_string();
    let tree = parser.parse(&source, None).ok_or("Could not parse file")?;
    let mut cursor = tree.walk();
    let mut items = Vec::new();
    let mut diagnostics = Vec::new();
    'walk: loop {
        if cancel.load(Ordering::Relaxed) || items.len() == SYMBOL_LIMIT {
            break;
        }
        let node = cursor.node();
        let issue = node.is_missing() || node.is_error();
        let mut name = node.child_by_field_name("name");
        if name.is_none() && node.kind() == "function_definition" {
            name = node
                .child_by_field_name("declarator")
                .and_then(|n| n.child_by_field_name("declarator"));
        }
        let symbol = match node.kind() {
            "element" | "script_element" | "style_element" if lang == "HTML" => node
                .named_child(0)
                .and_then(|tag| tag.named_child(0))
                .map(|n| ("Element", n)),
            "rule_set" if lang == "CSS" => node.named_child(0).map(|n| ("Selector", n)),
            "pair" if lang == "JSON" => node.child_by_field_name("key").map(|n| ("Property", n)),
            "assignment" if lang == "Python" => {
                node.child_by_field_name("left").map(|n| ("Variable", n))
            }
            "let_declaration" if lang == "Rust" => {
                node.child_by_field_name("pattern").map(|n| ("Variable", n))
            }
            _ => kind(node.kind()).zip(name),
        };
        if issue || symbol.is_some() {
            let (category, token) = symbol.unwrap_or(("Syntax", node));
            let pos = text.offset_to_position(token.start_byte());
            let label = if issue {
                let message = if node.is_missing() {
                    format!("Expected {}", node.kind())
                } else {
                    let fragment: String = source[node.byte_range()]
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(55)
                        .collect();
                    format!("Unexpected syntax  ·  {fragment}")
                };
                diagnostics.push(
                    Diagnostic::new(
                        pos..text.offset_to_position(node.end_byte()),
                        message.clone(),
                    )
                    .with_severity(DiagnosticSeverity::Error)
                    .with_source("Tree-sitter"),
                );
                message
            } else {
                source[token.byte_range()].chars().take(100).collect()
            };
            items.push(Entry {
                key: label.to_lowercase(),
                label,
                detail: format!("{category}   ·   Ln {}", pos.line + 1),
                target: Destination::Code(pos),
                problem: issue,
                end_line: node.end_position().row as u32,
                source_range: node.byte_range(),
            });
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                break 'walk;
            }
        }
    }
    items.sort_by_key(|e| !e.problem);
    Ok((items, diagnostics))
}

impl ForgeShell {
    pub(super) fn prepare_navigation(&mut self, cx: &mut Context<Self>) {
        let Some(sheet @ (Sheet::Files | Sheet::Symbols | Sheet::Palette)) = self.ui.sheet else {
            return;
        };
        let nav = &mut self.ui.navigator;
        nav.filter(&self.ui.draft);
        if nav.started {
            return;
        }
        nav.started = true;
        nav.loading = true;
        let cancel = nav.cancel.clone();
        let root = self.workspace.root.clone();
        let current = self
            .workspace
            .current()
            .and_then(|tab| tab.state.clone().map(|v| (tab.language(), v)));
        let snapshot = current
            .as_ref()
            .map(|(lang, state)| (*lang, state.read(cx).text().clone()));
        let sample: Vec<_> = if self.workspace.compass {
            editor::sample_files()
                .map(|(path, _)| Entry::file(path.to_owned()))
                .collect()
        } else {
            vec![]
        };
        nav.message = if sheet != Sheet::Symbols {
            "Scanning project…"
        } else {
            "Reading syntax…"
        }
        .into();
        cx.spawn(async move |this, cx| {
            let stop = cancel.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if sheet != Sheet::Symbols {
                        Ok((root.map_or(sample, |r| files(&r, &stop)), vec![]))
                    } else if let Some((lang, text)) = snapshot {
                        symbols(lang, &text, &stop)
                    } else {
                        Err("Open a source file first.".into())
                    }
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let nav = &mut s.ui.navigator;
                nav.loading = false;
                match result {
                    Ok((entries, diagnostics)) => {
                        if sheet == Sheet::Symbols
                            && let Some((_, state)) = current
                        {
                            state.update(cx, |v, cx| {
                                let text = v.text().clone();
                                if let Some(set) = v.diagnostics_mut() {
                                    set.reset(&text);
                                    set.extend(diagnostics);
                                    cx.notify();
                                }
                            });
                        }
                        nav.message = if entries.is_empty() {
                            if sheet == Sheet::Symbols {
                                "No recognized symbols or syntax errors"
                            } else {
                                "No project files"
                            }
                        } else {
                            "No matches"
                        }
                        .into();
                        nav.entries = entries;
                        nav.query = None;
                        nav.filter(&s.ui.draft);
                    }
                    Err(e) => nav.message = e,
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The inspector, breadcrumbs and Problems view share one parse of the active buffer.
#[derive(Default)]
pub(super) struct Outline {
    editor: Option<gpui::EntityId>,
    pub dirty: bool,
    pub pending: bool,
    pub message: Option<String>,
    pub entries: Vec<Entry>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Outline {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Outline {
    pub fn enclosing(&self, line: u32) -> Option<&Entry> {
        self.entries.iter().rev().find(|e| {
            matches!(e.target, Destination::Code(start) if !e.problem && start.line <= line && line <= e.end_line)
        })
    }
    pub fn problems(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.problem)
    }
}
impl ForgeShell {
    pub(super) fn prepare_outline(&mut self, cx: &mut Context<Self>) {
        let Some((lang, state)) = self
            .workspace
            .current()
            .and_then(|tab| tab.state.clone().map(|v| (tab.language(), v)))
        else {
            if self.ui.outline.editor.is_some() {
                self.ui.outline = Outline::default();
            }
            return;
        };
        let id = state.entity_id();
        let old = &mut self.ui.outline;
        let editing = old.editor == Some(id);
        if editing && !old.dirty {
            return;
        }
        let snapshot = state.read(cx).text().clone();
        let entries = if editing {
            std::mem::take(&mut old.entries)
        } else {
            Vec::new()
        };
        *old = Outline::default();
        old.editor = Some(id);
        old.pending = true;
        old.entries = entries;
        let token = old.cancel.clone();
        cx.spawn(async move |this, cx| {
            if editing {
                cx.background_executor()
                    .timer(Duration::from_millis(145))
                    .await;
            }
            if token.load(Ordering::Relaxed) {
                return;
            }
            let cancel = token.clone();
            let result = cx
                .background_executor()
                .spawn(async move { symbols(lang, &snapshot, &cancel) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if token.load(Ordering::Relaxed) || s.ui.outline.dirty {
                    return;
                }
                let outline = &mut s.ui.outline;
                outline.pending = false;
                match result {
                    Ok((items, diagnostics)) => {
                        outline.entries = items;
                        state.update(cx, |v, cx| {
                            let text = v.text().clone();
                            if let Some(set) = v.diagnostics_mut() {
                                set.reset(&text);
                                set.extend(diagnostics);
                                cx.notify();
                            }
                        });
                    }
                    Err(e) => {
                        outline.entries.clear();
                        outline.message = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn check_status(&self, u: &Ui) -> (&'static str, String, Hsla) {
        let outline = &self.ui.outline;
        if outline.editor.is_none() || outline.message.is_some() {
            return ("info", "Workspace".into(), u.text_secondary);
        }
        let errors = outline.problems().count();
        if outline.pending {
            ("pulse", "Checking syntax…".into(), u.text_secondary)
        } else if errors == 0 {
            ("success", "Syntax OK".into(), u.status_success)
        } else {
            (
                "warning",
                format!(
                    "{errors} syntax {}",
                    if errors == 1 { "error" } else { "errors" }
                ),
                u.status_error,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trail_map_tsx_has_a_type_and_a_function_in_the_outline() {
        let text = Rope::from(include_str!("../../../../examples/Sierra/src/TrailMap.tsx"));
        let (items, errors) = symbols("TSX", &text, &AtomicBool::new(false)).unwrap();
        assert!(errors.is_empty());
        assert!(items.iter().any(|item| item.label == "Props"));
        assert!(items.iter().any(|item| item.label == "TrailMap"));
    }

    #[test]
    fn fuzzy_picker_sees_collapsed_folders_and_respects_ignores() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("crates/deep")).unwrap();
        for name in ["crates/deep/storage.rs", "ignored.rs", ".secret"] {
            std::fs::write(root.join(name), "").unwrap();
        }
        std::fs::write(root.join(".ignore"), "ignored.rs").unwrap();
        let mut nav = Navigator::default();
        nav.entries = files(root, &nav.cancel);
        nav.filter("dstrs");
        assert_eq!(nav.entries.len(), 1);
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            nav.visible().next().unwrap().label,
            format!("crates{sep}deep{sep}storage.rs")
        );
    }

    #[test]
    fn nested_filenames_outrank_directory_matches_before_the_result_limit() {
        let mut nav = Navigator::default();
        for i in 0..150 {
            nav.entries.push(Entry::file(
                Path::new("storage.rs").join(format!("{i}.txt")),
            ));
        }
        let prefix = Path::new("tools").join("storage.rs.bak");
        let exact = Path::new("ui").join("Storage.rs");
        nav.entries.push(Entry::file(prefix.clone()));
        nav.entries.push(Entry::file(exact.clone()));

        nav.filter("storage.rs");
        assert_eq!(nav.matches.len(), 150);
        for (entry, expected) in nav.visible().zip([exact, prefix]) {
            assert_eq!(entry.label, expected.display().to_string());
            assert!(matches!(&entry.target, Destination::File(path) if path == &expected));
        }
    }

    #[test]
    fn repository_paths_match_native_file_names_without_changing_the_target() {
        let path = Path::new("src").join("UI").join("Ä.rs");
        let mut nav = Navigator::default();
        nav.entries.push(Entry::file(path.clone()));
        for query in ["src/ui/ä", "SR/U/Ä", &path.to_string_lossy()] {
            nav.filter(query);
            let entry = nav.visible().next().expect("nested file");
            assert_eq!(entry.label, path.to_string_lossy());
            assert!(matches!(&entry.target, Destination::File(p) if *p == path));
        }
    }

    #[cfg(unix)]
    #[test]
    fn backslashes_are_part_of_unix_filenames() {
        let mut nav = Navigator::default();
        nav.entries.push(Entry::file(r"a\storage.rs".into()));
        nav.entries.push(Entry::file("z/storage.rs".into()));
        nav.filter("storage.rs");
        assert_eq!(nav.matches, [1, 0]);
        nav.filter(r"a\storage.rs");
        assert_eq!(nav.matches, [0]);
    }

    #[test]
    fn unsaved_symbols_include_nested_methods_and_syntax_problems() {
        let src = Rope::from("struct Foo;\nimpl Foo { fn run() {} }\nfn broken() { let x = ; }");
        let (items, errors) = symbols("Rust", &src, &AtomicBool::new(false)).unwrap();
        assert!(!errors.is_empty());
        assert!(items[0].problem);
        assert!(
            items
                .iter()
                .any(|i| i.label == "run" && i.detail.ends_with("Ln 2"))
        );
    }
}

#[cfg(test)]
mod language_coverage {
    use super::*;
    #[test]
    fn web_java_and_structured_files_have_real_outlines() {
        for (lang, source, label) in [
            ("HTML", "<main><p>Hello</p></main>", "main"),
            ("CSS", "body { color: red; }", "body"),
            ("Java", "class Application { void greet() {} }", "greet"),
            ("JSON", r#"{"name":"test"}"#, r#""name""#),
            ("Python", "count = 0", "count"),
            ("Rust", "fn main() { let n = 2; }", "n"),
        ] {
            let (items, issues) =
                symbols(lang, &Rope::from(source), &AtomicBool::new(false)).unwrap();
            assert!(issues.is_empty(), "{lang}");
            assert!(items.iter().any(|e| e.label == label), "{lang}: {label}");
        }
    }
}
