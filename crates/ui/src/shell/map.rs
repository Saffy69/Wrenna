//! Project-local architecture and workflow diagrams. Layout and links are
//! user data in the profile, never injected into the checkout or a prompt.
mod view;
use super::*;
use gpui::{AppContext, Entity};
use gpui_component::input::InputState;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::Path};
use uuid::Uuid;

const MAX_NODES: usize = 240;
const NODE_W: f32 = 175.;
const NODE_H: f32 = 75.;
const KINDS: [&str; 5] = ["Component", "Function", "Variable", "State", "Workflow"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Source {
    path: PathBuf,
    line: u32,
    column: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Node {
    id: Uuid,
    kind: usize,
    label: String,
    value: String,
    x: f32,
    y: f32,
    source: Option<Source>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Graph {
    nodes: Vec<Node>,
    links: Vec<(Uuid, Uuid)>,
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
        });
        Ok(id)
    }
    fn link(&mut self, from: Uuid, to: Uuid) -> Result<(), String> {
        if from == to || self.node(from).is_none() || self.node(to).is_none() {
            return Err("Choose a different destination node.".into());
        }
        if let Some(i) = self.links.iter().position(|e| *e == (from, to)) {
            self.links.remove(i);
        } else if self.links.len() < 1000 {
            self.links.push((from, to));
        } else {
            return Err("Map has reached its connection limit.".into());
        }
        Ok(())
    }
    // Position each tree in layers. A node with multiple incoming links
    // belongs to its first traversed parent. Cycles retain their edges and
    // each node is placed once. Imports can leave prior manual layout intact.
    fn arrange(&mut self, start: usize) {
        use std::collections::{HashMap, HashSet};
        let mut next_y = self.nodes[..start]
            .iter()
            .map(|n| n.y + 120.)
            .fold(28., f32::max);
        let ids: Vec<_> = self.nodes[start..].iter().map(|node| node.id).collect();
        let mut unseen: HashSet<_> = ids.iter().copied().collect();
        let mut incoming = HashSet::new();
        let mut children: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for &(a, b) in &self.links {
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
    }
    fn validate(&self) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        if self.nodes.len() > MAX_NODES || self.links.len() > 1000 {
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

pub(super) struct ProjectMap {
    path: Option<PathBuf>,
    saved: Option<Vec<u8>>,
    graph: Graph,
    undo: Vec<Graph>,
    selection: Option<Uuid>,
    linking: Option<Uuid>,
    kind: usize,
    fields: Vec<Entity<InputState>>,
    drag: Option<DragState>,
    zoom: f32,
    pan: (f32, f32),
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
            selection: None,
            linking: None,
            kind: 0,
            fields: vec![],
            drag: None,
            zoom: 1.,
            pan: (0., 0.),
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
        if let Err(error) = self.save() {
            self.graph = previous;
            self.message = Some(error.clone());
            return Err(error);
        }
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
            node.id
        } else {
            self.graph.add(self.kind, label, value, None)?
        };
        self.commit(previous)?;
        self.select(Some(id));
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
        if let Some(previous) = self.undo.pop() {
            let current = std::mem::replace(&mut self.graph, previous);
            if let Err(error) = self.save() {
                self.message = Some(error);
                self.graph = current;
            }
            self.select(None);
        }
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
        self.zoom = ((width - 48.) / (x1 - x0))
            .min((height - 48.) / (y1 - y0))
            .clamp(0.25, 1.25);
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
    }
    pub(super) fn map_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let map = &mut self.ui.map;
        let input = map
            .fields
            .iter()
            .position(|field| field.read(cx).focus_handle(cx).is_focused(window));
        match key.key.as_str() {
            "escape" if map.linking.is_some() => map.linking = None,
            "escape" => self.open(None),
            "enter" if input.is_some() => {
                if let Err(msg) = map.edit(cx) {
                    map.message = Some(msg);
                }
            }
            "tab" if !map.fields.is_empty() => {
                map.fields[usize::from(input == Some(0))].update(cx, |v, cx| v.focus(window, cx))
            }
            "delete" if input.is_none() => map.delete(),
            "z" if input.is_none() && (key.modifiers.control || key.modifiers.platform) => {
                map.undo()
            }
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

    fn import_outline(&mut self) -> Result<(), String> {
        let tab = self
            .workspace
            .current()
            .filter(|tab| !tab.scratch && tab.state.is_some())
            .ok_or("Open a saved text file in the editor first.")?;
        if self.ui.outline.pending || self.ui.outline.dirty {
            return Err("Wait for symbol analysis.".into());
        }
        let map = &mut self.ui.map;
        let mut graph = map.graph.clone();
        let existing = graph
            .nodes
            .iter()
            .find(|n| {
                n.source.as_ref().is_some_and(|s| {
                    s.path == tab.path && n.kind == 0 && s.line == 0 && n.label == tab.name()
                })
            })
            .map(|n| n.id);
        let file = match existing {
            Some(id) => id,
            None => graph.add(
                0,
                tab.name(),
                tab.language().into(),
                Some(Source {
                    path: tab.path.clone(),
                    line: 0,
                    column: 0,
                }),
            )?,
        };
        let mut stack = vec![(file, usize::MAX)];
        let mut count = 0;
        for item in self
            .ui
            .outline
            .entries
            .iter()
            .filter(|e| !e.problem)
            .take(60)
        {
            let navigation::Destination::Code(pos) = item.target else {
                continue;
            };
            let source = Source {
                path: tab.path.clone(),
                line: pos.line,
                column: pos.character,
            };
            let kind = match item.detail.split_whitespace().next() {
                Some("Variable" | "Constant" | "Property") => 2,
                Some("Function" | "Method") => 1,
                _ => 0,
            };
            while stack.len() > 1
                && stack
                    .last()
                    .is_some_and(|(_, end)| *end <= item.source_range.start)
            {
                stack.pop();
            }
            let parent = stack.last().unwrap().0;
            let node = graph
                .nodes
                .iter()
                .find(|n| n.id != file && n.source.as_ref() == Some(&source))
                .map(|n| n.id);
            let id = match node {
                Some(id) => id,
                None => {
                    count += 1;
                    graph.add(
                        kind,
                        item.label
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(40)
                            .collect(),
                        item.detail.clone(),
                        Some(source),
                    )?
                }
            };
            if !graph.links.contains(&(parent, id)) && parent != id {
                graph.link(parent, id)?;
            }
            stack.push((id, item.source_range.end));
        }
        graph.arrange(map.graph.nodes.len());
        let before = std::mem::replace(&mut map.graph, graph);
        map.commit(before)?;
        map.select(Some(file));
        map.message = Some(format!(
            "Added {count} symbols from {} · first 60 per file",
            tab.name()
        ));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(ProjectMap::load(path).graph.links, [(one, two)]);
        map.graph.link(one, two).unwrap();
        assert!(map.graph.links.is_empty());
        assert!(map.graph.link(one, one).is_err());
    }
}
