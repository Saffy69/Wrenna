//! Notices files that changed on disk, for servers that leave it to the
//! editor. Wrenna knows when something may have changed them, such as Git or
//! a task, so this compares the project then instead of watching it all the time.
use super::{config::Kind, *};
use forge_lsp::Change;
use std::time::SystemTime;

type Stamp = (Option<SystemTime>, u64);

#[derive(Default)]
pub(super) struct Files {
    sources: HashMap<PathBuf, Stamp>,
    packages: HashMap<PathBuf, Stamp>,
}

fn stamp(info: &std::fs::Metadata) -> Stamp {
    (info.modified().ok(), info.len())
}

impl Files {
    pub fn scan(root: &Path, packages: &[PathBuf]) -> Self {
        let sources = files::walk(root).flatten().filter_map(|entry| {
            let path = entry.path().strip_prefix(root).ok()?;
            let used = Kind::of(path).is_some()
                || [Kind::Go, Kind::Python, Kind::Script]
                    .iter()
                    .any(|kind| kind.configured_by(path));
            let info = entry
                .metadata()
                .ok()
                .filter(|info| used && info.is_file())?;
            Some((path.to_owned(), stamp(&info)))
        });
        let packages = packages
            .iter()
            .filter_map(|path| Some((path.clone(), stamp(&path.metadata().ok()?))));
        Self {
            sources: sources.collect(),
            packages: packages.collect(),
        }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.sources.contains_key(path)
    }

    /// What is different in `next`.
    pub fn changes(&self, next: &Self) -> Vec<(PathBuf, Change)> {
        let removed = self.sources.keys().filter(|path| !next.contains(path));
        let removed = removed.map(|path| (path.clone(), Change::Deleted));
        let written = next.sources.iter().filter_map(|(path, now)| {
            let change = match self.sources.get(path) {
                Some(before) if before == now => return None,
                Some(_) => Change::Changed,
                None => Change::Created,
            };
            Some((path.clone(), change))
        });
        written.chain(removed).collect()
    }

    /// Packages that one of these folders holds were added or removed.
    pub fn reinstalled(&self, next: &Self, folders: &[PathBuf]) -> bool {
        folders
            .iter()
            .any(|path| self.packages.get(path) != next.packages.get(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_list_every_source_once_and_ignore_installed_packages() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let modules = root.join("node_modules");
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("src/a.ts", "1");
        write("src/b.ts", "1");
        write("notes.txt", "1");
        write("node_modules/x/index.js", "1");
        let packages = [modules.clone()];
        let before = Files::scan(&root, &packages);
        assert!(before.contains(Path::new("src/a.ts")));
        let same = Files::scan(&root, &packages);
        assert!(before.changes(&same).is_empty() && !before.reinstalled(&same, &packages));

        write("src/a.ts", "two");
        write("go.mod", "module x");
        write("notes.txt", "two");
        std::fs::remove_file(root.join("src/b.ts")).unwrap();
        let after = Files::scan(&root, &packages);
        let mut changes = before.changes(&after);
        changes.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = [
            ("go.mod", Change::Created),
            ("src/a.ts", Change::Changed),
            ("src/b.ts", Change::Deleted),
        ];
        assert_eq!(
            changes,
            expected.map(|(path, change)| (path.into(), change))
        );
        std::fs::remove_dir_all(modules).unwrap();
        assert!(before.reinstalled(&Files::scan(&root, &packages), &packages));
    }
}
