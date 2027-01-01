//! The protocol against an in-memory server that controls every reply.
use crate::{
    Answer, Change, Diagnostic, Error, Event, Features, FileEdit, Hue, Server, Severity, Spec,
    client::Client,
    session::{self, Command, Documents, End},
    wire,
};
use lsp_types::{
    Position, Range,
    request::{Request, Shutdown},
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use tokio::{
    io::{BufReader, DuplexStream, ReadHalf, WriteHalf, duplex, split},
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::JoinHandle,
    time::timeout,
};

struct Peer {
    reader: BufReader<ReadHalf<DuplexStream>>,
    writer: WriteHalf<DuplexStream>,
}

impl Peer {
    fn new(stream: DuplexStream) -> Self {
        let (reader, writer) = split(stream);
        Self {
            reader: BufReader::new(reader),
            writer,
        }
    }

    async fn read(&mut self) -> Value {
        let body = timeout(Duration::from_secs(5), wire::read(&mut self.reader)).await;
        serde_json::from_slice(&body.unwrap().unwrap().unwrap()).unwrap()
    }

    async fn write(&mut self, message: Value) {
        let body = message.to_string();
        wire::write(&mut self.writer, body.as_bytes())
            .await
            .unwrap();
    }

    async fn expect(&mut self, method: &str) -> Value {
        let mut message = self.read().await;
        assert_eq!(message["method"], method, "{message}");
        message["params"].take()
    }
}

enum Echo {}
impl Request for Echo {
    type Params = Value;
    type Result = Value;
    const METHOD: &'static str = "test/echo";
}

#[tokio::test]
async fn replies_match_their_request_in_any_order() {
    let (near, far) = duplex(4096);
    let (reader, writer) = split(near);
    let (client, _incoming, _tasks) = Client::new(reader, writer, Value::Null);
    let mut peer = Peer::new(far);
    let serve = async {
        let (a, b) = (peer.read().await, peer.read().await);
        for (id, answer) in [(&b["id"], &b["params"]), (&a["id"], &a["params"])] {
            // Unknown IDs, such as a late reply, change nothing.
            peer.write(json!({"id": 999, "result": 0})).await;
            peer.write(json!({"id": id, "result": answer})).await;
        }
        let c = peer.read().await;
        let error = json!({"code": -32803, "message": "Still loading"});
        peer.write(json!({"id": c["id"], "error": error})).await;
    };
    let (_, (a, b)) = tokio::join!(serve, async {
        let both = tokio::join!(
            client.request::<Echo>(json!("a")),
            client.request::<Echo>(json!("b"))
        );
        let error = client.request::<Echo>(json!("c")).await.unwrap_err();
        assert_eq!(error, Error::Server("Still loading".into()));
        both
    });
    assert_eq!((a.unwrap(), b.unwrap()), (json!("a"), json!("b")));
}

#[tokio::test]
async fn abandoned_requests_are_cancelled_and_a_closed_server_fails_the_rest() {
    let (near, far) = duplex(4096);
    let (reader, writer) = split(near);
    let (client, mut incoming, _tasks) = Client::new(reader, writer, Value::Null);
    let mut peer = Peer::new(far);
    let brief = Duration::from_millis(20);
    assert!(
        timeout(brief, client.request::<Echo>(json!(1)))
            .await
            .is_err()
    );
    let id = peer.read().await["id"].take();
    assert_eq!(peer.expect("$/cancelRequest").await, json!({"id": id}));
    // The server may answer anyway.
    peer.write(json!({"id": id, "result": 1})).await;

    let waiting = client.request::<Shutdown>(());
    let (result, ()) = tokio::join!(waiting, async {
        assert!(peer.read().await.get("params").is_none());
        drop(peer);
    });
    assert_eq!(result, Err(Error::Closed));
    assert!(client.is_closed());
    assert!(incoming.recv().await.is_none());
    assert_eq!(client.request::<Shutdown>(()).await, Err(Error::Closed));
}

struct Running {
    peer: Peer,
    commands: UnboundedSender<Command>,
    events: UnboundedReceiver<Event>,
    task: JoinHandle<End>,
    dir: tempfile::TempDir,
}

impl Running {
    /// Completes the handshake with the given position encoding.
    async fn start(encoding: Value, early: Vec<Command>) -> Self {
        let capabilities = json!({"positionEncoding": encoding});
        Self::start_with(capabilities, json!({}), early).await
    }

    /// A server that has a diagnostic provider is asked for problems.
    async fn start_with(capabilities: Value, settings: Value, early: Vec<Command>) -> Self {
        let pull = capabilities.get("diagnosticProvider").is_some();
        let dir = tempfile::tempdir().unwrap();
        let spec = Spec {
            program: PathBuf::new(),
            args: vec![],
            env: vec![],
            root: dir.path().canonicalize().unwrap(),
            options: json!({"check": 1}),
            settings,
            pull,
            watched: false,
            restart_delay: Duration::ZERO,
        };
        let (near, far) = duplex(1 << 16);
        let (commands, mut inbox) = unbounded_channel();
        let (outbox, events) = unbounded_channel();
        for command in early {
            commands.send(command).unwrap();
        }
        let task = tokio::spawn(async move {
            let (reader, writer) = split(near);
            let mut documents = Documents::default();
            session::run(reader, writer, &spec, &mut documents, &mut inbox, &outbox).await
        });
        let mut peer = Peer::new(far);
        let hello = peer.read().await;
        assert_eq!(hello["method"], "initialize");
        let params = &hello["params"];
        assert_eq!(params["initializationOptions"], json!({"check": 1}));
        assert_eq!(
            params["capabilities"]["general"]["positionEncodings"],
            json!(["utf-32", "utf-16"])
        );
        let asks = &params["capabilities"]["textDocument"]["diagnostic"];
        assert_eq!(asks.is_object(), pull);
        peer.write(json!({"id": hello["id"], "result": {"capabilities": capabilities}}))
            .await;
        peer.expect("initialized").await;
        Self {
            peer,
            commands,
            events,
            task,
            dir,
        }
    }

    fn uri(&self, path: &str) -> String {
        let root = self.dir.path().canonicalize().unwrap();
        crate::uri::from_path(&root.join(path)).unwrap().to_string()
    }

    fn server(&self) -> Server {
        Server {
            commands: self.commands.clone(),
        }
    }

    /// Checks the next request, answers it and returns what the host got.
    async fn answer<T>(
        &mut self,
        question: Answer<T>,
        method: &str,
        check: impl FnOnce(&Value),
        result: Value,
    ) -> Result<T, Error> {
        let request = self.peer.read().await;
        assert_eq!(request["method"], method, "{request}");
        check(&request["params"]);
        self.peer
            .write(json!({"id": request["id"], "result": result}))
            .await;
        timeout(Duration::from_secs(5), question).await.unwrap()
    }

    async fn publish(&mut self, uri: String, diagnostics: Value) {
        let params = json!({"uri": uri, "diagnostics": diagnostics});
        self.peer
            .write(json!({"method": "textDocument/publishDiagnostics", "params": params}))
            .await;
    }

    async fn check(&mut self, kind: &str) {
        let value = json!({"kind": kind, "title": "cargo check"});
        let params = json!({"token": "rust-analyzer/flycheck/0", "value": value});
        self.peer
            .write(json!({"method": "$/progress", "params": params}))
            .await;
    }

    async fn event(&mut self) -> Event {
        timeout(Duration::from_secs(5), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }
}

fn problem(line: u32, columns: (u32, u32), severity: u32, message: &str) -> Value {
    json!({
        "range": {"start": {"line": line, "character": columns.0},
                  "end": {"line": line, "character": columns.1}},
        "severity": severity, "message": message, "code": "E1", "source": "rustc",
    })
}

fn at(line: u32, start: u32, end: u32) -> Range {
    Range::new(Position::new(line, start), Position::new(line, end))
}

#[tokio::test]
async fn columns_are_converted_with_the_synced_text_or_the_file_on_disk() {
    let early = vec![
        Command::Update("open.rs".into(), "rust", "old".into()),
        Command::Update("open.rs".into(), "rust", "\n🦀🦀 x".into()),
    ];
    // Leaving the encoding out means UTF-16.
    let mut run = Running::start(Value::Null, early).await;
    let opened = run.peer.expect("textDocument/didOpen").await;
    assert_eq!(opened["textDocument"]["text"], "\n🦀🦀 x");
    let ready = Event::Ready {
        version: None,
        features: Default::default(),
    };
    assert_eq!(run.event().await, ready);
    std::fs::write(run.dir.path().join("disk.rs"), "é🦀 y").unwrap();

    let items = json!([
        problem(1, (5, 6), 2, "second"),
        problem(1, (0, 2), 1, "first"),
        problem(0, (0, 0), 4, "inactive code"),
    ]);
    run.publish(run.uri("open.rs"), items).await;
    let item = |range, severity, message: &str| Diagnostic {
        range,
        severity,
        message: message.into(),
        code: Some("E1".into()),
        source: Some("rustc".into()),
    };
    assert_eq!(
        run.event().await,
        Event::Diagnostics {
            path: "open.rs".into(),
            items: vec![
                item(at(1, 0, 1), Severity::Error, "first"),
                item(at(1, 3, 4), Severity::Warning, "second"),
            ],
        }
    );

    // Dependencies and the standard library aren't part of the project.
    run.publish("file:///usr/lib/other.rs".into(), json!([]))
        .await;
    run.publish(run.uri("disk.rs"), json!([problem(0, (4, 5), 3, "note")]))
        .await;
    assert_eq!(
        run.event().await,
        Event::Diagnostics {
            path: "disk.rs".into(),
            items: vec![item(at(0, 3, 4), Severity::Info, "note")],
        }
    );
}

#[tokio::test]
async fn server_requests_progress_and_status_are_handled() {
    let settings = json!({"python": {"analysis": {"mode": "off"}}});
    let capabilities = json!({"positionEncoding": "utf-32"});
    let mut run = Running::start_with(capabilities, settings, vec![]).await;
    run.event().await;
    for (method, params, result) in [
        (
            "workspace/configuration",
            json!({"items": [{}, {"section": "python.analysis"}, {"section": "pyright"}]}),
            json!([null, {"mode": "off"}, null]),
        ),
        // Nobody asked for any edits.
        (
            "workspace/applyEdit",
            json!({"edit": {"changes": {}}}),
            json!({"applied": false}),
        ),
        ("window/workDoneProgress/create", json!({}), Value::Null),
        ("client/registerCapability", json!({}), Value::Null),
    ] {
        run.peer
            .write(json!({"id": "s1", "method": method, "params": params}))
            .await;
        let reply = run.peer.read().await;
        assert_eq!(reply["id"], "s1");
        assert_eq!(reply["result"], result);
        assert!(reply.get("error").is_none());
    }
    run.peer
        .write(json!({"id": 7, "method": "other/ask"}))
        .await;
    assert_eq!(run.peer.read().await["error"]["code"], -32601);

    for (token, value) in [
        ("a", json!({"kind": "begin", "title": "Indexing"})),
        (
            "a",
            json!({"kind": "report", "percentage": 40, "message": "core"}),
        ),
        // Repeated reports with the same label aren't worth an event.
        (
            "a",
            json!({"kind": "report", "percentage": 40, "message": "std"}),
        ),
        ("b", json!({"kind": "begin", "title": "cargo check"})),
        ("a", json!({"kind": "end"})),
        ("b", json!({"kind": "end"})),
    ] {
        let params = json!({"token": token, "value": value});
        run.peer
            .write(json!({"method": "$/progress", "params": params}))
            .await;
    }
    for label in [
        Some("Indexing"),
        Some("Indexing 40%"),
        Some("cargo check"),
        None,
    ] {
        let label = label.map(Into::into);
        assert_eq!(run.event().await, Event::Working(label));
    }
    let status = json!({"health": "error", "quiescent": true, "message": "No manifest"});
    run.peer
        .write(json!({"method": "experimental/serverStatus", "params": status}))
        .await;
    assert_eq!(
        run.event().await,
        Event::Health {
            ok: false,
            settled: true,
            message: Some("No manifest".into())
        }
    );
}

#[tokio::test]
async fn files_with_several_batches_of_results_are_asked_about_again() {
    let early = vec![
        Command::Update("open.rs".into(), "rust", "text".into()),
        Command::Update("once.rs".into(), "rust", "text".into()),
    ];
    let mut run = Running::start(json!("utf-32"), early).await;
    run.event().await;
    for _ in 0..2 {
        run.peer.expect("textDocument/didOpen").await;
    }
    std::fs::write(run.dir.path().join("disk.rs"), "disk").unwrap();
    let publish = |run: &Running, path: &str, version: Option<i32>, count: u32| {
        let items: Vec<_> = (0..count).map(|i| problem(i, (0, 1), 2, "x")).collect();
        let params = json!({"uri": run.uri(path), "version": version, "diagnostics": items});
        json!({"method": "textDocument/publishDiagnostics", "params": params})
    };
    let progress = |kind: &str| {
        let value = json!({"kind": kind, "title": "cargo check"});
        let params = json!({"token": "rust-analyzer/flycheck/0", "value": value});
        json!({"method": "$/progress", "params": params})
    };
    let messages = [
        // Typing before the check doesn't count.
        publish(&run, "once.rs", Some(1), 0),
        progress("begin"),
        publish(&run, "once.rs", Some(1), 1),
        publish(&run, "open.rs", Some(1), 3),
        publish(&run, "disk.rs", None, 2),
        publish(&run, "disk.rs", None, 1),
        // Sent late, and incomplete.
        publish(&run, "open.rs", Some(1), 2),
        progress("end"),
    ];
    for message in messages {
        run.peer.write(message).await;
    }
    for (method, path, version) in [
        ("textDocument/didOpen", "disk.rs", Some(1)),
        ("textDocument/didClose", "disk.rs", None),
        ("textDocument/didClose", "open.rs", None),
        ("textDocument/didOpen", "open.rs", Some(2)),
    ] {
        let document = run.peer.expect(method).await["textDocument"].take();
        assert_eq!(document["uri"], run.uri(path));
        assert_eq!(document["version"].as_i64(), version);
    }
    // Results from before the file was opened again can't replace newer ones.
    for (version, count) in [
        (Some(1), 5),
        (None, 3),
        (Some(2), 4),
        (None, 6),
        (Some(1), 7),
        (Some(2), 8),
    ] {
        let message = publish(&run, "open.rs", version, count);
        run.peer.write(message).await;
    }
    let mut counts = vec![];
    while counts.last() != Some(&8) {
        if let Event::Diagnostics { path, items } = run.event().await
            && path == *"open.rs"
        {
            counts.push(items.len());
        }
    }
    assert_eq!(counts, [3, 2, 3, 4, 8]);

    // The next edit continues from the new version, and nothing else was sent.
    let edit = Command::Update("open.rs".into(), "rust", "more".into());
    run.commands.send(edit).unwrap();
    let changed = run.peer.expect("textDocument/didChange").await;
    assert_eq!(changed["textDocument"]["version"], 3);
}

#[tokio::test]
async fn a_save_is_repeated_once_if_no_check_starts() {
    let mut run = Running::start(json!("utf-32"), vec![]).await;
    run.event().await;
    for (known, checked) in [(false, false), (true, false), (true, true)] {
        run.commands.send(Command::Saved("a.rs".into())).unwrap();
        run.peer.expect("textDocument/didSave").await;
        if checked {
            run.check("begin").await;
        } else if known {
            let again = run.peer.expect("textDocument/didSave").await;
            assert_eq!(again["textDocument"]["uri"], run.uri("a.rs"));
        }
        // Nothing else arrives, however long it takes.
        let silence = timeout(Duration::from_millis(900), run.peer.read()).await;
        assert!(silence.is_err());
        if !known {
            // From here on it's a server that checks the project on a save.
            run.check("begin").await;
            run.check("end").await;
            for label in [Some("cargo check".into()), None] {
                assert_eq!(run.event().await, Event::Working(label));
            }
        }
    }
}

#[tokio::test]
async fn a_dropped_host_shuts_down_and_a_dropped_server_is_reported() {
    let mut run = Running::start(json!("utf-8"), vec![]).await;
    drop(run.commands);
    let shutdown = run.peer.read().await;
    assert_eq!(shutdown["method"], "shutdown");
    run.peer
        .write(json!({"id": shutdown["id"], "result": null}))
        .await;
    run.peer.expect("exit").await;
    assert_eq!(run.task.await.unwrap(), End::Stopped);

    let run = Running::start(json!("utf-8"), vec![]).await;
    drop(run.peer);
    let lost = End::Lost {
        ready: true,
        reason: None,
    };
    assert_eq!(run.task.await.unwrap(), lost);
}

/// One file with text whose columns differ between every encoding.
const TEXT: &str = "fn é(🦀: u8) {}\né(1);";

async fn asked(capabilities: Value) -> Running {
    let mut capabilities = capabilities;
    capabilities["positionEncoding"] = json!("utf-16");
    let early = vec![Command::Update("open.rs".into(), "rust", TEXT.into())];
    let mut run = Running::start_with(capabilities, json!({}), early).await;
    run.peer.expect("textDocument/didOpen").await;
    run.event().await;
    std::fs::write(run.dir.path().join("disk.rs"), "// 🦀 é();\n🦀é();\n").unwrap();
    run
}

fn range(line: u32, start: u32, end: u32) -> Value {
    json!({"start": {"line": line, "character": start}, "end": {"line": line, "character": end}})
}

#[test]
fn versions_are_readable() {
    let version = |text: &str| crate::session::plain(text.into());
    assert_eq!(version("1.2 (abc 2026-11-02)"), "1.2 (abc 2026-11-02)");
    let build = r#"{"GoVersion":"go1.26.1","Deps":[],"Version":"v0.25.0"}"#;
    assert_eq!(version(build), "v0.25.0");
}

#[tokio::test]
async fn features_follow_from_what_the_server_offers() {
    let capabilities = json!({
        "hoverProvider": true,
        "definitionProvider": false,
        "referencesProvider": {"workDoneProgress": true},
        "renameProvider": {"prepareProvider": true},
        "codeActionProvider": {"codeActionKinds": ["quickfix"]},
        "inlayHintProvider": {},
        "semanticTokensProvider": {"legend": {"tokenTypes": [], "tokenModifiers": []}, "full": {"delta": true}},
        "completionProvider": {"triggerCharacters": [".", ":"], "resolveProvider": true},
    });
    let mut run = Running::start_with(capabilities, json!({}), vec![]).await;
    let expected = Features {
        hover: true,
        references: true,
        rename: true,
        actions: true,
        hints: true,
        colors: true,
        completion: Some(vec!['.', ':']),
        ..Default::default()
    };
    let Event::Ready { features, .. } = run.event().await else {
        panic!("Not ready");
    };
    assert_eq!(features, expected);
}

#[tokio::test]
async fn positions_are_translated_in_questions_and_answers() {
    let mut run = asked(json!({})).await;
    let server = run.server();
    let here = Position::new(0, 6);
    let position = |params: &Value| {
        assert_eq!(params["position"], json!({"line": 0, "character": 7}));
    };

    let hover = json!({"contents": "a crab", "range": range(0, 5, 7)});
    let question = server.hover("open.rs".into(), here);
    let found = run
        .answer(question, "textDocument/hover", position, hover)
        .await;
    assert_eq!(found.unwrap().unwrap().range, Some(at(0, 5, 6)));

    // Three forms, and the target has its own text.
    let disk = run.uri("disk.rs");
    let location = json!({"uri": disk, "range": range(1, 2, 3)});
    let link = json!({
        "originSelectionRange": range(0, 5, 7), "targetUri": disk,
        "targetRange": range(1, 0, 3), "targetSelectionRange": range(1, 2, 3),
    });
    for (result, origin) in [
        (location.clone(), None),
        (json!([location]), None),
        (json!([link]), Some(at(0, 5, 6))),
    ] {
        let question = server.definition("open.rs".into(), here);
        let found = run
            .answer(question, "textDocument/definition", position, result)
            .await;
        let links = found.unwrap();
        assert_eq!(links[0].target_selection_range, at(1, 1, 2));
        assert_eq!(links[0].origin_selection_range, origin);
    }

    let result = json!([
        {"uri": disk, "range": range(1, 2, 3)},
        {"uri": run.uri("open.rs"), "range": range(1, 0, 1)},
        {"uri": disk, "range": range(0, 6, 7)},
        {"uri": disk, "range": range(1, 2, 3)},
    ]);
    let question = server.references("open.rs".into(), here);
    let found = run
        .answer(question, "textDocument/references", position, result)
        .await;
    let found: Vec<_> = found
        .unwrap()
        .into_iter()
        .map(|found| (found.path, found.range, found.line))
        .collect();
    let expected = [
        ("disk.rs", at(0, 5, 6), "// 🦀 é();"),
        ("disk.rs", at(1, 1, 2), "🦀é();"),
        ("open.rs", at(1, 0, 1), "é(1);"),
    ];
    assert_eq!(
        found,
        expected.map(|(path, at, line)| (path.into(), at, line.into()))
    );

    let hint = json!({"position": {"line": 0, "character": 7}, "label": "u8", "tooltip": "long"});
    let question = server.hints("open.rs".into());
    let whole = |params: &Value| {
        assert_eq!(params["range"]["end"], json!({"line": 1, "character": 5}));
    };
    let hints = run
        .answer(question, "textDocument/inlayHint", whole, json!([hint]))
        .await;
    let hints = hints.unwrap();
    assert_eq!(hints[0].position, here);
    assert!(hints[0].tooltip.is_none());
}

#[tokio::test]
async fn only_names_get_a_colour() {
    let legend = json!({"tokenTypes": ["keyword", "function", "parameter"], "tokenModifiers": []});
    let mut run = asked(json!({
        "semanticTokensProvider": {"legend": legend, "full": true}
    }))
    .await;
    // fn, é and 🦀 on the first line, then é and an unknown kind.
    let data = [
        [0, 0, 2, 0, 0],
        [0, 3, 1, 1, 0],
        [0, 2, 2, 2, 0],
        [1, 0, 1, 1, 0],
        [0, 2, 1, 9, 0],
    ];
    let question = run.server().colors("open.rs".into());
    let result = json!({"data": data.concat()});
    let colors = run
        .answer(question, "textDocument/semanticTokens/full", |_| {}, result)
        .await;
    let expected = vec![
        (at(0, 3, 4), Hue::Function),
        (at(0, 5, 6), Hue::Variable),
        (at(1, 0, 1), Hue::Function),
    ];
    assert_eq!(colors.unwrap(), expected);
}

#[tokio::test]
async fn suggestions_keep_their_edits_and_can_add_an_import() {
    let mut run = asked(json!({"completionProvider": {"resolveProvider": true}})).await;
    let server = run.server();
    let here = Position::new(0, 6);
    let item = json!({
        "label": "crab", "data": {"id": 7},
        "textEdit": {"range": range(0, 5, 7), "newText": "crab"},
    });
    let question = server.completion("open.rs".into(), here, Some('.'));
    let trigger = |params: &Value| {
        assert_eq!(
            params["context"],
            json!({"triggerKind": 2, "triggerCharacter": "."})
        );
    };
    let result = json!({"isIncomplete": true, "items": [item]});
    let found = run
        .answer(question, "textDocument/completion", trigger, result)
        .await;
    let mut found = found.unwrap();
    assert!(found.incomplete);
    let item = found.items.remove(0);
    let Some(lsp_types::CompletionTextEdit::Edit(edit)) = &item.text_edit else {
        panic!("Missing edit");
    };
    assert_eq!(edit.range, at(0, 5, 6));

    let question = server.resolve("open.rs".into(), item);
    let resolved = json!({
        "label": "crab",
        "additionalTextEdits": [{"range": range(0, 7, 7), "newText": "use crab;"}],
    });
    let original = |params: &Value| {
        assert_eq!(params["data"], json!({"id": 7}));
        assert!(params.get("textEdit").is_none());
    };
    let edits = run
        .answer(question, "completionItem/resolve", original, resolved)
        .await;
    assert_eq!(edits.unwrap()[0].range, at(0, 6, 6));
}

#[tokio::test]
async fn renames_are_ordered_and_stay_inside_the_project() {
    let mut run = asked(json!({"renameProvider": {"prepareProvider": true}})).await;
    let server = run.server();
    let here = Position::new(0, 3);
    for (result, expected) in [
        (range(0, 3, 4), Ok(Some("é".into()))),
        (
            json!({"range": range(0, 3, 4), "placeholder": "name"}),
            Ok(Some("name".into())),
        ),
        (json!({"defaultBehavior": true}), Ok(None)),
        (Value::Null, Err(Error::NoName)),
    ] {
        let question = server.rename_target("open.rs".into(), here);
        let name = run
            .answer(question, "textDocument/prepareRename", |_| {}, result)
            .await;
        assert_eq!(name, expected);
    }

    let edit = |line, start, end| json!({"range": range(line, start, end), "newText": "ok"});
    let (open, disk) = (run.uri("open.rs"), run.uri("disk.rs"));
    let named = |params: &Value| assert_eq!(params["newName"], "ok");
    // An annotated edit, a repeated one, and files in no particular order.
    let annotated = json!({"range": range(1, 2, 3), "newText": "ok", "annotationId": "a"});
    let result = json!({"documentChanges": [
        {"textDocument": {"uri": open, "version": 1}, "edits": [edit(1, 0, 1), edit(0, 3, 4)]},
        {"textDocument": {"uri": disk, "version": null}, "edits": [annotated, edit(0, 6, 7), edit(0, 6, 7)]},
    ]});
    let question = server.rename("open.rs".into(), here, "ok".into());
    let found = run
        .answer(question, "textDocument/rename", named, result)
        .await;
    let file = |path: &str, ranges: &[Range]| FileEdit {
        path: path.into(),
        edits: ranges
            .iter()
            .map(|&range| lsp_types::TextEdit::new(range, "ok".into()))
            .collect(),
    };
    let expected = vec![
        file("disk.rs", &[at(0, 5, 6), at(1, 1, 2)]),
        file("open.rs", &[at(0, 3, 4), at(1, 0, 1)]),
    ];
    assert_eq!(found.unwrap(), expected);

    let outside = json!({"changes": {"file:///usr/lib/a.rs": [edit(0, 0, 1)]}});
    let operation = json!({"documentChanges": [{"kind": "delete", "uri": disk}]});
    let overlap = json!({"changes": {open: [edit(0, 0, 3), edit(0, 2, 4)]}});
    for result in [outside, operation, overlap] {
        let question = server.rename("open.rs".into(), here, "ok".into());
        let refused = run
            .answer(question, "textDocument/rename", named, result)
            .await;
        assert!(refused.is_err());
    }
}

#[tokio::test]
async fn fixes_come_first_and_can_be_edits_or_commands() {
    let mut run = asked(json!({
        "codeActionProvider": {"resolveProvider": true},
        "executeCommandProvider": {"commands": ["fix.it"]},
    }))
    .await;
    let server = run.server();
    let mut item = problem(0, (5, 7), 1, "unused");
    item["data"] = json!({"fix": 1});
    run.publish(
        run.uri("open.rs"),
        json!([item, problem(1, (0, 1), 1, "far away")]),
    )
    .await;
    run.event().await;

    let reminded = |params: &Value| {
        assert_eq!(params["range"], range(0, 5, 7));
        let known = params["context"]["diagnostics"].as_array().unwrap();
        assert_eq!(known.len(), 1);
        assert_eq!(known[0]["data"], json!({"fix": 1}));
    };
    let change =
        json!({"changes": {run.uri("open.rs"): [{"range": range(0, 5, 7), "newText": "_"}]}});
    let offered = json!([
        {"title": "Extract", "kind": "refactor.extract", "data": 1},
        {"title": "Run a test", "kind": "quickfix", "command": {"title": "", "command": "editor.run"}},
        {"title": "Not now", "kind": "quickfix", "edit": change, "disabled": {"reason": "busy"}},
        {"title": "Ignore", "kind": "quickfix", "edit": change},
        {"title": "Run", "command": "fix.it", "arguments": [5]},
        {"title": "Remove", "kind": "quickfix", "isPreferred": true, "data": 2},
    ]);
    let question = server.actions("open.rs".into(), at(0, 5, 6));
    let found = run
        .answer(question, "textDocument/codeAction", reminded, offered)
        .await;
    let found = found.unwrap();
    let titles: Vec<_> = found.iter().map(|action| action.title.as_str()).collect();
    assert_eq!(titles, ["Remove", "Ignore", "Extract", "Run"]);

    let fixed = vec![FileEdit {
        path: "open.rs".into(),
        edits: vec![lsp_types::TextEdit::new(at(0, 5, 6), "_".into())],
    }];
    let resolved = json!({"title": "Remove", "edit": change});
    let question = server.perform(found[0].clone());
    let edits = run
        .answer(question, "codeAction/resolve", |_| {}, resolved)
        .await;
    assert_eq!(edits.unwrap(), fixed);
    assert_eq!(server.perform(found[1].clone()).await.unwrap(), fixed);

    // A command sends its edits back while it's running.
    let question = server.perform(found[3].clone());
    let request = run.peer.read().await;
    assert_eq!(
        request["params"],
        json!({"command": "fix.it", "arguments": [5]})
    );
    let apply = json!({"id": "e", "method": "workspace/applyEdit", "params": {"edit": change}});
    run.peer.write(apply.clone()).await;
    assert_eq!(run.peer.read().await["result"], json!({"applied": true}));
    run.peer
        .write(json!({"id": request["id"], "result": null}))
        .await;
    assert_eq!(question.await.unwrap(), fixed);
    run.peer.write(apply).await;
    assert_eq!(run.peer.read().await["result"], json!({"applied": false}));
}

#[tokio::test]
async fn questions_follow_the_edits_and_can_be_dropped() {
    let mut run = asked(json!({})).await;
    let server = run.server();
    server.update("open.rs".into(), "rust", "🦀🦀".into());
    let question = server.hover("open.rs".into(), Position::new(0, 2));
    let changed = run.peer.expect("textDocument/didChange").await;
    assert_eq!(changed["contentChanges"][0]["text"], "🦀🦀");
    let request = run.peer.read().await;
    assert_eq!(request["params"]["position"]["character"], 4);
    drop(question);
    let cancelled = run.peer.expect("$/cancelRequest").await;
    assert_eq!(cancelled["id"], request["id"]);

    // A server that is still loading drops questions. They stay valid until
    // the next edit.
    let modified = json!({"code": -32801, "message": "content modified"});
    let question = server.hover("open.rs".into(), Position::new(0, 2));
    let first = run.peer.read().await;
    run.peer
        .write(json!({"id": first["id"], "error": modified}))
        .await;
    let again = run.peer.read().await;
    assert_eq!(again["params"], first["params"]);
    server.update("open.rs".into(), "rust", "🦀".into());
    run.peer.expect("textDocument/didChange").await;
    run.peer
        .write(json!({"id": again["id"], "error": modified}))
        .await;
    let error = Error::Server("content modified".into());
    assert_eq!(question.await, Err(error));

    // There's nothing to ask about a file that isn't open.
    let question = server.hover("disk.rs".into(), Position::default());
    assert_eq!(question.await, Err(Error::Closed));
    let question = server.hints("open.rs".into());
    run.peer.read().await;
    drop(run.peer);
    assert!(matches!(question.await, Err(Error::Closed)));
}

#[tokio::test]
async fn problems_are_asked_for_after_a_pause_in_every_open_file() {
    let early = vec![
        Command::Update("a.ts".into(), "typescript", "let é = 1;".into()),
        Command::Update("b.tsx".into(), "typescriptreact", "b".into()),
        Command::Update("e.js".into(), "javascript", "1".into()),
    ];
    let provider = json!({"interFileDependencies": true, "workspaceDiagnostics": false});
    let mut run =
        Running::start_with(json!({"diagnosticProvider": provider}), json!({}), early).await;
    run.event().await;
    for language in ["typescript", "typescriptreact", "javascript"] {
        let opened = run.peer.expect("textDocument/didOpen").await;
        assert_eq!(opened["textDocument"]["languageId"], language);
    }
    let edit = |text: &str| Command::Update("a.ts".into(), "typescript", text.into());
    run.commands.send(edit("let é = 2;")).unwrap();
    run.peer.expect("textDocument/didChange").await;
    let mut requests = vec![];
    for path in ["a.ts", "b.tsx", "e.js"] {
        let request = run.peer.read().await;
        assert_eq!(request["method"], "textDocument/diagnostic");
        let params = json!({"textDocument": {"uri": run.uri(path)}});
        assert_eq!(request["params"], params, "optional fields are left out");
        requests.push(request["id"].clone());
    }
    // A failure says nothing about the file, so it isn't reported as clean.
    let error = json!({"code": -32602, "message": "InvalidParams"});
    run.peer
        .write(json!({"id": requests[1], "error": error}))
        .await;
    let items = json!([problem(0, (4, 5), 1, "unused")]);
    let report = json!({"kind": "full", "items": items});
    run.peer
        .write(json!({"id": requests[0], "result": report}))
        .await;
    let Event::Diagnostics { path, items } = run.event().await else {
        panic!("Missing problems");
    };
    assert_eq!((path.to_str(), items.len()), (Some("a.ts"), 1));

    // A change on disk asks again, and gives up on the previous question.
    let changed = vec![
        ("c.ts".into(), Change::Created),
        ("d.ts".into(), Change::Deleted),
    ];
    run.server().changed(changed);
    let params = run.peer.expect("workspace/didChangeWatchedFiles").await;
    let kinds: Vec<_> = params["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["type"].clone())
        .collect();
    assert_eq!(kinds, [1, 3]);
    let mut methods = vec![];
    for _ in 0..4 {
        methods.push(run.peer.read().await["method"].as_str().unwrap().to_owned());
    }
    methods.sort();
    let asked = "textDocument/diagnostic";
    assert_eq!(methods, ["$/cancelRequest", asked, asked, asked]);

    for (method, stale) in [
        ("workspace/inlayHint/refresh", true),
        ("workspace/diagnostic/refresh", false),
    ] {
        run.peer.write(json!({"id": "r", "method": method})).await;
        let mut reply = run.peer.read().await;
        while reply.get("method").is_some() {
            reply = run.peer.read().await;
        }
        assert_eq!(reply["id"], "r");
        if stale {
            assert_eq!(run.event().await, Event::Stale);
        }
    }
}
