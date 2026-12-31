//! Stateless OpenAI Responses API. Reconstruct tool turns locally, without
//! depending on a provider-stored conversation or a previous response ID.
use super::*;

pub(super) const MAX_CONTINUATION: usize = 256 * 1024;

/// Some reasoning models need opaque provider state for a follow-up tool
/// result. Keep it only alongside its own exchange, separate from the
/// visible answer, saved history, review card and debug output.
#[derive(Clone, Default)]
pub(super) struct Continuation(Vec<String>);

impl std::fmt::Debug for Continuation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Continuation(..)")
    }
}

impl Continuation {
    pub(super) fn len(&self) -> usize {
        self.0.iter().map(String::len).sum()
    }

    pub(super) fn append(&self, input: &mut Vec<Value>) {
        for data in &self.0 {
            input.push(json!({"type":"reasoning","encrypted_content":data,"summary":[]}));
        }
    }
}

#[derive(Deserialize)]
struct Reply {
    status: String,
    #[serde(default)]
    output: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    Message {
        role: String,
        status: Option<String>,
        content: Vec<Content>,
    },
    Reasoning {
        encrypted_content: Option<String>,
    },
    FunctionCall {
        call_id: String,
        name: String,
        arguments: String,
        status: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Content {
    OutputText { text: String },
    Refusal { refusal: String },
}

pub(super) fn parse(body: &[u8], allowed: &[Access]) -> Result<Step> {
    let reply: Reply = serde_json::from_slice(body).map_err(|_| Error::Response)?;
    match reply.status.as_str() {
        "completed" => {}
        "incomplete" => return Err(Error::Truncated),
        _ => return Err(Error::Response),
    }
    let mut text = String::new();
    let mut tool = None;
    let mut state = Continuation::default();
    let mut refused = false;
    for item in reply.output {
        match item {
            Item::Message {
                role,
                status,
                content,
            } => {
                if role != "assistant" || status.as_deref().is_some_and(|s| s != "completed") {
                    return Err(Error::Response);
                }
                for part in content {
                    match part {
                        Content::OutputText { text: delta } => text.push_str(&delta),
                        Content::Refusal { refusal } => {
                            refused = true;
                            text.push_str(&refusal);
                        }
                    }
                }
            }
            Item::Reasoning { encrypted_content } => {
                if let Some(data) = encrypted_content {
                    if state.0.len() >= 16 || state.len() + data.len() > MAX_CONTINUATION {
                        return Err(Error::TooLarge);
                    }
                    if data.is_empty() || !data.bytes().all(|b| b.is_ascii_graphic()) {
                        return Err(Error::Response);
                    }
                    state.0.push(data);
                }
            }
            Item::FunctionCall {
                call_id,
                name,
                arguments,
                status,
            } => {
                if tool.is_some() || status.as_deref().is_some_and(|s| s != "completed") {
                    return Err(Error::InvalidTool);
                }
                tool = Some((call_id, name, arguments));
            }
        }
    }
    let Some((id, name, args)) = tool else {
        return finish_text(text);
    };
    if refused {
        return Err(Error::InvalidTool);
    }
    let mut step = make_call(&id, &name, &args, text, allowed)?;
    if let Step::Tool(call) = &mut step {
        call.wire.continuation = state;
    }
    Ok(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function() -> Value {
        json!({"type":"function_call","call_id":"call_1","name":"outline_file",
            "arguments":r#"{"path":"lib.rs"}"#})
    }

    fn response(items: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"status":"completed","output":items})).unwrap()
    }

    #[test]
    fn responses_require_one_complete_authorized_action() {
        let tool = function();
        let valid = response(json!([tool]));
        assert!(matches!(parse(&valid, &[]), Err(Error::DisabledTool)));
        assert!(matches!(parse(&valid, &[Access::Read]), Ok(Step::Tool(_))));
        let mut unfinished = function();
        unfinished["status"] = json!("in_progress");
        let mut duplicate = function();
        duplicate["arguments"] = json!(r#"{"path":"a.rs","path":"b.rs"}"#);
        for items in [
            json!([tool, tool]),
            json!([unfinished]),
            json!([duplicate]),
            json!([{"type":"message","role":"assistant","content":[{"type":"refusal","refusal":"No"}]},tool]),
        ] {
            assert!(matches!(
                parse(&response(items), &[Access::Read]),
                Err(Error::InvalidTool)
            ));
        }
        assert!(matches!(
            parse(br#"{"status":"incomplete","output":[]}"#, &[]),
            Err(Error::Truncated)
        ));
        let huge =
            json!([{"type":"reasoning","encrypted_content":"a".repeat(MAX_CONTINUATION+1)},tool]);
        assert!(matches!(
            parse(&response(huge), &[Access::Read]),
            Err(Error::TooLarge)
        ));
    }

    #[test]
    fn continuation_state_compacts_only_at_exchange_boundaries() {
        let mut run = Run::new(Request {
            model: "model".into(),
            prompt: "Explain the code".into(),
            ..Default::default()
        })
        .unwrap();
        for id in ["first", "second"] {
            let mut tool = function();
            tool["call_id"] = json!(id);
            let items = json!([{"type":"reasoning","encrypted_content":id.repeat(MAX_CONTINUATION / 8)}, tool]);
            let Step::Tool(call) = parse(&response(items), &[Access::Read]).unwrap() else {
                panic!()
            };
            run.record(call, format!("{id} output"), Decision::Shared)
                .unwrap();
        }
        assert_eq!(run.trace.len(), 1);
        let body: Value =
            serde_json::from_slice(&run.body(Api::Responses, &[Access::Read]).unwrap()).unwrap();
        let input = body["input"].as_array().unwrap();
        assert_eq!(input.len(), 4);
        assert!(
            input[1]["encrypted_content"]
                .as_str()
                .unwrap()
                .starts_with("second")
        );
        assert_eq!(input[2]["call_id"], "second");
        assert_eq!(input[3]["output"], "second output");
        for protocol in [Api::ChatCompletions, Api::Messages] {
            let body = String::from_utf8(run.body(protocol, &[Access::Read]).unwrap()).unwrap();
            assert!(!body.contains("encrypted_content"));
            assert!(!body.contains("secondsecond"));
        }
    }
}
