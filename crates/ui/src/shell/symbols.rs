//! Full-color file and folder drawings use different artwork at sidebar sizes.
//! The controls remain template masks, tinted by the active appearance.
use super::*;
use std::path::Path;

pub(super) fn file_kind(path: &Path) -> &'static str {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if name == "license" || name == "licence" || name.starts_with("license.") {
        return "license";
    }
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return "env";
    }
    match name.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "rs" => "rs",
        "py" | "pyi" | "pyw" => "py",
        "ts" | "mts" | "cts" => "ts",
        "tsx" => "tsx",
        "js" | "mjs" | "cjs" => "js",
        "jsx" => "jsx",
        "go" => "go",
        "swift" => "swift",
        "html" | "htm" => "html",
        "css" | "scss" | "sass" => "css",
        "json" | "json5" | "jsonc" => "json",
        "toml" => "toml",
        "md" | "mdx" | "markdown" => "md",
        "sh" | "bash" | "zsh" => "sh",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" | "cxx" | "hh" | "hxx" => "cpp",
        "cs" => "cs",
        "java" => "java",
        "kt" | "kts" => "kt",
        "rb" => "rb",
        "php" => "php",
        "lua" => "lua",
        "vue" => "vue",
        "dart" => "dart",
        "yml" | "yaml" => "yaml",
        "sql" | "sqlite" | "sqlite3" | "db" => "sql",
        "zig" => "zig",
        "gitignore" | "gitattributes" | "gitmodules" => "git",
        "lock" => "lock",
        "svg" => "svg",
        "png" | "jpg" | "jpeg" | "heic" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "avif"
        | "ico" => "image",
        "woff" | "woff2" | "otf" | "ttf" => "fonts",
        "pdf" => "pdf",
        "csv" | "tsv" => "csv",
        "flac" | "ogg" | "mp3" | "wav" | "m4a" => "music",
        "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" => "zip",
        "log" => "log",
        _ => "txt",
    }
}

pub(super) fn folder_kind(path: &Path) -> &'static str {
    match path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
        .as_str()
    {
        "src" | "lib" | "source" | "include" => "source",
        "assets" | "art" | "media" | "icons" | "images" | "fonts" | "resources" => "assets",
        "doc" | "documentation" | "docs" => "docs",
        "test" | "tests" | "__tests__" | "spec" | "specs" => "tests",
        "crates" | "packages" | "modules" | "node_modules" | "vendor" | "deps" => "modules",
        "scripts" | "tools" | "bin" | "build" | "target" => "tools",
        "git" | ".git" | ".github" | "repo" => "repo",
        "public" | "web" | "www" | "static" | "site" => "web",
        "examples" | "samples" | "demo" | "demos" => "examples",
        "sierra" => "sierra",
        "wrenna" | "forge" | "apps" | "projects" => "project",
        _ => "plain",
    }
}

impl Ui {
    fn object(&self, name: String, size: f32) -> gpui::Img {
        let large = if size >= 30. { "-large" } else { "" };
        img(format!("{name}{large}.svg"))
            .size(self.p(size).round())
            .flex_none()
    }

    pub fn document(&self, path: &Path, size: f32) -> gpui::Img {
        self.object(format!("file-{}", file_kind(path)), size)
    }

    pub fn folder(&self, path: &Path, open: bool, size: f32) -> gpui::Img {
        let state = if open { "-open" } else { "" };
        let kind = if path.as_os_str().is_empty() {
            "project"
        } else {
            folder_kind(path)
        };
        self.object(format!("folder-{kind}{state}"), size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AssetSource;

    #[test]
    fn file_icons_are_consistent_across_paths_and_case() {
        for (path, kind) in [
            ("a/b/main.rs", "rs"),
            ("test.ts", "ts"),
            ("Card.TSX", "tsx"),
            ("script.mjs", "js"),
            ("view.jsx", "jsx"),
            ("Cargo.lock", "lock"),
            ("LICENSE", "license"),
            (".env.local", "env"),
            ("README", "txt"),
            ("logo.SVG", "svg"),
            ("logo.webp", "image"),
            ("foo.d.ts", "ts"),
        ] {
            assert_eq!(file_kind(Path::new(path)), kind);
            for suffix in ["", "-large"] {
                assert!(
                    Artwork
                        .load(&format!("file-{kind}{suffix}.svg"))
                        .unwrap()
                        .is_some()
                );
            }
        }
    }

    #[test]
    fn folders_change_shape_when_open_in_both_sizes() {
        for kind in [
            "plain", "project", "source", "assets", "docs", "tests", "modules", "tools", "repo",
            "web", "examples", "sierra",
        ] {
            for suffix in ["", "-large"] {
                let bytes = |state| {
                    Artwork
                        .load(&format!("folder-{kind}{state}{suffix}.svg"))
                        .unwrap()
                        .unwrap()
                };
                assert_ne!(bytes(""), bytes("-open"), "{kind}");
            }
        }
    }
}
