//! Bundled examples only. Command strings are for the clipboard, never a shell.
use super::catalog::Listing;

type Text = &'static str;
type Pair = (Text, Text);

pub(super) struct Setting {
    pub key: Text,
    pub name: Text,
    pub detail: Text,
    pub default: bool,
}

const fn option(key: Text, name: Text, detail: Text, default: bool) -> Setting {
    Setting {
        key,
        name,
        detail,
        default,
    }
}

pub(super) struct Guide {
    pub overview: Text,
    pub updated: Text,
    pub size: Text,
    pub license: Text,
    pub resources: [Pair; 3],
    pub settings: [Setting; 2],
    pub commands: [Pair; 2],
    pub release: Text,
    pub dependencies: [Pair; 2],
    pub file: Text,
    pub language: Text,
    pub example: fn([bool; 2]) -> String,
}

impl Listing {
    pub fn setting_key(self, index: usize) -> String {
        format!("{}.{}", self.id, self.guide.settings[index].key)
    }
}

pub(super) static RUST: Guide = Guide {
    overview: "See parameter names and inferred types as you work. Jump to a definition or check a compiler warning without leaving the editor.",
    updated: "2 days ago",
    size: "18.6 MB",
    license: "MIT",
    resources: [
        ("Documentation", "https://rust-analyzer.github.io/book/"),
        ("Repository", "https://github.com/rust-lang/rust-analyzer"),
        (
            "Report an issue",
            "https://github.com/rust-lang/rust-analyzer/issues/new/choose",
        ),
    ],
    settings: [
        option(
            "inlayHints",
            "Inlay hints",
            "Show inferred types in the editor",
            true,
        ),
        option(
            "checkOnSave",
            "Check on save",
            "Include Cargo checks in the preview settings",
            true,
        ),
    ],
    commands: [
        ("Check the workspace", "cargo check --workspace"),
        ("Show analyzer version", "rust-analyzer --version"),
    ],
    release: "Inlay hints now show inferred numeric types beside local bindings. The workspace check covers all member crates.",
    dependencies: [
        (
            "Rust toolchain",
            "Provides rustc and Cargo for type checking.",
        ),
        (
            "rust-src",
            "Optional sources for navigation into the standard library.",
        ),
    ],
    file: "trails.rs",
    language: "rust",
    example: |_| {
        include_str!("../../../../../examples/Sierra/src/trails.rs")
            .lines()
            .skip(14)
            .collect::<Vec<_>>()
            .join("\n")
    },
};

pub(super) static GIT: Guide = Guide {
    overview: "Follow a file through renames and compare revisions. Pick a commit to see the lines it changed and the message behind it.",
    updated: "5 days ago",
    size: "3.2 MB",
    license: "MIT",
    resources: [
        ("Documentation", "https://git-scm.com/docs/git-log"),
        (
            "Repository",
            "https://github.com/DonJayamanne/gitHistoryVSCode",
        ),
        (
            "Report an issue",
            "https://github.com/DonJayamanne/gitHistoryVSCode/issues",
        ),
    ],
    settings: [
        option(
            "follow",
            "Follow renames",
            "Include revisions under the previous path",
            true,
        ),
        option(
            "stats",
            "Change summary",
            "Show insertions and deletions for each commit",
            false,
        ),
    ],
    commands: [
        ("List recent commits", "git log -10 --oneline"),
        ("Inspect the latest commit", "git show --stat HEAD"),
    ],
    release: "History can follow a single file through renames. Commit summaries include optional change counts.",
    dependencies: [
        ("Git", "Reads commit history and calculates diffs."),
        (
            "Local repository",
            "History is available for files tracked by Git.",
        ),
    ],
    file: "history.sh",
    language: "bash",
    example: |[follow, stats]| {
        format!(
            "file=src/trails.rs\n\n# Recent changes to one file\ngit log -8{}{} -- \"$file\"\ngit diff HEAD -- \"$file\"",
            if follow { " --follow" } else { "" },
            if stats { " --stat" } else { "" }
        )
    },
};

pub(super) static MARKDOWN: Guide = Guide {
    overview: "Check headings, links and lists beside the source. Try a trail checklist and see how the workspace preferences change the example.",
    updated: "1 week ago",
    size: "940 KB",
    license: "MIT",
    resources: [
        (
            "Markdown guide",
            "https://www.markdownguide.org/basic-syntax/",
        ),
        ("CommonMark spec", "https://spec.commonmark.org/"),
        (
            "Task lists",
            "https://github.github.com/gfm/#task-list-items-extension-",
        ),
    ],
    settings: [
        option(
            "tasks",
            "Task lists",
            "Include checkboxes beside list items",
            true,
        ),
        option(
            "links",
            "Inline links",
            "Include destinations in the sample text",
            true,
        ),
    ],
    commands: [
        ("Copy a section heading", "## Trail notes"),
        ("Copy a checklist", "- [ ] Map\n- [ ] Water"),
    ],
    release: "Checklists and inline links are now available in the Markdown sample.",
    dependencies: [
        ("CommonMark", "Defines the core document syntax."),
        (
            "GitHub Flavored Markdown",
            "Adds task lists to standard Markdown.",
        ),
    ],
    file: "packing.md",
    language: "markdown",
    example: |[tasks, links]| {
        let box_ = if tasks { "[ ] " } else { "" };
        let map = if links {
            "[Trail map](map.pdf)"
        } else {
            "Trail map"
        };
        format!("# Alpine Loop\n\n- {box_}{map}\n- {box_}Water\n- {box_}First aid kit")
    },
};

pub(super) static METRICS: Guide = Guide {
    overview: "Compare compile times across crates and spot memory spikes. Build a local measurement command for a Rust workspace.",
    updated: "3 days ago",
    size: "1.7 MB",
    license: "MIT",
    resources: [
        (
            "Build timings",
            "https://doc.rust-lang.org/cargo/reference/timings.html",
        ),
        (
            "Cargo reference",
            "https://doc.rust-lang.org/cargo/commands/cargo-build.html",
        ),
        (
            "GNU Time manual",
            "https://www.gnu.org/software/time/manual/",
        ),
    ],
    settings: [
        option(
            "memory",
            "Peak memory",
            "Include maximum resident memory in the report",
            true,
        ),
        option(
            "timings",
            "Build timings",
            "Include a Cargo timing report",
            true,
        ),
    ],
    commands: [
        ("Inspect Cargo version", "cargo --version"),
        ("Show toolchain details", "rustc --version --verbose"),
    ],
    release: "The measurement example now separates elapsed time from peak memory and supports Cargo timing reports.",
    dependencies: [
        ("Cargo", "Generates a timing report for each build."),
        (
            "GNU Time",
            "Measures elapsed time and maximum resident memory on Linux.",
        ),
    ],
    file: "measure.sh",
    language: "bash",
    example: |[memory, timings]| {
        format!(
            "# Measure a local build\nreport='elapsed %E{}'\n\n/usr/bin/time -f \"$report\" \\\n    cargo build{}",
            if memory { " · peak %M KB" } else { "" },
            if timings { " --timings" } else { "" }
        )
    },
};

pub(super) static PRETTIER: Guide = Guide {
    overview: "Keep formatting consistent across a project. Compare quotes and line endings in a small JavaScript example before choosing a style.",
    updated: "4 days ago",
    size: "6.8 MB",
    license: "MIT",
    resources: [
        ("Documentation", "https://prettier.io/docs/"),
        ("Repository", "https://github.com/prettier/prettier-vscode"),
        (
            "Report an issue",
            "https://github.com/prettier/prettier-vscode/issues",
        ),
    ],
    settings: [
        option(
            "singleQuote",
            "Single quotes",
            "Prefer single quotes for strings",
            false,
        ),
        option(
            "semi",
            "Semicolons",
            "End statements with a semicolon",
            true,
        ),
    ],
    commands: [
        ("Check formatting", "prettier --check ."),
        ("Show formatter version", "prettier --version"),
    ],
    release: "JavaScript samples now reflect the workspace quote and semicolon choices.",
    dependencies: [
        ("Node.js", "Runs the JavaScript formatter."),
        (
            "Prettier",
            "The workspace package determines the formatting version.",
        ),
    ],
    file: "route.js",
    language: "javascript",
    example: |[single, semi]| {
        let q = if single { "'" } else { "\"" };
        let end = if semi { ";" } else { "" };
        format!(
            "const trail = {q}Alpine Loop{q}{end}\n\nfunction label(km) {{\n  return trail + {q} · {q} + km + {q} km{q}{end}\n}}"
        )
    },
};

pub(super) static PULLS: Guide = Guide {
    overview: "Review open pull requests from the command line. Narrow the example to your own changes or include drafts and completed reviews.",
    updated: "6 days ago",
    size: "8.1 MB",
    license: "MIT",
    resources: [
        ("Documentation", "https://cli.github.com/manual/gh_pr_list"),
        (
            "Repository",
            "https://github.com/microsoft/vscode-pull-request-github",
        ),
        (
            "Report an issue",
            "https://github.com/microsoft/vscode-pull-request-github/issues",
        ),
    ],
    settings: [
        option(
            "mine",
            "My changes",
            "Filter by the signed-in author",
            false,
        ),
        option(
            "closed",
            "Closed requests",
            "Include closed and merged pull requests",
            false,
        ),
    ],
    commands: [
        ("List pull requests", "gh pr list"),
        ("Show current pull request", "gh pr view"),
    ],
    release: "Review filters now include the current author and completed pull requests.",
    dependencies: [
        ("GitHub CLI", "Provides the gh pr commands shown here."),
        (
            "GitHub account",
            "Private repositories require authorized access. This preview never signs in.",
        ),
    ],
    file: "review.sh",
    language: "bash",
    example: |[mine, closed]| {
        format!(
            "# Review pull requests\ngh pr list{} \\\n    --state {} \\\n    --limit 10 \\\n    --json number,title,author",
            if mine { " --author @me" } else { "" },
            if closed { "all" } else { "open" }
        )
    },
};

pub(super) static DOCKER: Guide = Guide {
    overview: "Explore local images, containers and volumes. Adjust the example to list stopped containers or include container sizes.",
    updated: "1 week ago",
    size: "7.5 MB",
    license: "MIT",
    resources: [
        (
            "Documentation",
            "https://docs.docker.com/reference/cli/docker/",
        ),
        ("Repository", "https://github.com/microsoft/vscode-docker"),
        (
            "Report an issue",
            "https://github.com/microsoft/vscode-docker/issues",
        ),
    ],
    settings: [
        option(
            "all",
            "Stopped containers",
            "Include containers that have exited",
            false,
        ),
        option(
            "size",
            "Storage usage",
            "Show the size of each container",
            true,
        ),
    ],
    commands: [
        ("List containers", "docker container ls"),
        ("List images", "docker image ls"),
    ],
    release: "The container listing can include stopped containers and a storage breakdown.",
    dependencies: [
        ("Docker CLI", "Lists containers, images and volumes."),
        (
            "Docker Engine",
            "Provides a local container runtime to the CLI.",
        ),
    ],
    file: "containers.sh",
    language: "bash",
    example: |[all, size]| {
        format!(
            "# Inspect local resources\ndocker container ls{}{}\ndocker image ls\ndocker volume ls\ndocker system df",
            if all { " --all" } else { "" },
            if size { " --size" } else { "" }
        )
    },
};
