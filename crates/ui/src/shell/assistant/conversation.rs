//! Session-only history. Local slash commands use already visible UI state.
use super::*;
use chrono::{DateTime, Days, Local};
use std::cmp::Reverse;

#[derive(Default)]
pub(super) struct Answer {
    pub activity: String,
    pub plan: Option<String>,
    pub exchange: Option<provider::Exchange>,
    pub failure: Option<String>,
    pub page: usize,
    pub scroll: gpui::ScrollHandle,
    pub detail: String,
    pub text: String,
    pub lines: Vec<(String, String)>,
    pub steps_expanded: bool,
    pub source: Option<(PathBuf, u32, u32)>,
    pub proposal: Option<Box<review::Proposal>>,
    pub expanded: bool,
    pub vote: Option<bool>,
}

pub(super) struct Chat {
    pub title: String,
    pub turns: Vec<(Message, Answer)>,
    pub draft: Message,
    pub scroll: gpui::ScrollHandle,
    pub sample: bool,
    pub role: forge_assistant::Role,
    pub agent: bool,
    pub updated: DateTime<Local>,
}
impl Default for Chat {
    fn default() -> Self {
        Self {
            title: String::new(),
            turns: vec![],
            draft: Message::default(),
            scroll: gpui::ScrollHandle::new(),
            sample: false,
            role: Default::default(),
            agent: false,
            updated: Local::now(),
        }
    }
}

impl Chat {
    pub fn name(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        self.turns
            .first()
            .map(|(m, _)| {
                m.summary()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(80)
                    .collect()
            })
            .unwrap_or_else(|| "New chat".into())
    }
    pub fn transcript(&self) -> String {
        self.turns
            .iter()
            .map(|(m, a)| format!("You\n{}\n\nForge\n{}", m.summary(), a.copy_text()))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
impl Answer {
    pub fn copy_text(&self) -> String {
        let mut text = self.text.clone();
        if let Some(plan) = &self.plan {
            text.push_str(&format!("\nPlan\n{plan}"));
        }
        for (name, value) in &self.lines {
            text.push_str(&format!("\n{name}   {value}"));
        }
        if let Some((file, start, end)) = &self.source {
            text.push_str(&format!("\n{}  {start}–{end}", file.display()));
        }
        if let Some(proposal) = &self.proposal {
            text.push_str(&format!("\n\n{}", proposal.patch));
            if proposal.example() {
                text.push_str(&format!("\n{}", review::SUMMARY));
            }
        }
        text
    }
}
#[derive(Default)]
pub(in crate::shell) struct Chats {
    pub(super) items: Vec<Chat>,
    pub current: usize,
    pub history: bool,
    pub menu: bool,
    pub context: bool,
    pub query: Option<gpui::Entity<gpui_component::input::InputState>>,
    pub find: bool,
    pub history_scroll: gpui::ScrollHandle,
    pub rail_scroll: gpui::ScrollHandle,
    pub suggestions_scroll: gpui::ScrollHandle,
    pub selection: usize,
    pub option: Option<usize>,
    pub(super) confirm_forget: bool,
    pub options_scroll: gpui::ScrollHandle,
    pub review_permissions: bool,
    pub suggestions_hidden: bool,
    pub notice: Option<String>,
    pub(super) activity: Option<activity::Panel>,
}
impl Chats {
    // Pickers retain conversation indices. Reorder the view, never the data.
    pub(super) fn recent(&self) -> Vec<usize> {
        let mut indices: Vec<_> = (0..self.items.len()).collect();
        indices.sort_unstable_by_key(|&i| Reverse((self.items[i].updated, i)));
        indices
    }
    // The rail has one additional row for each date heading. History search
    // uses chat indices instead, so its selection cannot be reused here.
    fn rail_row(&self, index: usize) -> Option<usize> {
        let mut previous = None;
        let mut headings = 0;
        for (position, i) in self.recent().into_iter().enumerate() {
            let day = self.items[i].updated.date_naive();
            if previous != Some(day) {
                headings += 1;
                previous = Some(day);
            }
            if index == i {
                return Some(position + headings);
            }
        }
        None
    }
    pub(super) fn active(&self) -> &Chat {
        &self.items[self.current]
    }
    pub(super) fn active_mut(&mut self) -> &mut Chat {
        &mut self.items[self.current]
    }
    pub(super) fn open_history(&mut self) {
        if !self.history {
            self.reset_panels();
        }
        self.activity = None;
        self.history = true;
        self.find = true;
        self.selection = 0;
        self.history_scroll.scroll_to_item(0);
    }
    pub(super) fn reset_suggestions(&mut self) {
        self.selection = 0;
        self.suggestions_hidden = false;
        self.suggestions_scroll.scroll_to_item(0);
    }
    pub fn reset_panels(&mut self) {
        self.reset_suggestions();
        self.option = None;
        self.confirm_forget = false;
        self.review_permissions = false;
        self.history = false;
        self.activity = None;
        self.menu = false;
        self.query = None;
        self.find = false;
        self.notice = None;
    }
}
impl Session {
    // Only the active conversation keeps its live draft in the composer.
    // Park all other drafts with their conversations, keyed by workspace root.
    pub(in crate::shell) fn switch_chat_project(
        &mut self,
        previous: Option<PathBuf>,
        next: &Option<PathBuf>,
    ) {
        self.stop_chat();
        self.chats.reset_panels();
        self.composer = None;
        self.composer_focused = false;
        if !self.chats.items.is_empty() {
            self.chats.active_mut().draft = std::mem::take(&mut self.prompt);
            self.other_chats
                .insert(previous, std::mem::take(&mut self.chats));
        }
        self.chats = self.other_chats.remove(next).unwrap_or_default();
        self.prompt = self
            .chats
            .items
            .get_mut(self.chats.current)
            .map(|chat| std::mem::take(&mut chat.draft))
            .unwrap_or_default();
    }

    pub(super) fn open_chat_history(&mut self) {
        self.assistant = 0;
        self.chats.open_history();
    }

    pub(super) fn chat_draft(&self, index: usize) -> &Message {
        if self.chats.current == index {
            &self.prompt
        } else {
            &self.chats.items[index].draft
        }
    }
    pub(super) fn chat_name(&self, index: usize) -> String {
        let chat = &self.chats.items[index];
        if chat.title.is_empty() && chat.turns.is_empty() {
            let draft = self.chat_draft(index);
            if draft.ready() {
                return draft
                    .summary()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(80)
                    .collect();
            }
        }
        chat.name()
    }

    pub(super) fn switch_chat(&mut self, to: usize) {
        if to >= self.chats.items.len() {
            return;
        }
        if to != self.chats.current {
            self.stop_chat();
        }
        self.chats.active_mut().draft = std::mem::take(&mut self.prompt);
        self.chats.current = to;
        if let Some(row) = self.chats.rail_row(to) {
            self.chats
                .rail_scroll
                .scroll_to_item(if row == 1 { 0 } else { row });
        }
        self.prompt = std::mem::take(&mut self.chats.active_mut().draft);
        self.composer = None;
        self.show_chat();
    }
    pub(super) fn create_chat(&mut self) {
        if self.chats.items.is_empty()
            || self.prompt.ready()
            || !self.prompt.text.is_empty()
            || !self.chats.active().turns.is_empty()
            || self.chats.active().agent
        {
            self.chats.items.push(Chat::default());
            self.switch_chat(self.chats.items.len() - 1);
        } else {
            self.show_chat();
        }
    }
    pub(super) fn send(&mut self, answer: Answer) {
        if self.prompt.ready() {
            if self.chats.items.is_empty() {
                self.chats.items.push(Chat::default());
            }
            let chat = self.chats.active_mut();
            chat.updated = Local::now();
            chat.turns.push((std::mem::take(&mut self.prompt), answer));
            chat.scroll.scroll_to_bottom();
            self.chats.rail_scroll.scroll_to_item(0);
            self.composer = None;
        }
        self.show_chat();
    }
}

fn sierra_history(root: &std::path::Path) -> Vec<Chat> {
    let now = Local::now();
    let yesterday = now.checked_sub_days(Days::new(1)).unwrap_or(now);
    let example =
        |title: &str, question: &str, reply: &str, file: &str, start, end, updated| Chat {
            title: title.into(),
            turns: vec![(
                Message::plain(question),
                Answer {
                    text: reply.into(),
                    source: Some((file.into(), start, end)),
                    ..Default::default()
                },
            )],
            sample: true,
            updated,
            ..Default::default()
        };
    vec![
        example(
            "Sierra build warnings",
            "Where should I start if a new field triggers a dead code warning?",
            "Check whether the trail summary uses it. The Rust example prints the name, difficulty, cover, distance, ascent and walking time. Add a new field to the summary only if hikers need to see it.",
            "src/main.rs",
            25,
            33,
            yesterday,
        ),
        example(
            "Route filters",
            "Which routes would a distance filter under 10 km show?",
            "Alpine Loop and Lakeside Path. Glacier Pass is 13.2 km, so the filter would leave it out.",
            "sierra.json",
            4,
            31,
            yesterday,
        ),
        example(
            "Map keyboard controls",
            "Should tabbing through the page stop on the trail profile?",
            "The profile is a static image with an accessible name. Keep it out of the tab order. If you add zoom controls, make each control a labeled button.",
            "src/TrailMap.tsx",
            9,
            18,
            yesterday,
        ),
        example(
            "Theme-aware covers",
            "How does the trail profile stay legible in both themes?",
            "The line inherits the text color. The stylesheet pairs a deep green with the light background and a lighter green with the dark background.",
            "src/theme.css",
            1,
            5,
            now,
        ),
        sierra_time(),
        Chat {
            title: "Trail time display".into(),
            sample: true,
            turns: vec![(
                Message::plain("Show hike times as 3h 10m, 45m or 3h. Leave out empty units and keep walking_time in minutes so the route calculations stay the same."),
                Answer {
                    activity: "1 proposed edit".into(),
                    detail: "In the bundled example, src/trails.rs calculates whole minutes. Only the print statement in src/main.rs changes. This offline example runs no commands or tests.".into(),
                    text: "I’d format the time when Sierra prints the trail summary. The estimate stays in minutes.".into(),
                    proposal: Some(Box::new(review::Proposal::new(root))),
                    ..Default::default()
                },
            )],
            draft: Message {
                text: "Also add a test for walks under an hour.".into(),
                files: vec![root.join("src/trails.rs")],
                suggest_edit: false,
            },
            ..Default::default()
        },
    ]
}

pub(super) fn sierra_time() -> Chat {
    let first = Answer {
        activity: "Worked for 8s".into(),
        detail: "Example trace · Read the distance and ascent in featured_trail, then checked walking_time.".into(),
        text: "Alpine Loop takes about 3 hours 10 minutes.\n\nThe estimate adds two parts.".into(),
        lines: vec![
            ("8.4 km at 12 minutes per km".into(), "101 min".into()),
            ("420 m of climbing".into(), "89 min".into()),
        ],
        source: Some(("src/trails.rs".into(), 15, 19)),
        ..Default::default()
    };
    let next = Answer {
        activity: "Worked for 3s".into(),
        detail: "Example trace · Checked the difficulty field on the trail.".into(),
        text:
            "No. The trail is marked Moderate in the source. Only the time estimate uses elevation."
                .into(),
        ..Default::default()
    };
    Chat {
        title: "Alpine Loop trail time".into(),
        sample: true,
        turns: vec![
            (
                Message::plain("How does Sierra calculate the hiking time for Alpine Loop?"),
                first,
            ),
            (
                Message::plain("Does the elevation affect the rating?"),
                next,
            ),
        ],
        ..Default::default()
    }
}

impl ForgeShell {
    pub(in crate::shell) fn setup_chats(&mut self, active: View) {
        if self.ui.chats.items.is_empty()
            && (active == View::Ai || (active == View::Editor && self.ui.show_assistant))
        {
            if self.sierra_example()
                && let Some(root) = &self.workspace.root
            {
                self.ui.chats.items = sierra_history(root);
                let review = self.ui.chats.items.len() - 1;
                self.ui.chats.current = if active == View::Ai {
                    review
                } else {
                    review - 1
                };
                self.ui.prompt = std::mem::take(&mut self.ui.chats.active_mut().draft);
            } else {
                self.ui.chats.items.push(Chat::default());
            }
        }
    }

    fn outline_answer(&self) -> Answer {
        if !self.ui.permissions[0] {
            return Answer {
                text: "Read files is off. Enable it under Tools to use the editor outline.".into(),
                ..Default::default()
            };
        }
        let outline = &self.ui.outline;
        if outline.pending || outline.dirty {
            return Answer {
                text: "The editor is still indexing. Try /outline again in a moment.".into(),
                ..Default::default()
            };
        }
        if let Some(message) = &outline.message {
            return Answer {
                text: message.clone(),
                ..Default::default()
            };
        }
        let lines: Vec<_> = outline
            .entries
            .iter()
            .filter_map(|e| match e.target {
                navigation::Destination::Code(pos) if !e.problem => {
                    Some((e.label.clone(), format!("Line {}", pos.line + 1)))
                }
                _ => None,
            })
            .take(24)
            .collect();
        let file = self
            .workspace
            .current()
            .map_or_else(|| "the editor".into(), |t| t.name());
        Answer {
            activity: "Editor outline".into(),
            detail: "Shows up to 24 symbols from the active editor.".into(),
            text: if lines.is_empty() {
                format!("No symbols available for {file}.")
            } else {
                format!("Symbols in {file}")
            },
            lines,
            ..Default::default()
        }
    }

    pub(super) fn submit_prompt(&mut self, cx: &mut Context<Self>) {
        if !self.ui.prompt.ready() || self.ui.models.running() || self.ui.sheet.is_some() {
            return;
        }
        let answer = match self.ui.prompt.text.trim() {
            "/files" => Answer {
                activity: "Open tabs".into(),
                detail: "Only file names and editor status were used.".into(),
                text: if self.workspace.tabs.is_empty() {
                    "There are no open files.".into()
                } else {
                    format!("Open in {}", self.workspace.name())
                },
                lines: self.workspace.tabs.iter().map(|tab| {
                    let status = if tab.dirty { "Modified" } else { tab.language() };
                    (tab.name(), status.into())
                }).collect(),
                ..Default::default()
            },
            "/changes" => Answer::changes(&self.project),
            "/outline" => self.outline_answer(),
            text if text.starts_with('/') => {
                self.ui.chats.notice = Some("Unknown local command. Use /outline, /changes or /files.".into());
                return;
            }
            _ if self.ui.models.source != Source::Offline && !self.ui.chats.active().sample => {
                self.review_prompt(cx);
                return;
            }
            _ if self.ui.chats.active().sample && self.ui.models.source != Source::Offline => {
                self.ui.chats.notice = Some("This example stays offline. Start a new chat with Ctrl N to use your model.".into());
                return;
            }
            _ if self.ui.chats.active().agent => {
                self.ui.assistant_mode(3);
                self.ui.models.status = Some("Choose a model that supports tool calls. Your agent draft is still in Chat.".into());
                cx.notify();
                return;
            }
            _ => Answer {
                activity: "Saved in this session".into(),
                detail: "Attachments are references only. No files were read or sent.".into(),
                text: "Saved locally. Choose a model in Models, or use /outline, /changes or /files for a workspace summary.".into(),
                ..Default::default()
            },
        };
        self.ui.send(answer);
        cx.notify()
    }
}

impl Answer {
    fn changes(project: &project_tools::ProjectTools) -> Self {
        let branch = &project.branch;
        let mut answer = Answer {
            activity: "Source control".into(),
            detail: "Shows up to 30 paths from the latest Git status in Wrenna.".into(),
            ..Default::default()
        };
        answer.text = if project.reading_git() {
            "Git status is updating. Try /changes again in a moment.".into()
        } else if branch.is_empty() {
            "No Git status is available.".into()
        } else if project.rows.is_empty() {
            format!("No pending changes on {branch}.")
        } else {
            answer.lines = project
                .rows
                .iter()
                .take(30)
                .map(|(code, path)| (path.clone(), code.clone()))
                .collect();
            match project.rows.len() {
                1 => format!("1 changed path on {branch}"),
                n => format!("{n} changed paths on {branch}"),
            }
        };
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_selection_accounts_for_day_headings_and_resets_when_reopened() {
        let mut book = Chats::default();
        let today = Local::now();
        for days in [2, 0, 1, 0] {
            book.items.push(Chat {
                updated: today.checked_sub_days(Days::new(days)).unwrap(),
                ..Chat::default()
            });
        }
        assert_eq!(book.rail_row(3), Some(1));
        assert_eq!(book.rail_row(1), Some(2));
        assert_eq!(book.rail_row(2), Some(4));
        assert_eq!(book.rail_row(0), Some(6));
        book.open_history();
        book.selection = 3;
        book.open_history();
        assert_eq!(book.selection, 0);
    }
    #[test]
    fn sierra_review_draft_and_patch_are_isolated_from_the_sidebar_example() {
        let root = std::path::Path::new("Examples/Sierra");
        let mut ui = Session::default();
        ui.chats.items = sierra_history(root);
        let review = ui.chats.items.len() - 1;
        ui.switch_chat(review);
        let chat = ui.chats.active();
        assert_eq!(chat.name(), "Trail time display");
        assert!(
            chat.transcript()
                .contains("--- a/src/main.rs\n+++ b/src/main.rs")
        );
        assert!(!chat.transcript().contains("Also add a test"));
        assert_eq!(ui.prompt.files, [root.join("src/trails.rs")]);
        ui.prompt.text.push_str(" Preserve me.");
        ui.switch_chat(review - 1);
        assert_eq!(ui.chats.active().name(), "Alpine Loop trail time");
        assert!(!ui.prompt.ready());
        ui.switch_chat(review);
        assert!(ui.prompt.text.ends_with("Preserve me."));
    }

    #[test]
    fn sending_in_an_older_chat_moves_it_up_without_changing_chat_ids() {
        let mut ui = Session::default();
        ui.chats.items = sierra_history(std::path::Path::new("Examples/Sierra"));
        let existing = ui.chats.items.iter().map(Chat::name).collect::<Vec<_>>();
        let count = existing.len();
        assert!(
            ui.chats
                .items
                .iter()
                .all(|c| c.sample && !c.turns.is_empty())
        );
        assert_eq!(ui.chats.recent()[0], count - 1);
        ui.switch_chat(0);
        ui.prompt = Message::plain("Local follow-up");
        ui.send(Answer::default());
        assert_eq!(ui.chats.recent()[0], 0);
        assert_eq!(
            ui.chats.items.iter().map(Chat::name).collect::<Vec<_>>(),
            existing
        );
    }

    #[test]
    fn history_and_sections_keep_active_and_parked_drafts() {
        let mut ui = Session::default();
        ui.create_chat();
        ui.prompt = Message::plain("First draft\nNext line");
        ui.create_chat();
        ui.prompt.attach("notes.md".into());
        ui.assistant_mode(3);
        ui.open_chat_history();
        assert_eq!(ui.assistant, 0);
        assert!(ui.chats.history && ui.chats.find);
        assert_eq!(ui.chat_name(0), "First draft");
        assert_eq!(ui.chat_name(1), "notes.md");
        ui.assistant_mode(2);
        assert!(!ui.chats.history);
        ui.switch_chat(0);
        assert_eq!(ui.prompt.text, "First draft\nNext line");
        ui.switch_chat(1);
        assert_eq!(ui.prompt.files, vec![PathBuf::from("notes.md")]);
    }

    #[test]
    fn new_and_resumed_chats_keep_distinct_messages_and_drafts() {
        let mut ui = Session::default();
        ui.create_chat();
        ui.prompt = Message::plain("First question");
        ui.send(Answer {
            text: "Local".into(),
            ..Default::default()
        });
        ui.prompt = Message::plain("First draft");
        ui.prompt.attach("src/first.rs".into());
        ui.create_chat();
        assert!(!ui.prompt.ready());
        ui.prompt = Message::plain("Second draft");
        ui.switch_chat(0);
        assert_eq!(ui.prompt.text, "First draft");
        assert_eq!(ui.prompt.files.len(), 1);
        assert_eq!(ui.chats.active().name(), "First question");
        assert_eq!(
            ui.chats.active().transcript(),
            "You\nFirst question\n\nForge\nLocal"
        );
        ui.switch_chat(1);
        assert_eq!(ui.prompt.text, "Second draft");
    }

    #[test]
    fn switching_projects_preserves_the_selected_chat_but_isolates_its_contents() {
        let mut ui = Session::default();
        let example = Some(PathBuf::from("Examples/Sierra"));
        let project = Some(PathBuf::from("Projects/Sierra"));
        ui.chats.items.push(sierra_time());
        ui.create_chat();
        ui.prompt = Message::plain("Example draft");
        ui.prompt.attach("example.rs".into());
        ui.chats.open_history();
        ui.switch_chat_project(example.clone(), &project);
        assert!(ui.chats.items.is_empty());
        assert!(!ui.chats.history);
        assert!(!ui.prompt.ready());
        ui.create_chat();
        ui.prompt = Message::plain("Another project");
        ui.send(Answer::default());
        ui.prompt = Message::plain("Another draft");
        ui.switch_chat_project(project.clone(), &example);
        assert_eq!(ui.chats.current, 1);
        assert_eq!(ui.prompt.summary(), "Example draft   ·   example.rs");
        assert!(!ui.chats.history);
        ui.switch_chat(0);
        assert!(ui.chats.active().sample);
        assert!(ui.chats.active().turns[0].1.source.is_some());
        ui.switch_chat_project(example, &project);
        assert_eq!(ui.chats.items.len(), 1);
        assert!(!ui.chats.active().sample);
        assert_eq!(ui.chats.active().name(), "Another project");
        assert_eq!(ui.prompt, Message::plain("Another draft"));
    }

    #[test]
    fn extension_prompts_leave_existing_messages_and_attachments_unsent() {
        let mut ui = Session::default();
        ui.create_chat();
        ui.prompt.text = "Keep this".into();
        ui.prompt.attach("draft.txt".into());
        let original = ui.prompt.clone();
        ui.assistant_draft("Review this\n\n");
        assert_eq!(ui.prompt, Message::plain("Review this\n\n"));
        assert_eq!(ui.chats.items.len(), 2);
        assert!(ui.chats.items.iter().all(|chat| chat.turns.is_empty()));
        ui.switch_chat(0);
        assert_eq!(ui.prompt, original);
        ui.switch_chat(1);
        assert_eq!(ui.prompt, Message::plain("Review this\n\n"));
        ui.prompt.text = "   ".into();
        ui.assistant_draft("New draft");
        ui.switch_chat(1);
        assert_eq!(ui.prompt.text, "   ");
    }

    #[test]
    fn new_chat_does_not_reopen_a_later_conversation_from_an_empty_chat() {
        let mut ui = Session::default();
        ui.create_chat();
        ui.chats.items.push(sierra_time());
        ui.create_chat();
        assert_eq!(ui.chats.current, 0);
        assert_eq!(ui.chats.items.len(), 2);
        assert!(ui.chats.active().turns.is_empty());
    }
}
