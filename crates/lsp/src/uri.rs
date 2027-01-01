//! `file:` URIs. lsp-types 0.97 validates URIs but no longer converts paths.
use lsp_types::Uri;
use std::{
    fmt::Write as _,
    path::{Component, Path, PathBuf},
};

/// `None` for relative, non-Unicode and network paths.
pub(crate) fn from_path(path: &Path) -> Option<Uri> {
    encode(path.to_str()?, cfg!(windows))?.parse().ok()
}

/// The path inside `root`, or `None` for anything outside the project.
pub(crate) fn relative(uri: &Uri, root: &Path) -> Option<PathBuf> {
    let path = PathBuf::from(decode(uri.as_str(), cfg!(windows))?);
    let root = simplified(root.to_str()?, cfg!(windows));
    let path = path.strip_prefix(root).ok()?;
    (path.components().next().is_some()
        && path.components().all(|c| matches!(c, Component::Normal(_))))
    .then(|| path.to_owned())
}

/// Where a result is, relative to the project if it's part of it. `None` for
/// anything that isn't a local file.
pub fn locate(uri: &Uri, root: &Path) -> Option<PathBuf> {
    relative(uri, root).or_else(|| {
        let path = PathBuf::from(decode(uri.as_str(), cfg!(windows))?);
        path.components()
            .all(|c| !matches!(c, Component::ParentDir))
            .then_some(path)
    })
}

/// Canonical Windows paths start with `\\?\`, which has no URI equivalent.
fn simplified(path: &str, windows: bool) -> &str {
    match path.strip_prefix(r"\\?\") {
        Some(rest) if windows && drive(rest) => rest,
        _ => path,
    }
}

fn drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

fn encode(path: &str, windows: bool) -> Option<String> {
    let path = simplified(path, windows);
    let mut uri = String::from("file://");
    if windows {
        if !drive(path) {
            return None;
        }
        uri.push('/');
    } else if !path.starts_with('/') {
        return None;
    }
    for (i, byte) in path.bytes().enumerate() {
        match byte {
            b'\\' if windows => uri.push('/'),
            b':' if windows && i == 1 => uri.push(':'),
            b'/' | b'-' | b'.' | b'_' | b'~' => uri.push(byte.into()),
            _ if byte.is_ascii_alphanumeric() => uri.push(byte.into()),
            _ => write!(uri, "%{byte:02X}").ok()?,
        }
    }
    Some(uri)
}

fn decode(uri: &str, windows: bool) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') || rest.contains(['?', '#']) {
        return None;
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut input = rest.bytes();
    while let Some(byte) = input.next() {
        bytes.push(if byte == b'%' {
            let high = char::from(input.next()?).to_digit(16)?;
            let low = char::from(input.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    let path = String::from_utf8(bytes).ok()?;
    if !windows {
        return Some(path);
    }
    let path = &path[1..];
    if !drive(path) {
        return None;
    }
    // Servers disagree about the case of a drive letter.
    let (letter, rest) = path.split_at(1);
    Some(letter.to_ascii_uppercase() + &rest.replace('/', "\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip_with_spaces_unicode_and_reserved_characters() {
        let path = "/home/me/My Café #1/100%/src/main.rs";
        let uri = encode(path, false).unwrap();
        assert_eq!(
            uri,
            "file:///home/me/My%20Caf%C3%A9%20%231/100%25/src/main.rs"
        );
        assert_eq!(decode(&uri, false).unwrap(), path);
        assert!(uri.parse::<Uri>().is_ok());
        assert!(encode("src/main.rs", false).is_none());
    }

    #[test]
    fn windows_paths_drop_the_verbatim_prefix_and_normalize_the_drive() {
        let uri = encode(r"\\?\C:\Work Files\a.rs", true).unwrap();
        assert_eq!(uri, "file:///C:/Work%20Files/a.rs");
        assert!(uri.parse::<Uri>().is_ok());
        for uri in [&uri, "file:///c%3A/Work%20Files/a.rs"] {
            assert_eq!(decode(uri, true).unwrap(), r"C:\Work Files\a.rs");
        }
        assert!(encode(r"\\server\share\a.rs", true).is_none());
        assert!(encode(r"\\?\UNC\server\share\a.rs", true).is_none());
    }

    #[test]
    #[cfg(unix)]
    fn only_files_inside_the_project_have_a_relative_path() {
        let root = Path::new("/work/app");
        let relative = |uri: &str| relative(&uri.parse().unwrap(), root);
        assert_eq!(
            relative("file:///work/app/src/a.rs"),
            Some("src/a.rs".into())
        );
        for uri in [
            "file:///work/app",
            "file:///work/application/a.rs",
            "file:///work/app/../secret.rs",
            "file:///work/app/%2E%2E/secret.rs",
            "file://host/work/app/a.rs",
            "https://example.com/work/app/a.rs",
        ] {
            assert_eq!(relative(uri), None, "{uri}");
        }
        // A dependency or the standard library.
        let locate = |uri: &str| locate(&uri.parse().unwrap(), root);
        assert_eq!(locate("file:///work/app/a.rs"), Some("a.rs".into()));
        assert_eq!(locate("file:///lib/a.rs"), Some("/lib/a.rs".into()));
        assert_eq!(locate("file:///work/app/../a.rs"), None);
        assert_eq!(locate("https://example.com/a.rs"), None);
        assert_eq!(decode("file:///work/app/a%ZZ.rs", false), None);
        assert_eq!(decode("file:///work/app/a%F", false), None);
    }
}
