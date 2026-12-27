use super::*;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

fn example() -> Request {
    Request {
        model: "local/editor:7b".into(),
        prompt: "Where is the trailhead?".into(),
        ..Default::default()
    }
}

fn snapshot() -> Document {
    Document {
        name: "src/路.rs".into(),
        text: "let distance = 42;".into(),
    }
}

#[test]
fn endpoints_are_explicit_and_loopback_is_distinct() {
    for url in [
        "http://localhost:11434/v1",
        "http://127.0.0.1/v1",
        "https://[::1]/api",
    ] {
        let p = Provider::parse(url).unwrap();
        assert!(p.is_local());
        assert!(!p.has_key());
    }
    let p = Provider::parse("https://provider.example/api/v1/").unwrap();
    assert!(!p.is_local());
    assert_eq!(p.base_url(), "https://provider.example/api/v1");
    assert_eq!(Provider::ollama().base_url(), "http://127.0.0.1:11434/v1");
    for url in [
        "https://user:secret@example.test/v1",
        "http://127.0.0.1.example.org/v1",
        "http://10.2.3.4/v1",
        "http://localhost:0/v1",
        "http://example.test/v1",
        "file:///tmp/x",
        "https://example.test/v1?api_key=bad",
        "https://example.test/a#key",
        "https://a\nb.example/v1",
        "http://localhost/v1/chat/completions",
    ] {
        assert!(
            matches!(Provider::parse(url), Err(Error::Endpoint)),
            "{url}"
        );
    }
    assert!(matches!(
        Configured::from_values("https://api.example/v1", None, Some("x\r\ny".into())),
        Err(Error::Configuration)
    ));
    assert!(matches!(
        Configured::from_values("https://api.example/v1", Some("a\tb".into()), None),
        Err(Error::Model)
    ));
}

#[test]
fn only_supplied_context_enters_a_request() {
    let mut r = example();
    let minimal: Value = serde_json::from_slice(&r.body().unwrap()).unwrap();
    let messages = minimal["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1], json!({"role":"user","content":r.prompt}));
    assert_eq!(minimal["stream"], true);
    assert_eq!(minimal["model"], r.model);
    r.role = Role::Reviewer;
    r.history.push(Turn {
        question: "A question".into(),
        answer: "An answer".into(),
    });
    r.documents.push(snapshot());
    let full: Value = serde_json::from_slice(&r.body().unwrap()).unwrap();
    assert_ne!(full["messages"][0], messages[0]);
    assert_eq!(full["messages"][1]["role"], "user");
    assert_eq!(full["messages"][2]["content"], "An answer");
    let payload: Value =
        serde_json::from_str(full["messages"][3]["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        payload["files"],
        json!([{"name":snapshot().name,"text":snapshot().text}])
    );
    assert_eq!(payload["request"], r.prompt);
    r.role = Role::Researcher;
    let research: Value = serde_json::from_slice(&r.body().unwrap()).unwrap();
    assert_ne!(research["messages"][0], full["messages"][0]);
}

#[test]
fn request_limits_do_not_silently_truncate_or_read_disk() {
    let mut r = example();
    r.model.clear();
    assert_eq!(r.validate(), Err(Error::Model));
    r = example();
    r.prompt = "x".repeat(MAX_QUESTION + 1);
    assert_eq!(r.validate(), Err(Error::Prompt));
    r = example();
    r.suggest_edit = true;
    assert_eq!(r.validate(), Err(Error::EditTarget));
    r.documents = vec![snapshot(); 2];
    assert_eq!(r.validate(), Err(Error::EditTarget));
    r.documents = vec![snapshot(); MAX_DOCUMENTS + 1];
    assert_eq!(r.validate(), Err(Error::Context));
    r.documents = vec![snapshot()];
    assert!(r.validate().is_ok());
    r.documents[0].text = "x".repeat(MAX_SOURCE + 1);
    assert_eq!(r.validate(), Err(Error::Context));
    r.documents[0] = snapshot();
    for bad in [
        ".env",
        ".env.local",
        "dir/.ENV.PROD",
        "id_rsa",
        "key.PEM",
        "a/../b",
        "/tmp/a",
        "C:\\etc\\secret",
        "..\\a",
        "foo\n.rs",
        ".git/config",
        ".ssh/config",
    ] {
        r.documents[0].name = bad.to_owned();
        assert_eq!(r.validate(), Err(Error::Context), "{bad}");
    }
    r.documents.clear();
    r.history = vec![
        Turn {
            question: "a".into(),
            answer: "x".into()
        };
        MAX_HISTORY + 1
    ];
    assert_eq!(r.validate(), Err(Error::History));
    r.history = vec![Turn {
        question: "x".repeat(MAX_HISTORY_SIZE),
        answer: "a".into(),
    }];
    assert_eq!(r.validate(), Err(Error::History));
}

fn decode_stream(chunks: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Result<String> {
    let mut decoder = protocol::Decoder::default();
    let mut preview = String::new();
    for part in chunks {
        if decoder.push(part.as_ref(), |delta| preview.push_str(delta))? {
            break;
        }
    }
    let text = decoder.finish(|delta| preview.push_str(delta))?;
    assert_eq!(text, preview);
    Ok(text)
}

const STREAM: &str = concat!(
    ": heartbeat\r\n\r\n",
    "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\r\n\r\n",
    "data: {\"choices\":[{\"delta\":{\"content\":\"Here \"}}]}\n\n",
    "data: {\"choices\":[\r\ndata:{\"delta\":{\"content\":\"🌲\"},\"finish_reason\":\"stop\"}]}\r\n\r\n",
    "data: {\"choices\":[],\"usage\":{}}\n\n",
    "data: [DONE]\n\n",
);

#[test]
fn streaming_across_every_byte_boundary() {
    assert_eq!(
        decode_stream(STREAM.as_bytes().chunks(1)).unwrap(),
        "Here 🌲"
    );
    for split in 0..=STREAM.len() {
        let (a, b) = STREAM.as_bytes().split_at(split);
        assert_eq!(decode_stream([a, b]).unwrap(), "Here 🌲");
    }
    let data = "  \r\n{\"choices\":[{\"message\":{\"content\":\"山\"}}]}";
    assert_eq!(decode_stream(data.as_bytes().chunks(1)).unwrap(), "山");
}

#[test]
fn truncated_invalid_and_oversize_responses_are_not_successful() {
    for body in [
        "",
        "data: [DONE]\n\n",
        "data: broken\n\n",
        "{\"error\":\"private information\"}",
        "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"\\u0000\"}}]}\n\n",
        "{\"choices\":[{\"message\":{\"tool_calls\":[{}]}}]}",
    ] {
        assert_eq!(decode_stream([body]), Err(Error::Response));
    }
    assert_eq!(
        decode_stream([STREAM.replace("\"stop\"", "\"length\"")]),
        Err(Error::Truncated)
    );
    assert_eq!(
        decode_stream([vec![b'x'; protocol::WIRE_LIMIT + 1]]),
        Err(Error::TooLarge)
    );
    let body = json!({"choices":[{"message":{"content":"a".repeat(MAX_ANSWER+1)}}]}).to_string();
    assert_eq!(decode_stream([body]), Err(Error::TooLarge));
}

#[test]
fn models_are_unique_safe_and_bounded() {
    let items =
        json!({"data":[{"id":"z"},{"id":"a"},{"id":"z"},{"id":"a\nb"},{"id":"x".repeat(257)},{}]});
    assert_eq!(
        protocol::models(items.to_string().as_bytes()).unwrap(),
        ["a", "z"]
    );
    assert_eq!(protocol::models(br#"{"data":[]}"#), Err(Error::EmptyModels));
    assert_eq!(
        protocol::models(br#"{"error":"offline"}"#),
        Err(Error::Response)
    );
}

#[test]
fn edit_is_a_single_unambiguous_change_without_paths_or_tools() {
    let edit = |before: &str, after: &str| {
        json!({"summary":"Shorter route","before":before,"after":after}).to_string()
    };
    let fenced = format!("```json\n{}\n```", edit("line\n山", "short\n山"));
    let (_, result) = suggestion("line\r\n山\r\n", &fenced).unwrap();
    assert_eq!(result, "short\r\n山\r\n");
    for bad in [
        edit("xx", "y"),
        edit("x", ""),
        edit("xxx", ""),
        edit("xxx", "xxx"),
        edit("", "long"),
        edit("xxx", "\0"),
        edit("missing", "new"),
        "plain text".into(),
        r#"{"before":"xxx","after":"x","summary":"change","file":"other.rs"}"#.into(),
    ] {
        assert_eq!(suggestion("xxx", &bad), Err(Error::InvalidEdit));
    }
}

fn mock() -> (String, TcpListener) {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    (
        format!("http://{}/v1", server.local_addr().unwrap()),
        server,
    )
}

fn next(server: &TcpListener) -> (TcpStream, String, Vec<u8>) {
    let (mut connection, _) = server.accept().unwrap();
    connection
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(&mut connection);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut headers).unwrap() > 0);
        assert!(headers.len() < 16384);
    }
    let size = headers
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length: ")?
                .parse::<usize>()
                .ok()
        })
        .unwrap_or(0);
    let mut data = vec![0; size];
    reader.read_exact(&mut data).unwrap();
    (connection, headers, data)
}

fn reply(mut socket: TcpStream, code: &str, headers: &str, data: &str) {
    write!(
        socket,
        "HTTP/1.1 {code}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{data}",
        data.len()
    )
    .unwrap();
}

#[tokio::test]
async fn discovery_chat_stream_and_review_use_the_same_configured_endpoint() {
    let (base, server) = mock();
    let provider = Configured::from_values(&base, None, Some("test-only".into()))
        .unwrap()
        .provider;
    assert!(provider.has_key());
    let handle = thread::spawn(move || {
        let (socket, headers, body) = next(&server);
        assert!(headers.starts_with("GET /v1/models "));
        assert!(headers.contains("authorization: Bearer test-only\r\n"));
        assert!(body.is_empty());
        reply(
            socket,
            "200 OK",
            "",
            r#"{"data":[{"id":"local/editor:7b"}]}"#,
        );
        let (socket, headers, body) = next(&server);
        assert!(headers.starts_with("POST /v1/chat/completions "));
        assert_eq!(body, example().body().unwrap());
        reply(
            socket,
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            STREAM,
        );
        let (socket, _, _) = next(&server);
        let edit = json!({"before":"42","after":"18","summary":"Shorten the trail."});
        let response = json!({"choices":[{"message":{"content":edit.to_string()}}]});
        reply(
            socket,
            "200 OK",
            "Content-Type: application/json\r\n",
            &response.to_string(),
        );
    });
    let models = provider.models().await.unwrap();
    assert_eq!(models, [example().model]);
    let mut emitted = String::new();
    let answer = provider
        .complete(&example(), |s| emitted.push_str(s))
        .await
        .unwrap();
    assert_eq!(emitted, "Here 🌲");
    assert_eq!(answer.text, emitted);
    assert!(answer.edit.is_none());
    let mut r = example();
    r.documents.push(snapshot());
    r.suggest_edit = true;
    let answer = provider
        .complete(&r, |_| panic!("never expose a partial edit"))
        .await
        .unwrap();
    assert_eq!(answer.text, "Shorten the trail.");
    assert_eq!(answer.edit.unwrap().replacement, "let distance = 18;");
    handle.join().unwrap();
}

#[tokio::test]
async fn redirects_and_provider_errors_never_resend_or_echo_payloads() {
    let (base, server) = mock();
    let provider = Provider::parse(&base).unwrap();
    let handle = thread::spawn(move || {
        for status in [
            "302 Found",
            "401 Unauthorized",
            "403 Forbidden",
            "429 Rate limit",
            "500 Failure",
        ] {
            let (socket, headers, _) = next(&server);
            assert!(!headers.to_ascii_lowercase().contains("authorization:"));
            reply(
                socket,
                status,
                &format!("Location: {base}/other\r\n"),
                "confidential",
            );
        }
    });
    for error in [
        Error::Http(302),
        Error::Authentication,
        Error::Authentication,
        Error::RateLimit,
        Error::Http(500),
    ] {
        assert_eq!(provider.models().await, Err(error));
    }
    handle.join().unwrap();
}

#[tokio::test]
async fn cancellation_drops_the_inflight_request() {
    let (base, server) = mock();
    let provider = Provider::parse(&base).unwrap();
    let (started, ready) = tokio::sync::oneshot::channel();
    let handle = thread::spawn(move || {
        let (mut socket, _, _) = next(&server);
        started.send(()).unwrap();
        let mut byte = [0; 1];
        match socket.read(&mut byte) {
            Ok(0) => {}
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            other => panic!("connection was not closed after cancellation: {other:?}"),
        }
    });
    let task = tokio::spawn(async move { provider.complete(&example(), |_| {}).await });
    tokio::time::timeout(Duration::from_secs(15), ready)
        .await
        .unwrap()
        .unwrap();
    task.abort();
    assert!(task.await.is_err_and(|e| e.is_cancelled()));
    tokio::task::spawn_blocking(move || handle.join().unwrap())
        .await
        .unwrap();
}
