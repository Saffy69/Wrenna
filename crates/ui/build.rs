// Keep the desktop binary independent of the checkout, even for file artwork.
use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    // Cargo can reuse the build directory between a release archive and the
    // working tree. Keep tracked and embedded paths relative to this crate.
    let dir = PathBuf::from("../../assets");
    let mut entries = std::collections::BTreeMap::new();
    for folder in [
        "icons",
        "symbols",
        "appearance",
        "extension-art",
        "../examples/Sierra/assets",
    ] {
        let source = dir.join(folder);
        println!("cargo:rerun-if-changed={}", source.display());
        for item in fs::read_dir(source)? {
            let path = item?.path();
            if !matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("svg" | "png" | "webp")
            ) {
                continue;
            }
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            // The previous two-tone masks are superseded by single-drawing symbols.
            if !name.ends_with("-inlay.svg") {
                assert!(
                    entries.insert(name.clone(), path).is_none(),
                    "Duplicate asset {name}"
                );
            }
        }
    }
    for i in 0..7 {
        let name = format!("person{i}.png");
        let path = dir.join(&name);
        println!("cargo:rerun-if-changed={}", path.display());
        entries.insert(name, path);
    }
    let images = entries
        .into_iter()
        .map(|(name, path)| format!("({name:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/\", {path:?})) as &[u8]),\n"))
        .collect::<String>();
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo build directory"));
    fs::write(out.join("images.rs"), format!("&[{images}]"))
}
