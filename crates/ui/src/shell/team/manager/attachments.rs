//! The sole conversion between user-selected paths and portable file bytes.
//! An attachment's name is display data, never a destination or project path.
use super::*;
use forge_sessions::{Attachment, MAX_FILE_BYTES, MAX_FILES, save_new};
use std::{fs, io::Read, path::Path};

const REGULAR: &str = "Choose a regular file, not a link or directory.";
const READ: &str = "Couldn’t read that file. Check the path and permissions.";
const LARGE: &str = "Choose a file of 4 MiB or less.";
const FULL: &str = "Remove a file before attaching another. Each message can include four.";
const CHANGED: &str = "The session or draft changed. Close this dialog and try again.";

fn read_file(path: &Path) -> Result<Attachment, &'static str> {
    let mut file = Attachment {
        name: path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("Choose a UTF-8 file name.")?
            .to_owned(),
        bytes: Vec::new(),
    };
    file.validate()
        .map_err(|_| "Choose a portable file name without a leading dot or special characters.")?;
    if !fs::symlink_metadata(path).map_err(|_| READ)?.is_file() {
        return Err(REGULAR);
    }
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        // Don't follow a replaced link or wait on a pipe after the stat.
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let source = options.open(path).map_err(|_| READ)?;
    let metadata = source.metadata().map_err(|_| READ)?;
    if !metadata.is_file() {
        return Err(REGULAR);
    }
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(LARGE);
    }
    source
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut file.bytes)
        .map_err(|_| READ)?;
    file.validate().map_err(|_| LARGE)?;
    Ok(file)
}

impl Draft {
    fn stage(&mut self, file: Attachment) -> Result<(), &'static str> {
        if self.attachments.len() >= MAX_FILES {
            return Err(FULL);
        }
        if self.attachments.iter().any(|f| f.name == file.name) {
            return Err("A file with that name is already attached. Remove it first.");
        }
        self.attachments.push(file);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Transfer {
    Attach(Target, gpui::EntityId),
    Save(Uuid, usize),
}

enum Completion {
    Staged(Attachment),
    Saved(PathBuf),
}

impl Team {
    pub(in crate::shell::team) fn remove_attachment(
        &mut self,
        target: Target,
        index: Option<usize>,
    ) {
        let Some(draft) = self.drafts.get_mut(&target) else {
            return;
        };
        let i = index.unwrap_or_else(|| draft.attachments.len().saturating_sub(1));
        if i < draft.attachments.len() {
            draft.attachments.remove(i);
            self.focus = Some(target);
            if self.error == FULL {
                self.error.clear();
            }
        }
    }

    fn attachment_draft(
        &mut self,
        target: Target,
        input: gpui::EntityId,
    ) -> Result<&mut Draft, &'static str> {
        if self.location.session.is_none() || !self.visible(target) {
            return Err(CHANGED);
        }
        let d = self
            .drafts
            .get_mut(&target)
            .filter(|d| d.input.as_ref().is_some_and(|i| i.entity_id() == input))
            .ok_or(CHANGED)?;
        if d.attachments.len() >= MAX_FILES {
            return Err(FULL);
        }
        Ok(d)
    }
}

impl ForgeShell {
    pub(in crate::shell::team) fn attach_file(&mut self, target: Target) {
        let t = &mut self.team;
        if !t.loaded
            || !t.visible(target)
            || t.location.session.is_none()
            || self.ui.sheet.is_some()
        {
            return;
        }
        let Some(d) = t.drafts.get(&target) else {
            return;
        };
        let Some(input) = &d.input else { return };
        let transfer = Transfer::Attach(target, input.entity_id());
        if d.attachments.len() >= MAX_FILES {
            t.error = FULL.into();
            return;
        }
        t.picker = None;
        t.focus = Some(target);
        self.transfer_form(transfer);
    }

    pub(in crate::shell::team) fn save_attachment(&mut self, id: Uuid, index: usize) {
        if self.team.location.session.is_some()
            && self.ui.sheet.is_none()
            && self
                .team
                .session
                .files
                .get(&id)
                .and_then(|files| files.get(index))
                .is_some()
        {
            self.transfer_form(Transfer::Save(id, index));
        }
    }

    fn transfer_form(&mut self, transfer: Transfer) {
        self.open(Some(Sheet::LiveSessions));
        self.manager
            .file_form(FileOp::Transfer(transfer, self.team.session.epoch));
    }

    pub(super) fn transfer_file(
        &mut self,
        transfer: Transfer,
        epoch: Uuid,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if epoch != self.team.session.epoch || self.team.location.session.is_none() {
            self.manager.error = CHANGED.into();
            return;
        }
        // Capture only the immutable post the user saw. A subsequent history
        // reload cannot change the selected bytes or the chosen destination.
        let source = match transfer {
            Transfer::Attach(target, input) => {
                if let Err(e) = self.team.attachment_draft(target, input) {
                    self.manager.error = e.into();
                    return;
                }
                None
            }
            Transfer::Save(id, index) => {
                let Some(files) = self.team.session.files.get(&id).filter(|v| index < v.len())
                else {
                    self.manager.error = CHANGED.into();
                    return;
                };
                Some((files.clone(), index))
            }
        };
        let request = self.manager.begin();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some((files, index)) = source {
                        save_new(&path, &files[index].bytes).map_err(|e| e.to_string())?;
                        Ok(Completion::Saved(path))
                    } else {
                        read_file(&path)
                            .map(Completion::Staged)
                            .map_err(String::from)
                    }
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let m = &mut s.manager;
                if !m.finish(request) {
                    return;
                }
                cx.notify();
                m.focus(Some(Action::Path));
                match result {
                    Err(e) => m.error = e,
                    Ok(Completion::Saved(path)) => {
                        m.notice = format!("Saved to {}", path.display());
                        m.focus(Some(Action::Done));
                    }
                    Ok(Completion::Staged(file)) => {
                        let Transfer::Attach(target, input) = transfer else {
                            return;
                        };
                        if epoch != s.team.session.epoch {
                            m.error = CHANGED.into();
                        } else if let Err(e) = s
                            .team
                            .attachment_draft(target, input)
                            .and_then(|d| d.stage(file))
                        {
                            m.error = e.into();
                        } else {
                            s.team.focus = Some(target);
                            s.open(None);
                        }
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_sessions::{Post as Record, Store};

    #[test]
    fn regular_files_only_and_byte_limit_inclusive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("File.bin");
        fs::create_dir(root.join("Folder")).unwrap();
        assert_eq!(read_file(&root.join("Folder")), Err(REGULAR));
        assert!(read_file(&path).is_err());
        let file = fs::File::create(&path).unwrap();
        assert!(read_file(&path).unwrap().bytes.is_empty());
        file.set_len(MAX_FILE_BYTES as u64).unwrap();
        assert_eq!(read_file(&path).unwrap().bytes.len(), MAX_FILE_BYTES);
        file.set_len(MAX_FILE_BYTES as u64 + 1).unwrap();
        assert_eq!(read_file(&path), Err(LARGE));
        for name in [".env", "CON.txt", "unsafe\u{202e}name.txt"] {
            let file = root.join(name);
            fs::write(&file, b"private").unwrap();
            assert!(read_file(&file).is_err());
        }
        #[cfg(unix)]
        {
            let link = root.join("Link.bin");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert_eq!(read_file(&link), Err(REGULAR));
        }
    }

    #[test]
    fn drafts_reject_duplicate_and_fifth_files_and_keep_reactions_separate() {
        let mut team = Team::default();
        let main = team.target(None);
        let thread = team.target(Some(Uuid::new_v4()));
        let d = team.drafts.entry(main).or_default();
        let file = |i: u8| Attachment {
            name: format!("sample-{i}"),
            bytes: vec![i],
        };
        d.stage(file(0)).unwrap();
        assert!(d.stage(file(0)).is_err());
        for i in 1..MAX_FILES {
            d.stage(file(i as u8)).unwrap();
        }
        assert_eq!(d.stage(file(5)), Err(FULL));
        team.drafts
            .entry(thread)
            .or_default()
            .stage(file(7))
            .unwrap();
        assert!(team.take_draft(main, Some(Reaction::Heart)).is_none());
        assert_eq!(
            team.take_draft(thread, None).unwrap().attachments,
            [file(7)]
        );
        let mut draft = team.take_draft(main, None).unwrap();
        assert_eq!(draft.attachments.len(), MAX_FILES);
        draft.attachments.remove(0);
        assert!(draft.stage(file(5)).is_ok());
    }

    #[test]
    fn file_only_archive_contains_exact_staged_bytes_without_path_or_later_edits() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Client data.bin");
        let archive = dir.path().join("Session.forge-session");
        let data = [0, 1, 255, 0, 4];
        fs::write(&source, data).unwrap();
        let mut draft = Draft::default();
        draft.stage(read_file(&source).unwrap()).unwrap();
        fs::write(&source, b"later changes").unwrap();
        let mut db = Store::open(dir.path(), None).unwrap();
        let id = db.create("Studio").unwrap().id;
        let post = Record {
            id: Uuid::new_v4(),
            participant: db.participant(id).unwrap(),
            author: "Member".into(),
            files: draft.attachments,
            ..Default::default()
        };
        db.append(id, &post).unwrap();
        db.export(id, &archive).unwrap();
        assert!(
            !fs::read_to_string(&archive)
                .unwrap()
                .contains(dir.path().to_str().unwrap())
        );
        let mut other = Store::open(dir.path(), Some(Uuid::new_v4())).unwrap();
        let snapshot = other.import(&archive).unwrap();
        let file = &snapshot.posts[0].files[0];
        assert_eq!(file.name, "Client data.bin");
        assert!(matches!(
            save_new(&source, &file.bytes),
            Err(forge_sessions::Error::Exists)
        ));
        assert_eq!(fs::read(&source).unwrap(), b"later changes");
        let destination = dir.path().join("received.bin");
        save_new(&destination, &file.bytes).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), data);
    }
}
