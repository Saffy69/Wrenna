//! Keep the command line independent of GPUI so help and version work headless.
use anyhow::{Context, Result, ensure};
use std::{ffi::OsString, path::PathBuf};

pub const HELP: &str = concat!(
    "Wrenna ",
    env!("CARGO_PKG_VERSION"),
    " · Native code editor\n\n",
    "Usage: wrenna [FOLDER | FILE]\n",
    "       wrenna --sierra\n\n",
    "  FOLDER        Open a project (use . for the current directory)\n",
    "  FILE          Open a file in its containing folder\n",
    "  --sierra      Open the editable sample in its separate profile\n",
    "  -h, --help    Show this help\n",
    "  -V, --version Print the version\n\n",
    "Without a path, Wrenna restores your last project. Use -- before paths starting with -.\n"
);

#[derive(Debug, PartialEq)]
pub enum Launch {
    Help,
    Version,
    Desktop(Options),
}

#[derive(Default, Debug, PartialEq)]
pub struct Options {
    pub smoke: bool,
    pub sierra: bool,
    pub project: Option<PathBuf>,
    pub file: Option<PathBuf>,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Launch> {
    let mut options = Options::default();
    let mut flags = true;
    let mut path = None;
    for arg in args {
        match arg.to_str().filter(|_| flags) {
            Some("-h" | "--help") => return Ok(Launch::Help),
            Some("-V" | "--version") => return Ok(Launch::Version),
            Some("--smoke-exit") => options.smoke = true,
            Some("--sierra") => options.sierra = true,
            Some("--") => flags = false,
            // Finder can pass this when launching a .app bundle on older macOS.
            #[cfg(target_os = "macos")]
            Some(value) if value.starts_with("-psn_") => {}
            Some(value) if value.starts_with('-') => {
                anyhow::bail!("Unknown option {value}. Try wrenna --help.")
            }
            _ => {
                ensure!(!arg.is_empty(), "Provide a file or folder path");
                ensure!(path.is_none(), "Open one file or project at a time");
                path = Some(PathBuf::from(arg));
            }
        }
    }
    if let Some(path) = path {
        ensure!(!options.sierra, "Choose either --sierra or a project path");
        let meta = path
            .symlink_metadata()
            .with_context(|| format!("Cannot open {}", path.display()))?;
        if path.is_dir() {
            options.project = Some(path);
        } else {
            ensure!(meta.is_file(), "Choose a regular file or project folder");
            let name = path.file_name().context("Missing filename")?;
            ensure!(
                !name.to_string_lossy().starts_with('.'),
                "The editor excludes hidden files"
            );
            options.file = Some(name.into());
            let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
            options.project = Some(dir.map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")));
        }
    }
    Ok(Launch::Desktop(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(args: &[&str]) -> Result<Launch> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn launch_modes_are_explicit() {
        assert_eq!(launch(&[]).unwrap(), Launch::Desktop(Options::default()));
        assert_eq!(launch(&["--version"]).unwrap(), Launch::Version);
        assert_eq!(launch(&["-h"]).unwrap(), Launch::Help);
        assert_eq!(
            launch(&["--smoke-exit", "--sierra"]).unwrap(),
            Launch::Desktop(Options {
                smoke: true,
                sierra: true,
                ..Options::default()
            })
        );
        for invalid in [&["--sierra", "."][..], &[".", "."], &["--unknown"], &[""]] {
            assert!(launch(invalid).is_err());
        }
    }

    #[test]
    fn project_and_file_paths_retain_the_explicit_selection() {
        assert!(matches!(
            launch(&["."]),
            Ok(Launch::Desktop(Options {
                project: Some(_),
                file: None,
                ..
            }))
        ));
        let Launch::Desktop(options) = launch(&["--", "src/main.rs"]).unwrap() else {
            panic!()
        };
        assert_eq!(options.project, Some("src".into()));
        assert_eq!(options.file, Some("main.rs".into()));
        let Launch::Desktop(options) = launch(&["Cargo.toml"]).unwrap() else {
            panic!()
        };
        assert_eq!(options.project, Some(".".into()));
        assert!(launch(&["--", "--never-a-directory-here"]).is_err());
    }
}
