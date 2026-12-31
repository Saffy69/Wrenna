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
    let minimal: Value = serde_json::from_slice(&r.body(Api::ChatCompletions).unwrap()).unwrap();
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
    let full: Value = serde_json::from_slice(&r.body(Api::ChatCompletions).unwrap()).unwrap();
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
    let research: Value = serde_json::from_slice(&r.body(Api::ChatCompletions).unwrap()).unwrap();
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

fn decode_stream(
    protocol: Api,
    chunks: impl IntoIterator<Item = impl AsRef<[u8]>>,
) -> Result<String> {
    let mut decoder = protocol::Decoder::new(protocol);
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

const ANTHROPIC_STREAM: &str = concat!(
    "event: message_start\r\n",
    "data: {\"type\":\"message_start\",\"message\":{\"content\":[]}}\r\n\r\n",
    "event: ping\r\ndata: {\"type\":\"ping\"}\r\n\r\n",
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\r\n\r\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"private thought\"}}\n\n",
    "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
    "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"Here \"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"🌲\"}}\r\n\r\n",
    "data: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
    "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
    "data: {\"type\":\"message_stop\"}\n\n",
);

const RESPONSES_STREAM: &str = concat!(
    "event: response.created\r\ndata: {\"type\":\"response.created\"}\r\n\r\n",
    "data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"do not show\"}\n\n",
    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Here \"}\n\n",
    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"🌲\"}\n\n",
    "data: {\"type\":\"response.output_text.done\",\"text\":\"Here 🌲\"}\n\n",
    "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[",
    "{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Here 🌲\"}]}]}}\r\n\r\n",
);

#[test]
fn streaming_across_every_byte_boundary() {
    for (protocol, stream) in [
        (Api::ChatCompletions, STREAM),
        (Api::Responses, RESPONSES_STREAM),
        (Api::Messages, ANTHROPIC_STREAM),
    ] {
        assert_eq!(
            decode_stream(protocol, stream.as_bytes().chunks(1)).unwrap(),
            "Here 🌲"
        );
        for split in 0..=stream.len() {
            let (a, b) = stream.as_bytes().split_at(split);
            assert_eq!(decode_stream(protocol, [a, b]).unwrap(), "Here 🌲");
        }
    }
    for (protocol, data) in [
        (
            Api::ChatCompletions,
            "  \r\n{\"choices\":[{\"message\":{\"content\":\"山\"}}]}",
        ),
        (
            Api::Messages,
            "  \r\n{\"content\":[{\"type\":\"text\",\"text\":\"山\"}],\"stop_reason\":\"end_turn\"}",
        ),
    ] {
        assert_eq!(
            decode_stream(protocol, data.as_bytes().chunks(1)).unwrap(),
            "山"
        );
    }
}

#[test]
fn responses_require_consistent_final_output() {
    let (partial, _) = RESPONSES_STREAM.rsplit_once("data: ").unwrap();
    for data in [
        partial.to_string(),
        format!("{partial}data: [DONE]\n\n"),
        RESPONSES_STREAM.replace("\"delta\":\"Here ", "\"delta\":\"Other "),
        RESPONSES_STREAM.replace("\"role\":\"assistant\"", "\"role\":\"user\""),
        RESPONSES_STREAM.replace("response.completed", "response.failed"),
    ] {
        assert_eq!(decode_stream(Api::Responses, [data]), Err(Error::Response));
    }
    assert_eq!(
        decode_stream(
            Api::Responses,
            [RESPONSES_STREAM.replace("response.completed", "response.incomplete")]
        ),
        Err(Error::Truncated)
    );
    for body in [
        r#"{"choices":[{"message":{"content":"x","tool_calls":[{}]}}]}"#,
        r#"{"choices":[{"message":{"content":"x"}},{"message":{"content":"y"}}]}"#,
        "data: {\"choices\":[{\"delta\":{\"content\":\"answer\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"extra\"}}]}\n\n",
    ] {
        assert_eq!(
            decode_stream(Api::ChatCompletions, [body]),
            Err(Error::Response)
        );
    }
}

#[test]
fn truncated_invalid_and_oversize_responses_are_not_successful() {
    let openai = Api::ChatCompletions;
    for body in [
        "",
        "data: [DONE]\n\n",
        "data: broken\n\n",
        "{\"error\":\"private information\"}",
        "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"\\u0000\"}}]}\n\n",
        "{\"choices\":[{\"message\":{\"tool_calls\":[{}]}}]}",
    ] {
        assert_eq!(decode_stream(openai, [body]), Err(Error::Response));
    }
    assert_eq!(
        decode_stream(openai, [STREAM.replace("\"stop\"", "\"length\"")]),
        Err(Error::Truncated)
    );
    assert_eq!(
        decode_stream(openai, [vec![b'x'; protocol::WIRE_LIMIT + 1]]),
        Err(Error::TooLarge)
    );
    let body = json!({"choices":[{"message":{"content":"a".repeat(MAX_ANSWER+1)}}]}).to_string();
    assert_eq!(decode_stream(openai, [body]), Err(Error::TooLarge));
}

#[test]
fn anthropic_requires_matching_blocks_and_a_complete_message() {
    let protocol = Api::Messages;
    let (truncated, _) = ANTHROPIC_STREAM.rsplit_once("data: ").unwrap();
    for body in [
        truncated.to_owned(),
        ANTHROPIC_STREAM.replace("\"index\":1,\"delta\"", "\"index\":2,\"delta\""),
        ANTHROPIC_STREAM.replace(
            "\"type\":\"text\",\"text\":\"Here \"",
            "\"type\":\"tool_use\"",
        ),
        ANTHROPIC_STREAM.replace("🌲", "\\u0000"),
        ANTHROPIC_STREAM.replace("\"end_turn\"", "\"tool_use\""),
    ] {
        assert_eq!(decode_stream(protocol, [body]), Err(Error::Response));
    }
    assert_eq!(
        decode_stream(
            protocol,
            [ANTHROPIC_STREAM.replace("\"end_turn\"", "\"max_tokens\"")]
        ),
        Err(Error::Truncated)
    );
    assert_eq!(
        decode_stream(
            protocol,
            [
                "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"private information\"}}\n\n"
            ]
        ),
        Err(Error::Http(529))
    );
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
        assert_eq!(body, example().body(Api::ChatCompletions).unwrap());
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
async fn anthropic_stream_uses_native_messages_and_withholds_edit_previews() {
    let (base, server) = mock();
    let provider = Configured::connect(
        Protocol::Anthropic,
        &base,
        "messages",
        None,
        Some("test-only".into()),
    )
    .unwrap()
    .provider;
    let handle = thread::spawn(move || {
        let (socket, headers, body) = next(&server);
        assert!(headers.starts_with("POST /v1/messages "));
        assert!(headers.contains("x-api-key: test-only\r\n"));
        assert!(headers.contains("anthropic-version: 2023-06-01\r\n"));
        assert!(!headers.contains("authorization:"));
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["model"], example().model);
        assert_eq!(body["max_tokens"], 8192);
        assert!(
            body["system"]
                .as_str()
                .unwrap()
                .contains("coding assistant")
        );
        assert_eq!(
            body["messages"],
            json!([{"role":"user","content":example().prompt}])
        );
        reply(
            socket,
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            ANTHROPIC_STREAM,
        );
        let (socket, _, body) = next(&server);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["stream"], true);
        let edit = json!({"before":"42","after":"18","summary":"Shorten the trail."});
        let delta = json!({"type":"text_delta","text":edit.to_string()});
        let stream = ANTHROPIC_STREAM
            .replace("Here ", "")
            .replace(r#"{"type":"text_delta","text":"🌲"}"#, &delta.to_string());
        reply(
            socket,
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            &stream,
        );
    });
    let mut chunks = Vec::new();
    let response = provider
        .complete(&example(), |text| chunks.push(text.to_owned()))
        .await
        .unwrap();
    assert_eq!(response.text, "Here 🌲");
    assert_eq!(chunks, ["Here ", "🌲"]);
    let mut request = example();
    request.documents.push(snapshot());
    request.suggest_edit = true;
    let response = provider
        .complete(&request, |_| panic!("never expose partial edits"))
        .await
        .unwrap();
    assert_eq!(response.text, "Shorten the trail.");
    assert_eq!(response.edit.unwrap().replacement, "let distance = 18;");
    handle.join().unwrap();
}

#[tokio::test]
async fn responses_gateway_streams_edits_and_round_trips_only_approved_tool_data() {
    use agent::{Access, Decision, Run, Step};
    let (base, server) = mock();
    let provider = Configured::connect(
        Protocol::OpenAi,
        &base,
        "custom/responses",
        None,
        Some("test-only".into()),
    )
    .unwrap()
    .provider;
    let handle = thread::spawn(move || {
        let request = || {
            let (socket, headers, body) = next(&server);
            assert!(headers.starts_with("POST /v1/custom/responses "));
            assert!(headers.contains("authorization: Bearer test-only\r\n"));
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["store"], false);
            assert_eq!(body["model"], example().model);
            assert!(body.get("previous_response_id").is_none());
            assert!(body.get("messages").is_none());
            assert!(body["instructions"].as_str().unwrap().contains("Wrenna"));
            (socket, body)
        };
        let (socket, body) = request();
        assert_eq!(body["stream"], true);
        assert_eq!(
            body["input"],
            json!([{"role":"user","content":example().prompt}])
        );
        assert!(body.get("tools").is_none());
        reply(
            socket,
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            RESPONSES_STREAM,
        );

        let (socket, body) = request();
        assert_eq!(body["stream"], true);
        let message = |text: &str| {
            json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}]}).to_string()
        };
        let edit = json!({"before":"42","after":"18","summary":"Shorten the trail."});
        reply(socket, "200 OK", "", &message(&edit.to_string()));

        let (socket, body) = request();
        assert_eq!(body["stream"], false);
        assert_eq!(body["parallel_tool_calls"], false);
        assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
        let tools = body["tools"].as_array().unwrap();
        assert!(
            tools
                .iter()
                .any(|t| t["name"] == "read_file" && t["parameters"]["type"] == "object")
        );
        assert!(!tools.iter().any(|t| t["name"] == "run_command"));
        let args = json!({"path":"src/lib.rs","start":"2"});
        let response = json!({"status":"completed","output":[
            {"type":"reasoning","summary":[],"encrypted_content":"opaque-state"},
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":"Checking the route."}]},
            {"type":"function_call","id":"fc_1","call_id":"call_1","status":"completed","name":"read_file","arguments":args.to_string()}
        ]});
        reply(socket, "200 OK", "", &response.to_string());

        let (socket, body) = request();
        let input = body["input"].as_array().unwrap();
        assert_eq!(input.len(), 5);
        assert_eq!(input[1]["encrypted_content"], "opaque-state");
        assert_eq!(
            input[2],
            json!({"role":"assistant","content":"Checking the route."})
        );
        assert_eq!(input[3]["type"], "function_call");
        assert_eq!(input[3]["call_id"], "call_1");
        assert_eq!(
            serde_json::from_str::<Value>(input[3]["arguments"].as_str().unwrap()).unwrap(),
            args
        );
        assert_eq!(input[4]["type"], "function_call_output");
        assert_eq!(input[4]["call_id"], "call_1");
        assert!(input[4]["output"].as_str().unwrap().contains("withheld"));
        assert!(!body.to_string().contains("private local result"));
        reply(socket, "200 OK", "", &message("Waiting for more context."));
    });
    let mut streamed = String::new();
    let answer = provider
        .complete(&example(), |s| streamed.push_str(s))
        .await
        .unwrap();
    assert_eq!(answer.text, "Here 🌲");
    assert_eq!(streamed, answer.text);
    let mut edit = example();
    edit.documents.push(snapshot());
    edit.suggest_edit = true;
    let result = provider
        .complete(&edit, |_| panic!("edit stream leaked"))
        .await
        .unwrap();
    assert_eq!(result.edit.unwrap().replacement, "let distance = 18;");
    let mut run = Run::new(example()).unwrap();
    let allowed = [Access::Read];
    let Step::Tool(call) = provider.step(&run, &allowed).await.unwrap() else {
        panic!()
    };
    assert!(!format!("{call:?}").contains("opaque-state"));
    run.record(call, "private local result".into(), Decision::Withheld)
        .unwrap();
    assert!(
        matches!(provider.step(&run, &allowed).await, Ok(Step::Done(text)) if text == "Waiting for more context.")
    );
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
