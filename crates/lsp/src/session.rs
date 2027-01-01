//! One connection: the handshake, document sync and incoming events.
use crate::{
    Change, Diagnostic, Event, Features, Severity, Spec,
    client::{Client, Incoming},
    position::{Columns, Encoding},
    query::{Ask, Context},
    uri,
};
use lsp_types::{
    ClientCapabilities, ClientInfo, DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
    DocumentDiagnosticParams, DocumentDiagnosticReport, DocumentDiagnosticReportResult,
    FileChangeType, FileEvent, InitializeParams, InitializedParams, NumberOrString, OneOf,
    ProgressParams, ProgressParamsValue, PublishDiagnosticsParams, Range,
    SemanticTokensFullOptions, SemanticTokensServerCapabilities, ServerCapabilities,
    TextDocumentContentChangeEvent, TextDocumentIdentifier, TextDocumentItem, Uri,
    VersionedTextDocumentIdentifier, WorkDoneProgress, WorkspaceFolder,
    notification::{
        DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument, DidOpenTextDocument,
        DidSaveTextDocument, Exit, Initialized, Notification as _, Progress, PublishDiagnostics,
    },
    request::{DocumentDiagnosticRequest, Initialize, Shutdown},
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    task::JoinSet,
    time::{Instant, sleep_until, timeout},
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);
/// Part of the progress token that rust-analyzer uses while Cargo runs.
const CHECK: &str = "flycheck";
/// How long after a check its last results can still arrive.
const SETTLE: Duration = Duration::from_millis(300);
/// How long a check can take to start after a save.
const START: Duration = Duration::from_millis(700);
/// How long the text has to stay the same before asking for its problems.
const PULL: Duration = Duration::from_millis(250);
/// Closed files to ask about again after one check.
const MAX_REPEATED: usize = 100;
const MAX_ITEMS: usize = 1000;
const MAX_MESSAGE: usize = 4096;
const MAX_FILE: u64 = 8 * 1024 * 1024;

pub(crate) enum Command {
    /// Opens a document or replaces its text.
    Update(PathBuf, &'static str, Arc<str>),
    /// The file on disk changed. It doesn't have to be open.
    Saved(PathBuf),
    Changed(Vec<(PathBuf, Change)>),
    Close(PathBuf),
    Ask(Ask),
}

/// Copies share the text, so that questions can have one.
#[derive(Clone, Default)]
struct Document {
    version: i32,
    language: &'static str,
    text: Arc<str>,
    /// As the server sent them, to remind it when it's asked for fixes.
    problems: Arc<[lsp_types::Diagnostic]>,
    /// The version that the server was told to open.
    opened: i32,
    /// The latest version with results since then.
    seen: i32,
}

impl Document {
    /// Whether these results are at least as recent as the previous ones.
    /// Those without a version describe the file before it was opened.
    fn accepts(&mut self, version: Option<i32>) -> bool {
        let stale = version.is_some_and(|v| v < self.opened) || version.unwrap_or(0) < self.seen;
        if !stale {
            self.seen = version.unwrap_or(0);
        }
        !stale
    }
}

/// The editor's open files. They outlive a connection, so that a restarted
/// server gets the current text.
#[derive(Clone, Default)]
pub(crate) struct Documents(BTreeMap<PathBuf, Document>);

impl Documents {
    pub fn apply(&mut self, command: Command) {
        match command {
            Command::Update(path, language, text) => {
                let document = self.0.entry(path).or_default();
                document.version += 1;
                document.language = language;
                document.text = text;
            }
            Command::Close(path) => {
                self.0.remove(&path);
            }
            // Dropping a question answers it.
            Command::Saved(_) | Command::Changed(_) | Command::Ask(_) => {}
        }
    }

    pub fn text(&self, path: &Path) -> Option<Arc<str>> {
        self.0.get(path).map(|document| document.text.clone())
    }

    pub fn problems(&self, path: &Path, range: Range) -> Vec<lsp_types::Diagnostic> {
        let known = self.0.get(path).map(|document| &document.problems[..]);
        let touches = |item: &&lsp_types::Diagnostic| {
            item.range.start <= range.end && range.start <= item.range.end
        };
        known
            .unwrap_or_default()
            .iter()
            .filter(touches)
            .cloned()
            .collect()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// The host dropped its handle.
    Stopped,
    /// The connection failed, before or after the handshake.
    Lost { ready: bool, reason: Option<String> },
}

#[derive(Deserialize)]
struct ServerStatus {
    health: String,
    quiescent: bool,
    message: Option<String>,
}

fn capabilities(spec: &Spec) -> ClientCapabilities {
    let mut all = json!({
        "general": {"positionEncodings": Encoding::offered()},
        "window": {"workDoneProgress": true},
        "workspace": {
            "applyEdit": true,
            "configuration": true,
            "workspaceEdit": {"documentChanges": true},
            "executeCommand": {},
            "didChangeWatchedFiles": {"dynamicRegistration": spec.watched},
            "inlayHint": {"refreshSupport": true},
            "semanticTokens": {"refreshSupport": true},
        },
        "textDocument": {
            "synchronization": {"didSave": true},
            "publishDiagnostics": {
                "relatedInformation": true, "versionSupport": true, "dataSupport": true,
            },
            "hover": {"contentFormat": ["markdown", "plaintext"]},
            "definition": {"linkSupport": true},
            "references": {},
            "rename": {"prepareSupport": true},
            "inlayHint": {},
            "formatting": {},
            "completion": {
                "contextSupport": true,
                "completionItem": {
                    "snippetSupport": true,
                    "deprecatedSupport": true,
                    "labelDetailsSupport": true,
                    "documentationFormat": ["markdown", "plaintext"],
                    "resolveSupport": {"properties": ["additionalTextEdits"]},
                },
            },
            "codeAction": {
                "isPreferredSupport": true,
                "disabledSupport": true,
                "dataSupport": true,
                "resolveSupport": {"properties": ["edit"]},
                "codeActionLiteralSupport": {"codeActionKind": {"valueSet": [
                    "quickfix", "refactor", "refactor.extract", "refactor.inline",
                    "refactor.rewrite", "source", "source.organizeImports",
                ]}},
            },
            "semanticTokens": {
                "requests": {"full": true},
                "formats": ["relative"],
                "tokenModifiers": [],
                "tokenTypes": [
                    "namespace", "type", "class", "enum", "interface", "struct", "typeParameter",
                    "parameter", "variable", "property", "enumMember", "function", "method",
                    "macro", "keyword", "comment", "string", "number", "operator",
                ],
            },
        },
        // rust-analyzer reports manifest errors and "finished loading" here.
        "experimental": {"serverStatusNotification": true},
    });
    // rust-analyzer stops sending problems to a client that asks for them,
    // and then they're missing the compiler's.
    if spec.pull {
        all["textDocument"]["diagnostic"] = json!({});
        all["workspace"]["diagnostics"] = json!({"refreshSupport": true});
    }
    serde_json::from_value(all).expect("valid client capabilities")
}

fn features(server: &ServerCapabilities) -> Features {
    /// Most of them are either a flag or an object with options.
    fn on<T>(provider: &Option<OneOf<bool, T>>) -> bool {
        !matches!(provider, None | Some(OneOf::Left(false)))
    }
    let completion = server.completion_provider.as_ref();
    let full = match &server.semantic_tokens_provider {
        Some(SemanticTokensServerCapabilities::SemanticTokensOptions(o)) => &o.full,
        Some(SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(o)) => {
            &o.semantic_tokens_options.full
        }
        None => &None,
    };
    Features {
        hover: !matches!(
            server.hover_provider,
            None | Some(lsp_types::HoverProviderCapability::Simple(false))
        ),
        definition: on(&server.definition_provider),
        references: on(&server.references_provider),
        rename: on(&server.rename_provider),
        actions: !matches!(
            server.code_action_provider,
            None | Some(lsp_types::CodeActionProviderCapability::Simple(false))
        ),
        hints: on(&server.inlay_hint_provider),
        colors: !matches!(full, None | Some(SemanticTokensFullOptions::Bool(false))),
        format: on(&server.document_formatting_provider),
        completion: completion.map(|options| {
            let triggers = options.trigger_characters.iter().flatten();
            triggers.filter_map(|text| text.chars().next()).collect()
        }),
    }
}

/// gopls describes its whole build as JSON.
pub(crate) fn plain(version: String) -> String {
    let build = serde_json::from_str::<serde_json::Value>(&version).ok();
    let found = build.as_ref().and_then(|build| build["Version"].as_str());
    found.map(Into::into).unwrap_or(version)
}

fn shorten(mut text: String, limit: usize) -> String {
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
        text.push('…');
    }
    text
}

/// Runs until the host stops or the connection ends. `events` closing is not
/// an error: the host may only care about shutting down cleanly.
pub(crate) async fn run(
    reader: impl AsyncRead + Send + Unpin + 'static,
    writer: impl AsyncWrite + Send + Unpin + 'static,
    spec: &Spec,
    documents: &mut Documents,
    commands: &mut UnboundedReceiver<Command>,
    events: &UnboundedSender<Event>,
) -> End {
    let lost = |ready, reason: Option<&str>| End::Lost {
        ready,
        reason: reason.map(Into::into),
    };
    let Some(root) = uri::from_path(&spec.root) else {
        return lost(
            false,
            Some("Language servers need a local folder with a Unicode path."),
        );
    };
    let (client, mut incoming, _streams) = Client::new(reader, writer, spec.settings.clone());
    let name = spec.root.file_name().unwrap_or(spec.root.as_os_str());
    #[allow(deprecated)] // Older servers only read root_uri.
    let params = InitializeParams {
        process_id: Some(std::process::id()),
        root_uri: Some(root.clone()),
        workspace_folders: Some(vec![WorkspaceFolder {
            uri: root,
            name: name.to_string_lossy().into_owned(),
        }]),
        initialization_options: Some(spec.options.clone()),
        capabilities: capabilities(spec),
        client_info: Some(ClientInfo {
            name: "Wrenna".into(),
            version: Some(env!("CARGO_PKG_VERSION").into()),
        }),
        ..Default::default()
    };
    let handshake = timeout(HANDSHAKE_TIMEOUT, client.request::<Initialize>(params));
    tokio::pin!(handshake);
    let server = loop {
        tokio::select! {
            result = &mut handshake => match result {
                Ok(Ok(server)) => break server,
                Ok(Err(crate::Error::Closed)) => return lost(false, None),
                Ok(Err(error)) => return lost(false, Some(&error.to_string())),
                Err(_) => return lost(false, Some("The language server didn't respond.")),
            },
            // Nothing can be sent yet. Remember it for the first sync.
            command = commands.recv() => match command {
                Some(command) => documents.apply(command),
                None => return End::Stopped,
            },
        }
    };
    let mut session = Session {
        client: &client,
        spec,
        root: spec.root.as_path().into(),
        encoding: Encoding::chosen(server.capabilities.position_encoding.as_ref()),
        pulls: spec.pull && server.capabilities.diagnostic_provider.is_some(),
        server: Arc::new(server.capabilities),
        pull: None,
        events,
        work: Vec::new(),
        label: None,
        batches: BTreeMap::new(),
        settle: None,
        checks: false,
        unchecked: None,
    };
    client.notify::<Initialized>(InitializedParams {});
    for (path, document) in &mut documents.0 {
        session.open(path, document);
    }
    session.emit(Event::Ready {
        version: server.server_info.and_then(|info| info.version).map(plain),
        features: features(&session.server),
    });
    // They end with the connection, which answers every open question.
    let mut questions = JoinSet::new();
    let mut pulled = JoinSet::new();
    loop {
        while questions.try_join_next().is_some() {}
        let pull = session.pull;
        let settle = session.settle;
        let unchecked = session.unchecked.as_ref().map(|(_, at)| *at);
        tokio::select! {
            () = sleep_until(settle.unwrap_or_else(Instant::now)),
                if settle.is_some() => session.repeat(documents).await,
            () = sleep_until(unchecked.unwrap_or_else(Instant::now)),
                if unchecked.is_some() => {
                    // rust-analyzer forgets to start a check when it notices
                    // a change on disk at the same time. Once is enough.
                    if let Some((path, _)) = session.unchecked.take() {
                        session.saved(&path);
                    }
                }
            () = sleep_until(pull.unwrap_or_else(Instant::now)),
                if pull.is_some() => {
                    pulled = session.ask_for_problems(documents);
                }
            Some(answer) = pulled.join_next() => {
                if let Ok(Some((path, version, items))) = answer {
                    session.publish(path, Some(version), items, documents).await;
                }
            }
            command = commands.recv() => {
                let Some(command) = command else {
                    let _ = timeout(SHUTDOWN_TIMEOUT, client.request::<Shutdown>(())).await;
                    client.notify::<Exit>(());
                    let _ = timeout(SHUTDOWN_TIMEOUT, client.flush()).await;
                    return End::Stopped;
                };
                if let Command::Ask(ask) = command {
                    questions.spawn(ask(session.context(documents)));
                } else {
                    session.sync(command, documents);
                }
            }
            message = incoming.recv() => {
                let Some(message) = message else {
                    return lost(true, None);
                };
                session.receive(message, documents).await;
            }
        }
        // The writer can fail while the server's output is still open.
        if client.is_closed() && incoming.is_empty() {
            return lost(true, None);
        }
    }
}

struct Session<'a> {
    client: &'a Client,
    spec: &'a Spec,
    root: Arc<Path>,
    server: Arc<ServerCapabilities>,
    encoding: Encoding,
    /// Whether problems have to be asked for, and when to do that next.
    pulls: bool,
    pull: Option<Instant>,
    events: &'a UnboundedSender<Event>,
    /// Oldest first. The newest task describes what is happening now.
    work: Vec<(NumberOrString, String)>,
    label: Option<String>,
    /// How many results each file got since the current check began.
    batches: BTreeMap<PathBuf, usize>,
    /// When the results of the last check should be complete.
    settle: Option<Instant>,
    /// The server has run a check before, so a save should start another.
    checks: bool,
    /// The last saved file, and when to give up on its check starting.
    unchecked: Option<(PathBuf, Instant)>,
}

fn is_check((token, _): &(NumberOrString, String)) -> bool {
    matches!(token, NumberOrString::String(token) if token.contains(CHECK))
}

impl Session<'_> {
    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn uri(&self, path: &Path) -> Option<Uri> {
        uri::from_path(&self.spec.root.join(path))
    }

    fn context(&self, documents: &Documents) -> Context {
        Context {
            client: self.client.clone(),
            server: self.server.clone(),
            encoding: self.encoding,
            root: self.root.clone(),
            documents: documents.clone(),
        }
    }

    fn open(&mut self, path: &Path, document: &mut Document) {
        document.opened = document.version;
        document.seen = 0;
        self.pull_soon();
        if let Some(uri) = self.uri(path) {
            self.client
                .notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
                    text_document: TextDocumentItem {
                        uri,
                        language_id: document.language.into(),
                        version: document.version,
                        text: document.text.as_ref().into(),
                    },
                });
        }
    }

    fn pull_soon(&mut self) {
        if self.pulls {
            self.pull = Some(Instant::now() + PULL);
        }
    }

    /// A change in one file can cause or solve problems in the others. The
    /// previous questions are cancelled when the result replaces them.
    fn ask_for_problems(
        &mut self,
        documents: &Documents,
    ) -> JoinSet<Option<(PathBuf, i32, Vec<lsp_types::Diagnostic>)>> {
        self.pull = None;
        let mut pulled = JoinSet::new();
        for (path, document) in &documents.0 {
            let Some(uri) = self.uri(path) else {
                continue;
            };
            let (client, path, version) = (self.client.clone(), path.clone(), document.version);
            pulled.spawn(async move {
                let params = DocumentDiagnosticParams {
                    text_document: TextDocumentIdentifier { uri },
                    identifier: None,
                    previous_result_id: None,
                    work_done_progress_params: Default::default(),
                    partial_result_params: Default::default(),
                };
                match client.request::<DocumentDiagnosticRequest>(params).await {
                    Ok(DocumentDiagnosticReportResult::Report(DocumentDiagnosticReport::Full(
                        report,
                    ))) => Some((path, version, report.full_document_diagnostic_report.items)),
                    // Not the same as a file without problems.
                    Ok(_) => None,
                    Err(error) => {
                        tracing::warn!(%error, "The language server did not check a file");
                        None
                    }
                }
            });
        }
        pulled
    }

    fn sync(&mut self, command: Command, documents: &mut Documents) {
        let path = match &command {
            Command::Update(path, ..) | Command::Saved(path) | Command::Close(path) => path.clone(),
            Command::Changed(files) => return self.changed(files),
            Command::Ask(_) => return,
        };
        let Some(uri) = self.uri(&path) else {
            return;
        };
        let was_open = documents.0.contains_key(&path);
        let saved = matches!(command, Command::Saved(_));
        documents.apply(command);
        match documents.0.get_mut(&path) {
            _ if saved => {
                self.saved(&path);
                if self.checks {
                    self.unchecked = Some((path, Instant::now() + START));
                }
            }
            // A change without a range replaces the whole text. Servers that
            // ask for incremental sync have to accept it too.
            Some(document) if was_open => {
                self.pull_soon();
                self.client
                    .notify::<DidChangeTextDocument>(DidChangeTextDocumentParams {
                        text_document: VersionedTextDocumentIdentifier {
                            uri,
                            version: document.version,
                        },
                        content_changes: vec![TextDocumentContentChangeEvent {
                            range: None,
                            range_length: None,
                            text: document.text.as_ref().into(),
                        }],
                    })
            }
            Some(document) => self.open(&path, document),
            None if was_open => self.close(&path),
            None => {}
        }
    }

    fn changed(&mut self, files: &[(PathBuf, Change)]) {
        let changes: Vec<_> = files
            .iter()
            .filter_map(|(path, change)| {
                let kind = match change {
                    Change::Created => FileChangeType::CREATED,
                    Change::Changed => FileChangeType::CHANGED,
                    Change::Deleted => FileChangeType::DELETED,
                };
                Some(FileEvent::new(self.uri(path)?, kind))
            })
            .collect();
        if !changes.is_empty() {
            self.client
                .notify::<DidChangeWatchedFiles>(DidChangeWatchedFilesParams { changes });
            self.pull_soon();
        }
    }

    fn saved(&self, path: &Path) {
        if let Some(uri) = self.uri(path) {
            self.client
                .notify::<DidSaveTextDocument>(DidSaveTextDocumentParams {
                    text_document: TextDocumentIdentifier { uri },
                    text: None,
                });
        }
    }

    fn close(&self, path: &Path) {
        if let Some(uri) = self.uri(path) {
            self.client
                .notify::<DidCloseTextDocument>(DidCloseTextDocumentParams {
                    text_document: TextDocumentIdentifier { uri },
                });
        }
    }

    /// rust-analyzer sends the results of a check in growing batches, and can
    /// send them out of order. An incomplete batch that arrives last would
    /// stay until the next check. Closing a file makes it send everything it
    /// knows about that file once more.
    async fn repeat(&mut self, documents: &mut Documents) {
        self.settle = None;
        let mut closed = 0;
        for (path, count) in std::mem::take(&mut self.batches) {
            if count < 2 {
                continue;
            }
            if let Some(document) = documents.0.get_mut(&path) {
                self.close(&path);
                document.version += 1;
                self.open(&path, document);
            } else if closed < MAX_REPEATED
                && path.extension().is_some_and(|e| e == "rs")
                && let Some(text) = read(&self.spec.root.join(&path)).await
            {
                closed += 1;
                let mut document = Document {
                    version: 1,
                    language: "rust",
                    text: text.into(),
                    ..Default::default()
                };
                self.open(&path, &mut document);
                self.close(&path);
            }
        }
    }

    async fn receive(&mut self, message: Incoming, documents: &mut Documents) {
        let Incoming { method, params } = message;
        match method.as_str() {
            PublishDiagnostics::METHOD => {
                if let Ok(params) = serde_json::from_value::<PublishDiagnosticsParams>(params)
                    && let Some(path) = uri::relative(&params.uri, &self.root)
                {
                    *self.batches.entry(path.clone()).or_default() += 1;
                    self.publish(path, params.version, params.diagnostics, documents)
                        .await;
                }
            }
            "workspace/diagnostic/refresh" => self.pull_soon(),
            "workspace/inlayHint/refresh" | "workspace/semanticTokens/refresh" => {
                self.emit(Event::Stale);
            }
            Progress::METHOD => {
                if let Ok(params) = serde_json::from_value(params) {
                    self.progress(params);
                }
            }
            "experimental/serverStatus" => {
                if let Ok(status) = serde_json::from_value::<ServerStatus>(params) {
                    self.emit(Event::Health {
                        ok: status.health != "error",
                        settled: status.quiescent,
                        message: status.message.map(|text| shorten(text, MAX_MESSAGE)),
                    });
                }
            }
            _ => {}
        }
    }

    async fn publish(
        &self,
        path: PathBuf,
        version: Option<i32>,
        mut items: Vec<lsp_types::Diagnostic>,
        documents: &mut Documents,
    ) {
        if let Some(document) = documents.0.get_mut(&path) {
            if !document.accepts(version) {
                return;
            }
            document.problems = items.as_slice().into();
        }
        // Hints mark things like inactive code. They aren't problems.
        items.retain(|item| item.severity != Some(lsp_types::DiagnosticSeverity::HINT));
        items.truncate(MAX_ITEMS);
        // Compiler errors can point at files that aren't open.
        let disk;
        let text = if items.is_empty() || self.encoding == Encoding::Characters {
            ""
        } else if let Some(document) = documents.0.get(&path) {
            &*document.text
        } else {
            disk = read(&self.spec.root.join(&path)).await.unwrap_or_default();
            &disk
        };
        let columns = Columns::new(self.encoding, text);
        let mut items: Vec<_> = items
            .into_iter()
            .map(|item| Diagnostic {
                range: columns.range(item.range),
                severity: match item.severity {
                    Some(lsp_types::DiagnosticSeverity::WARNING) => Severity::Warning,
                    Some(lsp_types::DiagnosticSeverity::INFORMATION) => Severity::Info,
                    _ => Severity::Error,
                },
                message: shorten(item.message, MAX_MESSAGE),
                code: item.code.map(|code| match code {
                    NumberOrString::Number(n) => n.to_string(),
                    NumberOrString::String(s) => s,
                }),
                source: item.source,
            })
            .collect();
        items.sort_by_key(|item| (item.range.start, item.range.end, item.severity));
        self.emit(Event::Diagnostics { path, items });
    }

    fn progress(&mut self, params: ProgressParams) {
        let ProgressParamsValue::WorkDone(progress) = params.value;
        let index = self
            .work
            .iter()
            .position(|(token, _)| *token == params.token);
        let describe = |title: &str, percentage: Option<u32>| match percentage {
            Some(n) if n > 0 => format!("{title} {}%", n.min(100)),
            _ => title.to_owned(),
        };
        let mut percentage = None;
        match (progress, index) {
            (WorkDoneProgress::Begin(begin), None) => {
                percentage = begin.percentage;
                let work = (params.token, shorten(begin.title, 80));
                if is_check(&work) {
                    self.checks = true;
                    self.unchecked = None;
                    if self.settle.take().is_none() && !self.work.iter().any(is_check) {
                        self.batches.clear();
                    }
                }
                self.work.push(work);
            }
            (WorkDoneProgress::Report(report), Some(i)) if i + 1 == self.work.len() => {
                percentage = report.percentage;
            }
            (WorkDoneProgress::End(_), Some(i)) => {
                let ended = self.work.remove(i);
                if is_check(&ended) && !self.work.iter().any(is_check) {
                    self.settle = Some(Instant::now() + SETTLE);
                }
            }
            _ => return,
        }
        let label = self
            .work
            .last()
            .map(|(_, title)| describe(title, percentage));
        if label != self.label {
            self.label.clone_from(&label);
            self.emit(Event::Working(label));
        }
    }
}

pub(crate) async fn read(path: &Path) -> Option<String> {
    let info = tokio::fs::metadata(path).await.ok()?;
    if !info.is_file() || info.len() > MAX_FILE {
        return None;
    }
    tokio::fs::read_to_string(path).await.ok()
}
