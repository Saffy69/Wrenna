//! The bundled catalog is illustrative. Only the local preview changes here.
use super::guide;

#[derive(Clone, Copy)]
pub(super) struct Listing {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub publisher: &'static str,
    pub verified: bool,
    pub icon: &'static str,
    pub rating: &'static str,
    pub downloads: &'static str,
    pub description: &'static str,
    pub version: &'static str,
    pub guide: &'static guide::Guide,
    pub previous: Option<&'static str>,
}

pub(super) const LISTINGS: [Listing; 7] = [
    Listing {
        id: "rust-lang.rust-analyzer",
        name: "Rust Analyzer",
        subtitle: "Language support for Rust",
        publisher: "rust-lang",
        verified: true,
        icon: "extension-rust.svg",
        rating: "4.9",
        downloads: "4.2M",
        description: "Code completion, diagnostics and navigation for Rust projects.",
        version: "0.4.2",
        guide: &guide::RUST,
        previous: None,
    },
    Listing {
        id: "donjayamanne.githistory",
        name: "Git History",
        subtitle: "View file history and compare revisions",
        publisher: "Don Jayamanne",
        verified: false,
        icon: "extension-git.svg",
        rating: "4.5",
        downloads: "12M",
        description: "Compare commits, follow renames and explore the history of a line.",
        version: "0.6.21",
        guide: &guide::GIT,
        previous: Some("0.6.20"),
    },
    Listing {
        id: "forge.markdown-preview",
        name: "Markdown Preview",
        subtitle: "Preview documents as you write",
        publisher: "Forge",
        verified: true,
        icon: "extension-markdown.svg",
        rating: "4.8",
        downloads: "86K",
        description: "View formatted Markdown beside your source as you edit.",
        version: "1.3.0",
        guide: &guide::MARKDOWN,
        previous: None,
    },
    Listing {
        id: "forge.workspace-metrics",
        name: "Workspace Metrics",
        subtitle: "Track memory use and build times",
        publisher: "Forge",
        verified: true,
        icon: "extension-metrics.svg",
        rating: "4.6",
        downloads: "38K",
        description: "Explore build times and memory usage across workspace sessions.",
        version: "1.0.4",
        guide: &guide::METRICS,
        previous: None,
    },
    Listing {
        id: "esbenp.prettier-vscode",
        name: "Prettier",
        subtitle: "Format JavaScript, CSS and HTML",
        publisher: "Prettier",
        verified: false,
        icon: "extension-prettier.svg",
        rating: "4.8",
        downloads: "54M",
        description: "Apply a consistent format to JavaScript, CSS, HTML and Markdown.",
        version: "11.0.0",
        guide: &guide::PRETTIER,
        previous: None,
    },
    Listing {
        id: "github.vscode-pull-request-github",
        name: "GitHub Pull Requests",
        subtitle: "Review and manage pull requests",
        publisher: "GitHub",
        verified: true,
        icon: "extension-pull-requests.svg",
        rating: "4.6",
        downloads: "8.9M",
        description: "Browse pull requests and discuss changes alongside the code.",
        version: "0.100.0",
        guide: &guide::PULLS,
        previous: None,
    },
    Listing {
        id: "ms-azuretools.vscode-docker",
        name: "Docker",
        subtitle: "Manage containers and images",
        publisher: "Microsoft",
        verified: true,
        icon: "extension-docker.svg",
        rating: "4.7",
        downloads: "39M",
        description: "Inspect containers, images and volumes from your workspace.",
        version: "1.29.2",
        guide: &guide::DOCKER,
        previous: None,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Installed,
    Updates,
    Recommended,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::Installed, Self::Updates, Self::Recommended];

    pub fn label(self) -> &'static str {
        match self {
            Self::Installed => "Installed",
            Self::Updates => "Updates",
            Self::Recommended => "Recommended",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Filter {
    #[default]
    All,
    Group(Group),
    Enabled,
    Disabled,
}

impl Filter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Group(Group::Installed),
        Self::Enabled,
        Self::Disabled,
        Self::Group(Group::Updates),
        Self::Group(Group::Recommended),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All extensions",
            Self::Group(group) => group.label(),
            Self::Enabled => "Enabled",
            Self::Disabled => "Disabled",
        }
    }

    fn shows(self, group: Group) -> bool {
        match self {
            Self::All => true,
            Self::Group(g) => group == g,
            Self::Enabled | Self::Disabled => group == Group::Installed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Heading(Group, usize),
    Item(Group, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Install {
    pub enabled: bool,
    pub current: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    Install,
    Toggle,
    Update,
    Uninstall,
}

pub(super) struct Catalog {
    pub installed: [Option<Install>; LISTINGS.len()],
    pub expanded: [bool; 3],
    pub filter: Filter,
    pub query: String,
    pub group: Group,
    // A package can appear twice, under both Installed and Updates.
    // Track the clicked group separately so there is only one selection.
    history: Vec<usize>,
    position: usize,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            installed: std::array::from_fn(|i| {
                (i < 4).then_some(Install {
                    enabled: true,
                    current: LISTINGS[i].previous.is_none(),
                })
            }),
            expanded: [true, false, true],
            filter: Filter::All,
            query: String::new(),
            group: Group::Installed,
            history: vec![0],
            position: 0,
        }
    }
}

impl Catalog {
    pub fn restore(&mut self, id: &str) {
        self.history = vec![LISTINGS.iter().position(|item| item.id == id).unwrap_or(0)];
        self.position = 0;
        self.reveal();
    }

    pub fn version(&self, i: usize) -> &'static str {
        let item = LISTINGS[i];
        if self.installed[i].is_some_and(|state| !state.current) {
            item.previous.unwrap_or(item.version)
        } else {
            item.version
        }
    }

    pub fn selected(&self) -> usize {
        self.history[self.position]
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
            self.reveal();
        }
    }

    pub fn select(&mut self, group: Group, i: usize) {
        self.group = group;
        if i == self.selected() {
            return;
        }
        self.history.truncate(self.position + 1);
        self.history.push(i);
        if self.history.len() > 100 {
            self.history.remove(0);
        }
        self.position = self.history.len() - 1;
    }

    pub fn filtered(&self) -> bool {
        self.filter != Filter::All || !self.query.trim().is_empty()
    }

    pub fn matches(&self, group: Group, i: usize) -> bool {
        if !self.filter.shows(group) {
            return false;
        }
        let present = match (group, self.installed[i]) {
            (Group::Installed, Some(state)) => match self.filter {
                Filter::Enabled => state.enabled,
                Filter::Disabled => !state.enabled,
                _ => true,
            },
            (Group::Updates, Some(state)) => !state.current,
            (Group::Recommended, None) => true,
            _ => false,
        };
        if !present || self.query.trim().is_empty() {
            return present;
        }
        let item = LISTINGS[i];
        self.query.split_whitespace().all(|term| {
            [
                item.name,
                item.id,
                item.publisher,
                item.subtitle,
                item.description,
            ]
            .iter()
            .any(|s| s.to_ascii_lowercase().contains(&term.to_ascii_lowercase()))
        })
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        for group in Group::ALL {
            let matches: Vec<_> = (0..LISTINGS.len())
                .filter(|&i| self.matches(group, i))
                .collect();
            if matches.is_empty() && self.filtered() {
                continue;
            }
            rows.push(Row::Heading(group, matches.len()));
            if self.expanded[group as usize] {
                rows.extend(matches.into_iter().map(|i| Row::Item(group, i)));
            }
        }
        rows
    }

    pub fn refine(&mut self, filter: Filter, query: String) {
        self.filter = filter;
        self.query = query;
        self.expanded = [true, self.filter == Filter::Group(Group::Updates), true];
        if self.matches(self.group, self.selected()) && self.expanded[self.group as usize] {
            return;
        }
        let rows = self.rows();
        if let Some((group, index)) = rows.iter().find_map(|row| match row {
            Row::Item(group, index) => Some((*group, *index)),
            _ => None,
        }) {
            self.select(group, index);
        }
    }

    // Returning to an older item or moving it between groups should never
    // leave the active selection hidden by a previous filter.
    pub fn reveal(&mut self) {
        let i = self.selected();
        self.group = if self.installed[i].is_none() {
            Group::Recommended
        } else if self.matches(Group::Updates, i) && self.filter == Filter::Group(Group::Updates) {
            Group::Updates
        } else {
            Group::Installed
        };
        if !self.matches(self.group, i) {
            self.filter = Filter::All;
            self.query.clear();
        }
        self.expanded[self.group as usize] = true;
    }

    pub fn change(&mut self, i: usize, action: Change) {
        let state = &mut self.installed[i];
        match (action, *state) {
            (Change::Install, None) => {
                *state = Some(Install {
                    enabled: true,
                    current: true,
                })
            }
            (Change::Toggle, Some(old)) => {
                *state = Some(Install {
                    enabled: !old.enabled,
                    ..old
                })
            }
            (Change::Update, Some(old)) => {
                *state = Some(Install {
                    current: true,
                    ..old
                })
            }
            (Change::Uninstall, Some(_)) => *state = None,
            _ => return,
        }
        self.select(self.group, i);
        self.reveal();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Group::*;

    #[test]
    fn package_groups_share_one_install_state() {
        let mut model = Catalog::default();
        let rows = model.rows();
        assert_eq!(rows.len(), 10);
        for (g, n) in [(Installed, 4), (Updates, 1), (Recommended, 3)] {
            assert!(rows.contains(&Row::Heading(g, n)));
        }
        assert!(!rows.contains(&Row::Item(Updates, 1)));
        model.refine(Filter::Group(Updates), String::new());
        assert_eq!(
            model.rows(),
            [Row::Heading(Updates, 1), Row::Item(Updates, 1)]
        );
        model.change(1, Change::Toggle);
        model.change(1, Change::Update);
        assert_eq!(
            model.installed[1],
            Some(Install {
                enabled: false,
                current: true
            })
        );
        assert!(model.rows().contains(&Row::Heading(Updates, 0)));
        assert_eq!(model.group, Installed);
        model.refine(Filter::Disabled, String::new());
        assert_eq!(
            model.rows(),
            [Row::Heading(Installed, 1), Row::Item(Installed, 1)]
        );
    }

    #[test]
    fn search_intersects_group_filters_and_matches_multiple_fields() {
        let mut model = Catalog::default();
        model.refine(Filter::All, "  IMAGES microsoft  ".into());
        assert_eq!(model.selected(), 6);
        assert_eq!(
            model.rows(),
            [Row::Heading(Recommended, 1), Row::Item(Recommended, 6)]
        );
        model.refine(Filter::Enabled, "microsoft".into());
        assert!(model.rows().is_empty());
        model.refine(Filter::All, LISTINGS[0].id.to_string());
        assert_eq!(model.selected(), 0);
        model.refine(Filter::Enabled, "🦀".into());
        assert!(model.rows().is_empty());
    }

    #[test]
    fn moving_between_groups_reveals_the_selection_and_preserves_history() {
        let mut model = Catalog::default();
        model.refine(Filter::Group(Recommended), "docker".into());
        model.change(6, Change::Install);
        assert_eq!(model.group, Installed);
        assert!(model.rows().contains(&Row::Item(Installed, 6)));
        model.change(6, Change::Uninstall);
        assert_eq!(model.group, Recommended);
        assert_eq!(model.selected(), 6);
        model.navigate(true);
        assert_eq!(model.selected(), 0);
        model.navigate(false);
        assert_eq!(model.selected(), 6);
        model.navigate(true);
        model.select(Installed, 2);
        assert!(!model.can_navigate(false));
    }
}
