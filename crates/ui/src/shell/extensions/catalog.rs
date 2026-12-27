//! The worker prepares the search index once per immutable registry snapshot.
//! Only IDs survive a refresh. Positions can change when an entry is retired.
use forge_extensions::{Entry, Listing, Registry, bundled_catalog};
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Installed,
    Updates,
    Available,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::Installed, Self::Updates, Self::Available];

    pub fn label(self) -> &'static str {
        match self {
            Self::Installed => "Installed",
            Self::Updates => "Updates",
            Self::Available => "Available",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Group(Group),
    Enabled,
    Disabled,
    Snippets,
    Templates,
    Prompts,
}

impl Filter {
    pub const ALL: [Self; 9] = [
        Self::All,
        Self::Group(Group::Installed),
        Self::Enabled,
        Self::Disabled,
        Self::Group(Group::Updates),
        Self::Group(Group::Available),
        Self::Snippets,
        Self::Templates,
        Self::Prompts,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All extensions",
            Self::Group(group) => group.label(),
            Self::Enabled => "Enabled",
            Self::Disabled => "Disabled",
            Self::Snippets => "Code snippets",
            Self::Templates => "File templates",
            Self::Prompts => "Assistant prompts",
        }
    }

    fn matches(self, group: Group, item: &Item) -> bool {
        match self {
            Self::All => true,
            Self::Group(g) => group == g,
            Self::Enabled => group == Group::Installed && item.enabled,
            Self::Disabled => group == Group::Installed && !item.enabled,
            Self::Snippets => item.counts[0] > 0,
            Self::Templates => item.counts[1] > 0,
            Self::Prompts => item.counts[2] > 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Heading(Group, usize),
    Item(Group, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Install,
    Repair,
    Update,
    Enable,
    Disable,
    Uninstall,
}

impl Change {
    pub fn label(self) -> &'static str {
        match self {
            Self::Install => "Install",
            Self::Repair => "Repair",
            Self::Update => "Update",
            Self::Enable => "Enable",
            Self::Disable => "Disable",
            Self::Uninstall => "Uninstall",
        }
    }

    pub fn downloads(self) -> bool {
        matches!(self, Self::Install | Self::Repair | Self::Update)
    }
}

pub(super) struct Item {
    pub id: String,
    pub name: String,
    pub category: String,
    pub summary: String,
    pub installed: bool,
    pub enabled: bool,
    pub damaged: bool,
    pub retired: bool,
    pub changes: Vec<Change>,
    counts: [usize; 3],
    search: String,
}

impl Item {
    fn new(id: &str, listing: Option<&Listing>, entry: Option<&Entry>, unreadable: bool) -> Self {
        let pin = entry.and_then(Entry::installed);
        let installed = pin.is_some() || unreadable;
        let damaged = unreadable || entry.is_some_and(Entry::damaged);
        let enabled = entry.is_some_and(Entry::enabled);
        let mut changes = Vec::new();
        if entry.is_some_and(Entry::can_install) {
            changes.push(if entry.is_some_and(Entry::update_available) {
                Change::Update
            } else if damaged {
                Change::Repair
            } else {
                Change::Install
            });
        }
        if !damaged && pin.is_some_and(Listing::compatible) {
            changes.push(if enabled {
                Change::Disable
            } else {
                Change::Enable
            });
        }
        if installed {
            changes.push(Change::Uninstall);
        }

        let mut search = id.to_string();
        let counts = listing.map_or([0; 3], |l| {
            let m = &l.metadata;
            let _ = write!(
                search,
                "\n{}\n{}\n{}\n{}",
                m.name, m.category, m.author, m.description
            );
            for s in &l.snippets {
                let _ = write!(search, "\nsnippet {} {} {}", s.title, s.language, s.prefix);
            }
            for t in &l.templates {
                let _ = write!(search, "\ntemplate {} {}", t.title, t.name);
            }
            for p in &l.prompts {
                let _ = write!(search, "\nprompt {p}");
            }
            [l.snippets.len(), l.templates.len(), l.prompts.len()]
        });
        let summary = counts
            .into_iter()
            .zip(["snippet", "template", "prompt"])
            .filter(|(n, _)| *n > 0)
            .map(|(n, kind)| format!("{n} {kind}{}", if n == 1 { "" } else { "s" }))
            .collect::<Vec<_>>()
            .join("  ·  ");
        Self {
            id: id.to_owned(),
            name: listing.map_or_else(|| id.to_owned(), |l| l.metadata.name.clone()),
            category: listing.map_or_else(|| "Unknown".into(), |l| l.metadata.category.clone()),
            summary,
            installed,
            enabled,
            damaged,
            retired: installed && entry.and_then(Entry::latest).is_none(),
            changes,
            counts,
            search: search.to_lowercase(),
        }
    }

    pub fn group(&self) -> Group {
        if self.installed {
            Group::Installed
        } else {
            Group::Available
        }
    }

    pub fn download(&self) -> Option<Change> {
        self.changes.first().copied().filter(|c| c.downloads())
    }

    pub fn primary(&self, change: Change) -> bool {
        self.changes.first() == Some(&change) && (change.downloads() || change == Change::Enable)
    }

    pub fn status(&self) -> &'static str {
        if self.damaged {
            "Damaged"
        } else if self.enabled {
            "Enabled"
        } else if self.installed {
            "Disabled"
        } else {
            "Available"
        }
    }
}

pub(super) struct Snapshot {
    pub registry: Option<Registry>,
    pub items: Vec<Item>,
}

impl Snapshot {
    pub fn from_registry(registry: Registry) -> Self {
        let mut items: Vec<_> = registry
            .entries()
            .iter()
            .map(|e| {
                Item::new(
                    e.id(),
                    Some(e.installed().unwrap_or_else(|| e.listing())),
                    Some(e),
                    registry.unreadable().iter().any(|id| id == e.id()),
                )
            })
            .collect();
        for id in registry.unreadable() {
            if registry.entry(id).is_none() {
                items.push(Item::new(id, None, None, true));
            }
        }
        Self {
            registry: Some(registry),
            items,
        }
    }

    fn bundled() -> Self {
        Self {
            registry: None,
            items: bundled_catalog()
                .iter()
                .map(|l| Item::new(&l.metadata.id, Some(l), None, false))
                .collect(),
        }
    }

    pub fn entry(&self, i: usize) -> Option<&Entry> {
        self.registry.as_ref()?.entries().get(i)
    }

    // Show what is installed until an update succeeds. Never use new catalog
    // indices or titles to address a contribution in an older package.
    pub fn listing(&self, i: usize) -> Option<&Listing> {
        if self.registry.is_none() {
            return bundled_catalog().get(i);
        }
        let entry = self.entry(i)?;
        Some(entry.installed().unwrap_or_else(|| entry.listing()))
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|item| item.id == id)
    }
}

pub(super) struct Catalog {
    pub snapshot: Snapshot,
    pub expanded: [bool; 3],
    pub rows: Vec<Row>,
    pub revision: u64,
    pub filter: Filter,
    pub query: String,
    pub group: Group,
    selected: usize,
    history: Vec<String>,
    position: usize,
}

impl Default for Catalog {
    fn default() -> Self {
        let snapshot = Snapshot::bundled();
        let mut this = Self {
            history: vec![snapshot.items[0].id.clone()],
            snapshot,
            expanded: [true; 3],
            rows: vec![],
            revision: 0,
            filter: Filter::All,
            query: String::new(),
            group: Group::Available,
            selected: 0,
            position: 0,
        };
        this.rebuild();
        this
    }
}

impl Catalog {
    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn item(&self) -> &Item {
        &self.snapshot.items[self.selected]
    }

    pub fn listing(&self) -> Option<&Listing> {
        self.snapshot.listing(self.selected)
    }

    pub fn entry(&self) -> Option<&Entry> {
        self.snapshot.entry(self.selected)
    }

    pub fn replace(&mut self, snapshot: Snapshot) {
        let had_results = !self.rows.is_empty();
        let current = &self.history[self.position];
        let selection = snapshot.index(current);
        let before = self.history[..self.position]
            .iter()
            .filter(|id| snapshot.index(id).is_some())
            .count();
        self.history.retain(|id| snapshot.index(id).is_some());
        self.snapshot = snapshot;
        if let Some(index) = selection {
            self.position = before;
            self.selected = index;
        } else if self.history.is_empty() {
            self.restore("");
            return;
        } else {
            self.position = before.min(self.history.len() - 1);
            self.selected = self.snapshot.index(&self.history[self.position]).unwrap();
        }
        self.rebuild();
        if (had_results || !self.rows.is_empty())
            && !self.rows.contains(&Row::Item(self.group, self.selected))
        {
            self.reveal();
        } else if self.rows.is_empty() {
            self.group = self.item().group();
        }
    }

    pub fn restore(&mut self, id: &str) {
        self.selected = self
            .snapshot
            .index(id)
            .or_else(|| self.snapshot.items.iter().position(|item| item.installed))
            .unwrap_or(0);
        self.history = vec![self.item().id.clone()];
        self.position = 0;
        self.filter = Filter::All;
        self.query.clear();
        self.expanded.fill(true);
        self.reveal();
    }

    pub fn can_navigate(&self, back: bool) -> bool {
        if back {
            self.position > 0
        } else {
            self.position + 1 < self.history.len()
        }
    }

    pub fn navigate(&mut self, back: bool) {
        if self.can_navigate(back) {
            if back {
                self.position -= 1
            } else {
                self.position += 1
            }
            self.selected = self.snapshot.index(&self.history[self.position]).unwrap();
            self.reveal();
        }
    }

    pub fn select(&mut self, group: Group, i: usize) {
        self.group = group;
        if i == self.selected {
            return;
        }
        self.selected = i;
        self.history.truncate(self.position + 1);
        self.history.push(self.item().id.clone());
        if self.history.len() > 100 {
            self.history.remove(0);
        }
        self.position = self.history.len() - 1;
    }

    pub fn filtered(&self) -> bool {
        self.filter != Filter::All || !self.query.trim().is_empty()
    }

    pub fn rebuild(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.rows.clear();
        let query = self.query.to_lowercase();
        let mut groups: [Vec<usize>; 3] = Default::default();
        for (i, item) in self.snapshot.items.iter().enumerate() {
            if !query
                .split_whitespace()
                .all(|term| item.search.contains(term))
            {
                continue;
            }
            let group = item.group();
            if self.filter.matches(group, item) {
                groups[group as usize].push(i);
            }
            if item.download() == Some(Change::Update) && self.filter.matches(Group::Updates, item)
            {
                groups[Group::Updates as usize].push(i);
            }
        }
        for (group, matches) in Group::ALL.into_iter().zip(groups) {
            if matches.is_empty() {
                continue;
            }
            self.rows.push(Row::Heading(group, matches.len()));
            if self.expanded[group as usize] {
                self.rows
                    .extend(matches.into_iter().map(|i| Row::Item(group, i)));
            }
        }
    }

    pub fn refine(&mut self, filter: Filter, query: String) {
        self.filter = filter;
        self.query = query;
        self.expanded.fill(true);
        self.rebuild();
        if self.rows.contains(&Row::Item(self.group, self.selected)) {
            return;
        }
        if let Some(&Row::Item(group, i)) =
            self.rows.iter().find(|row| matches!(row, Row::Item(..)))
        {
            self.select(group, i);
        }
    }

    pub fn reveal(&mut self) {
        self.group = self.item().group();
        if !self.filter.matches(self.group, self.item())
            || !self
                .query
                .to_lowercase()
                .split_whitespace()
                .all(|term| self.item().search.contains(term))
        {
            self.filter = Filter::All;
            self.query.clear();
        }
        self.expanded[self.group as usize] = true;
        self.rebuild();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_intersects_contribution_filters_and_searches_real_prefixes_and_files() {
        let mut catalog = Catalog::default();
        assert!(
            catalog
                .snapshot
                .items
                .iter()
                .all(|item| item.changes.is_empty())
        );
        catalog.refine(Filter::Snippets, "  RUST  rsfreq ".into());
        assert_eq!(catalog.item().id, "forge.rust-tools");
        assert_eq!(catalog.rows[0], Row::Heading(Group::Available, 1));
        catalog.refine(Filter::Templates, "decision.md".into());
        assert_eq!(catalog.item().id, "forge.markdown-team");
        catalog.refine(Filter::Prompts, "design regression".into());
        assert_eq!(catalog.item().id, "forge.review-lab");
        catalog.refine(Filter::Snippets, "forge.review-lab".into());
        assert!(catalog.rows.is_empty());
        catalog.refine(Filter::Enabled, "🦀".into());
        assert!(catalog.rows.is_empty());
    }

    #[test]
    fn refresh_reconciles_history_by_id_and_handles_retired_and_reordered_entries() {
        let mut catalog = Catalog::default();
        let first = catalog.item().id.clone();
        catalog.refine(Filter::All, "rsfreq".into());
        catalog.refine(Filter::All, "mdtrade".into());
        let mut next = Snapshot::bundled();
        next.items.reverse();
        catalog.replace(next);
        assert_eq!(catalog.item().id, "forge.markdown-team");
        catalog.navigate(true);
        assert_eq!(catalog.item().id, "forge.rust-tools");
        assert!(!catalog.filtered());
        let mut next = Snapshot::bundled();
        next.items.retain(|i| i.id != "forge.rust-tools");
        catalog.replace(next);
        assert_eq!(catalog.item().id, "forge.markdown-team");
        catalog.navigate(true);
        assert_eq!(catalog.item().id, first);
        catalog.refine(Filter::Templates, "review.md".into());
        assert!(!catalog.can_navigate(false));
    }

    #[test]
    fn disabled_updates_are_one_pin_and_can_leave_the_only_matching_filter() {
        let mut catalog = Catalog::default();
        let mut snapshot = Snapshot::bundled();
        let index = snapshot.index("forge.rust-tools").unwrap();
        let item = &mut snapshot.items[index];
        item.installed = true;
        item.changes = vec![Change::Update, Change::Enable, Change::Uninstall];
        catalog.replace(snapshot);
        catalog.refine(Filter::Disabled, "rsfreq".into());
        assert_eq!(
            catalog.rows,
            [
                Row::Heading(Group::Installed, 1),
                Row::Item(Group::Installed, index)
            ]
        );
        catalog.refine(Filter::Group(Group::Updates), "rust".into());
        assert_eq!(catalog.group, Group::Updates);
        let mut next = Snapshot::bundled();
        next.items[index].installed = true;
        next.items[index].changes = vec![Change::Enable, Change::Uninstall];
        catalog.replace(next);
        assert_eq!(catalog.group, Group::Installed);
        assert!(catalog.rows.contains(&Row::Item(Group::Installed, index)));
        assert_eq!(catalog.item().changes[0], Change::Enable);
    }

    #[test]
    fn read_only_catalog_never_claims_an_install_and_an_orphaned_bad_pin_can_be_removed() {
        let bad = Item::new("old.unreadable", None, None, true);
        assert!(bad.damaged && bad.retired && !bad.enabled);
        assert_eq!(bad.changes, [Change::Uninstall]);
        let temp = tempfile::tempdir().unwrap();
        let registry = Registry::open(temp.path()).unwrap();
        let mut catalog = Catalog::default();
        assert!(catalog.item().changes.is_empty());
        catalog.replace(Snapshot::from_registry(registry));
        assert_eq!(catalog.item().changes, [Change::Install]);
        assert_eq!(catalog.group, Group::Available);
        assert!(temp.path().read_dir().unwrap().next().is_none());
    }
}
