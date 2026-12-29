use super::*;
use forge_common::{ForgeError, ForgeResult, WorkspaceId};
use forge_storage::MissionDraft;

#[derive(Default)]
pub(super) struct Drafts {
    loaded: Option<Option<WorkspaceId>>,
    items: Vec<MissionDraft>,
    pub error: Option<String>,
}

impl Drafts {
    pub fn items(&self) -> &[MissionDraft] {
        &self.items
    }
}

impl ForgeShell {
    pub(super) fn sync_missions(&mut self) {
        let id = self.workspace.project_id(&self.core.lock());
        if self.ui.missions.loaded != Some(id) {
            self.reload_missions();
        }
    }

    pub(super) fn reload_missions(&mut self) {
        let core = self.core.lock();
        let id = self.workspace.project_id(&core);
        self.ui.missions.loaded = Some(id);
        match core.load_missions(id) {
            Ok(drafts) => {
                self.ui.missions.items = drafts;
                self.ui.missions.error = None;
            }
            Err(error) => {
                self.ui.missions.items.clear();
                self.ui.missions.error = Some(error.to_string());
            }
        }
    }

    pub(super) fn write_mission(
        &mut self,
        id: Option<i64>,
        replacement: Option<String>,
    ) -> ForgeResult<()> {
        let core = self.core.lock();
        let project = self.workspace.project_id(&core);
        if self.ui.missions.loaded != Some(project) {
            return Err(ForgeError::Validation(
                "The project changed. Reopen the draft list.".into(),
            ));
        }
        let items = &mut self.ui.missions.items;
        if let Some(id) = id {
            let index = items
                .iter()
                .position(|draft| draft.id == id)
                .ok_or_else(|| {
                    ForgeError::Validation(
                        "This draft no longer exists. Reopen the draft list.".into(),
                    )
                })?;
            core.change_mission(project, &items[index], replacement.as_deref())?;
            if let Some(text) = replacement {
                items[index].text = text.trim().into();
            } else {
                items.remove(index);
            }
        } else if let Some(text) = replacement {
            items.insert(0, core.create_mission(project, &text)?);
        }
        Ok(())
    }

    pub(super) fn save_mission(&mut self, id: Option<i64>, replacement: Option<String>) {
        match self.write_mission(id, replacement) {
            Ok(()) => self.open(Some(Sheet::Missions)),
            Err(error) => self.ui.missions.error = Some(error.to_string()),
        }
    }

    pub(super) fn edit_mission(&mut self, id: i64) {
        let Some(draft) = self.ui.missions.items.iter().find(|draft| draft.id == id) else {
            return;
        };
        let text = draft.text.clone();
        self.open(Some(Sheet::EditMission(id)));
        self.ui.draft = text;
    }
}
