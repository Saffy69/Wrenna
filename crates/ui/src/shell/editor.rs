use super::*;
use forge_storage::PreviewSelection;
use gpui::{AppContext, Entity};
use gpui_component::input::{
    Editor, EditorState, GutterStyle, InputEditsEvent, Position, Rope, TabSize,
};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Component, Path},
};

const EXAMPLES: [(&str, &str); 6] = [
    (
        "src/main.rs",
        include_str!("../../../../examples/Compass/src/main.rs"),
    ),
    (
        "src/ui.rs",
        include_str!("../../../../examples/Compass/src/ui.rs"),
    ),
    (
        "src/core/mod.rs",
        include_str!("../../../../examples/Compass/src/core/mod.rs"),
    ),
    (
        "src/core/pace.rs",
        include_str!("../../../../examples/Compass/src/core/pace.rs"),
    ),
    (
        "Cargo.toml",
        include_str!("../../../../examples/Compass/Cargo.toml"),
    ),
    (
        "README.md",
        include_str!("../../../../examples/Compass/README.md"),
    ),
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Pane {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Endings {
    Lf,
    Crlf,
    Mixed,
}
impl Endings {
    pub fn detect(text: &str) -> Self {
        let mut crlf = false;
        let mut lf = false;
        for (i, _) in text.match_indices('\n') {
            // Normalizing CRCRLF to CRLF would lose a literal CR when the
            // buffer is saved. Keep these files verbatim like mixed files.
            if text[..i].ends_with("\r\r") {
                return Self::Mixed;
            }
            if text[..i].ends_with('\r') {
                crlf = true
            } else {
                lf = true
            }
            if crlf && lf {
                return Self::Mixed;
            }
        }
        if crlf { Self::Crlf } else { Self::Lf }
    }
    pub fn after_save(self, text: &str) -> Self {
        // A one-line save can temporarily remove every line ending. Keep
        // the original convention for subsequent typing and Undo.
        if self == Self::Crlf && !text.contains('\n') {
            self
        } else {
            Self::detect(text)
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
            Self::Mixed => "Mixed",
        }
    }
    pub fn load(self, text: &str) -> String {
        // Keep mixed files verbatim so edits don't rewrite unrelated lines.
        if self == Self::Crlf {
            text.replace("\r\n", "\n")
        } else {
            text.to_owned()
        }
    }
    pub fn encode(self, text: String) -> String {
        if self == Self::Crlf {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text
        }
    }
}

pub(super) enum Surface {
    Text,
    Image(Box<images::ImageTab>),
    Unavailable(String),
}

pub(super) struct Tab {
    /// Reopening the same path creates a different buffer. A pending change
    /// must never cross that boundary, even if both files contain equal text.
    pub id: uuid::Uuid,
    pub path: PathBuf,
    /// Counts the edits since the buffer was created.
    pub revision: u64,
    pub body: String,
    pub endings: Endings,
    pub saved: Option<Rope>,
    pub gutter: gutter::Gutter,
    pub snippets: snippets::Session,
    /// Not a file of the project.
    pub scratch: bool,
    /// A read-only copy of a file elsewhere, which the path points to. It's
    /// also a scratch tab.
    pub outside: bool,
    pub state: Option<Entity<EditorState>>,
    pub dirty: bool,
    pub surface: Surface,
    wrap: bool,
}
impl Tab {
    fn tab_size(&self) -> TabSize {
        TabSize {
            tab_size: if matches!(
                self.language(),
                "Rust" | "Python" | "Go" | "C" | "CPP" | "Java"
            ) {
                4
            } else {
                2
            },
            hard_tabs: self.language() == "Go",
        }
    }
    fn highlight_language(&self) -> String {
        if self.body.len() > 1024 * 1024 {
            "plaintext".into()
        } else {
            self.language().to_lowercase()
        }
    }
    /// Keep the cursor, selections and undo history across a Save As.
    pub fn update_language(&self, cx: &mut Context<ForgeShell>) {
        if let Some(state) = &self.state {
            state.update(cx, |v, cx| {
                let text = v.text().clone();
                if let Some(diagnostics) = v.diagnostics_mut() {
                    diagnostics.reset(&text);
                }
                v.set_highlighter(self.highlight_language(), cx);
                v.set_tab_size(self.tab_size(), cx);
            });
        }
    }
    /// Construct the same undoable editor for visible tabs and for a reviewed
    /// edit applied before its tab has ever been shown.
    pub fn init_text(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<ForgeShell>) {
        debug_assert!(self.state.is_none() && matches!(self.surface, Surface::Text));
        let lang = self.highlight_language();
        // A new template starts with an empty baseline. Insert its body as
        // one undoable edit and retain the normal scratch Save As behavior.
        let template = (self.scratch && self.dirty && !self.body.is_empty())
            .then(|| std::mem::take(&mut self.body));
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(lang)
                .line_number(true)
                .tab_size(self.tab_size())
                .indent_guides(true)
                .folding(true)
                .searchable(true)
                .replaceable(true)
                .auto_close(true)
                .smart_indent(true)
                .soft_wrap(wrap)
                .default_value(self.endings.load(&self.body))
        });
        self.snippets = Default::default();
        let mut last = Position::default();
        cx.observe(&state, move |_, editor, cx| {
            let pos = editor.read(cx).cursor_position();
            if last != pos {
                last = pos;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(
            &state,
            window,
            |s, state, e: &InputEditsEvent, window, cx| {
                let mut tabs = s.workspace.tabs.iter();
                if let Some(index) = tabs.position(|t| t.state.as_ref() == Some(state)) {
                    let tab = &mut s.workspace.tabs[index];
                    // Rope snapshots share storage. Different lengths compare in O(1).
                    s.ui.outline.dirty = true;
                    s.workspace.symbols.invalidate();
                    tab.gutter.changed = true;
                    tab.revision += 1;
                    s.language.edited(tab, e);
                    let lang = tab.language();
                    let edited = state.update(cx, |v, cx| tab.snippets.changed(v, lang, e, cx));
                    tab.dirty = tab.saved.as_ref() != Some(state.read(cx).text());
                    match edited {
                        snippets::Edited::Typed(c, local) => s.suggest_typed(index, c, local, cx),
                        snippets::Edited::Accepted(item) => {
                            s.suggestion_accepted(index, item, window, cx);
                        }
                        snippets::Edited::Other => s.language.drop_suggestions(),
                    }
                    cx.notify();
                }
            },
        )
        .detach();
        self.gutter = gutter::Gutter::new(state.update(cx, |v, cx| {
            v.create_gutter_decorations_collection(vec![], cx)
        }));
        self.saved = Some(state.read(cx).text().clone());
        if let Some(body) = template {
            state.update(cx, |v, cx| v.replace_all(body, window, cx));
            self.dirty = true;
        }
        self.state = Some(state);
        self.wrap = wrap;
    }

    pub(super) fn file(path: PathBuf, body: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            path,
            revision: 0,
            endings: Endings::detect(&body),
            saved: None,
            gutter: Default::default(),
            snippets: Default::default(),
            body,
            scratch: false,
            outside: false,
            dirty: false,
            surface: Surface::Text,
            wrap: false,
            state: None,
        }
    }

    fn open(root: &Path, path: &Path) -> std::io::Result<Self> {
        if symbols::file_kind(path) == "image" {
            checked_file(root, path)?;
            let mut tab = Self::file(path.to_owned(), String::new());
            tab.surface = Surface::Image(Default::default());
            return Ok(tab);
        }
        Ok(Self::file(path.to_owned(), preview(root, path)?))
    }

    /// The user gets here through the code, so the file can be anywhere.
    fn outside(path: &Path) -> Self {
        let text = || {
            let size = fs::metadata(path)?.len();
            if size > files::MAX_BYTES {
                return Err(std::io::Error::other("This file is too large."));
            }
            fs::read_to_string(path)
        };
        let (body, surface) = match text() {
            Ok(body) => (body, Surface::Text),
            Err(error) => (String::new(), Surface::Unavailable(error.to_string())),
        };
        Self {
            scratch: true,
            outside: true,
            surface,
            ..Self::file(path.to_owned(), body)
        }
    }

    /// The file on disk now has this text.
    pub fn saved_as(&mut self, snapshot: Rope, text: String) {
        self.gutter.invalidate();
        self.dirty = false;
        self.saved = Some(snapshot);
        self.endings = self.endings.after_save(&text);
        self.body = text;
    }

    pub fn image(&self) -> Option<&images::ImageTab> {
        match &self.surface {
            Surface::Image(image) => Some(image),
            _ => None,
        }
    }

    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
    pub fn description(&self) -> String {
        let status = match (self.scratch, self.dirty) {
            (true, _) if self.outside => "  ·  Outside this project",
            (true, _) => "  ·  Scratch tab",
            (_, true) => "  ·  Modified",
            _ => "",
        };
        format!("{}{status}", self.path.display())
    }
    pub fn language(&self) -> &'static str {
        if let Some(image) = self.image() {
            return image.format();
        }
        language_for_path(&self.path)
    }
}

pub(super) fn language_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("rs") => "Rust",
        Some("toml") => "TOML",
        Some("md" | "markdown") => "Markdown",
        Some("js" | "jsx" | "mjs" | "cjs") => "JavaScript",
        Some("ts" | "mts" | "cts") => "TypeScript",
        Some("tsx") => "TSX",
        Some("java") => "Java",
        Some("html" | "htm" | "xhtml") => "HTML",
        Some("css") => "CSS",
        Some("json" | "jsonl" | "geojson") => "JSON",
        Some("go") => "Go",
        Some("sh" | "bash") => "Bash",
        Some("c" | "h") => "C",
        Some("cpp" | "hpp" | "cc" | "cxx" | "hh" | "hxx") => "CPP",
        Some("py" | "pyi" | "pyw") => "Python",
        _ => "Plain Text",
    }
}
pub(super) struct Workspace {
    pub compass: bool,
    pub root: Option<PathBuf>,
    pub expanded: HashSet<PathBuf>,
    pub guide: Option<String>,
    pub tabs: Vec<Tab>,
    pub symbols: navigation::ProjectSymbols,
    /// Files saved since the language server last heard about it.
    pub written: Vec<PathBuf>,
    /// Something else, such as Git or a task, may have changed files.
    pub refreshed: bool,
    primary: usize,
    secondary: Option<usize>,
    focused: Pane,
    entries: Vec<(usize, PathBuf, bool)>,
    pub tree_scroll: gpui::UniformListScrollHandle,
    tab_scroll: [gpui::ScrollHandle; 2],
    pane_widths: [std::cell::Cell<Pixels>; 2],
    back: Vec<Place>,
    forward: Vec<Place>,
}

/// A step of the Back and Forward buttons.
struct Place {
    tab: usize,
    /// For a jump within one file. Otherwise the tab knows its own position.
    at: Option<(u32, u32)>,
}
impl Workspace {
    pub fn from_core(core: &Mutex<AppCore>) -> Self {
        let (root, split, saved) = {
            let core = core.lock();
            (
                core.active_workspace().map(|ws| ws.root_path.clone()),
                core.layout().split_active,
                core.load_previews().unwrap_or_else(|error| {
                    tracing::warn!(%error, "Could not load preview selection");
                    None
                }),
            )
        };
        let mut ws = Self::new(root, saved);
        ws.set_split(split);
        ws
    }

    fn selection(&self) -> PreviewSelection {
        let path = |i: usize| {
            self.tabs
                .get(i)
                .filter(|t| !t.scratch && t.path.to_str().is_some())
                .map(|t| t.path.clone())
        };
        PreviewSelection {
            left: path(self.primary),
            right: self.secondary.and_then(path),
            focus_right: self.focused == Pane::Right,
        }
    }

    // Exploring the in-memory sample leaves the last disk project in AppCore
    // for the next launch. Never borrow that project's history or settings.
    pub fn project_id(&self, core: &AppCore) -> Option<forge_common::WorkspaceId> {
        let root = self.root.as_ref()?;
        core.active_workspace()
            .filter(|ws| &ws.root_path == root)
            .map(|ws| ws.id)
    }

    pub fn save(&self, core: &Mutex<AppCore>) {
        let core = core.lock();
        if self.project_id(&core).is_some()
            && let Err(error) = core.save_previews(&self.selection())
        {
            tracing::warn!(%error, "Could not save preview selection");
        }
    }

    pub fn new(root: Option<PathBuf>, saved: Option<PreviewSelection>) -> Self {
        let mut state = Self {
            compass: false,
            root,
            guide: None,
            expanded: HashSet::from([PathBuf::new()]),
            tabs: vec![],
            symbols: Default::default(),
            written: vec![],
            refreshed: false,
            primary: 0,
            secondary: None,
            focused: Pane::Left,
            entries: vec![],
            tree_scroll: Default::default(),
            tab_scroll: Default::default(),
            pane_widths: Default::default(),
            back: vec![],
            forward: vec![],
        };
        if let Some(root) = state.root.clone() {
            for path in [
                "apps",
                "apps/desktop",
                "apps/desktop/src",
                "crates",
                "crates/ui",
                "crates/ui/src",
                "src",
            ] {
                if root.join(path).is_dir() {
                    state.expanded.insert(path.into());
                }
            }
            if root.file_name().is_some_and(|name| name == "Sierra")
                && root.join("src/trails.rs").is_file()
                && let Ok(guide) = preview(&root, Path::new("sierra.json"))
                && guide.len() <= 128 * 1024
            {
                state.guide = Some(guide);
                state.expanded.insert("assets".into());
            }
            if let Some(saved) = saved {
                // Only reopen the two visible files. Each path is revalidated and read afresh.
                for path in [saved.left, saved.right].into_iter().flatten() {
                    if !state.tabs.iter().any(|t| t.path == path)
                        && let Ok(tab) = Tab::open(&root, &path)
                    {
                        state.tabs.push(tab);
                    }
                }
                if !state.tabs.is_empty() {
                    state.secondary = Some(state.tabs.len() - 1);
                    if saved.focus_right {
                        state.focused = Pane::Right;
                    }
                }
            }
            if state.is_sierra() {
                for name in ["src/trails.rs", "src/TrailMap.tsx", "sierra.json"] {
                    let path = PathBuf::from(name);
                    if !state.tabs.iter().any(|t| t.path == path)
                        && let Ok(body) = preview(&root, &path)
                    {
                        state.tabs.push(Tab::file(path, body));
                    }
                }
            }
            if state.tabs.is_empty()
                && let Some((path, body)) = [
                    "src/main.rs",
                    "main.rs",
                    "apps/desktop/src/main.rs",
                    "src/lib.rs",
                    "lib.rs",
                    "index.html",
                    "src/main.tsx",
                    "src/main.jsx",
                    "src/index.ts",
                    "src/index.js",
                    "index.ts",
                    "index.js",
                    "main.py",
                    "app.py",
                    "main.go",
                    "main.c",
                    "main.cpp",
                    "Main.java",
                    "Cargo.toml",
                    "README.md",
                ]
                .into_iter()
                .map(PathBuf::from)
                .find_map(|path| preview(&root, &path).ok().map(|body| (path, body)))
            {
                state.tabs.push(Tab::file(path, body));
            }
        }
        state.refresh();
        state.reveal_current();
        state
    }

    pub fn compass() -> Self {
        let mut state = Self::new(None, None);
        state.compass = true;
        state.expanded.insert("src".into());
        for (path, body) in EXAMPLES.iter().take(3) {
            state.tabs.push(Tab::file(path.into(), body.to_string()))
        }
        state.refresh();
        state.reveal_current();
        state
    }
    pub fn is_sierra(&self) -> bool {
        self.guide.is_some()
    }
    pub fn is_installed_sierra(&self, data_dir: &Path) -> bool {
        // A checkout with the same guide, name and sources still owns its chats.
        self.is_sierra() && self.root.as_ref() == Some(&data_dir.join("Examples/Sierra"))
    }
    pub fn name(&self) -> String {
        self.root
            .as_ref()
            .map(|p| {
                p.file_name()
                    .unwrap_or(p.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| {
                if self.compass {
                    "Compass".into()
                } else {
                    "No folder open".into()
                }
            })
    }
    pub fn rows(&self) -> &[(usize, PathBuf, bool)] {
        &self.entries
    }
    pub fn set_split(&mut self, split: bool) {
        if split {
            self.secondary
                .get_or_insert_with(|| (self.primary + 1) % self.tabs.len().max(1));
        } else {
            self.primary = self.current_index();
            self.focused = Pane::Left;
            self.secondary = None;
        }
    }
    fn index(&self, pane: Pane) -> usize {
        match pane {
            Pane::Left => self.primary,
            Pane::Right => self.secondary.unwrap_or(self.primary),
        }
    }
    pub fn visible(&self, index: usize) -> bool {
        index == self.primary || Some(index) == self.secondary
    }
    pub fn current_index(&self) -> usize {
        self.index(self.focused)
    }
    pub fn current(&self) -> Option<&Tab> {
        self.tabs.get(self.current_index())
    }
    // Show just enough of a parent path to distinguish same-named tabs.
    fn tab_context(&self, index: usize) -> Option<String> {
        let tab = &self.tabs[index];
        let mut others = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(i, t)| *i != index && t.path.file_name() == tab.path.file_name())
            .map(|(_, t)| t);
        let first = others.next()?;
        if tab.scratch && !tab.outside {
            return Some(format!("Scratch {}", index + 1));
        }
        let parent = tab.path.parent()?;
        if parent.as_os_str().is_empty() {
            return Some(self.name());
        }
        let common = std::iter::once(first)
            .chain(others)
            .filter_map(|t| t.path.parent())
            .map(|dir| {
                dir.iter()
                    .rev()
                    .zip(parent.iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count()
            })
            .max()
            .unwrap_or(0);
        let count = parent.iter().count();
        let suffix = parent
            .iter()
            .skip(count.saturating_sub(common + 1))
            .collect::<PathBuf>();
        Some(suffix.display().to_string())
    }
    pub fn zoom_image(&self, zoom: images::Zoom) {
        if let Some(image) = self.current().and_then(Tab::image) {
            image.zoom(self.focused, zoom);
        }
    }
    pub fn can_navigate(&self, back: bool) -> bool {
        let stack = if back { &self.back } else { &self.forward };
        let current = self.current_index();
        stack
            .iter()
            .any(|place| place.tab != current || place.at.is_some())
    }
    /// `here` is the cursor. Returns where it should go, if that isn't up to
    /// the tab.
    pub fn navigate(&mut self, back: bool, here: Option<(u32, u32)>) -> Option<(u32, u32)> {
        let current = self.current_index();
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        while let Some(Place { tab, at }) = from.pop() {
            if tab != current || (at.is_some() && at != here) {
                to.push(Place {
                    tab: current,
                    at: at.and(here),
                });
                self.activate(tab);
                return at;
            }
        }
        None
    }
    fn remember(&mut self, at: Option<(u32, u32)>) {
        if self.back.len() == 100 {
            self.back.remove(0);
        }
        self.back.push(Place {
            tab: self.current_index(),
            at,
        });
        self.forward.clear();
    }
    /// Open what a name in the code refers to. An absolute path is outside
    /// the project. `here` is the cursor, for the way back.
    pub fn show(&mut self, path: &Path, here: Option<(u32, u32)>) {
        // Libraries can be where the project doesn't look, such as in `.venv`
        // or behind the links that pnpm makes.
        let library = self
            .root
            .as_deref()
            .filter(|root| path.is_relative() && checked_file(root, path).is_err())
            .map(|root| root.join(path));
        let path = library.as_deref().unwrap_or(path);
        let found = self
            .tabs
            .iter()
            .position(|t| t.path == path && (!t.scratch || t.outside));
        match found {
            Some(index) if index == self.current_index() => self.remember(here),
            Some(index) => self.select_tab(index),
            None if path.is_absolute() => {
                self.tabs.push(Tab::outside(path));
                self.select_tab(self.tabs.len() - 1);
            }
            None => self.select(path, false),
        }
    }
    pub fn select_tab(&mut self, index: usize) {
        let current = self.current_index();
        if current != index && current < self.tabs.len() && index < self.tabs.len() {
            self.remember(None);
        }
        self.activate(index);
    }
    fn activate(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.tab_scroll[(self.focused == Pane::Right) as usize].scroll_to_item(index);
            match self.focused {
                Pane::Left => self.primary = index,
                Pane::Right => self.secondary = Some(index),
            }
            self.reveal_current();
        }
    }

    /// Reveal only on navigation so that a manually collapsed folder stays
    /// collapsed while the user types, scrolls or resizes the window.
    pub fn reveal_current(&mut self) {
        let Some(tab) = self
            .current()
            .filter(|t| !t.scratch && !matches!(t.surface, Surface::Unavailable(_)))
        else {
            return;
        };
        let path = tab.path.clone();
        if !self.entries.iter().any(|(_, p, _)| *p == path) {
            self.expanded
                .extend(path.ancestors().skip(1).map(Path::to_owned));
            self.refresh();
        }
        if let Some(row) = self.entries.iter().position(|(_, p, _)| *p == path) {
            self.tree_scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Nearest);
        }
    }
    pub fn refresh_after_git(&mut self) {
        self.symbols.clear();
        self.refreshed = true;
        let Some(root) = self.root.as_ref() else {
            return;
        };
        for tab in &mut self.tabs {
            if tab.dirty || tab.scratch {
                continue;
            }
            match Tab::open(root, &tab.path) {
                Ok(next) if matches!(tab.surface, Surface::Text) && tab.body == next.body => {}
                Ok(next) => *tab = next,
                Err(err) => {
                    let mut next = Tab::file(tab.path.clone(), String::new());
                    next.surface = Surface::Unavailable(err.to_string());
                    *tab = next;
                }
            }
        }
        if self.guide.is_some() {
            self.guide = preview(root, Path::new("sierra.json"))
                .ok()
                .filter(|s| s.len() <= 128 * 1024);
        }
        self.refresh();
    }

    pub fn refresh(&mut self) {
        if self.root.is_none() && !self.compass {
            self.entries.clear();
            return;
        }
        self.entries = vec![(0, PathBuf::new(), true)];
        self.list(Path::new(""), 1);
        // The regular listing has depth and fan-out limits. A valid file from
        // the picker can be outside those limits. Pin just its branch, without
        // walking an unbounded directory or reopening a collapsed folder.
        let Some(tab) = self
            .current()
            .filter(|t| !t.scratch && !matches!(t.surface, Surface::Unavailable(_)))
        else {
            return;
        };
        let path = tab.path.clone();
        if !self.expanded.contains(Path::new(""))
            || self.entries.iter().any(|(_, p, _)| *p == path)
            || !path.ancestors().skip(1).all(|p| self.expanded.contains(p))
            || self
                .root
                .as_ref()
                .is_some_and(|r| checked_file(r, &path).is_err())
        {
            return;
        }
        let mut parent = 0;
        let mut parts: Vec<_> = path.ancestors().collect();
        parts.reverse();
        for (level, part) in parts.into_iter().enumerate().skip(1) {
            parent = self
                .entries
                .iter()
                .position(|(_, p, _)| p == part)
                .unwrap_or_else(|| {
                    self.entries
                        .insert(parent + 1, (level, part.to_owned(), part != path));
                    parent + 1
                });
        }
    }
    fn list(&mut self, dir: &Path, level: usize) {
        if !self.expanded.contains(dir) || level > 15 {
            return;
        }
        let mut rows = vec![];
        if let Some(root) = &self.root {
            if let Ok(items) = read_folder(root, dir) {
                for file in items.take(4096).flatten() {
                    let Ok(kind) = file.file_type() else { continue };
                    if !(kind.is_dir() || kind.is_file())
                        || file.file_name().to_string_lossy().starts_with('.')
                    {
                        continue;
                    }
                    rows.push((dir.join(file.file_name()), kind.is_dir()))
                }
            }
            rows.sort_by_cached_key(|(path, is_dir)| {
                let rank = if self.is_sierra() {
                    [
                        "src",
                        "src/main.rs",
                        "src/trails.rs",
                        "src/TrailMap.tsx",
                        "src/theme.css",
                        "src/profile.ts",
                        "assets",
                        "sierra.json",
                        "tests",
                        "Cargo.toml",
                        "README.md",
                    ]
                    .iter()
                    .position(|item| path == Path::new(item))
                    .unwrap_or(usize::MAX)
                } else {
                    usize::from(!is_dir)
                };
                (rank, path.clone())
            });
        } else {
            rows = sample_children(dir);
        }
        for (path, folder) in rows {
            self.entries.push((level, path.clone(), folder));
            if folder {
                self.list(&path, level + 1)
            }
        }
    }
    pub fn select(&mut self, path: &Path, folder: bool) {
        if folder {
            if !self.expanded.remove(path) {
                self.expanded.insert(path.to_owned());
            }
            self.refresh();
            return;
        }
        if let Some(index) = self.tabs.iter().position(|t| !t.scratch && t.path == path) {
            self.select_tab(index);
            return;
        }
        let tab = if let Some(root) = &self.root {
            Tab::open(root, path).unwrap_or_else(|error| {
                let mut tab = Tab::file(path.to_owned(), String::new());
                tab.surface = Surface::Unavailable(error.to_string());
                tab
            })
        } else if self.compass {
            let body = EXAMPLES
                .iter()
                .find(|e| Path::new(e.0) == path)
                .map(|e| e.1.to_string())
                .unwrap_or_default();
            Tab::file(path.to_owned(), body)
        } else {
            return;
        };
        self.tabs.push(tab);
        self.select_tab(self.tabs.len() - 1);
    }
    pub fn add_scratch(&mut self, path: PathBuf) {
        self.tabs.push(Tab {
            scratch: true,
            ..Tab::file(path.clone(), String::new())
        });
        self.select_tab(self.tabs.len() - 1);
    }
    pub fn add_template(&mut self, name: &str, body: &str) {
        self.add_scratch(name.into());
        let index = self.current_index();
        let tab = &mut self.tabs[index];
        tab.body = body.into();
        tab.dirty = true;
    }
    pub fn close(&mut self, i: usize) {
        if i < self.tabs.len() {
            let closing_active = self.current_index() == i;
            let closing_left = self.primary == i;
            let closing_right = self.secondary == Some(i);
            if self.tabs[i].dirty && !self.tabs[i].scratch {
                self.symbols.clear();
            }
            self.tabs.remove(i);
            for stack in [&mut self.back, &mut self.forward] {
                stack.retain(|place| place.tab != i);
                for place in stack {
                    if place.tab > i {
                        place.tab -= 1;
                    }
                }
            }
            for index in std::iter::once(&mut self.primary).chain(&mut self.secondary) {
                if *index > i || *index == self.tabs.len() {
                    *index = index.saturating_sub(1);
                }
            }
            // If the adjacent tab is already visible in the other pane,
            // leave that editor where it is and reveal a different buffer.
            if (closing_left || closing_right)
                && self.secondary == Some(self.primary)
                && self.tabs.len() > 1
            {
                let other = if self.primary + 1 < self.tabs.len() {
                    self.primary + 1
                } else {
                    self.primary - 1
                };
                if closing_left && (!closing_right || self.focused == Pane::Right) {
                    self.primary = other;
                } else {
                    self.secondary = Some(other);
                }
            }
            if closing_active {
                self.reveal_current();
            }
            for pane in [Pane::Left, Pane::Right] {
                self.tab_scroll[pane as usize].scroll_to_item(self.index(pane));
            }
        }
    }
}
pub(super) fn sample_files() -> impl Iterator<Item = (&'static Path, &'static str)> {
    EXAMPLES.iter().map(|(name, body)| (Path::new(name), *body))
}
pub(super) fn sample_children(dir: &Path) -> Vec<(PathBuf, bool)> {
    ["src", "src/core"]
        .into_iter()
        .map(Path::new)
        .chain(sample_files().map(|(path, _)| path))
        .filter(|path| path.parent() == Some(dir))
        .map(|path| (path.to_owned(), path.extension().is_none()))
        .collect()
}

pub(super) fn read_folder(root: &Path, path: &Path) -> std::io::Result<fs::ReadDir> {
    fs::read_dir(checked_path(root, path)?)
}

fn checked_path(root: &Path, path: &Path) -> std::io::Result<PathBuf> {
    if !path.components().all(
        |part| matches!(part, Component::Normal(name) if !name.to_string_lossy().starts_with('.')),
    ) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let file = root.join(path);
    // A previously opened file may have been replaced by a symlink between sessions.
    if file.canonicalize()? != file {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

pub(super) fn checked_file(root: &Path, path: &Path) -> std::io::Result<PathBuf> {
    let file = checked_path(root, path)?;
    if !file.is_file() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

pub(super) fn read_bytes(root: &Path, path: &Path) -> std::io::Result<Vec<u8>> {
    read_bytes_limited(root, path, files::MAX_BYTES)
}

pub(super) fn read_bytes_limited(root: &Path, path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let file = checked_file(root, path)?;
    let mut bytes = vec![];
    fs::File::open(file)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::other(format!(
            "File exceeds the {} KiB limit",
            limit / 1024
        )));
    }
    Ok(bytes)
}

pub(super) fn preview(root: &Path, path: &Path) -> std::io::Result<String> {
    let bytes = read_bytes(root, path)?;
    if bytes.contains(&0) {
        return Err(std::io::Error::other("Binary file"));
    }
    String::from_utf8(bytes).map_err(|_| std::io::Error::other("File is not UTF-8"))
}

impl ForgeShell {
    pub(super) fn prepare_editors(
        &mut self,
        active: View,
        u: &Ui,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let showing =
            active == View::Editor && self.ui.browser.is_none() && !self.ui.preview_expanded;
        if self.ui.sheet.is_some() {
            if self.ui.field.is_none()
                && !matches!(
                    self.ui.sheet,
                    Some(Sheet::LiveSessions | Sheet::Connection | Sheet::Hub | Sheet::Map)
                )
            {
                self.focus_handle.focus(window, cx);
            }
            self.ui.last_editor = None;
        }
        if !showing {
            self.ui.last_editor = None;
            // A restored Assistant or a tab chosen in Context can precede the
            // editor's first frame. Let the normal outline worker index that
            // buffer without opening the editor or moving its cursor.
            let index = self.workspace.current_index();
            if active == View::Ai
                && self.ui.permissions[0]
                && let Some(tab) = self.workspace.tabs.get_mut(index)
                && tab.state.is_none()
                && matches!(tab.surface, Surface::Text)
            {
                tab.init_text(self.ui.wrap, window, cx);
            }
            // The browser and expanded preview replace the editor without
            // changing workspaces. Never direct typing to the hidden buffer.
            if active == View::Editor
                && self.ui.sheet.is_none()
                && !self.focus_handle.is_focused(window)
            {
                self.focus_handle.focus(window, cx);
            }
            return;
        }
        self.prepare_project_symbols(cx);
        let ws = &mut self.workspace;
        for (index, tab) in ws.tabs.iter_mut().enumerate() {
            if index != ws.primary
                && Some(index) != ws.secondary
                && let Surface::Image(image) = &mut tab.surface
            {
                image.release(window);
            }
        }
        for i in std::iter::once(ws.primary).chain(ws.secondary) {
            let Some(t) = ws.tabs.get_mut(i) else {
                continue;
            };
            match &mut t.surface {
                Surface::Unavailable(_) => continue,
                Surface::Image(image) => {
                    if let Some(root) = ws.root.as_ref() {
                        image.prepare(root, &t.path, cx);
                    }
                    continue;
                }
                Surface::Text => {}
            }
            if t.state.is_none() {
                t.init_text(self.ui.wrap, window, cx);
                if ws.guide.is_some()
                    && t.path == Path::new("src/trails.rs")
                    && self.ui.jump.is_none()
                    && ws.focused == Pane::Left
                    && i == ws.primary
                {
                    self.ui.jump = Some((6, 28));
                }
            }
            t.update_gutter(&self.project, ws.root.as_deref(), u, cx);
            if t.wrap != self.ui.wrap {
                t.wrap = self.ui.wrap;
                t.state
                    .as_ref()
                    .unwrap()
                    .update(cx, |v, cx| v.set_soft_wrap(t.wrap, window, cx));
            }
        }
        if self.ui.sheet.is_some() {
            return;
        }
        let editor_requested =
            self.ui.focus_request == Some(FocusTarget::Editor) || self.ui.jump.is_some();
        if !editor_requested
            && (self.ui.composer_focused
                || self.options_focus.is_focused(window)
                || self.terminal_focused(window, cx))
        {
            return;
        }
        if let Some(state) = self.workspace.current().and_then(|t| t.state.as_ref()) {
            self.ui.keyboard.vim.bind(state.entity_id());
            if editor_requested || self.ui.last_editor != Some(state.entity_id()) {
                self.ui.last_editor = Some(state.entity_id());
                state.update(cx, |v, cx| v.focus(window, cx));
            }
            if let Some((line, col)) = self.ui.jump.take() {
                state.update(cx, |v, cx| {
                    // Jumping to a symbol inside a fold otherwise stops at
                    // its boundary. Leave unrelated regions collapsed.
                    let destination = Position::new(line, col);
                    v.unfold_at(destination, cx);
                    v.set_cursor_position(destination, window, cx)
                })
            }
        } else {
            self.ui.jump = None;
            if self.ui.last_editor.take().is_some() || editor_requested {
                self.focus_handle.focus(window, cx);
            }
        }
    }
    fn breadcrumbs(&self, u: &Ui, side: Pane, tab: &Tab, cx: &mut Context<Self>) -> Div {
        let second = side == Pane::Right;
        let compact = self.workspace.secondary.is_some() || u.width < 1100.;
        let mut path = row().gap(u.p(7.)).flex_1().min_w_0().overflow_hidden();
        if !tab.scratch {
            let parent = tab.path.parent().unwrap_or(Path::new(""));
            let mut ancestors: Vec<_> = parent.ancestors().map(Path::to_owned).collect();
            let cap = if compact { 1 } else { 3 };
            let skip = ancestors.len().saturating_sub(cap);
            ancestors.reverse();
            for (i, folder) in ancestors.into_iter().skip(skip).enumerate() {
                let name = folder
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.workspace.name());
                let icon = if folder.as_os_str().is_empty() && self.workspace.is_sierra() {
                    u.folder(Path::new("Sierra"), false, 16.)
                } else {
                    u.folder(&folder, false, 16.)
                };
                path = path
                    .child(
                        u.hit(format!("crumb-{second}-{i}"), cx, move |s, cx| {
                            s.browse(folder.clone(), cx)
                        })
                        .gap(u.p(5.))
                        .min_w_0()
                        .h(u.p(24.))
                        .child(icon)
                        .child(u.label(name, 12.3, u.text_secondary).max_w(u.p(110.))),
                    )
                    .child(u.icon("right", 10.).opacity(0.75));
            }
        }
        path = path.child(
            u.hit(format!("crumb-file-{second}"), cx, |s, _| {
                s.open(Some(Sheet::Files))
            })
            .min_w_0()
            .gap(u.p(5.))
            .h(u.p(24.))
            .child(u.document(&tab.path, 16.))
            .tooltip(u.hint(tab.description()))
            .child(
                u.label(tab.name(), 12.3, u.text_secondary)
                    .text_ellipsis_middle()
                    .max_w(u.p(160.)),
            ),
        );
        if self.workspace.focused == side
            && !compact
            && let Some(state) = &tab.state
            && let Some(entry) = self
                .ui
                .outline
                .enclosing(state.read(cx).cursor_position().line)
        {
            path = path.child(u.icon("right", 10.).opacity(0.75)).child(
                u.hit(format!("current-symbol-{second}"), cx, |s, _| {
                    s.open(Some(Sheet::Symbols))
                })
                .min_w_0()
                .h(u.p(24.))
                .gap(u.p(5.))
                .child(u.label("ƒ", 14., u.color(0xc4adf4, 0x7353a2)))
                .child(u.label(entry.label.clone(), 12.3, u.text_secondary)),
            );
        }
        row()
            .h(u.p(if u.height < 800. { 32. } else { 36. }))
            .flex_none()
            .gap(u.p(6.))
            .border_b_1()
            .border_color(u.hairline())
            .pl(u.p(if compact { 10. } else { 19. }))
            .pr(u.p(8.))
            .child(path)
            .child(
                u.button(format!("more-{second}"), "more", cx, |s, _| {
                    s.open(Some(Sheet::Palette))
                })
                .aria_label("Editor commands")
                .tooltip(u.hint("Editor commands  ·  Ctrl K")),
            )
    }

    pub(super) fn editor(&self, u: &Ui, side: Pane, width: f32, cx: &mut Context<Self>) -> Div {
        let ws = &self.workspace;
        let active = ws.index(side);
        let second = side == Pane::Right;
        let split = ws.secondary.is_some();
        let small = split || u.width < 1230.;
        let dirty = ws.tabs.get(active).is_some_and(|t| t.dirty);
        let crowded = ws.tabs.len() > 1
            && (ws.tabs.len() > 3 || width < 78. + ws.tabs.len() as f32 * 148. * u.type_scale);
        let tools = 78. + if dirty { 32. } else { 0. } + if crowded { 32. } else { 0. };
        let strip = width - tools;
        // Account for the Save button appearing after the first edit.
        // A manual scroll should survive further typing in the same tab.
        if ws.pane_widths[side as usize].replace(u.p(strip)) != u.p(strip) {
            ws.tab_scroll[side as usize].scroll_to_item(active);
        }
        let mut tabs = row()
            .flex_1()
            .h_full()
            .min_w_0()
            .id(("tabs", second as usize))
            .track_scroll(&ws.tab_scroll[second as usize])
            .overflow_x_scroll();
        for (i, tab) in ws.tabs.iter().enumerate() {
            let on = i == active;
            let foreground = if on { u.text_primary } else { u.text_secondary };
            let context = ws.tab_context(i);
            let label_width = (strip - if small { 74. } else { 94. }).max(60.);
            let show_context = context.is_some() && label_width > 126.;
            let name_width = if show_context {
                label_width - 64.
            } else {
                label_width
            };
            tabs = tabs.child(
                u.choice(
                    format!("tab-{second}-{i}"),
                    on.then_some(u.bg_canvas),
                    cx,
                    move |s, _| {
                        s.workspace.focused = side;
                        s.workspace.select_tab(i);
                        s.ui.focus_request = Some(FocusTarget::Editor);
                    },
                )
                .h_full()
                .flex_none()
                .relative()
                .rounded_none()
                .aria_label(tab.description())
                .tooltip(u.hint(tab.description()))
                .aria_selected(on)
                .pl(u.p(if small { 9. } else { 14. }))
                .pr(u.p(if small { 7. } else { 12. }))
                .gap(u.p(if small { 5. } else { 7. }))
                .border_r_1()
                .border_color(u.hairline())
                .when(on, |d| {
                    d.child(div().absolute().top_0().left_0().w_full().h(u.p(2.)).bg(
                        if ws.focused == side {
                            u.active()
                        } else {
                            u.text_muted
                        },
                    ))
                })
                .when(!on, |d| d.border_b_1())
                .child(u.document(&tab.path, 18.))
                .child(
                    u.label(tab.name(), if small { 12.5 } else { 13.3 }, foreground)
                        .max_w(u.p(name_width.min(if small { 110. } else { 174. })))
                        .text_ellipsis_middle()
                        .font_weight(if on {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        }),
                )
                .when_some(context.filter(|_| show_context), |d, label| {
                    d.child(
                        u.label(label, 11.75, u.text_secondary)
                            .max_w(u.p(if small { 56. } else { 86. }))
                            .text_ellipsis_middle(),
                    )
                })
                .when(on || tab.dirty, |d| {
                    d.child(
                        u.hit(format!("close-{second}-{i}"), cx, move |s, _| {
                            s.close_tab(i)
                        })
                        .aria_label("Close tab")
                        .tooltip(u.hint("Close tab  ·  Ctrl W"))
                        .size(u.p(19.))
                        .justify_center()
                        .when(tab.dirty, |d| d.child(u.dot(7., u.accent_primary)))
                        .when(!tab.dirty, |d| d.child(u.icon("close", 13.).opacity(0.8))),
                    )
                }),
            );
        }
        let pane = col()
            .flex_1()
            .h_full()
            .bg(u.bg_canvas)
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| {
                    if s.workspace.focused != side || s.ui.composer_focused {
                        s.ui.focus_request = Some(FocusTarget::Editor);
                        s.workspace.focused = side;
                        s.workspace.reveal_current();
                        cx.notify();
                    }
                }),
            )
            .child(
                row()
                    .h(u.p(u.tab_h()))
                    .w_full()
                    .flex_none()
                    .bg(u.bg_surface)
                    .child(tabs)
                    .child(
                        row()
                            .flex_none()
                            .h_full()
                            .border_b_1()
                            .border_color(u.hairline())
                            .px(u.p(7.))
                            .when(crowded, |d| {
                                d.child(
                                    u.button(
                                        format!("open-tabs-{second}"),
                                        "down",
                                        cx,
                                        move |s, _| {
                                            s.workspace.focused = side;
                                            s.switch_picker(Sheet::Tabs)
                                        },
                                    )
                                    .tooltip(u.hint("Open tabs  ·  Ctrl Shift E"))
                                    .aria_label("Open tabs"),
                                )
                            })
                            .when(dirty, |d| {
                                d.child(
                                    u.button(format!("save-{second}"), "save", cx, move |s, cx| {
                                        s.workspace.focused = side;
                                        s.save_file(None, cx);
                                    })
                                    .tooltip(u.hint("Save  ·  Ctrl S"))
                                    .aria_label("Save"),
                                )
                            })
                            .child(
                                u.button(format!("new-{second}"), "plus", cx, |s, _| {
                                    s.open(Some(Sheet::NewFile))
                                })
                                .aria_label("New file")
                                .tooltip(u.hint("New file  ·  Ctrl N")),
                            )
                            .child(
                                u.button(format!("split-{second}"), "split", cx, |s, cx| {
                                    s.run_command("layout.toggle_split", cx)
                                })
                                .aria_label("Toggle split")
                                .tooltip(u.hint("Toggle split editor  ·  Ctrl \\")),
                            ),
                    ),
            );

        let Some(tab) = ws.tabs.get(active) else {
            return pane.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(u.p(14.))
                    .child(u.brand(60.))
                    .child(u.title(ws.name()))
                    .child(u.sub("Select a file in Projects"))
                    .child(
                        u.hit(format!("choose-{second}"), cx, |s, _| {
                            s.open(Some(Sheet::Projects))
                        })
                        .p(u.p(10.))
                        .bg(u.bg_elevated)
                        .child(u.text("Open Project")),
                    ),
            );
        };
        let pane = pane.child(self.breadcrumbs(u, side, tab, cx));
        match &tab.surface {
            Surface::Image(image) => return pane.child(image.render(u, side, width, cx)),
            Surface::Unavailable(reason) => {
                return pane.child(images::unavailable(u, &tab.name(), reason, side, cx));
            }
            Surface::Text => {}
        }
        let font = self.core.lock().config().typography.clone();
        let size = font.editor_font_size_px.clamp(11., 25.);
        let Some(state) = &tab.state else {
            return pane.child(u.sub(tab.body.clone()).p(u.p(20.)));
        };
        // One input entity can own only one selection and one layout at a time.
        if split && ws.secondary == Some(ws.primary) && ws.focused != side {
            return pane.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(u.p(12.))
                    .child(u.icon("split", 30.))
                    .child(u.text("File open in the other pane"))
                    .child(u.sub("Choose another tab or click here to edit")),
            );
        }
        pane.child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .pt(u.p(10.))
                .pl(u.p(if small { 4. } else { 15. }))
                .child(
                    Editor::new(state)
                        .when_some(self.language.context_menu(tab, state), Editor::context_menu)
                        .readonly(tab.outside)
                        .appearance(false)
                        .bordered(false)
                        .aria_label(tab.name())
                        .gutter_style(
                            GutterStyle::default()
                                .with_line_number_font_size(
                                    u.p((size * 0.8).max(11.)).max(px(10.5)),
                                )
                                .with_line_number_color(u.text_muted)
                                .with_active_line_number_color(u.text_primary)
                                .with_gap(u.p(if small { 5. } else { 8. })),
                        )
                        .h(gpui::relative(1.))
                        .font_family(font.mono_font_family)
                        .text_size(u.p(size))
                        .line_height(u.p(size * font.line_height_ratio.clamp(1.2, 2.))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_active_profiles_example_can_seed_chats() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let data = root.join("data");
        let example = data.join("example");
        let installed = Workspace::new(Some(crate::sample::install(&data).unwrap()), None);
        let isolated = Workspace::new(Some(crate::sample::install(&example).unwrap()), None);
        let copy = Workspace::new(Some(crate::sample::install(&root).unwrap()), None);
        assert!(copy.is_sierra());
        assert!(installed.is_installed_sierra(&data));
        assert!(isolated.is_installed_sierra(&example));
        assert!(!installed.is_installed_sierra(&example));
        assert!(!isolated.is_installed_sierra(&data));
        assert!(!copy.is_installed_sierra(&data));
        assert!(!copy.is_installed_sierra(&example));
    }

    #[test]
    fn tab_labels_only_add_context_for_duplicate_file_names() {
        let mut ws = Workspace::compass();
        assert!(ws.tab_context(0).is_none());
        ws.select(Path::new("app/src/main.rs"), false);
        ws.select(Path::new("tools/src/main.rs"), false);
        ws.select(Path::new("main.rs"), false);
        ws.add_scratch("src/main.rs".into());
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(ws.tab_context(0).as_deref(), Some("src"));
        assert_eq!(ws.tab_context(3), Some(format!("app{sep}src")));
        assert_eq!(ws.tab_context(4), Some(format!("tools{sep}src")));
        assert_eq!(ws.tab_context(5), Some(ws.name()));
        assert_eq!(ws.tab_context(6).as_deref(), Some("Scratch 7"));
        assert!(ws.tab_context(1).is_none());
    }

    #[test]
    fn image_tabs_restore_without_becoming_text_or_reading_links() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = Path::new("cover.WEBP");
        fs::write(
            root.join(path),
            include_bytes!("../../../../examples/Sierra/assets/alpine.webp"),
        )
        .unwrap();
        let mut workspace = Workspace::new(Some(root.clone()), None);
        workspace.select(path, false);
        let restored = Workspace::new(Some(root.clone()), Some(workspace.selection()));
        let tab = restored.current().unwrap();
        assert!(tab.image().is_some());
        assert!(!tab.dirty && tab.state.is_none() && tab.body.is_empty());
        assert!(preview(&root, path).is_err());
        assert!(Tab::open(&root, Path::new("../cover.WEBP")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join(path), root.join("link.webp")).unwrap();
            assert!(Tab::open(&root, Path::new("link.webp")).is_err());
        }
    }

    #[test]
    fn navigation_reveals_existing_tabs_and_keeps_other_folders_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("docs/guide")).unwrap();
        fs::create_dir_all(root.join("tests")).unwrap();
        fs::write(root.join("README.md"), "home").unwrap();
        let path = Path::new("docs/guide/start.md");
        fs::write(root.join(path), "start").unwrap();
        let mut ws = Workspace::new(Some(root.clone()), None);
        ws.select(Path::new(""), true);
        ws.select(path, false);
        assert!(ws.rows().contains(&(3, path.to_owned(), false)));
        assert!(!ws.expanded.contains(Path::new("tests")));
        ws.select(Path::new("docs"), true);
        ws.refresh();
        assert!(!ws.expanded.contains(Path::new("docs")));
        ws.select(path, false);
        assert!(ws.expanded.contains(Path::new("docs")));
        assert_eq!(ws.tabs.len(), 2);
        ws.navigate(true, None);
        ws.select(Path::new("docs"), true);
        ws.navigate(false, None);
        assert!(ws.expanded.contains(Path::new("docs")));
        let restored = Workspace::new(Some(root), Some(ws.selection()));
        assert!(restored.rows().contains(&(3, path.to_owned(), false)));
    }

    #[test]
    fn a_large_folder_is_sorted_before_the_tree_reveals_a_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("many")).unwrap();
        for i in (1..=290).rev() {
            fs::write(root.join(format!("many/{i:03}.txt")), "").unwrap();
        }
        let mut ws = Workspace::new(Some(root), None);
        ws.select(Path::new("many/290.txt"), false);
        assert_eq!(ws.rows().len(), 292);
        assert_eq!(ws.rows()[2].1, Path::new("many/001.txt"));
        assert_eq!(ws.rows().last().unwrap().1, Path::new("many/290.txt"));
        ws.select(Path::new("many"), true);
        assert_eq!(ws.rows().len(), 2);
    }

    #[test]
    fn search_can_reveal_files_beyond_the_regular_tree_limits() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = PathBuf::from("nested/".repeat(18)).join("test.rs");
        fs::create_dir_all(root.join(path.parent().unwrap())).unwrap();
        fs::write(root.join(&path), "").unwrap();
        for i in 0..4200 {
            fs::write(root.join(format!("item-{i:03}")), "").unwrap();
        }
        let mut ws = Workspace::new(Some(root), None);
        for (p, level) in [(path, 19), ("item-4199".into(), 1)] {
            ws.select(&p, false);
            assert!(ws.rows().contains(&(level, p, false)));
        }
        ws.add_scratch("scratch/file.rs".into());
        ws.select(Path::new("../outside/bad.rs"), false);
        assert!(!ws.expanded.contains(Path::new("scratch")));
        assert!(!ws.expanded.contains(Path::new("..")));
    }

    #[test]
    fn newline_roundtrip_and_edits() {
        for (text, mode) in [
            ("a\r\nb\r\n", Endings::Crlf),
            ("a\nb", Endings::Lf),
            ("a\r\nb\n", Endings::Mixed),
            ("a\r\rb\r\r\nc\r\n", Endings::Mixed),
        ] {
            assert_eq!(Endings::detect(text), mode);
            assert_eq!(
                mode.encode(mode.load(text).replace('a', "🦀")),
                text.replace('a', "🦀")
            );
        }
        assert_eq!(Endings::Crlf.encode("a\r\nb\n".into()), "a\r\nb\r\n");
        for empty in ["", "one"] {
            let convention = Endings::Crlf.after_save(empty);
            assert_eq!(convention.encode("one\n".into()), "one\r\n");
            assert_eq!(Endings::Lf.after_save(empty), Endings::Lf);
        }
    }

    #[test]
    fn closing_a_visible_tab_keeps_split_panes_distinct_when_possible() {
        for pane in [Pane::Left, Pane::Right] {
            let mut ws = Workspace::compass();
            ws.set_split(true);
            ws.focused = pane;
            ws.select_tab(2);
            let other = if pane == Pane::Left {
                Pane::Right
            } else {
                Pane::Left
            };
            ws.focused = other;
            ws.select_tab(1);
            let kept = ws.current().unwrap().id;
            ws.focused = pane;
            ws.close(2);
            assert_eq!(ws.tabs[ws.index(other)].id, kept);
            assert_eq!(ws.current_index(), 0);
            assert_eq!(ws.current().unwrap().name(), "main.rs");
            ws.close(0);
            assert_eq!(ws.current().unwrap().id, kept);
            assert_eq!(ws.index(other), ws.current_index());
        }

        // Closing a hidden tab must not undo a deliberate same-tab choice.
        let mut ws = Workspace::compass();
        ws.set_split(true);
        ws.select_tab(1);
        ws.close(0);
        assert_eq!(ws.index(Pane::Left), ws.index(Pane::Right));
    }

    #[test]
    fn selecting_a_file_only_changes_the_focused_pane() {
        let mut ws = Workspace::compass();
        ws.set_split(true);
        assert_eq!(ws.index(Pane::Left), 0);
        assert_eq!(ws.index(Pane::Right), 1);

        ws.focused = Pane::Right;
        ws.select_tab(2);
        ws.set_split(true);
        assert_eq!(ws.index(Pane::Left), 0);
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("mod.rs"));

        ws.focused = Pane::Left;
        ws.select(Path::new("Cargo.toml"), false);
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("Cargo.toml"));
        assert_eq!(ws.index(Pane::Right), 2);

        ws.focused = Pane::Right;
        ws.set_split(false);
        assert_eq!(ws.focused, Pane::Left);
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("mod.rs"));
    }

    #[test]
    fn closing_tabs_keeps_both_selections_valid_even_when_empty() {
        let mut ws = Workspace::compass();
        ws.select_tab(1);
        ws.set_split(true);
        ws.close(0);
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("ui.rs"));
        ws.focused = Pane::Right;
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("mod.rs"));
        ws.close(ws.current_index());
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("ui.rs"));
        ws.close(0);
        ws.close(0);
        assert!(ws.current().is_none());
        ws.select(Path::new("src/main.rs"), false);
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("main.rs"));
        assert_eq!(ws.index(Pane::Left), 0);
    }

    #[test]
    fn extension_templates_create_distinct_dirty_buffers_in_the_focused_pane_only() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("main.rs"), "original").unwrap();
        let mut ws = Workspace::new(Some(root.clone()), None);
        ws.tabs[0].dirty = true;
        ws.set_split(true);
        ws.focused = Pane::Right;
        ws.add_template("main.rs", "first");
        ws.add_template("main.rs", "second");
        assert_eq!(ws.index(Pane::Left), 0);
        assert_eq!(ws.tabs[0].body, "original");
        assert!(ws.tabs[0].dirty);
        assert_eq!(ws.current_index(), 2);
        assert!(
            ws.tabs[1..]
                .iter()
                .all(|tab| tab.scratch && tab.dirty && tab.language() == "Rust")
        );
        assert!(ws.selection().right.is_none());
        assert_eq!(ws.selection().left.as_deref(), Some(Path::new("main.rs")));
        ws.navigate(true, None);
        assert_eq!(ws.current().unwrap().body, "first");
        ws.select(Path::new("main.rs"), false);
        assert_eq!(ws.current_index(), 0);
        assert_eq!(
            fs::read_to_string(root.join("main.rs")).unwrap(),
            "original"
        );
        assert_eq!(root.read_dir().unwrap().count(), 1);
    }

    #[test]
    fn back_returns_to_the_place_a_jump_was_made_from() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let project = root.join("project");
        fs::create_dir(&project).unwrap();
        for path in ["project/a.rs", "project/b.rs", "library.rs"] {
            fs::write(root.join(path), "text").unwrap();
        }
        let mut ws = Workspace::new(Some(project), None);
        ws.select(Path::new("a.rs"), false);
        let open = |ws: &Workspace| ws.current().unwrap().path.clone();
        ws.show(Path::new("a.rs"), Some((1, 2)));
        ws.show(Path::new("b.rs"), Some((5, 0)));
        ws.show(&root.join("library.rs"), Some((7, 0)));
        let library = ws.current().unwrap();
        assert!(library.scratch && library.outside && library.body == "text");
        assert!(ws.selection().left.is_none());
        assert_eq!(ws.navigate(true, None), None);
        assert_eq!(open(&ws), Path::new("b.rs"));
        assert_eq!(ws.navigate(true, None), None);
        assert_eq!(open(&ws), Path::new("a.rs"));
        assert_eq!(ws.navigate(true, Some((5, 0))), Some((1, 2)));
        assert_eq!(ws.navigate(false, Some((1, 2))), Some((5, 0)));
        assert_eq!(ws.navigate(false, None), None);
        assert_eq!(open(&ws), Path::new("b.rs"));
        // The same file again, instead of a second copy.
        ws.show(&root.join("library.rs"), None);
        assert_eq!(ws.tabs.iter().filter(|tab| tab.outside).count(), 1);
    }

    #[test]
    fn a_library_in_a_hidden_folder_opens_read_only() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join(".venv")).unwrap();
        fs::write(root.join(".venv/lib.py"), "text").unwrap();
        fs::write(root.join("main.py"), "").unwrap();
        let mut ws = Workspace::new(Some(root.clone()), None);
        for path in [".venv/lib.py", "main.py", ".venv/lib.py"] {
            ws.show(Path::new(path), None);
        }
        let library = ws.current().unwrap();
        assert!(library.outside && library.body == "text");
        assert_eq!(library.path, root.join(".venv/lib.py"));
        assert_eq!(ws.tabs.iter().filter(|tab| tab.outside).count(), 1);
    }

    #[test]
    fn scratch_tabs_do_not_shadow_real_files() {
        let temp = tempfile::tempdir().expect("workspace");
        let root = temp.path().canonicalize().expect("canonical root");
        fs::write(root.join("notes.txt"), "on disk").expect("write fixture");
        let mut ws = Workspace::new(Some(root), None);
        ws.add_scratch("notes.txt".into());
        ws.set_split(true);
        ws.focused = Pane::Right;
        ws.select(Path::new("notes.txt"), false);
        ws.select(Path::new("notes.txt"), false);
        assert_eq!(ws.tabs.len(), 2);
        assert_eq!(ws.current().map(|t| t.body.as_str()), Some("on disk"));
        assert!(ws.tabs[ws.index(Pane::Left)].scratch);
        assert!(ws.selection().left.is_none());
        assert_eq!(
            ws.selection().right.as_deref(),
            Some(Path::new("notes.txt"))
        );
    }

    #[test]
    fn restart_restores_each_projects_visible_files_and_focus_from_disk() {
        use forge_storage::ForgePaths;

        let tmp = tempfile::tempdir().expect("workspace");
        let paths = ForgePaths::from_dirs(tmp.path().join("cfg"), tmp.path().join("data"));
        let project = tmp.path().join("project");
        fs::create_dir(&project).expect("project");
        fs::write(project.join("a.rs"), "left").expect("fixture");
        fs::write(project.join("b.rs"), "right").expect("fixture");
        let core = Mutex::new(AppCore::initialize(paths.clone()).expect("init"));
        core.lock().open_workspace(&project).expect("open");
        core.lock().toggle_split().expect("split");
        let mut ws = Workspace::from_core(&core);
        ws.select(Path::new("a.rs"), false);
        ws.focused = Pane::Right;
        ws.select(Path::new("b.rs"), false);
        ws.save(&core);
        core.lock()
            .open_workspace(tmp.path())
            .expect("other project");
        assert_eq!(core.lock().load_previews().expect("read"), None);
        core.lock().open_workspace(&project).expect("switch back");
        drop(core);

        fs::write(project.join("b.rs"), "updated").expect("edit fixture");
        let core = Mutex::new(AppCore::initialize(paths).expect("restart"));
        let restored = Workspace::from_core(&core);
        assert_eq!(restored.selection(), ws.selection());
        assert_eq!(restored.current().map(|t| t.body.as_str()), Some("updated"));
        fs::rename(project.join("a.rs"), project.join("moved.rs")).expect("move fixture");
        let restored = Workspace::from_core(&core);
        assert_eq!(restored.tabs.len(), 1);
        assert_eq!(restored.current().map(Tab::name).as_deref(), Some("b.rs"));
    }

    #[test]
    fn restore_rejects_hidden_and_absolute_paths_and_falls_back_to_default() {
        let temp = tempfile::tempdir().expect("workspace");
        let root = temp.path().canonicalize().expect("root");
        fs::write(root.join(".env"), "hidden").expect("hidden fixture");
        fs::write(root.join("other.txt"), "text").expect("fixture");
        fs::write(root.join("README.md"), "readme").expect("readme");
        let selection = PreviewSelection {
            left: Some(".env".into()),
            right: Some(root.join("other.txt")),
            focus_right: true,
        };
        let ws = Workspace::new(Some(root), Some(selection));
        assert_eq!(ws.tabs.len(), 1);
        assert_eq!(ws.current().map(Tab::name).as_deref(), Some("README.md"));
    }

    #[test]
    fn workspace_opens_a_real_project_file_and_sorts_the_tree() {
        let temp = tempfile::tempdir().expect("temporary workspace");
        let root = temp.path().canonicalize().expect("canonical workspace");
        fs::create_dir_all(root.join("src")).expect("source directory");
        fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("source file");
        fs::write(root.join("Cargo.toml"), "[package]\nname='sample'\n").expect("manifest");

        let workspace = Workspace::new(Some(root), None);
        assert_eq!(
            workspace.current().map(Tab::name).as_deref(),
            Some("main.rs")
        );
        assert_eq!(
            workspace.current().map(|tab| tab.body.as_str()),
            Some("fn main() {}\n")
        );
        assert!(
            workspace
                .rows()
                .iter()
                .any(|(_, path, folder)| { path == Path::new("src") && *folder })
        );
    }

    #[cfg(unix)]
    #[test]
    fn editor_preview_refuses_paths_that_escape_the_workspace() {
        use std::os::unix::fs::symlink;

        let workspace = tempfile::tempdir().expect("temporary workspace");
        let outside = tempfile::tempdir().expect("outside directory");
        fs::write(outside.path().join("secret.txt"), "private").expect("outside file");
        let root = workspace
            .path()
            .canonicalize()
            .expect("canonical workspace");
        symlink(outside.path().join("secret.txt"), root.join("escape.txt"))
            .expect("outside symlink");
        fs::write(root.join(".env"), "hidden").expect("hidden file");
        symlink(root.join(".env"), root.join("visible.txt")).expect("hidden symlink");

        assert!(preview(&root, Path::new("visible.txt")).is_err());
        assert!(preview(&root, Path::new("escape.txt")).is_err());
        assert!(preview(&root, Path::new("../secret.txt")).is_err());
    }
}

#[cfg(test)]
mod clean_start {
    use super::*;
    #[test]
    fn empty_window_has_no_implicit_examples() {
        let mut ws = Workspace::new(None, None);
        assert!(!ws.compass && ws.tabs.is_empty() && ws.rows().is_empty());
        ws.select(Path::new("src/main.rs"), false);
        assert!(ws.tabs.is_empty());
        assert!(!Workspace::compass().tabs.is_empty());
    }
}
