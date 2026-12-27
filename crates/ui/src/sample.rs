//! An optional, editable project. No command is run when the example opens.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn install(data_dir: &Path) -> io::Result<PathBuf> {
    let parent = data_dir.join("Examples");
    fs::create_dir_all(&parent)?;
    let destination = parent.join("Sierra");
    if destination.try_exists()? {
        if fs::symlink_metadata(&destination)?.is_dir() && destination.join("sierra.json").is_file()
        {
            return Ok(destination);
        }
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is already in use", destination.display()),
        ));
    }
    let stage = tempfile::tempdir_in(parent)?;
    macro_rules! copy {
        ($($path:literal),+ $(,)?) => {$({
            let file = stage.path().join($path);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, include_bytes!(concat!("../../../examples/Sierra/", $path)))?;
        })+}
    }
    copy!(
        "src/main.rs",
        "src/trails.rs",
        "src/TrailMap.tsx",
        "src/theme.css",
        "src/profile.ts",
        "assets/alpine.webp",
        "assets/alpine-night.webp",
        "sierra.json",
        "tests/routes.rs",
        "Cargo.toml",
        "README.md",
        ".gitignore",
    );
    fs::rename(stage.path(), &destination)?;
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_keeps_edits_and_removed_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = install(temp.path()).unwrap();
        assert!(root.join("assets/alpine.webp").is_file());
        fs::write(root.join("src/trails.rs"), "edited").unwrap();
        fs::remove_file(root.join("src/theme.css")).unwrap();
        assert_eq!(root, install(temp.path()).unwrap());
        assert_eq!(
            fs::read_to_string(root.join("src/trails.rs")).unwrap(),
            "edited"
        );
        assert!(!root.join("src/theme.css").exists());
    }
}
