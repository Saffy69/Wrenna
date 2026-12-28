//! Only verified local pins contribute actions. No package-provided command,
//! path or URL is executed. All body text goes to a draft or an unsaved tab.
use super::*;
use forge_extensions::{CATALOG_REPOSITORY, Contributions, Listing};
use gpui::ScrollAnchor;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    Overview,
    Contents,
    Changelog,
}

impl Section {
    pub const ALL: [Self; 3] = [Self::Overview, Self::Contents, Self::Changelog];

    pub fn name(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Contents => "Contents",
            Self::Changelog => "Changelog",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Content {
    Snippet(usize),
    Template(usize),
    Prompt(usize),
}

impl Content {
    pub fn all(l: &Listing) -> impl Iterator<Item = Self> {
        (0..l.snippets.len())
            .map(Self::Snippet)
            .chain((0..l.templates.len()).map(Self::Template))
            .chain((0..l.prompts.len()).map(Self::Prompt))
    }

    pub fn body(self, data: &Contributions) -> Option<&str> {
        Some(match self {
            Self::Snippet(i) => &data.snippets.get(i)?.body,
            Self::Template(i) => &data.templates.get(i)?.body,
            Self::Prompt(i) => &data.prompts.get(i)?.body,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Prompt(_) => "Draft",
            _ => "Open",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Prompt(_) => "Create an editable Assistant draft without sending",
            Self::Template(_) => "Open this template in a new unsaved tab",
            Self::Snippet(_) => "Open this example in a new unsaved tab",
        }
    }
}

fn snippet_filename(snippet: &forge_extensions::Snippet) -> String {
    let ext = match snippet.language.as_str() {
        "Rust" => "rs",
        "Markdown" => "md",
        "JavaScript" => "js",
        "TypeScript" => "ts",
        "TSX" => "tsx",
        "CSS" => "css",
        "Go" => "go",
        "C" => "c",
        "CPP" => "cpp",
        "TOML" => "toml",
        "JSON" => "json",
        "Python" => "py",
        _ => "txt",
    };
    format!("snippet-{}.{ext}", snippet.prefix)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Change(Change),
    Open(Content),
    Copy(Content),
    Source,
    Contribute,
    Suggest,
    CopyId,
    CopyListing,
    CopyDigest,
    Contents,
    Refresh,
    Reload,
    Cancel,
    Retry,
    Dismiss,
}

impl Action {
    pub fn resource(self) -> &'static str {
        match self {
            Self::Source => "View source",
            Self::Contribute => "Contribute an extension",
            Self::Suggest => "Suggest an extension",
            _ => unreachable!(),
        }
    }

    pub fn url(self, listing: Option<&Listing>) -> String {
        let root = format!("https://github.com/{CATALOG_REPOSITORY}");
        match self {
            Self::Source => {
                if let Some(l) = listing {
                    format!(
                        "{root}/blob/main/extensions/packages/{}/{}.json",
                        l.metadata.id, l.metadata.version
                    )
                } else {
                    format!("{root}/tree/main/extensions")
                }
            }
            Self::Contribute => format!("{root}/blob/main/extensions/README.md"),
            Self::Suggest => format!("{root}/issues/new?template=extension.yml"),
            _ => unreachable!(),
        }
    }
}

impl Extensions {
    pub fn registry(&self) -> Option<&forge_extensions::Registry> {
        self.catalog.snapshot.registry.as_ref()
    }

    pub fn active(&self) -> Option<&Contributions> {
        self.catalog.entry()?.contributions()
    }

    pub(super) fn section(&mut self, tab: Section) {
        self.section = tab;
        self.clear_action();
        self.focus = Some(false);
        self.details.scroll_to_top_of_item(0);
    }

    pub(super) fn cycle_section(&mut self, reverse: bool) {
        let index = self.section as usize;
        let len = Section::ALL.len();
        self.section(Section::ALL[(index + if reverse { len - 1 } else { 1 }) % len]);
    }

    pub(super) fn clear_action(&mut self) {
        self.action = None;
        self.anchor = None;
    }

    pub(super) fn example(&self) -> Option<Content> {
        let data = self.active()?;
        if !data.templates.is_empty() {
            Some(Content::Template(0))
        } else if !data.snippets.is_empty() {
            Some(Content::Snippet(0))
        } else if !data.prompts.is_empty() {
            Some(Content::Prompt(0))
        } else {
            None
        }
    }

    pub(super) fn actions(&self) -> Vec<Action> {
        let mut actions = vec![];
        if self.worker.cancel.is_some() {
            actions.push(Action::Cancel);
        }
        if let Some(notice) = &self.worker.notice {
            if notice.retry.is_some() {
                actions.push(Action::Retry);
            }
            actions.push(Action::Dismiss);
        }
        if !self.catalog.rows.is_empty() {
            if self.worker.idle() {
                actions.extend(
                    self.catalog
                        .item()
                        .changes
                        .iter()
                        .copied()
                        .map(Action::Change),
                );
            }
            if let Some(listing) = self.catalog.listing() {
                match self.section {
                    Section::Overview => {
                        actions.push(Action::Contents);
                        if let Some(c) = self.example() {
                            actions.extend([Action::Copy(c), Action::Open(c)]);
                        }
                    }
                    Section::Contents if self.active().is_some() => {
                        for content in Content::all(listing) {
                            actions.extend([Action::Copy(content), Action::Open(content)]);
                        }
                    }
                    _ => {}
                }
                actions.push(Action::CopyDigest);
            }
            actions.extend([Action::Source, Action::Contribute, Action::Suggest]);
        }
        actions
    }

    pub(super) fn cycle_action(&mut self, reverse: bool) {
        let actions = self.actions();
        let len = actions.len();
        if len == 0 {
            return;
        }
        let index = actions.iter().position(|a| Some(*a) == self.action);
        let next = match (index, reverse) {
            (None, false) => 0,
            (None, true) => len - 1,
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
        };
        self.action = Some(actions[next]);
        self.anchor = Some(ScrollAnchor::for_handle(self.details.clone()));
        self.focus = Some(false);
        self.heading = None;
    }
}

impl ForgeShell {
    fn extension_copy(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(value));
        let ext = &mut self.ui.extensions;
        ext.copied = true;
        ext.copy_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |s, cx| {
                s.ui.extensions.copied = false;
                cx.notify();
            });
        }));
    }

    pub(super) fn extension_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let ext = &mut self.ui.extensions;
        ext.focus = Some(false);
        if ext.action != Some(action)
            || !matches!(
                action,
                Action::Copy(_)
                    | Action::CopyDigest
                    | Action::Source
                    | Action::Contribute
                    | Action::Suggest
            )
        {
            ext.clear_action();
        }
        let model = &ext.catalog;
        match action {
            Action::Change(change) => {
                if !ext.worker.idle() || !model.item().changes.contains(&change) {
                    return;
                }
                if matches!(change, Change::Enable | Change::Disable) {
                    let id = model.item().id.clone();
                    self.extension_operation(Operation::Change(id, change), cx);
                } else {
                    ext.show_menu(Menu::Confirm(change));
                }
            }
            Action::Open(content) | Action::Copy(content) => {
                let Some(data) = ext.active() else { return };
                let Some(body) = content.body(data) else {
                    return;
                };
                if matches!(action, Action::Copy(_)) {
                    let value = body.to_owned();
                    self.extension_copy(value, cx);
                } else if matches!(content, Content::Prompt(_)) {
                    let draft = body.to_owned();
                    self.setup_chats(View::Ai);
                    self.ui.assistant_draft(&draft);
                    self.run_command("env.ai", cx);
                } else {
                    let name = match content {
                        Content::Snippet(i) => snippet_filename(&data.snippets[i]),
                        Content::Template(i) => data.templates[i].name.clone(),
                        Content::Prompt(_) => unreachable!(),
                    };
                    self.workspace.add_template(&name, body);
                    self.ui.jump = None;
                    self.run_command("env.editor", cx);
                }
            }
            Action::Source | Action::Contribute | Action::Suggest => {
                cx.open_url(&action.url(model.listing()))
            }
            Action::CopyId | Action::CopyListing | Action::CopyDigest => {
                let Some(listing) = model.listing() else {
                    let id = model.item().id.clone();
                    self.extension_copy(id, cx);
                    return;
                };
                let m = &listing.metadata;
                let value = match action {
                    Action::CopyListing => format!(
                        "{} v{} · {}\n{}\n{}",
                        m.name,
                        m.version,
                        m.author,
                        m.description,
                        Action::Source.url(Some(listing))
                    ),
                    Action::CopyDigest => listing.sha256.clone(),
                    _ => m.id.clone(),
                };
                self.extension_copy(value, cx);
            }
            Action::Contents => ext.section(Section::Contents),
            Action::Refresh => self.extension_operation(Operation::Refresh, cx),
            Action::Reload => self.extension_operation(Operation::Reload, cx),
            Action::Cancel => ext.worker.cancel(),
            Action::Dismiss => ext.worker.notice = None,
            Action::Retry => {
                if let Some(op) = ext
                    .worker
                    .notice
                    .as_ref()
                    .and_then(|notice| notice.retry.clone())
                {
                    if let Operation::Change(id, change) = op {
                        if let Some(i) = ext
                            .catalog
                            .snapshot
                            .items
                            .iter()
                            .position(|item| item.id == id)
                        {
                            ext.catalog.select(ext.catalog.snapshot.items[i].group(), i);
                            ext.catalog.reveal();
                            ext.show_selected();
                            self.extension_action(Action::Change(change), cx);
                        }
                    } else {
                        self.extension_operation(op, cx);
                    }
                }
            }
        }
    }
}
