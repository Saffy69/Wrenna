//! Questions about an open file. Each one runs as its own task next to the
//! document sync, and dropping the returned future cancels it on the server.
use crate::{
    Completions, Error, FileEdit, Hue, Reference, Result, Server,
    client::Client,
    position::{Columns, Encoding},
    session::{self, Command, Documents},
    uri,
};
use lsp_types::{
    CodeAction, CodeActionContext, CodeActionOrCommand, CodeActionParams, CompletionContext,
    CompletionItem, CompletionParams, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, DocumentChanges, DocumentFormattingParams, FormattingOptions,
    GotoDefinitionParams, GotoDefinitionResponse, Hover, HoverParams, InlayHint, InlayHintParams,
    Location, LocationLink, OneOf, Position, PrepareRenameResponse, Range, ReferenceContext,
    ReferenceParams, RenameParams, SemanticTokensParams, SemanticTokensResult,
    SemanticTokensServerCapabilities, ServerCapabilities, TextDocumentIdentifier,
    TextDocumentPositionParams, TextEdit, Uri, WorkspaceEdit, request,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    task::{self, Poll},
};
use tokio::sync::oneshot;

/// More results than anyone reads, and each one needs a line of its file.
const MAX_REFERENCES: usize = 1000;

type Work = Pin<Box<dyn Future<Output = ()> + Send>>;
pub(crate) type Ask = Box<dyn FnOnce(Context) -> Work + Send>;

/// Everything a question needs, as of the moment the server was up to date
/// with every edit that the host had sent.
pub(crate) struct Context {
    pub client: Client,
    pub server: Arc<ServerCapabilities>,
    pub encoding: Encoding,
    pub root: Arc<Path>,
    pub documents: Documents,
}

/// One file with what it takes to translate its columns.
struct File {
    uri: Uri,
    encoding: Encoding,
    text: Arc<str>,
}

impl File {
    fn columns(&self) -> Columns<'_> {
        Columns::new(self.encoding, &self.text)
    }

    fn at(&self, position: Position) -> TextDocumentPositionParams {
        TextDocumentPositionParams {
            text_document: self.id(),
            position: self.columns().encode(position),
        }
    }

    fn id(&self) -> TextDocumentIdentifier {
        TextDocumentIdentifier {
            uri: self.uri.clone(),
        }
    }
}

impl Context {
    fn file(&self, path: &Path) -> Result<File> {
        Ok(File {
            uri: uri::from_path(&self.root.join(path)).ok_or(Error::Protocol)?,
            encoding: self.encoding,
            text: self.documents.text(path).ok_or(Error::Closed)?,
        })
    }

    /// The text of any file, from the editor if it's open there.
    async fn text(&self, path: &Path) -> Arc<str> {
        match self.documents.text(path) {
            Some(text) => text,
            None => session::read(&self.root.join(path))
                .await
                .unwrap_or_default()
                .into(),
        }
    }

    /// The same, or nothing if its columns don't need a translation.
    async fn columns_of(&self, path: &Path) -> Arc<str> {
        if self.encoding == Encoding::Characters {
            return "".into();
        }
        self.text(path).await
    }

    async fn hover(self, path: PathBuf, at: Position) -> Result<Option<Hover>> {
        let file = self.file(&path)?;
        let params = HoverParams {
            text_document_position_params: file.at(at),
            work_done_progress_params: Default::default(),
        };
        let hover = self.client.request::<request::HoverRequest>(params).await?;
        Ok(hover.map(|hover| Hover {
            range: hover.range.map(|range| file.columns().range(range)),
            ..hover
        }))
    }

    async fn definition(self, path: PathBuf, at: Position) -> Result<Vec<LocationLink>> {
        let file = self.file(&path)?;
        let params = GotoDefinitionParams {
            text_document_position_params: file.at(at),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        let found = self
            .client
            .request::<request::GotoDefinition>(params)
            .await?;
        let plain = |location: Location| LocationLink {
            origin_selection_range: None,
            target_uri: location.uri,
            target_range: location.range,
            target_selection_range: location.range,
        };
        let mut links: Vec<_> = match found {
            None => vec![],
            Some(GotoDefinitionResponse::Scalar(location)) => vec![plain(location)],
            Some(GotoDefinitionResponse::Array(all)) => all.into_iter().map(plain).collect(),
            Some(GotoDefinitionResponse::Link(links)) => links,
        };
        for link in &mut links {
            let text = match uri::locate(&link.target_uri, &self.root) {
                Some(target) => self.columns_of(&target).await,
                None => "".into(),
            };
            let columns = Columns::new(self.encoding, &text);
            link.target_range = columns.range(link.target_range);
            link.target_selection_range = columns.range(link.target_selection_range);
            link.origin_selection_range = link
                .origin_selection_range
                .map(|range| file.columns().range(range));
        }
        Ok(links)
    }

    /// Sorted by file and position, each with the line it's on.
    async fn references(self, path: PathBuf, at: Position) -> Result<Vec<Reference>> {
        let params = ReferenceParams {
            text_document_position: self.file(&path)?.at(at),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: ReferenceContext {
                include_declaration: true,
            },
        };
        let found = self.client.request::<request::References>(params).await?;
        let mut files = BTreeMap::<PathBuf, Vec<Range>>::new();
        for location in found.unwrap_or_default() {
            if let Some(path) = uri::locate(&location.uri, &self.root) {
                files.entry(path).or_default().push(location.range);
            }
        }
        let mut all = Vec::new();
        for (path, mut ranges) in files {
            ranges.sort_by_key(|range| (range.start, range.end));
            ranges.dedup();
            let text = self.text(&path).await;
            let columns = Columns::new(self.encoding, &text);
            let mut lines = text.split('\n').enumerate();
            let mut line = lines.next();
            for range in ranges {
                while line.is_some_and(|(row, _)| row < range.start.line as usize) {
                    line = lines.next();
                }
                all.push(Reference {
                    path: path.clone(),
                    range: columns.range(range),
                    line: line.map_or("", |(_, text)| text.trim_end()).to_owned(),
                });
                if all.len() == MAX_REFERENCES {
                    return Ok(all);
                }
            }
        }
        Ok(all)
    }

    async fn completion(
        self,
        path: PathBuf,
        at: Position,
        trigger: Option<char>,
    ) -> Result<Completions> {
        let file = self.file(&path)?;
        let params = CompletionParams {
            text_document_position: file.at(at),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: Some(CompletionContext {
                trigger_kind: match trigger {
                    Some(_) => CompletionTriggerKind::TRIGGER_CHARACTER,
                    None => CompletionTriggerKind::INVOKED,
                },
                trigger_character: trigger.map(Into::into),
            }),
        };
        let (mut items, incomplete) =
            match self.client.request::<request::Completion>(params).await? {
                None => (vec![], false),
                Some(CompletionResponse::Array(items)) => (items, false),
                Some(CompletionResponse::List(list)) => (list.items, list.is_incomplete),
            };
        if self.encoding != Encoding::Characters {
            let columns = file.columns();
            for item in &mut items {
                match &mut item.text_edit {
                    Some(CompletionTextEdit::Edit(edit)) => edit.range = columns.range(edit.range),
                    Some(CompletionTextEdit::InsertAndReplace(edit)) => {
                        edit.insert = columns.range(edit.insert);
                        edit.replace = columns.range(edit.replace);
                    }
                    None => {}
                }
                for edit in item.additional_text_edits.iter_mut().flatten() {
                    edit.range = columns.range(edit.range);
                }
            }
        }
        Ok(Completions { items, incomplete })
    }

    /// What else has to change when this suggestion is accepted, such as an
    /// import. `path` has to be as the suggestion was made for.
    async fn resolve(self, path: PathBuf, mut item: CompletionItem) -> Result<Vec<TextEdit>> {
        let file = self.file(&path)?;
        // Its columns have been translated, and the server knows them anyway.
        item.text_edit = None;
        let item = self
            .client
            .request::<request::ResolveCompletionItem>(item)
            .await?;
        sorted(
            item.additional_text_edits.unwrap_or_default(),
            &file.text,
            self.encoding,
        )
    }

    /// What the name field starts with. `None` means the word at the cursor.
    async fn rename_target(self, path: PathBuf, at: Position) -> Result<Option<String>> {
        let prepares = matches!(
            &self.server.rename_provider,
            Some(OneOf::Right(options)) if options.prepare_provider == Some(true)
        );
        if !prepares {
            return Ok(None);
        }
        let file = self.file(&path)?;
        let found = self
            .client
            .request::<request::PrepareRenameRequest>(file.at(at))
            .await?;
        Ok(match found.ok_or(Error::NoName)? {
            PrepareRenameResponse::DefaultBehavior { .. } => None,
            PrepareRenameResponse::RangeWithPlaceholder { placeholder, .. } => Some(placeholder),
            PrepareRenameResponse::Range(range) => {
                let Range { start, end } = file.columns().range(range);
                let line = file.text.split('\n').nth(start.line as usize);
                let name: String = line
                    .unwrap_or_default()
                    .chars()
                    .take(end.character as usize)
                    .skip(start.character as usize)
                    .collect();
                (start.line == end.line && !name.is_empty()).then_some(name)
            }
        })
    }

    async fn rename(self, path: PathBuf, at: Position, name: String) -> Result<Vec<FileEdit>> {
        let params = RenameParams {
            text_document_position: self.file(&path)?.at(at),
            new_name: name,
            work_done_progress_params: Default::default(),
        };
        let edit = self.client.request::<request::Rename>(params).await?;
        self.edits(edit.ok_or(Error::NoName)?).await
    }

    /// Fixes for the problems in this range come first.
    async fn actions(self, path: PathBuf, range: Range) -> Result<Vec<CodeAction>> {
        let file = self.file(&path)?;
        let range = {
            let columns = file.columns();
            Range::new(columns.encode(range.start), columns.encode(range.end))
        };
        let params = CodeActionParams {
            text_document: file.id(),
            range,
            context: CodeActionContext {
                // Some servers only fix what they're reminded of.
                diagnostics: self.documents.problems(&path, range),
                only: None,
                trigger_kind: Some(lsp_types::CodeActionTriggerKind::INVOKED),
            },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        let found = self
            .client
            .request::<request::CodeActionRequest>(params)
            .await?;
        let mut actions: Vec<_> = found
            .unwrap_or_default()
            .into_iter()
            .map(|action| match action {
                CodeActionOrCommand::CodeAction(action) => action,
                CodeActionOrCommand::Command(command) => CodeAction {
                    title: command.title.clone(),
                    command: Some(command),
                    ..Default::default()
                },
            })
            .filter(|action| {
                let does_something = action.edit.is_some()
                    || action.data.is_some()
                    || action
                        .command
                        .as_ref()
                        .is_some_and(|c| self.runs(&c.command));
                action.disabled.is_none() && does_something
            })
            .collect();
        actions.sort_by_key(|action| {
            let fix = action.kind.as_ref().is_some_and(|kind| {
                kind.as_str() == "quickfix" || kind.as_str().starts_with("quickfix.")
            });
            (!fix, action.is_preferred != Some(true))
        });
        Ok(actions)
    }

    /// Servers also name commands that the editor is supposed to implement.
    fn runs(&self, command: &str) -> bool {
        let known = self.server.execute_command_provider.as_ref();
        known.is_some_and(|provider| provider.commands.iter().any(|name| name == command))
    }

    async fn perform(self, mut action: CodeAction) -> Result<Vec<FileEdit>> {
        if action.edit.is_none() && action.data.is_some() {
            action = self
                .client
                .request::<request::CodeActionResolveRequest>(action)
                .await?;
        }
        if let Some(edit) = action.edit {
            return self.edits(edit).await;
        }
        let Some(command) = action.command.filter(|c| self.runs(&c.command)) else {
            return Ok(vec![]);
        };
        // The command's own result says nothing. Its edits arrive as a request
        // from the server while it's running.
        let (result, edits) = self.client.execute(command).await;
        result?;
        let mut all = Vec::new();
        for edit in edits {
            all.extend(self.edits(edit).await?);
        }
        Ok(all)
    }

    /// Without the parts that Wrenna doesn't use, which are most of it.
    async fn hints(self, path: PathBuf) -> Result<Vec<InlayHint>> {
        let file = self.file(&path)?;
        let lines = file.text.split('\n').count() as u32;
        let params = InlayHintParams {
            work_done_progress_params: Default::default(),
            text_document: file.id(),
            range: Range::new(
                Position::default(),
                file.columns().encode(end_of(&file.text, lines)),
            ),
        };
        let hints = self
            .client
            .request::<request::InlayHintRequest>(params)
            .await?;
        let columns = file.columns();
        Ok(hints
            .unwrap_or_default()
            .into_iter()
            .map(|hint| InlayHint {
                position: columns.decode(hint.position),
                tooltip: None,
                text_edits: None,
                data: None,
                ..hint
            })
            .collect())
    }

    /// Only names, because the syntax tree gets everything else right.
    async fn colors(self, path: PathBuf) -> Result<Vec<(Range, Hue)>> {
        let legend = match &self.server.semantic_tokens_provider {
            Some(SemanticTokensServerCapabilities::SemanticTokensOptions(options)) => {
                &options.legend
            }
            Some(SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(options)) => {
                &options.semantic_tokens_options.legend
            }
            None => return Ok(vec![]),
        };
        let hues: Vec<_> = legend
            .token_types
            .iter()
            .map(|kind| Hue::of(kind.as_str()))
            .collect();
        let file = self.file(&path)?;
        let params = SemanticTokensParams {
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            text_document: file.id(),
        };
        let found = self
            .client
            .request::<request::SemanticTokensFullRequest>(params)
            .await?;
        let data = match found {
            Some(SemanticTokensResult::Tokens(tokens)) => tokens.data,
            Some(SemanticTokensResult::Partial(partial)) => partial.data,
            None => vec![],
        };
        let columns = file.columns();
        let mut start = Position::default();
        let mut colors = Vec::new();
        for token in data {
            if token.delta_line > 0 {
                start = Position::new(start.line + token.delta_line, 0);
            }
            start.character += token.delta_start;
            if let Some(Some(hue)) = hues.get(token.token_type as usize) {
                let end = Position::new(start.line, start.character + token.length);
                colors.push((columns.range(Range::new(start, end)), *hue));
            }
        }
        Ok(colors)
    }

    async fn format(self, path: PathBuf, options: FormattingOptions) -> Result<Vec<TextEdit>> {
        let file = self.file(&path)?;
        let params = DocumentFormattingParams {
            text_document: file.id(),
            options,
            work_done_progress_params: Default::default(),
        };
        let edits = self.client.request::<request::Formatting>(params).await?;
        sorted(edits.unwrap_or_default(), &file.text, self.encoding)
    }

    /// One entry per file, in the editor's columns and ordered by position.
    async fn edits(&self, edit: WorkspaceEdit) -> Result<Vec<FileEdit>> {
        let mut files = BTreeMap::<PathBuf, Vec<TextEdit>>::new();
        let mut add = |uri: &Uri, edits: Vec<TextEdit>| match uri::relative(uri, &self.root) {
            Some(path) => {
                files.entry(path).or_default().extend(edits);
                Ok(())
            }
            None => Err(Error::Unsupported(
                "This would change files outside the project.",
            )),
        };
        match edit.document_changes {
            // Newer servers send both, and this one is the complete one.
            Some(DocumentChanges::Edits(documents)) => {
                for document in documents {
                    add(&document.text_document.uri, plain(document.edits))?;
                }
            }
            Some(DocumentChanges::Operations(operations)) => {
                for operation in operations {
                    let lsp_types::DocumentChangeOperation::Edit(document) = operation else {
                        return Err(Error::Unsupported(
                            "This also creates, renames or deletes files, which has to be done by hand.",
                        ));
                    };
                    add(&document.text_document.uri, plain(document.edits))?;
                }
            }
            None => {
                for (uri, edits) in edit.changes.unwrap_or_default() {
                    add(&uri, edits)?;
                }
            }
        }
        let mut all = Vec::new();
        for (path, edits) in files {
            let text = self.columns_of(&path).await;
            let edits = sorted(edits, &text, self.encoding)?;
            if !edits.is_empty() {
                all.push(FileEdit { path, edits });
            }
        }
        Ok(all)
    }
}

fn plain(edits: Vec<OneOf<TextEdit, lsp_types::AnnotatedTextEdit>>) -> Vec<TextEdit> {
    edits
        .into_iter()
        .map(|edit| match edit {
            OneOf::Left(edit) => edit,
            OneOf::Right(annotated) => annotated.text_edit,
        })
        .collect()
}

fn end_of(text: &str, lines: u32) -> Position {
    let last = text.rsplit('\n').next().unwrap_or_default();
    Position::new(lines - 1, last.chars().count() as u32)
}

/// All of the edits describe the same text, so none of them may overlap.
fn sorted(mut edits: Vec<TextEdit>, text: &str, encoding: Encoding) -> Result<Vec<TextEdit>> {
    let columns = Columns::new(encoding, text);
    for edit in &mut edits {
        edit.range = columns.range(edit.range);
    }
    edits.retain(|edit| edit.range.start != edit.range.end || !edit.new_text.is_empty());
    // Insertions at one place keep the order that the server gave them.
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    edits.dedup();
    if edits
        .windows(2)
        .any(|pair| pair[0].range.end > pair[1].range.start)
    {
        return Err(Error::Protocol);
    }
    Ok(edits)
}

/// It describes the text as of the last [`Server::update`]. Dropping it tells
/// the server to stop.
#[must_use]
pub struct Answer<T>(oneshot::Receiver<Result<T>>);

impl<T> Future for Answer<T> {
    type Output = Result<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<Self::Output> {
        // A question is discarded if the server isn't ready for it.
        let answer = Pin::new(&mut self.0).poll(cx);
        answer.map(|received| received.unwrap_or(Err(Error::Closed)))
    }
}

impl Server {
    fn ask<T, F>(&self, work: impl FnOnce(Context) -> F + Send + 'static) -> Answer<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T>> + Send + 'static,
    {
        let (mut reply, answer) = oneshot::channel();
        self.send(Command::Ask(Box::new(move |context| {
            Box::pin(async move {
                let result = tokio::select! {
                    () = reply.closed() => return,
                    result = work(context) => result,
                };
                let _ = reply.send(result);
            })
        })));
        Answer(answer)
    }
}

macro_rules! questions {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $kind:ty),*) -> $answer:ty;)*) => {
        impl Server {$(
            $(#[$doc])*
            pub fn $name(&self, $($arg: $kind),*) -> Answer<$answer> {
                self.ask(move |context| context.$name($($arg),*))
            }
        )*}
    };
}

questions! {
    hover(path: PathBuf, at: Position) -> Option<Hover>;
    definition(path: PathBuf, at: Position) -> Vec<LocationLink>;
    /// Includes the declaration.
    references(path: PathBuf, at: Position) -> Vec<Reference>;
    /// `trigger` is the character that was just typed, if it's one of those
    /// that the server asked for.
    completion(path: PathBuf, at: Position, trigger: Option<char>) -> Completions;
    /// Further edits that belong to an accepted suggestion, such as an import.
    /// Ask before sending the text that contains it.
    resolve(path: PathBuf, item: CompletionItem) -> Vec<TextEdit>;
    /// The current name, or `None` to start with the word at the cursor.
    rename_target(path: PathBuf, at: Position) -> Option<String>;
    rename(path: PathBuf, at: Position, name: String) -> Vec<FileEdit>;
    actions(path: PathBuf, range: Range) -> Vec<CodeAction>;
    perform(action: CodeAction) -> Vec<FileEdit>;
    hints(path: PathBuf) -> Vec<InlayHint>;
    colors(path: PathBuf) -> Vec<(Range, Hue)>;
    format(path: PathBuf, options: FormattingOptions) -> Vec<TextEdit>;
}
