//! Process supervision against a real child. This binary starts itself as
//! the server, which keeps the checks identical on every platform.
use forge_lsp::{Event, Server, Severity, Spec};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{runtime::Runtime, sync::mpsc::UnboundedReceiver, time::timeout};

const MODE: &str = "FORGE_LSP_TEST_SERVER";

fn receive(input: &mut impl std::io::BufRead) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn reply(message: Value) {
    let body = message.to_string();
    let mut out = std::io::stdout().lock();
    write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    out.flush().unwrap();
}

/// Appends what it sees to a file next to the project's sources. Text with
/// "crash" in it ends the process without a reply.
fn serve(mode: &str) {
    if mode == "broken" {
        eprintln!("info: checking");
        eprintln!("error: component 'rust-analyzer' is missing");
        std::process::exit(1);
    }
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("server.log")
        .unwrap();
    writeln!(log, "start {}", std::process::id()).unwrap();
    assert!(env::var_os("FORGE_LSP_TEST_SECRET").is_none());
    let mut input = std::io::stdin().lock();
    while let Some(message) = receive(&mut input) {
        let method = message["method"].as_str().unwrap_or_default();
        let document = &message["params"]["textDocument"];
        match method {
            "initialize" => reply(json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                "capabilities": {"positionEncoding": "utf-16"},
                "serverInfo": {"name": "test", "version": "1.2"},
            }})),
            "shutdown" => {
                assert!(message.get("params").is_none());
                reply(json!({"jsonrpc": "2.0", "id": message["id"], "result": null}));
            }
            "exit" => {
                writeln!(log, "exit").unwrap();
                return;
            }
            "textDocument/didOpen" | "textDocument/didChange" => {
                let text = document["text"]
                    .as_str()
                    .or(message["params"]["contentChanges"][0]["text"].as_str())
                    .unwrap();
                writeln!(log, "{method} v{} {text}", document["version"]).unwrap();
                if text.contains("crash") {
                    if text.contains("silent") {
                        eprintln!("WARN unrelated");
                        std::process::exit(7);
                    }
                    eprintln!("thread 'main' panicked");
                    std::process::exit(101);
                }
                reply(json!({
                    "jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
                    "params": {"uri": document["uri"], "diagnostics": [{
                        "range": {"start": {"line": 0, "character": 3},
                                  "end": {"line": 0, "character": 4}},
                        "severity": 1, "message": text,
                    }]}
                }));
            }
            _ => writeln!(log, "{method}").unwrap(),
        }
    }
}

struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("wrenna lsp ")
            .tempdir()
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        Self { _dir: dir, root }
    }

    fn spec(&self, mode: &str) -> Spec {
        Spec {
            program: env::current_exe().unwrap(),
            args: vec![],
            env: vec![
                (MODE.into(), Some(mode.into())),
                ("FORGE_LSP_TEST_SECRET".into(), None),
            ],
            root: self.root.clone(),
            options: Value::Null,
            settings: json!({}),
            pull: false,
            watched: false,
            restart_delay: Duration::from_millis(20),
        }
    }

    fn log(&self) -> String {
        fs::read_to_string(self.root.join("server.log")).unwrap_or_default()
    }
}

async fn next(events: &mut UnboundedReceiver<Event>) -> Option<Event> {
    timeout(Duration::from_secs(20), events.recv())
        .await
        .expect("The server did not respond in time")
}

async fn ready(events: &mut UnboundedReceiver<Event>) {
    let version = Some("1.2".into());
    assert_eq!(
        next(events).await,
        Some(Event::Ready {
            version,
            features: Default::default()
        })
    );
}

async fn message(events: &mut UnboundedReceiver<Event>) -> (PathBuf, String) {
    match next(events).await {
        Some(Event::Diagnostics { path, mut items }) => {
            let item = items.pop().unwrap();
            assert_eq!(item.severity, Severity::Error);
            // The crab before the error is one character and two units.
            assert_eq!(item.range.start.character, 2);
            (path, item.message)
        }
        other => panic!("Expected diagnostics, got {other:?}"),
    }
}

async fn a_failed_start_is_reported_once_with_its_reason() {
    let project = Project::new();
    let handle = tokio::runtime::Handle::current();
    let (_server, mut events) = Server::start(&handle, project.spec("broken"));
    let reason = "error: component 'rust-analyzer' is missing".into();
    assert_eq!(next(&mut events).await, Some(Event::Failed { reason }));
    assert_eq!(next(&mut events).await, None);

    let mut spec = project.spec("serve");
    spec.program = project.root.join("missing-server");
    let (_server, mut events) = Server::start(&handle, spec);
    let Some(Event::Failed { reason }) = next(&mut events).await else {
        panic!("Expected a failure");
    };
    assert!(reason.contains("missing-server"), "{reason}");
    assert_eq!(next(&mut events).await, None);
}

async fn dropping_the_handle_shuts_the_server_down_in_order() {
    let project = Project::new();
    let handle = tokio::runtime::Handle::current();
    let (server, mut events) = Server::start(&handle, project.spec("serve"));
    let path = Path::new("src").join("a b.rs");
    server.update(path.clone(), "rust", "🦀 one".into());
    ready(&mut events).await;
    assert_eq!(message(&mut events).await, (path.clone(), "🦀 one".into()));
    server.update(path.clone(), "rust", "🦀 two".into());
    assert_eq!(message(&mut events).await.1, "🦀 two");
    server.saved(path.clone());
    server.close(path);
    drop(server);
    // The channel closes once the process has been waited for.
    assert_eq!(next(&mut events).await, None);
    let log = project.log();
    let lines: Vec<_> = log.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "initialized",
            "textDocument/didOpen v1 🦀 one",
            "textDocument/didChange v2 🦀 two",
            "textDocument/didSave",
            "textDocument/didClose",
            "exit",
        ]
    );
}

async fn a_crash_restarts_with_the_current_documents_and_then_gives_up() {
    let project = Project::new();
    let handle = tokio::runtime::Handle::current();
    let (server, mut events) = Server::start(&handle, project.spec("serve"));
    ready(&mut events).await;
    server.update("kept.rs".into(), "rust", "🦀 kept".into());
    message(&mut events).await;
    server.update("bad.rs".into(), "rust", "crash".into());
    let restarting = |event| match event {
        Some(Event::Restarting { reason }) => assert_eq!(reason, "thread 'main' panicked"),
        other => panic!("Expected a restart, got {other:?}"),
    };
    restarting(next(&mut events).await);
    // The replacement gets the corrected text, never the one that crashed.
    server.update("bad.rs".into(), "rust", "🦀 fixed".into());
    ready(&mut events).await;
    let (first, second) = (message(&mut events).await, message(&mut events).await);
    assert_eq!(first, ("bad.rs".into(), "🦀 fixed".into()));
    assert_eq!(second, ("kept.rs".into(), "🦀 kept".into()));

    server.update("bad.rs".into(), "rust", "crash".into());
    let mut restarts = 1;
    loop {
        match next(&mut events).await {
            Some(Event::Restarting { .. }) => restarts += 1,
            Some(Event::Failed { reason }) => {
                assert_eq!(reason, "thread 'main' panicked");
                break;
            }
            Some(_) => {}
            None => panic!("Missing the final failure"),
        }
    }
    assert_eq!(restarts, 3);
    assert_eq!(next(&mut events).await, None);
}

async fn a_crash_without_a_message_reports_the_exit_code() {
    let project = Project::new();
    let handle = tokio::runtime::Handle::current();
    let (server, mut events) = Server::start(&handle, project.spec("serve"));
    ready(&mut events).await;
    server.update("bad.rs".into(), "rust", "silent crash".into());
    let reason = "It exited with code 7.".into();
    assert_eq!(next(&mut events).await, Some(Event::Restarting { reason }));
}

fn main() {
    if let Ok(mode) = env::var(MODE) {
        serve(&mode);
        return;
    }
    // Inherited by the children, where the spec has to remove it again.
    // SAFETY: No other thread exists yet.
    unsafe { env::set_var("FORGE_LSP_TEST_SECRET", "1") };
    let runtime = Runtime::new().unwrap();
    runtime.block_on(async {
        tokio::join!(
            a_failed_start_is_reported_once_with_its_reason(),
            dropping_the_handle_shuts_the_server_down_in_order(),
            a_crash_restarts_with_the_current_documents_and_then_gives_up(),
            a_crash_without_a_message_reports_the_exit_code(),
        );
    });
    println!("language server process checks passed");
}
