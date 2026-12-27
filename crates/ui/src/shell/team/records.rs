//! Immutable, independently published messages. Keep the first three channel
//! numbers stable so existing shared folders do not need migration.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    path::{Component, Path},
};
pub(super) const SIERRA_ROOT: Uuid = Uuid::from_u128(0x51e22a00000000000000000000000001);
pub(super) const ROOMS: [&str; 8] = [
    "General",
    "Code review",
    "Releases",
    "Design",
    "Maya",
    "Sahil",
    "Priya",
    "Aarushi",
];
pub(super) const CHANNELS: [usize; 4] = [0, 3, 1, 2];
pub(super) const DIRECT: usize = 4;

pub(super) use forge_sessions::Reaction;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Post {
    pub id: Uuid,
    pub at: i64,
    pub author: String,
    /// Only populated from validated session history. A folder post cannot
    /// impersonate a session participant by setting this field.
    #[serde(skip)]
    pub participant: Option<Uuid>,
    pub room: usize,
    pub text: String,
    pub quote: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Uuid>,
    /// A main-chat reference, independent of the thread/reaction parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(windows, serde(serialize_with = "write_references"))]
    pub files: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction: Option<Reaction>,
}

// Only Windows interprets backslashes as separators. Write its validated
// relative paths with slashes so a Unix checkout can open the same files.
#[cfg(windows)]
fn write_references<S: serde::Serializer>(
    files: &[PathBuf],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(
        files
            .iter()
            .map(|file| file.to_string_lossy().replace('\\', "/")),
    )
}

pub(super) fn reference(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .to_str()
            .is_some_and(|s| s.len() <= 512 && !s.chars().any(char::is_control))
        && path
            .components()
            .all(|c| matches!(c,Component::Normal(n) if !n.to_string_lossy().starts_with('.')))
}
impl Post {
    pub fn timeline(&self) -> bool {
        self.parent.is_none() && self.reaction.is_none()
    }
    fn valid(&self) -> bool {
        self.room < ROOMS.len()
            && !self.author.trim().is_empty()
            && self.author.len() <= 80
            && self.text.len() <= 8192
            && self.quote.as_ref().is_none_or(|q| q.len() <= 400)
            && self.parent != Some(self.id)
            && self
                .reply_to
                .is_none_or(|id| self.timeline() && id != self.id)
            && (self.reaction.is_none() || self.parent.is_some())
            && self.files.len() <= 4
            && self.files.iter().all(|p| reference(p))
    }
    pub fn excerpt(&self) -> String {
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            let mut chars = text.chars();
            let mut snippet = chars.by_ref().take(140).collect::<String>();
            if chars.next().is_some() {
                snippet.push('…');
            }
            return snippet;
        }
        match self.files.split_first() {
            Some((first, others)) => {
                let name = first.file_name().unwrap_or_default().to_string_lossy();
                if others.is_empty() {
                    name.into_owned()
                } else {
                    format!("{name} +{}", others.len())
                }
            }
            None => "Message".into(),
        }
    }
    pub fn copy_text(&self) -> String {
        std::iter::once(self.text.clone())
            .filter(|text| !text.is_empty())
            .chain(self.files.iter().map(|p| p.display().to_string()))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn time(&self) -> String {
        chrono::DateTime::from_timestamp_millis(self.at)
            .map(|v| {
                v.with_timezone(&chrono::Local)
                    .format("%-I:%M %p")
                    .to_string()
            })
            .unwrap_or_default()
    }
    pub fn day(&self) -> String {
        let now = chrono::Local::now().date_naive();
        let Some(date) = chrono::DateTime::from_timestamp_millis(self.at)
            .map(|d| d.with_timezone(&chrono::Local).date_naive())
        else {
            return "Earlier".into();
        };
        match (now - date).num_days() {
            0 => "Today".into(),
            1 => "Yesterday".into(),
            _ => date.format("%b %-d, %Y").to_string(),
        }
    }
}

/// The legacy directory also holds per-project directories, one level down.
pub(super) fn has_history(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            path.extension().is_some_and(|e| e == "json")
                && entry.file_type().is_ok_and(|t| t.is_file())
                && path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| Uuid::parse_str(n).is_ok())
        })
    })
}

fn chat_directory(dir: &Path) -> io::Result<bool> {
    match dir.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(io::Error::other(
            "Chat folder must be a directory, not a link or file.",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn append(dir: &Path, post: &Post) -> io::Result<()> {
    if !post.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid message or attachment",
        ));
    }
    if !chat_directory(dir)? {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, post)?;
    tmp.persist_noclobber(dir.join(format!("{}.json", post.id)))
        .map_err(|e| e.error)?;
    Ok(())
}

pub(super) fn history(dir: &Path, known: &HashSet<Uuid>) -> io::Result<Vec<Post>> {
    let mut posts = Vec::new();
    if !chat_directory(dir)? {
        return Ok(posts);
    }
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json")
            || !entry.file_type().is_ok_and(|t| t.is_file())
        {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| Uuid::parse_str(s).ok())
        else {
            continue;
        };
        if known.contains(&id) {
            continue;
        }
        let mut bytes = vec![];
        if let Ok(file) = fs::File::open(path)
            && file.take(65537).read_to_end(&mut bytes).is_ok()
            && bytes.len() <= 65536
            && let Ok(post) = serde_json::from_slice::<Post>(&bytes)
            && post.id == id
            && post.valid()
        {
            posts.push(post)
        }
    }
    posts.sort_by_key(|p| (p.at, p.id));
    Ok(posts)
}

/// The bundled example is isolated, like its editor session. These records
/// never enter shared folders or the user's actual chat directory.
pub(super) fn sierra(now: i64) -> Vec<Post> {
    let id = |n| Uuid::from_u128(SIERRA_ROOT.as_u128() - 1 + n);
    let mut rows = vec![];
    for (j,(author,minutes,text,files,reply)) in [
        ("Maya",26,"Here are the two covers for Alpine Loop. The artwork now follows the theme you’re using in the editor.",vec!["assets/alpine.webp","assets/alpine-night.webp"],false),
        ("Sahil",24,"I’d keep the moon a little higher. The title cuts into it on smaller windows.",vec![],true),
        ("Priya",21,"Good catch. How does it look with a tighter crop?",vec![],true),
        ("Maya",15,"Much better. I moved the crop up and left the lake in frame.",vec!["assets/alpine-night.webp"],true),
        ("Sahil",12,"The night version looks great. Can we use it in the trail preview too?",vec!["src/TrailMap.tsx"],false),
        ("You",5,"Yes. I’ll hook it up and check both themes before we merge.",vec![],false),
    ].into_iter().enumerate() {
        rows.push(Post{id:id(j as u128+1),at:now.saturating_sub(minutes*60_000),room:3,author:author.into(),text:text.into(),files:files.into_iter().map(PathBuf::from).collect(),parent:reply.then(||id(1)),..Post::default()});
    }
    for (j, name) in ["Aarushi", "Sahil", "Priya", "Olivia", "Sahil", "Priya"]
        .iter()
        .enumerate()
    {
        rows.push(Post {
            id: id(j as u128 + 7),
            at: now.saturating_sub(14 * 60_000),
            room: 3,
            author: name.to_string(),
            parent: Some(id(1)),
            reaction: Some(if j < 4 {
                Reaction::Heart
            } else {
                Reaction::Like
            }),
            ..Post::default()
        })
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn main_replies_round_trip_without_changing_the_original_or_thread_records() {
        let dir = tempfile::tempdir().unwrap();
        let original = Post {
            id: Uuid::new_v4(),
            author: "Ada".into(),
            text: "Original text".into(),
            ..Default::default()
        };
        append(dir.path(), &original).unwrap();
        let file = dir.path().join(format!("{}.json", original.id));
        let before = fs::read(&file).unwrap();
        assert!(
            serde_json::to_value(&original)
                .unwrap()
                .get("reply_to")
                .is_none()
        );
        let main = Post {
            id: Uuid::new_v4(),
            at: 1,
            author: "Ren".into(),
            reply_to: Some(original.id),
            text: "Main message".into(),
            ..Default::default()
        };
        append(dir.path(), &main).unwrap();
        let thread = Post {
            id: Uuid::new_v4(),
            at: 2,
            parent: Some(main.id),
            author: "Ada".into(),
            text: "Thread message".into(),
            ..Default::default()
        };
        append(dir.path(), &thread).unwrap();
        assert_eq!(fs::read(file).unwrap(), before);
        assert_eq!(
            history(dir.path(), &HashSet::new()).unwrap(),
            vec![original.clone(), main.clone(), thread.clone()]
        );
        assert!(
            !Post {
                reply_to: Some(main.id),
                ..main
            }
            .valid()
        );
        for reaction in [None, Some(Reaction::Like)] {
            assert!(
                !Post {
                    reaction,
                    reply_to: Some(original.id),
                    ..thread.clone()
                }
                .valid()
            );
        }
    }

    #[test]
    fn excerpts_collapse_lines_bound_unicode_and_fall_back_to_attachment_names() {
        let mut p = Post {
            text: "  First\n   second\tword  ".into(),
            ..Default::default()
        };
        assert_eq!(p.excerpt(), "First second word");
        p.text = "山".repeat(141);
        assert_eq!(p.excerpt(), format!("{}…", "山".repeat(140)));
        p.text.clear();
        p.files = vec!["src/lib.rs".into(), "Cargo.toml".into()];
        assert_eq!(p.excerpt(), "lib.rs +1");
    }

    #[test]
    fn shared_posts_are_immutable_and_skip_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let post = Post {
            id: Uuid::new_v4(),
            at: 3,
            author: "a".into(),
            text: "Hello".into(),
            ..Default::default()
        };
        append(dir.path(), &post).unwrap();
        assert!(append(dir.path(), &post).is_err());
        let older = Post {
            id: Uuid::new_v4(),
            at: 2,
            ..post.clone()
        };
        append(dir.path(), &older).unwrap();
        fs::write(dir.path().join("other.json"), "{}").unwrap();
        assert_eq!(
            history(dir.path(), &HashSet::new()).unwrap(),
            vec![older.clone(), post.clone()]
        );
        assert_eq!(
            history(dir.path(), &HashSet::from([older.id])).unwrap(),
            vec![post]
        );
    }
    #[test]
    #[cfg(unix)]
    fn folder_references_preserve_unix_backslash_names() {
        let dir = tempfile::tempdir().unwrap();
        let post = Post {
            id: Uuid::new_v4(),
            author: "Member".into(),
            files: vec![PathBuf::from(r"src/a\b.rs")],
            ..Default::default()
        };
        append(dir.path(), &post).unwrap();
        assert_eq!(history(dir.path(), &HashSet::new()).unwrap(), vec![post]);
    }

    #[test]
    fn old_channel_records_read_and_references_are_relative() {
        let post:Post=serde_json::from_str(r#"{"id":"ffbc7307-11a8-4c3c-b4ea-326aaad0dbb2","at":2,"author":"a","text":"b","room":1,"quote":"q"}"#).unwrap();
        assert!(post.valid() && post.parent.is_none() && post.files.is_empty());
        assert_eq!(ROOMS[post.room], "Code review");
        for p in ["../x", "/tmp/file.txt", "src/.key", "bad\nname", ""] {
            assert!(!reference(Path::new(p)));
        }
        assert!(reference(Path::new("src/lib.rs")));
    }
}
