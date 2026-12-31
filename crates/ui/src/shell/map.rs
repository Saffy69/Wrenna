//! Project-local architecture and workflow diagrams. Layout and links are
//! user data in the profile, never injected into the checkout or a prompt.
mod view;
use super::*;
use gpui::{AppContext, Entity};
use gpui_component::input::{InputEvent, InputState};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::Path,
    rc::Rc,
};
use uuid::Uuid;

const MAX_NODES: usize = 240;
const IMPORT_LIMIT: usize = 60;
const MAX_LINKS: usize = 1000;
const NODE_W: f32 = 175.;
const NODE_H: f32 = 75.;
const OVERVIEW_ZOOM: f32 = 0.45;
const KINDS: [&str; 5] = ["Component", "Function", "Variable", "State", "Workflow"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Source {
    path: PathBuf,
    line: u32,
    column: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<SourceKey>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum SourceKey {
    File,
    Symbol {
        parent: Uuid,
        name: String,
        category: String,
        occurrence: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Node {
    id: Uuid,
    kind: usize,
    label: String,
    value: String,
    x: f32,
    y: f32,
    source: Option<Source>,
    #[serde(default, skip_serializing_if = "is_false")]
    edited: bool,
}
type Link = (Uuid, Uuid);

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Graph {
    nodes: Vec<Node>,
    links: Vec<Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden_links: Vec<Link>,
}

fn is_false(value: &bool) -> bool {
    !value
}

fn validate(label: &str, value: &str, kind: usize) -> Result<(), String> {
    if label.trim().is_empty()
        || label.len() > 160
        || value.len() > 240
        || kind >= KINDS.len()
        || label.chars().chain(value.chars()).any(char::is_control)
    {
        return Err("Use a name up to 160 bytes and a value up to 240 bytes.".into());
    }
    Ok(())
}
impl Graph {
    fn node(&self, id: Uuid) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }
    fn neighbor(&self, selection: Option<Uuid>, direction: &str) -> Option<Uuid> {
        let Some(current) = selection.and_then(|id| self.node(id)) else {
            return self.nodes.first().map(|node| node.id);
        };
        // Prefer cards aligned with this row or column, while still letting
        // arrows reach branches on a staggered or hand-positioned diagram.
        self.nodes
            .iter()
            .filter_map(|node| {
                let dx = node.x - current.x;
                let dy = node.y - current.y;
                let (along, across) = match direction {
                    "left" => (-dx, dy),
                    "right" => (dx, dy),
                    "up" => (-dy, dx),
                    "down" => (dy, dx),
                    _ => return None,
                };
                (along > 0.).then_some((node.id, along + 2. * across.abs()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }
    fn add(
        &mut self,
        kind: usize,
        label: String,
        value: String,
        source: Option<Source>,
    ) -> Result<Uuid, String> {
        validate(&label, &value, kind)?;
        if self.nodes.len() >= MAX_NODES {
            return Err(format!("A map can contain up to {MAX_NODES} nodes."));
        }
        let id = Uuid::new_v4();
        let (mut x, mut y) = (28., 28.);
        for i in 0..=MAX_NODES * 4 {
            x = 28. + (i % 4) as f32 * 220.;
            y = 28. + (i / 4) as f32 * 120.;
            if self
                .nodes
                .iter()
                .all(|n| (n.x - x).abs() > NODE_W || (n.y - y).abs() > NODE_H)
            {
                break;
            }
        }
        self.nodes.push(Node {
            id,
            kind,
            label,
            value,
            x,
            y,
            source,
            edited: false,
        });
        Ok(id)
    }
    fn link(&mut self, from: Uuid, to: Uuid) -> Result<(), String> {
        if from == to || self.node(from).is_none() || self.node(to).is_none() {
            return Err("Choose a different destination node.".into());
        }
        let link = (from, to);
        let from_source = self.source_link(to) == Some(link);
        if let Some(i) = self.links.iter().position(|e| *e == link) {
            self.links.remove(i);
        } else if let Some(i) = self.hidden_links.iter().position(|e| *e == link) {
            self.hidden_links.remove(i);
            return Ok(());
        } else if self.links.len() < MAX_LINKS && !from_source {
            self.links.push(link);
            return Ok(());
        } else if !from_source {
            return Err("Map has reached its connection limit.".into());
        }
        if from_source && self.hidden_links.len() < MAX_NODES {
            self.hidden_links.push(link);
        }
        Ok(())
    }

    fn source_link(&self, id: Uuid) -> Option<Link> {
        let source = self.node(id)?.source.as_ref()?;
        if let Some(SourceKey::Symbol { parent, .. }) = source.key.as_ref()
            && *parent != id
            && self
                .node(*parent)
                .and_then(|n| n.source.as_ref())
                .is_some_and(|p| p.path == source.path)
        {
            Some((*parent, id))
        } else {
            None
        }
    }

    fn links(&self) -> impl Iterator<Item = Link> + '_ {
        self.links
            .iter()
            .copied()
            .chain(self.nodes.iter().filter_map(|n| {
                let link = self.source_link(n.id)?;
                (!self.links.contains(&link) && !self.hidden_links.contains(&link)).then_some(link)
            }))
    }
    // Position each tree in layers. A node with multiple incoming links
    // belongs to its first traversed parent. Cycles retain their edges and
    // each node is placed once. Imports can leave prior manual layout intact.
    fn arrange(&mut self, start: usize) {
        let mut next_y = self.nodes[..start]
            .iter()
            .map(|n| n.y + 120.)
            .fold(28., f32::max);
        let ids: Vec<_> = self.nodes[start..].iter().map(|node| node.id).collect();
        let mut unseen: HashSet<_> = ids.iter().copied().collect();
        let mut incoming = HashSet::new();
        let mut children: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for (a, b) in self.links() {
            if unseen.contains(&a) && unseen.contains(&b) {
                incoming.insert(b);
                children.entry(a).or_default().push(b);
            }
        }
        fn visit(
            id: Uuid,
            depth: usize,
            children: &HashMap<Uuid, Vec<Uuid>>,
            unseen: &mut HashSet<Uuid>,
            next_y: &mut f32,
            positions: &mut HashMap<Uuid, (f32, f32)>,
        ) -> f32 {
            unseen.remove(&id);
            let mut branch = Vec::new();
            for &child in children.get(&id).into_iter().flatten() {
                if unseen.contains(&child) {
                    branch.push(visit(child, depth + 1, children, unseen, next_y, positions));
                }
            }
            let center = match (branch.first(), branch.last()) {
                (Some(first), Some(last)) => (first + last) * 0.5,
                _ => {
                    let y = *next_y;
                    *next_y += 114.;
                    y
                }
            };
            positions.insert(id, (28. + depth as f32 * (NODE_W + 68.), center));
            center
        }
        let mut positions = HashMap::new();
        for &id in ids
            .iter()
            .filter(|i| !incoming.contains(*i))
            .chain(ids.iter())
        {
            if unseen.contains(&id) {
                visit(id, 0, &children, &mut unseen, &mut next_y, &mut positions);
                next_y += 18.;
            }
        }
        for node in &mut self.nodes[start..] {
            (node.x, node.y) = positions[&node.id];
        }
    }

    fn remove(&mut self, id: Uuid) {
        self.nodes.retain(|n| n.id != id);
        self.links.retain(|(a, b)| *a != id && *b != id);
        self.hidden_links.retain(|(a, b)| *a != id && *b != id);
    }
    fn refresh_file(
        &mut self,
        path: &Path,
        label: String,
        language: &str,
        entries: &[navigation::Entry],
    ) -> Result<(Uuid, usize, usize, bool), String> {
        let prune = !entries.iter().any(|e| e.problem) && entries.len() <= IMPORT_LIMIT;
        let old_len = self.nodes.len();
        let file = self.import_file_node(path, label, language)?;
        let file_added = self.nodes.len() > old_len;
        let mut matches = HashSet::new();
        let mut counts = HashMap::new();
        let mut stack = vec![(file, usize::MAX)];
        let mut pending = Vec::new();

        for item in entries.iter().filter(|e| !e.problem).take(IMPORT_LIMIT) {
            let navigation::Destination::Code(pos) = item.target else {
                continue;
            };
            while stack.len() > 1
                && stack
                    .last()
                    .is_some_and(|(_, end)| *end <= item.source_range.start)
            {
                stack.pop();
            }
            let parent = stack.last().unwrap().0;
            let category = item.category;
            let kind = match category {
                "Variable" | "Constant" | "Property" => 2,
                "Function" | "Method" => 1,
                _ => 0,
            };
            let occurrence = counts
                .entry((parent, item.label.as_str(), category))
                .or_insert(0);
            let key = SourceKey::Symbol {
                parent,
                name: item.label.clone(),
                category: category.into(),
                occurrence: *occurrence,
            };
            *occurrence += 1;
            let source = Source {
                path: path.to_owned(),
                line: pos.line,
                column: pos.character,
                key: Some(key),
            };
            let label: String = item
                .label
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .scan(0, |bytes, c| {
                    *bytes += c.len_utf8();
                    (*bytes <= 160).then_some(c)
                })
                .collect();
            let label = if label.is_empty() {
                category.into()
            } else {
                label
            };
            let existing = self.nodes.iter().position(|n| {
                n.source
                    .as_ref()
                    .is_some_and(|old| old.path == path && old.key == source.key)
                    && !matches.contains(&n.id)
            });
            let legacy = existing
                .is_none()
                .then(|| {
                    // Old maps lacked provenance. Adopt only uniquely identifiable nodes and
                    // leave their connections in the manual list.
                    let legacy_label: String = label.chars().take(40).collect();
                    let mut candidates = self.nodes.iter().enumerate().filter(|(_, n)| {
                        !matches.contains(&n.id)
                            && n.source.as_ref().is_some_and(|old| {
                                old.path == path
                                    && old.key.is_none()
                                    && n.kind == kind
                                    && n.label == legacy_label
                                    && n.value
                                        == format!(
                                            "{category}   ·   Ln {}",
                                            old.line.saturating_add(1)
                                        )
                            })
                    });
                    let (ix, _) = candidates.next()?;
                    candidates.next().is_none().then_some(ix)
                })
                .flatten();
            let id = if let Some(index) = existing.or(legacy) {
                let node = &mut self.nodes[index];
                if !node.edited {
                    node.value = item.detail.clone();
                }
                node.source = Some(source);
                node.id
            } else {
                let id = Uuid::new_v4();
                pending.push(Node {
                    id,
                    kind,
                    label,
                    value: item.detail.clone(),
                    x: 0.,
                    y: 0.,
                    source: Some(source),
                    edited: false,
                });
                id
            };
            matches.insert(id);
            stack.push((id, item.source_range.end));
        }
        let mut retired = 0;
        if prune {
            let stale: Vec<_> = self
                .nodes
                .iter()
                .filter(|n| {
                    n.source.as_ref().is_some_and(|s| {
                        s.path == path && matches!(s.key, Some(SourceKey::Symbol { .. }))
                    }) && !matches.contains(&n.id)
                })
                .map(|n| (n.id, n.edited))
                .collect();
            for (id, edited) in stale {
                if edited || self.links.iter().any(|&(a, b)| a == id || b == id) {
                    if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
                        node.source = None;
                    }
                } else {
                    self.remove(id);
                }
                retired += 1;
            }
        }
        let mut hidden = std::mem::take(&mut self.hidden_links);
        hidden.retain(|&(a, b)| self.source_link(b) == Some((a, b)));
        self.hidden_links = hidden;
        let first_new = self.nodes.len();
        let added = pending.len();
        if first_new + added > MAX_NODES {
            return Err(format!("A map can contain up to {MAX_NODES} nodes."));
        }
        self.nodes.extend(pending);
        self.arrange(first_new - usize::from(file_added));
        Ok((file, added, retired, !prune))
    }

    fn import_file_node(
        &mut self,
        path: &Path,
        label: String,
        language: &str,
    ) -> Result<Uuid, String> {
        let file = self.nodes.iter_mut().find(|n| {
            n.source.as_ref().is_some_and(|s| {
                s.path == path
                    && (s.key == Some(SourceKey::File)
                        || (s.key.is_none()
                            && s.line == 0
                            && s.column == 0
                            && n.kind == 0
                            && n.label == label))
            })
        });
        if let Some(node) = file {
            node.source.as_mut().unwrap().key = Some(SourceKey::File);
            Ok(node.id)
        } else {
            self.add(
                0,
                label,
                language.into(),
                Some(Source {
                    path: path.to_owned(),
                    line: 0,
                    column: 0,
                    key: Some(SourceKey::File),
                }),
            )
        }
    }

    fn validate(&self) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        if self.nodes.len() > MAX_NODES
            || self.links.len() > MAX_LINKS
            || self.hidden_links.len() > MAX_NODES
        {
            return Err("Map exceeds the size limit.".into());
        }
        for node in &self.nodes {
            validate(&node.label, &node.value, node.kind)?;
            if !ids.insert(node.id)
                || !node.x.is_finite()
                || !node.y.is_finite()
                || node.x.abs() > 1e5
                || node.y.abs() > 1e5
                || node.source.as_ref().is_some_and(|s| {
                    s.path.as_os_str().is_empty()
                        || !s
                            .path
                            .components()
                            .all(|c| matches!(c, std::path::Component::Normal(_)))
                })
            {
                return Err("Invalid map node.".into());
            }
        }
        if self
            .links
            .iter()
            .chain(&self.hidden_links)
            .any(|(a, b)| a == b || !ids.contains(a) || !ids.contains(b))
        {
            return Err("Invalid connection.".into());
        }
        Ok(())
    }
}

struct DragState {
    node: Option<Uuid>,
    last: gpui::Point<Pixels>,
    checkpoint: Option<Graph>,
}

#[derive(Clone, Copy)]
struct Viewport {
    bounds: gpui::Bounds<Pixels>,
    scale: f32,
}

pub(super) struct ProjectMap {
    path: Option<PathBuf>,
    saved: Option<Vec<u8>>,
    graph: Graph,
    undo: Vec<Graph>,
    redo: Vec<Graph>,
    search: Option<Entity<InputState>>,
    find_requested: bool,
    focus_name: bool,
    selection: Option<Uuid>,
    linking: Option<Uuid>,
    kind: usize,
    fields: Vec<Entity<InputState>>,
    drag: Option<DragState>,
    zoom: f32,
    pan: (f32, f32),
    viewport: Rc<Cell<Option<Viewport>>>,
    message: Option<String>,
    blocked: bool,
}
impl Default for ProjectMap {
    fn default() -> Self {
        Self {
            path: None,
            saved: None,
            graph: Graph::default(),
            undo: vec![],
            redo: vec![],
            search: None,
            find_requested: false,
            focus_name: false,
            selection: None,
            linking: None,
            kind: 0,
            fields: vec![],
            drag: None,
            zoom: 1.,
            pan: (0., 0.),
            viewport: Default::default(),
            message: None,
            blocked: false,
        }
    }
}

fn contents(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && m.len() <= 1024 * 1024 => {
            fs::read(path).map(Some).map_err(|e| e.to_string())
        }
        Ok(_) => Err("Project map is not a regular file under 1 MiB.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

impl ProjectMap {
    fn load(path: PathBuf) -> Self {
        let mut state = Self {
            path: Some(path.clone()),
            ..Default::default()
        };
        let result = contents(&path).and_then(|bytes| {
            if let Some(data) = bytes {
                let graph: Graph =
                    serde_json::from_slice(&data).map_err(|_| "Cannot read the project map.")?;
                graph.validate()?;
                state.graph = graph;
                state.saved = Some(data);
            }
            Ok(())
        });
        if let Err(error) = result {
            state.message = Some(error);
            state.blocked = true;
        }
        state
    }
    fn save(&mut self) -> Result<(), String> {
        if self.blocked {
            return Err("Reopen the project map to reload changes.".into());
        }
        let path = self.path.as_ref().ok_or("Open a project to save a map.")?;
        self.graph.validate()?;
        let dir = path.parent().ok_or("No profile directory.")?;
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let data = serde_json::to_vec(&self.graph).map_err(|e| e.to_string())?;
        if data.len() > 1024 * 1024 {
            return Err("Map exceeds 1 MiB.".into());
        }
        let mut f = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        f.write_all(&data)
            .and_then(|_| f.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        if contents(path)? != self.saved {
            self.blocked = true;
            return Err("Map changed in another window. Reopen it before editing.".into());
        }
        if self.saved.is_none() {
            f.persist_noclobber(path)
        } else {
            f.persist(path)
        }
        .map_err(|e| e.to_string())?;
        self.saved = Some(data);
        self.message = None;
        Ok(())
    }
    fn commit(&mut self, previous: Graph) -> Result<(), String> {
        if previous == self.graph {
            return Ok(());
        }
        if let Err(error) = self.save() {
            self.graph = previous;
            self.message = Some(error.clone());
            return Err(error);
        }
        self.redo.clear();
        self.undo.push(previous);
        if self.undo.len() > 16 {
            self.undo.remove(0);
        }
        Ok(())
    }
    fn select(&mut self, id: Option<Uuid>) {
        self.selection = id;
        self.fields.clear();
        self.linking = None;
        if let Some(node) = id.and_then(|id| self.graph.node(id)) {
            self.kind = node.kind;
        }
    }
    fn new_node(&mut self) {
        self.select(None);
        self.focus_name = true;
    }
    fn toggle_link(&mut self) {
        self.linking = if self.linking.is_some() {
            None
        } else {
            self.selection
        };
    }
    fn connect(&mut self, from: Uuid, to: Uuid) {
        let previous = self.graph.clone();
        self.linking = None;
        match self.graph.link(from, to) {
            Ok(()) => {
                let _ = self.commit(previous);
            }
            Err(error) => self.message = Some(error),
        }
    }
    fn browse(&mut self, id: Uuid) {
        let linking = self.linking;
        self.select(Some(id));
        self.linking = linking;
        self.zoom = self.zoom.max(0.85);
        self.reveal_selection();
    }
    fn edit(&mut self, cx: &App) -> Result<(), String> {
        if self.fields.len() != 2 {
            return Err("Enter a node name.".into());
        }
        let label = self.fields[0].read(cx).text().to_string().trim().to_owned();
        let value = self.fields[1].read(cx).text().to_string().trim().to_owned();
        validate(&label, &value, self.kind)?;
        let previous = self.graph.clone();
        let id = if let Some(node) = self
            .graph
            .nodes
            .iter_mut()
            .find(|n| Some(n.id) == self.selection)
        {
            node.kind = self.kind;
            node.label = label;
            node.value = value;
            node.edited = true;
            node.id
        } else {
            self.graph.add(self.kind, label, value, None)?
        };
        self.commit(previous)?;
        self.select(Some(id));
        self.reveal_selection();
        Ok(())
    }
    fn delete(&mut self) {
        if let Some(id) = self.selection {
            let before = self.graph.clone();
            self.graph.remove(id);
            if self.commit(before).is_ok() {
                self.select(None);
            }
        }
    }
    fn undo(&mut self) {
        self.restore(false);
    }
    fn redo(&mut self) {
        self.restore(true);
    }
    fn restore(&mut self, forward: bool) {
        self.finish_drag();
        let from = if forward {
            &mut self.redo
        } else {
            &mut self.undo
        };
        let Some(target) = from.pop() else { return };
        let current = std::mem::replace(&mut self.graph, target);
        if let Err(error) = self.save() {
            self.message = Some(error);
            let target = std::mem::replace(&mut self.graph, current);
            if forward {
                self.redo.push(target);
            } else {
                self.undo.push(target);
            }
            return;
        }
        self.select(None);
        if forward {
            self.undo.push(current);
        } else {
            self.redo.push(current);
        }
    }
    fn matches(&self, needle: &str) -> Vec<Uuid> {
        let needle = needle.trim().to_lowercase();
        self.graph
            .nodes
            .iter()
            .filter(|node| {
                needle.is_empty()
                    || [node.label.as_str(), &node.value, KINDS[node.kind]]
                        .iter()
                        .any(|text| text.to_lowercase().contains(&needle))
            })
            .map(|node| node.id)
            .collect()
    }
    fn find_next(&mut self, backwards: bool, cx: &App) {
        let Some(input) = &self.search else { return };
        let matches = self.matches(&input.read(cx).text().to_string());
        if matches.is_empty() {
            return;
        }
        let index = matches.iter().position(|&id| Some(id) == self.selection);
        let n = matches.len();
        let next = if backwards {
            (index.unwrap_or(0) + n - 1) % n
        } else {
            index.map_or(0, |i| (i + 1) % n)
        };
        self.browse(matches[next]);
    }
    pub(super) fn finish_drag(&mut self) {
        if let Some(drag) = self.drag.take()
            && let Some(before) = drag.checkpoint
        {
            let _ = self.commit(before);
        }
    }
    fn fit(&mut self, width: f32, height: f32) {
        if self.graph.nodes.is_empty() {
            self.zoom = 1.;
            self.pan = (0., 0.);
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for n in &self.graph.nodes {
            x0 = x0.min(n.x);
            y0 = y0.min(n.y);
            x1 = x1.max(n.x + NODE_W);
            y1 = y1.max(n.y + NODE_H);
        }
        // A wide tree can have sixty leaves from a single import. At very
        // small scales the canvas uses colored overview cards instead of text.
        self.zoom = ((width - 48.) / (x1 - x0))
            .min((height - 48.) / (y1 - y0))
            .clamp(0.0001, 1.25);
        self.pan = (
            ((width - (x1 - x0) * self.zoom) / 2.).max(24.) - x0 * self.zoom,
            ((height - (y1 - y0) * self.zoom) / 2.).max(24.) - y0 * self.zoom,
        );
    }
}

impl ForgeShell {
    fn map_file(&self) -> Option<PathBuf> {
        let core = self.core.lock();
        let id = self.workspace.project_id(&core)?;
        Some(
            core.paths()
                .data_dir
                .join("maps")
                .join(format!("{}.json", id.0)),
        )
    }
    pub(super) fn open_map(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.map_file() else {
            self.open(Some(Sheet::Projects));
            return;
        };
        self.ui.map = ProjectMap::load(path);
        self.prepare_outline(cx);
        self.open(Some(Sheet::Map));
        cx.notify();
    }
    pub(super) fn prepare_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let map = &mut self.ui.map;
        if map.viewport.get().is_none() && !map.graph.nodes.is_empty() {
            // Wait for the actual canvas bounds, including wrapped controls.
            let viewport = map.viewport.clone();
            cx.on_next_frame(window, move |s, _, cx| {
                let map = &mut s.ui.map;
                if s.ui.sheet == Some(Sheet::Map)
                    && Rc::ptr_eq(&viewport, &map.viewport)
                    && let Some((width, height)) = map.viewport_size()
                {
                    map.fit(width, height);
                    cx.notify();
                }
            });
        }
        if std::mem::take(&mut map.find_requested) {
            let input = map.search.get_or_insert_with(|| {
                let field = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("Find a node, value or type")
                        .validate(|v, _| v.len() <= 240 && !v.chars().any(char::is_control))
                });
                cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
                .detach();
                field
            });
            input.update(cx, |v, cx| v.focus(window, cx));
        }
        if !map.fields.is_empty() {
            return;
        }
        let node = map.selection.and_then(|id| map.graph.node(id));
        for (hint, initial) in [
            ("Node name", node.map(|n| n.label.clone())),
            ("Value, state or note", node.map(|n| n.value.clone())),
        ] {
            map.fields.push(cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(initial.unwrap_or_default())
                    .validate(|v, _| v.len() <= 240 && !v.chars().any(char::is_control))
            }));
        }
        if std::mem::take(&mut map.focus_name) {
            map.fields[0].update(cx, |v, cx| v.focus(window, cx));
        }
    }
    fn go_to_map_source(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(source) = self.ui.map.graph.node(id).and_then(|n| n.source.as_ref()) {
            self.workspace.select(&source.path, false);
            self.ui.jump = Some((source.line, source.column));
            self.run_command("env.editor", cx);
        }
    }
    pub(super) fn map_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let map = &mut self.ui.map;
        let command = key.modifiers.control || key.modifiers.platform;
        let plain = !command && !key.modifiers.alt;
        let searching = map
            .search
            .as_ref()
            .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(window));
        let input = map
            .fields
            .iter()
            .position(|field| field.read(cx).focus_handle(cx).is_focused(window));
        match key.key.as_str() {
            "f" if command => map.find_requested = true,
            "escape" if map.search.is_some() => {
                map.search = None;
                self.focus_handle.focus(window, cx);
            }
            "enter" if searching => map.find_next(key.modifiers.shift, cx),
            _ if searching && key.key != "tab" => return false,
            "escape" if map.linking.is_some() => map.linking = None,
            "escape" => self.open(None),
            "enter" if input.is_some() => {
                if let Err(msg) = map.edit(cx) {
                    map.message = Some(msg);
                } else {
                    self.focus_handle.focus(window, cx);
                }
            }
            "tab" if plain && !map.fields.is_empty() => {
                let len = map.fields.len() + 1;
                let step = if key.modifiers.shift { len - 1 } else { 1 };
                let next = (input.unwrap_or(len - 1) + step) % len;
                if let Some(field) = map.fields.get(next) {
                    field.update(cx, |v, cx| v.focus(window, cx));
                } else {
                    self.focus_handle.focus(window, cx);
                }
            }
            _ if input.is_some() => return false,
            "left" | "right" | "up" | "down" if plain => {
                if let Some(id) = map.graph.neighbor(map.selection, &key.key) {
                    map.browse(id);
                }
            }
            "enter" if plain => {
                if let (Some(from), Some(to)) = (map.linking, map.selection) {
                    map.connect(from, to);
                } else if let Some(id) = map.selection
                    && map.graph.node(id).is_some_and(|n| n.source.is_some())
                {
                    self.go_to_map_source(id, cx);
                } else if let Some(field) = map.fields.first() {
                    field.update(cx, |v, cx| v.focus(window, cx));
                }
            }
            "n" if command => map.new_node(),
            "l" if command => map.toggle_link(),
            "0" if command => {
                if let Some((width, height)) = map.viewport_size() {
                    map.fit(width, height);
                }
            }
            "delete" if plain => map.delete(),
            "z" if command => map.restore(key.modifiers.shift),
            "y" if command => map.redo(),
            _ => return false,
        }
        true
    }

    pub(super) fn agent_map_node(
        &mut self,
        kind: String,
        label: String,
        from: String,
    ) -> Result<String, String> {
        let path = self.map_file().ok_or("Open a project first.")?;
        let mut map = ProjectMap::load(path);
        let kind = if kind.eq_ignore_ascii_case("architecture") {
            0
        } else {
            KINDS
                .iter()
                .position(|v| v.eq_ignore_ascii_case(&kind))
                .ok_or("Unknown node type.")?
        };
        let id = map.graph.add(kind, label.clone(), String::new(), None)?;
        if !from.is_empty() {
            let sources = map
                .graph
                .nodes
                .iter()
                .filter(|n| n.label == from && n.id != id)
                .collect::<Vec<_>>();
            if sources.len() != 1 {
                return Err("Choose a unique existing source label.".into());
            }
            map.graph.link(sources[0].id, id)?;
        }
        map.save()?;
        self.ui.map = map;
        Ok(format!("Added {label} to the project map."))
    }

    fn import_outline(&mut self) -> Result<bool, String> {
        let tab = self
            .workspace
            .current()
            .filter(|tab| !tab.scratch && tab.state.is_some())
            .ok_or("Open a saved text file in the editor first.")?;
        let outline = &self.ui.outline;
        if !outline.matches(tab.state.as_ref().unwrap()) {
            return Err("Wait for symbol analysis.".into());
        }
        if let Some(error) = &outline.message {
            return Err(error.clone());
        }
        let map = &mut self.ui.map;
        let mut graph = map.graph.clone();
        let was_empty = graph.nodes.is_empty();
        let (file, added, retired, partial) =
            graph.refresh_file(&tab.path, tab.name(), tab.language(), &outline.entries)?;
        if graph != map.graph {
            let before = std::mem::replace(&mut map.graph, graph);
            map.commit(before)?;
        }
        map.select(Some(file));
        map.message = Some(format!(
            "{} · {} added · {} retired{}",
            tab.name(),
            added,
            retired,
            if partial {
                " · Unmatched nodes kept due to syntax errors or the 60-symbol limit"
            } else {
                ""
            },
        ));
        Ok(was_empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_component::input::Rope;
    use std::sync::atomic::AtomicBool;

    fn refresh(graph: &mut Graph, source: &str) -> (Uuid, usize, usize, bool) {
        let (entries, _) =
            navigation::symbols("Rust", &Rope::from(source), &AtomicBool::default()).unwrap();
        graph
            .refresh_file(Path::new("src/lib.rs"), "lib.rs".into(), "Rust", &entries)
            .unwrap()
    }

    #[test]
    fn refresh_moves_source_positions_and_preserves_layout_notes_and_manual_links() {
        let mut graph = Graph::default();
        let (file, added, _, _) = refresh(&mut graph, "fn one() {}\nfn two() {}\nfn three() {}");
        assert_eq!(added, 3);
        let one = graph.nodes[1].id;
        let two = graph.nodes[2].id;
        let three = graph.nodes[3].id;
        let manual = graph.add(4, "Workflow".into(), "".into(), None).unwrap();
        graph.link(manual, two).unwrap();
        graph.link(file, one).unwrap();
        graph.nodes[1].x = 837.;
        graph.nodes[1].value = "My note".into();
        graph.nodes[1].edited = true;
        assert_eq!(refresh(&mut graph, "\n\nfn one() {}"), (file, 0, 2, false));
        assert_eq!(graph.node(one).unwrap().source.as_ref().unwrap().line, 2);
        assert_eq!(graph.node(one).unwrap().value, "My note");
        assert_eq!(graph.node(one).unwrap().x, 837.);
        assert!(graph.node(two).unwrap().source.is_none());
        assert!(graph.node(three).is_none());
        assert_eq!(graph.links().collect::<Vec<_>>(), [(manual, two)]);
        let state = serde_json::to_vec(&graph).unwrap();
        assert_eq!(refresh(&mut graph, "\n\nfn one() {}"), (file, 0, 0, false));
        assert_eq!(serde_json::to_vec(&graph).unwrap(), state);
        graph.validate().unwrap();
    }

    #[test]
    fn same_named_methods_have_distinct_parent_identities() {
        let mut graph = Graph::default();
        refresh(
            &mut graph,
            "impl One { fn run() {} }\nimpl Two { fn run() {} }",
        );
        let one = graph.nodes[2].id;
        let two = graph.nodes[4].id;
        let (_, added, _, _) = refresh(
            &mut graph,
            "\nimpl Two { fn run() {} }\n\nimpl One { fn run() {} }",
        );
        assert_eq!(added, 0);
        assert_eq!(graph.node(one).unwrap().source.as_ref().unwrap().line, 3);
        assert_eq!(graph.node(two).unwrap().source.as_ref().unwrap().line, 1);
        assert_eq!(graph.links().count(), 4);
    }

    #[test]
    fn a_partial_parse_keeps_previous_nodes_and_old_maps_remain_readable() {
        let mut graph = Graph::default();
        let (file, _, _, _) = refresh(&mut graph, "fn still_here() {}");
        let old = graph.nodes[1].id;
        assert!(refresh(&mut graph, "fn broken( {").3);
        assert!(graph.node(old).is_some());
        let mut legacy = serde_json::to_value(&graph).unwrap();
        for node in legacy["nodes"].as_array_mut().unwrap() {
            if let Some(source) = node["source"].as_object_mut() {
                source.remove("key");
            }
        }
        let mut legacy: Graph = serde_json::from_value(legacy).unwrap();
        assert_eq!(refresh(&mut legacy, "\nfn still_here() {}").0, file);
        assert_eq!(legacy.node(old).unwrap().source.as_ref().unwrap().line, 1);
        legacy.validate().unwrap();
    }

    #[test]
    fn refreshing_legacy_symbols_leaves_user_notes_untouched() {
        let mut graph = Graph::default();
        refresh(&mut graph, "fn send() {}\nfn receive() {}");
        let send = graph.nodes[1].id;
        let receive = graph.nodes[2].id;
        for node in &mut graph.nodes {
            node.source.as_mut().unwrap().key = None;
        }
        graph.nodes[1].value = "Function awaiting review".into();
        refresh(&mut graph, "\nfn send() {}\nfn receive() {}");
        refresh(&mut graph, "\n\nfn send() {}\nfn receive() {}");
        let note = graph.node(send).unwrap();
        assert_eq!(note.value, "Function awaiting review");
        assert_eq!(note.source.as_ref().unwrap().key, None);
        let matched = graph.node(receive).unwrap();
        assert_eq!(matched.source.as_ref().unwrap().line, 3);
        assert_eq!(matched.value, "Function   ·   Ln 4");
    }

    #[test]
    fn layout_preserves_manual_nodes_and_handles_cycles_and_shared_children() {
        let mut graph = Graph::default();
        let ids = (0..6)
            .map(|i| {
                graph
                    .add(1, format!("step {i}"), String::new(), None)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        graph.nodes[0].x = 415.;
        for (a, b) in [(1, 2), (1, 3), (2, 4), (3, 4), (4, 5), (5, 2)] {
            graph.link(ids[a], ids[b]).unwrap();
        }
        graph.arrange(1);
        assert_eq!(graph.nodes[0].x, 415.);
        assert!(graph.nodes[1].x < graph.nodes[2].x);
        for (i, a) in graph.nodes.iter().enumerate() {
            for b in &graph.nodes[i + 1..] {
                assert!((a.x - b.x).abs() >= NODE_W || (a.y - b.y).abs() >= NODE_H);
            }
        }
        assert_eq!(graph.links.len(), 6);
        graph.validate().unwrap();
    }
    #[test]
    fn canvas_navigation_prefers_aligned_nodes_and_keeps_the_link_source() {
        let mut map = ProjectMap::default();
        let ids = (0..6)
            .map(|i| {
                map.graph
                    .add(0, format!("node {i}"), String::new(), None)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert_eq!(map.graph.neighbor(None, "left"), Some(ids[0]));
        assert_eq!(map.graph.neighbor(Some(ids[0]), "left"), None);
        assert_eq!(map.graph.neighbor(Some(ids[0]), "down"), Some(ids[4]));
        assert_eq!(map.graph.neighbor(Some(ids[5]), "up"), Some(ids[1]));
        assert_eq!(map.graph.neighbor(Some(ids[1]), "right"), Some(ids[2]));
        map.select(Some(ids[0]));
        map.toggle_link();
        map.browse(ids[4]);
        assert_eq!(map.selection, Some(ids[4]));
        assert_eq!(map.linking, Some(ids[0]));
        map.toggle_link();
        assert!(map.linking.is_none());
    }

    #[test]
    fn fit_frames_every_card_even_with_sixty_imported_symbols() {
        let mut map = ProjectMap::default();
        let source = (0..IMPORT_LIMIT)
            .map(|i| format!("fn f_{i}() {{}}\n"))
            .collect::<String>();
        assert_eq!(refresh(&mut map.graph, &source).1, IMPORT_LIMIT);
        map.fit(680., 320.);
        assert!(map.zoom < OVERVIEW_ZOOM);
        for node in &map.graph.nodes {
            let left = map.pan.0 + node.x * map.zoom;
            let top = map.pan.1 + node.y * map.zoom;
            assert!(left >= 23.9 && top >= 23.9);
            assert!(left + NODE_W * map.zoom <= 656.1);
            assert!(top + NODE_H * map.zoom <= 296.1);
        }
        let last = map.graph.nodes.last().unwrap().id;
        map.browse(last);
        assert!(map.zoom >= OVERVIEW_ZOOM);
        assert_eq!(map.selection, Some(last));
    }

    #[test]
    fn map_round_trip_toggle_delete_undo_and_concurrent_change() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("maps/one.json");
        let mut map = ProjectMap::load(path.clone());
        let one = map
            .graph
            .add(1, "load".into(), String::new(), None)
            .unwrap();
        let two = map
            .graph
            .add(3, "ready".into(), "false".into(), None)
            .unwrap();
        map.graph.link(one, two).unwrap();
        map.save().unwrap();
        let mut stale = ProjectMap::load(path.clone());
        assert_eq!(stale.graph.links, [(one, two)]);
        map.select(Some(one));
        map.delete();
        assert!(map.graph.links.is_empty());
        assert!(stale.save().is_err());
        map.undo();
        assert_eq!(ProjectMap::load(path.clone()).graph.links, [(one, two)]);
        assert_eq!(map.matches(" LOAD "), [one]);
        assert_eq!(map.matches("State"), [two]);
        assert_eq!(map.matches("False"), [two]);
        map.redo();
        assert_eq!(ProjectMap::load(path).graph.nodes.len(), 1);
        map.undo();
        let previous = map.graph.clone();
        map.graph.link(one, two).unwrap();
        map.commit(previous).unwrap();
        assert!(map.redo.is_empty());
        assert!(map.graph.links.is_empty());
        assert!(map.graph.link(one, one).is_err());
    }
}
