use super::*;
mod activity;
pub(super) mod agent;
mod conversation;
mod models;
pub(super) use models::Setup;
mod options;
mod page;
mod provider;
mod response;
mod sharing;
mod sheets;
mod surfaces;
use options::role_name;
pub(super) use provider::Models;
use provider::Source;
mod review;
mod stream;
pub(super) use conversation::Chats;
use conversation::{Answer, Chat};
use gpui::AppContext;
use gpui_component::input::{InputEvent, Textarea, TextareaState};
pub(super) use options::AGENTS;

/// Draft attachments remain references until a share preview is requested.
#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Message {
    pub text: String,
    files: Vec<PathBuf>,
    suggest_edit: bool,
}
impl Message {
    fn plain(s: &str) -> Self {
        Self {
            text: s.into(),
            files: vec![],
            suggest_edit: false,
        }
    }
    fn attach(&mut self, path: PathBuf) {
        if !self.files.contains(&path) {
            self.files.push(path);
        }
    }
    fn ready(&self) -> bool {
        !self.text.trim().is_empty() || !self.files.is_empty()
    }
    fn summary(&self) -> String {
        let mut pieces = vec![];
        if !self.text.trim().is_empty() {
            pieces.push(self.text.trim().to_owned());
        }
        pieces.extend(
            self.files
                .iter()
                .filter_map(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned()),
        );
        pieces.join("   ·   ")
    }
}

impl Session {
    // A source citation and the review card are both Assistant requests to
    // open a file. Check before selecting it, including already open tabs.
    fn select_source(
        &mut self,
        workspace: &mut Workspace,
        path: &std::path::Path,
        position: (u32, u32),
    ) -> bool {
        if !self.permissions[0] {
            self.chats.notice = Some("Enable Read files in Tools to open the source.".into());
            return false;
        }
        self.chats.notice = None;
        workspace.select(path, false);
        self.jump = Some(position);
        true
    }

    fn assistant_visible(&self, active: View) -> bool {
        active == View::Ai
            || (active == View::Editor
                && self.browser.is_none()
                && self.show_assistant
                && self.docks.right.is_some())
    }

    fn composer_visible(&self, active: View) -> bool {
        self.assistant == 0 && self.assistant_visible(active) && !self.chats.history
    }

    pub(super) fn show_chat(&mut self) {
        self.assistant_mode(0);
        if self.models.agent.as_ref().is_some_and(|a| a.reviewing) {
            self.chats.active().scroll.scroll_to_bottom();
        }
    }
    pub(super) fn assistant_mode(&mut self, mode: usize) {
        if mode == 0
            && self.chats.review_permissions
            && let Some(chat) = self.chats.items.get(self.chats.current)
            && chat.turns.last().is_some_and(|(_, a)| a.proposal.is_some())
        {
            chat.scroll.scroll_to_bottom();
        }
        self.chats.reset_panels();
        self.assistant = mode;
        self.chats.options_scroll.scroll_to_item(0);
        self.focus_assistant();
    }

    pub(super) fn focus_assistant(&mut self) {
        if self.chats.history {
            self.chats.find = true;
        } else {
            self.focus_request = Some(if self.assistant == 0 {
                FocusTarget::Composer
            } else {
                FocusTarget::AssistantOptions
            });
        }
    }
}
impl ForgeShell {
    pub(super) fn prepare_composer(
        &mut self,
        active: View,
        u: &Ui,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.setup_chats(active);
        if !self.ui.assistant_visible(active) && self.ui.chats.history {
            self.ui.chats.reset_panels();
            self.ui.last_editor = None;
        }
        self.prepare_chat_search(active, window, cx);
        if !self.ui.composer_visible(active) {
            let options = active == View::ModelCockpit
                || (self.ui.assistant_visible(active) && self.ui.assistant != 0);
            if options
                && self.ui.sheet.is_none()
                && self.ui.focus_request == Some(FocusTarget::AssistantOptions)
            {
                self.options_focus.focus(window, cx);
            }
            self.ui.composer_focused = self.chat_search_focused(window, cx);
            if (!options && self.options_focus.is_focused(window))
                || self
                    .ui
                    .composer
                    .as_ref()
                    .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
            {
                self.focus_handle.focus(window, cx);
                self.ui.last_editor = None;
            }
            return;
        }
        let compact =
            active == View::Editor && self.ui.docks.right.is_some_and(|w| w < 345. * u.type_scale);
        let hint = if compact {
            "Ask, @ files, / actions"
        } else {
            "Ask anything, @ for files, / for actions"
        };
        if self.ui.composer.is_none() {
            let text = self.ui.prompt.text.clone();
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 6)
                    .submit_on_enter(true)
                    .placeholder(hint)
                    .default_value(text)
            });
            input.update(cx, |input, cx| {
                let end = input.text().len();
                input.set_selected_range(end..end, cx);
            });
            cx.subscribe(&input, |s, input, event: &InputEvent, cx| {
                if s.ui.composer.as_ref() != Some(&input) {
                    return;
                }
                match event {
                    InputEvent::Focus | InputEvent::Blur => {}
                    InputEvent::Change => {
                        s.ui.prompt.text = input.read(cx).text().to_string();
                        s.ui.chats.reset_suggestions();
                    }
                    InputEvent::PressEnter { shift: false, .. }
                        if s.ui.sheet.is_none()
                            && !s.ui.chats.menu
                            && !input.read(cx).is_composing() =>
                    {
                        s.ui.prompt.text = input.read(cx).text().to_string();
                        s.submit_prompt(cx);
                    }
                    _ => return,
                }
                cx.notify();
            })
            .detach();
            self.ui.composer = Some(input);
        }
        // A click requests focus once. Reapplying it on each render would
        // steal the next click from the terminal before a blur event arrives.
        if let Some(input) = &self.ui.composer {
            if self.ui.compact_prompt != compact {
                self.ui.compact_prompt = compact;
                input.update(cx, |v, cx| v.set_placeholder(hint, window, cx));
            }
            let handle = input.read(cx).focus_handle(cx);
            if self.ui.focus_request == Some(FocusTarget::Composer)
                && self.ui.sheet.is_none()
                && !handle.is_focused(window)
            {
                input.update(cx, |v, cx| v.focus(window, cx));
            }
            self.ui.composer_focused = handle.is_focused(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_links_obey_read_permission_and_preserve_modified_tabs() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::sample::install(&temp.path().canonicalize().unwrap()).unwrap();
        let mut workspace = Workspace::new(Some(root), None);
        let mut ui = Session::default();
        let start = workspace.current_index();
        workspace.tabs[start].dirty = true;
        let count = workspace.tabs.len();
        let position = (29, 8);
        for name in ["src/TrailMap.tsx", "src/main.rs"] {
            assert!(!ui.select_source(&mut workspace, name.as_ref(), position));
            assert!(ui.chats.notice.as_deref().unwrap().contains("Read files"));
            assert_eq!(workspace.current_index(), start);
            assert_eq!(workspace.tabs.len(), count);
            assert!(ui.jump.is_none());
        }
        ui.permissions[0] = true;
        assert!(ui.select_source(&mut workspace, "src/main.rs".as_ref(), position));
        assert_eq!(workspace.current().unwrap().name(), "main.rs");
        assert_eq!(ui.jump, Some(position));
        assert!(ui.chats.notice.is_none());
        assert!(workspace.tabs[start].dirty);
    }

    #[test]
    fn only_the_visible_chat_can_take_keyboard_input() {
        let mut ui = Session {
            show_assistant: true,
            ..Default::default()
        };
        assert!(!ui.composer_visible(View::Editor));
        ui.docks.right = Some(280.);
        assert!(ui.composer_visible(View::Editor));
        ui.browser = Some(Default::default());
        assert!(!ui.composer_visible(View::Editor));
        assert!(ui.composer_visible(View::Ai));
        assert!(!ui.composer_visible(View::Collaboration));
        ui.assistant = 1;
        assert!(!ui.composer_visible(View::Ai));
    }

    #[test]
    fn attachment_only_message_round_trips_without_reading_files() {
        let mut ui = Session::default();
        ui.send(Answer::default());
        assert!(ui.chats.items.is_empty());
        for path in ["one/main.rs", "one/main.rs", "two/main.rs"] {
            ui.prompt.attach(path.into());
        }
        let original = ui.prompt.clone();
        assert_eq!(original.files.len(), 2);
        ui.send(Answer::default());
        assert_eq!(ui.chats.active().turns[0].0, original);
        assert!(!ui.prompt.ready());
        assert_eq!(
            ui.chats.active().turns[0].0.summary(),
            "main.rs   ·   main.rs"
        );
    }
}
