//! The languages that have a server, how to find it and how to start it.
//! Everything else treats all of them the same.
use super::*;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Rust,
    Go,
    Python,
    /// TypeScript and JavaScript share a server.
    Script,
}

/// Extension, server, and the protocol's name for the language.
const FILES: [(&str, Kind, &str); 12] = [
    ("rs", Kind::Rust, "rust"),
    ("go", Kind::Go, "go"),
    ("py", Kind::Python, "python"),
    ("pyi", Kind::Python, "python"),
    ("ts", Kind::Script, "typescript"),
    ("tsx", Kind::Script, "typescriptreact"),
    ("mts", Kind::Script, "typescript"),
    ("cts", Kind::Script, "typescript"),
    ("js", Kind::Script, "javascript"),
    ("jsx", Kind::Script, "javascriptreact"),
    ("mjs", Kind::Script, "javascript"),
    ("cjs", Kind::Script, "javascript"),
];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Launch {
    pub program: PathBuf,
    pub args: &'static [&'static str],
    pub options: Value,
    pub settings: Value,
    /// The server only reports problems when it's asked.
    pub pull: bool,
    /// The server relies on the editor to notice changes on disk.
    pub watched: bool,
    /// Installed packages. Servers don't expect those to change.
    pub packages: Vec<PathBuf>,
}

impl Launch {
    fn new(program: PathBuf) -> Self {
        Self {
            program,
            args: &[],
            options: json!({}),
            settings: json!({}),
            pull: false,
            watched: true,
            packages: vec![],
        }
    }
}

/// What can be started for the open files.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum Setup {
    /// Nothing open belongs to a project that the server could load.
    #[default]
    Unneeded,
    Missing,
    Ready(Box<Launch>),
}

/// The closest folder with this entry, without leaving the project.
fn nearest(root: &Path, file: &Path, entry: &str) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .map(|dir| root.join(dir).join(entry))
        .find(|path| path.exists())
}

/// Seven is the first version with a server of its own. Older ones need the
/// separate typescript-language-server.
fn has_server(package: &Path) -> bool {
    let text = std::fs::read_to_string(package.join("package.json")).unwrap_or_default();
    let version = serde_json::from_str::<Value>(&text).unwrap_or_default();
    let major = version["version"]
        .as_str()
        .and_then(|v| v.split('.').next());
    major.and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) >= 7
}

impl Kind {
    pub fn of(path: &Path) -> Option<Self> {
        Self::named(path).map(|(kind, _)| kind)
    }

    pub fn named(path: &Path) -> Option<(Self, &'static str)> {
        let extension = path.extension()?;
        let mut files = FILES.iter();
        let (_, kind, name) = files.find(|(known, ..)| extension.eq_ignore_ascii_case(known))?;
        Some((*kind, name))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Go => "Go",
            Self::Python => "Python",
            Self::Script => "TypeScript",
        }
    }

    pub fn server(self) -> &'static str {
        match self {
            Self::Rust => "rust-analyzer",
            Self::Go => "gopls",
            Self::Python => "Pyright",
            Self::Script => "TypeScript's server",
        }
    }

    pub fn install(self) -> &'static str {
        match self {
            Self::Rust => "rustup component add rust-analyzer",
            Self::Go => "go install golang.org/x/tools/gopls@latest",
            Self::Python => "npm install -g pyright",
            Self::Script => "npm install -g typescript typescript-language-server",
        }
    }

    /// The others report problems in open files only.
    pub fn whole_project(self) -> bool {
        matches!(self, Self::Rust | Self::Go)
    }

    /// Besides its source files.
    pub fn configured_by(self, path: &Path) -> bool {
        let names: &[&str] = match self {
            Self::Rust => &["Cargo.toml", "Cargo.lock"],
            Self::Go => &["go.mod", "go.sum", "go.work"],
            Self::Python => &["pyproject.toml", "pyrightconfig.json"],
            Self::Script => &["package.json", "tsconfig.json", "jsconfig.json"],
        };
        let name = path.file_name().unwrap_or_default();
        names.iter().any(|known| name == *known)
            // Such as tsconfig.build.json, which others extend.
            || (self == Self::Script && name.to_string_lossy().starts_with("tsconfig."))
    }

    pub fn reads(self, path: &Path) -> bool {
        Self::of(path) == Some(self) || self.configured_by(path)
    }

    pub fn find(self, root: &Path, files: &[&Path]) -> Setup {
        let search = |name| project_tools::language_server(root, name);
        let launch = match self {
            Self::Rust => {
                let manifests = files.iter().filter_map(|f| nearest(root, f, "Cargo.toml"));
                let Some(manifest) = manifests.min() else {
                    return Setup::Unneeded;
                };
                search("rust-analyzer").map(|program| {
                    // Canonical Windows paths have a prefix that many tools can't read.
                    #[cfg(windows)]
                    let manifest = dunce::simplified(&manifest);
                    let found = root.join("Cargo.toml").is_file();
                    Launch {
                        options: if found {
                            json!({})
                        } else {
                            json!({"linkedProjects": [manifest]})
                        },
                        watched: false,
                        ..Launch::new(program)
                    }
                })
            }
            Self::Go => search("gopls").map(|program| {
                let hints = [
                    "assignVariableTypes",
                    "parameterNames",
                    "rangeVariableTypes",
                ];
                let hints: serde_json::Map<_, _> = hints
                    .map(|name| (name.into(), json!(true)))
                    .into_iter()
                    .collect();
                let options = json!({"semanticTokens": true, "hints": hints});
                Launch {
                    settings: json!({"gopls": options}),
                    options,
                    ..Launch::new(program)
                }
            }),
            Self::Python => search("pyright-langserver").map(|program| {
                let folder = [".venv", "venv"]
                    .map(|name| root.join(name))
                    .into_iter()
                    .find(|dir| dir.join("pyvenv.cfg").is_file());
                let python = folder.as_ref().map(|dir| {
                    dir.join(if cfg!(windows) {
                        "Scripts/python.exe"
                    } else {
                        "bin/python"
                    })
                });
                Launch {
                    args: &["--stdio"],
                    settings: json!({"python": {"pythonPath": python}}),
                    packages: folder.iter().flat_map(|dir| site_packages(dir)).collect(),
                    ..Launch::new(program)
                }
            }),
            Self::Script => Self::script(root, files),
        };
        launch.map_or(Setup::Missing, |launch| Setup::Ready(Box::new(launch)))
    }

    /// A project that comes with a compiler expects that one to be used.
    fn script(root: &Path, files: &[&Path]) -> Option<Launch> {
        let hints = json!({
            "parameterNames": {"enabled": "literals"},
            "variableTypes": {"enabled": true},
            "functionLikeReturnTypes": {"enabled": true},
        });
        let settings = json!({"inlayHints": hints});
        let own = files
            .iter()
            .find_map(|file| nearest(root, file, "node_modules/typescript"));
        let native = match &own {
            Some(package) if has_server(package) => {
                let name = if cfg!(windows) { "tsc.cmd" } else { "tsc" };
                Some(package.with_file_name(".bin").join(name)).filter(|path| path.is_file())
            }
            Some(_) => None,
            None => project_tools::language_server(root, "tsc").filter(|path| {
                let target = path.canonicalize().unwrap_or_default();
                target.ancestors().nth(2).is_some_and(has_server)
            }),
        };
        let mut launch = match native {
            Some(program) => Launch {
                args: &["--lsp", "--stdio"],
                pull: true,
                settings: json!({"typescript": settings, "javascript": settings}),
                ..Launch::new(program)
            },
            None => Launch {
                args: &["--stdio"],
                options: json!({"preferences": {
                    "includeInlayParameterNameHints": "literals",
                    "includeInlayVariableTypeHints": true,
                    "includeInlayFunctionLikeReturnTypeHints": true,
                }}),
                watched: false,
                ..Launch::new(project_tools::language_server(
                    root,
                    "typescript-language-server",
                )?)
            },
        };
        let modules = files
            .iter()
            .filter_map(|f| nearest(root, f, "node_modules"));
        launch.packages = modules.take(1).collect();
        Some(launch)
    }
}

fn site_packages(venv: &Path) -> Vec<PathBuf> {
    if cfg!(windows) {
        return vec![venv.join("Lib/site-packages")];
    }
    let versions = std::fs::read_dir(venv.join("lib")).into_iter().flatten();
    let folders = versions
        .flatten()
        .map(|dir| dir.path().join("site-packages"));
    folders.filter(|dir| dir.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_belong_to_one_server_by_extension() {
        for (path, expected) in [
            ("src/main.rs", Some((Kind::Rust, "rust"))),
            ("a/B.TSX", Some((Kind::Script, "typescriptreact"))),
            ("a.d.ts", Some((Kind::Script, "typescript"))),
            ("types.pyi", Some((Kind::Python, "python"))),
            ("main.go", Some((Kind::Go, "go"))),
            ("go.mod", None),
            ("README", None),
        ] {
            assert_eq!(Kind::named(Path::new(path)), expected, "{path}");
        }
        for (kind, path, expected) in [
            (Kind::Rust, "member/Cargo.lock", true),
            (Kind::Rust, "config.toml", false),
            (Kind::Go, "go.mod", true),
            (Kind::Go, "main.go", true),
            (Kind::Script, "web/tsconfig.build.json", true),
            (Kind::Script, "data.json", false),
            (Kind::Python, "main.go", false),
        ] {
            assert_eq!(kind.reads(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn the_closest_manifest_wins_and_the_search_stays_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        let root = dir.path().join("work");
        std::fs::create_dir_all(root.join("tools/gen/src")).unwrap();
        std::fs::create_dir_all(root.join("notes")).unwrap();
        let manifest = root.join("tools/gen/Cargo.toml");
        std::fs::write(&manifest, "").unwrap();
        let find = |path: &str| nearest(&root, Path::new(path), "Cargo.toml");
        assert_eq!(find("tools/gen/src/main.rs"), Some(manifest));
        assert_eq!(find("notes/a.rs"), None);
        assert_eq!(find("a.rs"), None);
        let notes = [Path::new("notes/a.rs")];
        assert_eq!(Kind::Rust.find(&root, &notes), Setup::Unneeded);
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(find("notes/a.rs"), Some(root.join("Cargo.toml")));
    }

    #[test]
    fn a_projects_own_compiler_is_used_if_it_has_a_server() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let modules = root.join("web/node_modules");
        std::fs::create_dir_all(modules.join("typescript")).unwrap();
        std::fs::create_dir_all(modules.join(".bin")).unwrap();
        let compiler = modules
            .join(".bin")
            .join(if cfg!(windows) { "tsc.cmd" } else { "tsc" });
        std::fs::write(&compiler, "").unwrap();
        let version = |version: &str| {
            let text = json!({"version": version}).to_string();
            std::fs::write(modules.join("typescript/package.json"), text).unwrap();
            Kind::script(&root, &[Path::new("web/src/a.ts")])
        };
        let launch = version("7.1.2").unwrap();
        assert_eq!(launch.program, compiler);
        assert!(launch.pull);
        assert_eq!(launch.packages, std::slice::from_ref(&modules));
        // Whatever is installed for the whole computer, but not this one.
        assert!(version("5.9.3").is_none_or(|launch| launch.program != compiler && !launch.pull));
    }
}
