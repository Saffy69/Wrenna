//! The picker only fills in a path. A separate, explicit action commits it.
//! Keep paths out of session records, even when the picker is unavailable.
use super::*;
use forge_sessions::{Snapshot, Store};
use std::path::Path;

const EXT: &str = "forge-session";
const PICKER_ERROR: &str = "The file picker is unavailable. Type or paste the full path instead.";

#[derive(Clone, Copy)]
pub(super) enum Archive {
    Export(Uuid),
    Import,
}

#[derive(Clone, Copy)]
pub(super) enum FileOp {
    Archive(Archive),
    Transfer(Transfer, Uuid),
}

pub(super) struct FileForm {
    pub op: FileOp,
    pub input: Option<Entity<InputState>>,
    picked: Option<String>,
}

impl FileForm {
    pub fn prepare(&mut self, window: &mut Window, cx: &mut Context<ForgeShell>) {
        let input = self.input.get_or_insert_with(|| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(match self.op {
                        FileOp::Transfer(..) => "Full path, including file name",
                        FileOp::Archive(_) if cfg!(windows) => r"~\Documents\Session.forge-session",
                        FileOp::Archive(_) => "~/Documents/Session.forge-session",
                    })
                    .validate(|v, _| readable(v))
            })
        });
        if let Some(path) = self.picked.take() {
            input.update(cx, |v, cx| v.set_value(path, window, cx));
        }
    }
}

fn readable(value: &str) -> bool {
    !value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

/// For save-as, pass a locally generated name, never a name from a peer.
pub(in crate::shell::team) fn choose_file(
    cx: &mut Context<ForgeShell>,
    save_as: Option<&str>,
) -> impl Future<Output = Result<Option<PathBuf>, &'static str>> + 'static {
    let save = save_as.map(|name| {
        cx.prompt_for_new_path(
            &std::env::home_dir().unwrap_or_else(|| PathBuf::from(".")),
            Some(name),
        )
    });
    let open = save.is_none().then(|| {
        cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose file".into()),
        })
    });
    async move {
        if let Some(save) = save {
            save.await
                .map_err(|_| PICKER_ERROR)?
                .map_err(|_| PICKER_ERROR)
        } else {
            let result = open
                .unwrap()
                .await
                .map_err(|_| PICKER_ERROR)?
                .map_err(|_| PICKER_ERROR)?;
            result
                .map(|mut paths| paths.pop().ok_or("Choose a local file."))
                .transpose()
        }
    }
}

pub(in crate::shell::team) fn local_path(value: &str) -> Result<PathBuf, &'static str> {
    let path = Path::new(value);
    let path = if let Ok(relative) = path.strip_prefix("~") {
        std::env::home_dir()
            .ok_or("Enter an absolute path.")?
            .join(relative)
    } else {
        path.to_owned()
    };
    if !path.is_absolute()
        || path.file_name().is_none()
        || !readable(value)
        || value.ends_with(std::path::is_separator)
        || value == "~"
    {
        return Err("Enter the full path, including the file name.");
    }
    Ok(path)
}

impl Archive {
    fn path(self, value: &str) -> Result<PathBuf, &'static str> {
        let mut path = local_path(value)?;
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(EXT))
        {
            if matches!(self, Self::Import) {
                return Err("Choose a .forge-session file.");
            }
            path.as_mut_os_string().push(".forge-session");
        }
        Ok(path)
    }

    fn run(self, db: &mut Store, path: PathBuf) -> forge_sessions::Result<Receipt> {
        match self {
            Self::Export(id) => {
                db.export(id, &path)?;
                Ok(Receipt::Exported(path))
            }
            Self::Import => {
                let snapshot = Snapshot::read(path)?;
                let added = db.merge(&snapshot)?;
                Ok(Receipt::Imported(snapshot.id, snapshot.title, added))
            }
        }
    }
}

enum Receipt {
    Exported(PathBuf),
    Imported(Uuid, String, usize),
}

impl Manager {
    pub(super) fn file_form(&mut self, op: FileOp) {
        self.notice.clear();
        self.file = Some(FileForm {
            op,
            input: None,
            picked: None,
        });
        self.scroll = Default::default();
        self.focus(Some(Action::Path));
    }

    pub(super) fn back(&mut self) {
        self.error.clear();
        self.busy = false;
        self.scroll = Default::default();
        let action = self.file.take().and_then(|f| match f.op {
            FileOp::Archive(Archive::Export(_)) => Some(Action::Export),
            FileOp::Archive(Archive::Import) => Some(Action::Import),
            FileOp::Transfer(..) => None,
        });
        self.focus(action);
    }
}

impl ForgeShell {
    pub(super) fn browse_file(&mut self, cx: &mut Context<Self>) {
        let Some(file) = &self.manager.file else {
            return;
        };
        let name = match file.op {
            FileOp::Transfer(Transfer::Save(..), _) => Some("Attachment.bin".to_owned()),
            FileOp::Archive(Archive::Export(_)) => Some(format!(
                "Session {}.forge-session",
                chrono::Local::now().format("%Y-%m-%d %H-%M-%S")
            )),
            _ => None,
        };
        let epoch = self.team.session.epoch;
        let request = self.manager.begin();
        let dialog = choose_file(cx, name.as_deref());
        cx.spawn(async move |this, cx| {
            let result = dialog.await;
            let _ = this.update(cx, |s, cx| {
                let m = &mut s.manager;
                if !m.finish(request) {
                    return;
                }
                if s.team.session.epoch != epoch {
                    m.error = "Session changed. Close this dialog and try again.".into();
                    cx.notify();
                    return;
                }
                let Some(file) = &mut m.file else { return };
                match result {
                    Ok(Some(path)) => match path.to_str().filter(|p| readable(p)) {
                        Some(p) => file.picked = Some(p.into()),
                        None => m.error = "Choose a file with a readable name.".into(),
                    },
                    Ok(None) => {}
                    Err(error) => m.error = error.into(),
                }
                m.focus(Some(Action::Path));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn confirm_file(&mut self, cx: &mut Context<Self>) {
        let m = &mut self.manager;
        let Some(file) = &m.file else { return };
        let op = file.op;
        let Some(input) = &file.input else { return };
        let value = input.read(cx).value();
        let selected = match op {
            FileOp::Archive(a) => a.path(&value),
            FileOp::Transfer(..) => local_path(&value),
        };
        let path = match selected {
            Ok(path) => path,
            Err(message) => {
                m.error = message.into();
                m.focus(Some(Action::Path));
                return;
            }
        };
        let op = match op {
            FileOp::Transfer(transfer, epoch) => {
                return self.transfer_file(transfer, epoch, path, cx);
            }
            FileOp::Archive(op) => op,
        };
        let request = m.begin();
        self.session_db(
            cx,
            move |db| op.run(db, path),
            move |s, result, cx| {
                // The sheet can close after confirmation while the transaction runs.
                if let Ok(Receipt::Imported(id, ..)) = &result
                    && s.team.location.session == Some(*id)
                {
                    s.reload_session(cx);
                }
                let m = &mut s.manager;
                if !m.finish(request) {
                    return;
                }
                match result {
                    Ok(Receipt::Exported(path)) => {
                        m.back();
                        m.notice = format!("Exported to {}", path.display());
                    }
                    Ok(Receipt::Imported(id, title, added)) => {
                        m.navigate(Page::Saved);
                        m.selected = Some((id, title));
                        m.focus(Some(Action::Name));
                        m.notice = match added {
                            0 => "Imported locally. No new entries.".into(),
                            1 => "Imported locally. Added 1 new entry.".into(),
                            n => format!("Imported locally. Added {n} new entries."),
                        };
                    }
                    Err(error) => {
                        m.error = error.to_string();
                        m.focus(Some(Action::Path));
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_sessions::{Error, Post};

    #[test]
    fn paths_are_explicit_and_preserve_file_names() {
        let temp = tempfile::tempdir().unwrap();
        let save = Archive::Export(Uuid::new_v4());
        let base = temp.path().join("Day 1.2");
        let archive = temp.path().join("Day 1.2.forge-session");
        assert_eq!(save.path(base.to_str().unwrap()).unwrap(), archive);
        assert_eq!(save.path(archive.to_str().unwrap()).unwrap(), archive);
        assert_eq!(
            Archive::Import.path(archive.to_str().unwrap()).unwrap(),
            archive
        );
        assert!(Archive::Import.path(base.to_str().unwrap()).is_err());
        for value in [
            "",
            "notes",
            "~/",
            "/tmp/",
            "/tmp/hidden\u{202e}name",
            "/tmp/name\n",
        ] {
            assert!(save.path(value).is_err());
        }
    }

    #[test]
    fn cancel_disposes_pending_picker_and_keeps_selection() {
        let id = Uuid::new_v4();
        let mut m = Manager {
            selected: Some((id, "Session".to_owned())),
            ..Default::default()
        };
        m.file_form(FileOp::Archive(Archive::Export(id)));
        let pending = m.begin();
        m.back();
        assert!(!m.finish(pending));
        assert!(m.file.is_none());
        assert_eq!(m.focus, Some(Action::Export));
        assert_eq!(m.selected.unwrap().0, id);
    }

    #[test]
    fn archive_round_trip_merges_independent_edits_only_in_selected_project() {
        let dir = tempfile::tempdir().unwrap();
        let project_a = Some(Uuid::new_v4());
        let project_b = Some(Uuid::new_v4());
        let open = |p| Store::open(dir.path(), p).unwrap();
        let path = dir.path().join("Day 1.forge-session");
        let mut a = open(project_a);
        let id = a.create("Studio").unwrap().id;
        let post = |db: &mut Store, text: &str| {
            let post = Post {
                id: Uuid::new_v4(),
                participant: db.participant(id).unwrap(),
                author: "Member".into(),
                text: text.into(),
                ..Default::default()
            };
            assert!(db.append(id, &post).unwrap());
        };
        post(&mut a, "Base");
        let export = Archive::Export(id);
        export.run(&mut a, path.clone()).unwrap();
        post(&mut a, "Offline A");
        assert!(matches!(
            export.run(&mut a, path.clone()),
            Err(Error::Exists)
        ));
        drop(a);
        let mut b = open(project_b);
        let import =
            |db: &mut Store, path: &Path| match Archive::Import.run(db, path.to_owned()).unwrap() {
                Receipt::Imported(session, title, added) => {
                    assert_eq!((session, title), (id, "Studio".to_owned()));
                    added
                }
                _ => unreachable!(),
            };
        assert_eq!(import(&mut b, &path), 1);
        post(&mut b, "Offline B");
        let other = dir.path().join("Day 2.forge-session");
        export.run(&mut b, other.clone()).unwrap();
        let mut a = open(project_a);
        assert_ne!(a.participant(id).unwrap(), b.participant(id).unwrap());
        assert_eq!(import(&mut a, &other), 1);
        assert_eq!(import(&mut a, &other), 0);
        let snapshot = a.load(id).unwrap();
        let mut texts: Vec<_> = snapshot.posts.iter().map(|p| p.text.as_str()).collect();
        texts.sort();
        assert_eq!(texts, ["Base", "Offline A", "Offline B"]);
        assert_eq!(b.load(id).unwrap().posts.len(), 2);
        assert!(open(None).recent(1).unwrap().is_empty());
    }
}
