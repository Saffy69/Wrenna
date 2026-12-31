//! Decode both chat completions JSON and incremental server-sent events.
//! Network chunk boundaries can occur inside UTF-8 sequences or CRLF pairs.
use super::{Api, Error, MAX_ANSWER, Result, agent, valid_model};
use serde_json::Value;

pub const WIRE_LIMIT: usize = 4 * 1024 * 1024;
const MAX_EVENT: usize = 512 * 1024;

fn decode(data: &[u8]) -> Result<Value> {
    serde_json::from_slice(data).map_err(|_| Error::Response)
}

pub fn models(body: &[u8]) -> Result<Vec<String>> {
    let body = decode(body)?;
    let entries = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or(Error::Response)?;
    let mut ids = entries
        .iter()
        .filter_map(|entry| entry.get("id")?.as_str())
        .filter(|id| valid_model(id))
        .take(1024)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err(Error::EmptyModels);
    }
    Ok(ids)
}

pub struct Decoder {
    protocol: Api,
    received: usize,
    plain_json: Option<bool>,
    line: Vec<u8>,
    event: Vec<u8>,
    output: String,
    cr: bool,
    finished: bool,
    done: bool,
    started: bool,
    next_block: u64,
    block: Option<Block>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Text,
    Thinking,
    RedactedThinking,
}

impl Decoder {
    pub fn new(protocol: Api) -> Self {
        Self {
            protocol,
            received: 0,
            plain_json: None,
            line: Vec::new(),
            event: Vec::new(),
            output: String::new(),
            cr: false,
            finished: false,
            done: false,
            started: false,
            next_block: 0,
            block: None,
        }
    }

    pub fn push(&mut self, bytes: &[u8], mut emit: impl FnMut(&str)) -> Result<bool> {
        self.received += bytes.len();
        if self.received > WIRE_LIMIT {
            return Err(Error::TooLarge);
        }
        // Some compatible servers omit Content-Type or return a single
        // response despite stream=true. Avoid relying on chunk boundaries.
        if self.plain_json.is_none() {
            self.plain_json = bytes
                .iter()
                .find(|b| !b.is_ascii_whitespace())
                .map(|b| *b == b'{');
        }
        match self.plain_json {
            None => return Ok(false),
            Some(true) => {
                self.line.extend_from_slice(bytes);
                return Ok(false);
            }
            Some(false) => {}
        }
        for &byte in bytes {
            if byte == b'\n' && self.cr {
                self.cr = false;
                continue;
            }
            self.cr = byte == b'\r';
            if matches!(byte, b'\r' | b'\n') {
                self.flush_line(&mut emit)?;
                if self.done {
                    break;
                }
            } else {
                self.line.push(byte);
                if self.line.len() > MAX_EVENT {
                    return Err(Error::TooLarge);
                }
            }
        }
        Ok(self.done)
    }

    fn flush_line(&mut self, emit: &mut impl FnMut(&str)) -> Result<()> {
        if self.line.is_empty() {
            return self.flush_event(emit);
        }
        if let Some(value) = self.line.strip_prefix(b"data:") {
            if !self.event.is_empty() {
                self.event.push(b'\n');
            }
            self.event
                .extend_from_slice(value.strip_prefix(b" ").unwrap_or(value));
            if self.event.len() > MAX_EVENT {
                return Err(Error::TooLarge);
            }
        }
        self.line.clear();
        Ok(())
    }

    fn flush_event(&mut self, emit: &mut impl FnMut(&str)) -> Result<()> {
        let data = self.event.trim_ascii();
        if !data.is_empty() {
            if self.protocol == Api::ChatCompletions && data == b"[DONE]" {
                self.done = true;
            } else {
                let event = decode(data)?;
                match self.protocol {
                    Api::ChatCompletions => self.openai(event, false, emit)?,
                    Api::Responses => self.responses(&event, emit)?,
                    Api::Messages => self.anthropic(&event, emit)?,
                }
            }
        }
        self.event.clear();
        Ok(())
    }

    fn append(&mut self, text: &str, emit: &mut impl FnMut(&str)) -> Result<()> {
        if self.output.len() + text.len() > MAX_ANSWER {
            return Err(Error::TooLarge);
        }
        if text.contains('\0') {
            return Err(Error::Response);
        }
        if !text.is_empty() {
            self.output.push_str(text);
            emit(text);
        }
        Ok(())
    }

    fn openai(&mut self, value: Value, plain: bool, emit: &mut impl FnMut(&str)) -> Result<()> {
        let choices = value
            .get("choices")
            .and_then(Value::as_array)
            .ok_or(Error::Response)?;
        // A trailing usage event can contain no choices.
        if !plain && choices.is_empty() && value.get("usage").is_some() {
            return Ok(());
        }
        let [first] = choices.as_slice() else {
            return Err(Error::Response);
        };
        if self.finished {
            return Err(Error::Response);
        }
        match first.get("finish_reason").and_then(Value::as_str) {
            Some("stop") => self.finished = true,
            Some("length") => return Err(Error::Truncated),
            Some(_) => return Err(Error::Response),
            None => {}
        }
        let channel = if plain { "message" } else { "delta" };
        let content = &first[channel];
        if !content["function_call"].is_null()
            || (!content["tool_calls"].is_null()
                && !content["tool_calls"].as_array().is_some_and(Vec::is_empty))
        {
            return Err(Error::Response);
        }
        if let Some(text) = first
            .get(channel)
            .and_then(|c| c.get("content"))
            .and_then(Value::as_str)
        {
            self.append(text, emit)?;
        }
        Ok(())
    }

    fn responses(&mut self, event: &Value, emit: &mut impl FnMut(&str)) -> Result<()> {
        match event["type"].as_str().ok_or(Error::Response)? {
            "response.output_text.delta" | "response.refusal.delta" => {
                self.append(event["delta"].as_str().ok_or(Error::Response)?, emit)?;
            }
            "response.completed" => {
                // Require an authoritative final response. Never apply a
                // partial edit, or mix text from different streamed items.
                let final_body =
                    serde_json::to_vec(&event["response"]).map_err(|_| Error::Response)?;
                let agent::Step::Done(final_text) = agent::parse(Api::Responses, &final_body, &[])?
                else {
                    return Err(Error::Response);
                };
                if self.output.is_empty() {
                    self.append(&final_text, emit)?;
                } else if self.output != final_text {
                    return Err(Error::Response);
                }
                self.done = true;
            }
            "response.incomplete" => return Err(Error::Truncated),
            "response.failed" | "error" => return Err(Error::Response),
            "response.function_call_arguments.delta" | "response.function_call_arguments.done" => {
                return Err(Error::InvalidTool);
            }
            // Ignore progress, reasoning, annotations and duplicate text
            // in item-level completion events. Only answer deltas render.
            _ => {}
        }
        Ok(())
    }

    fn anthropic(&mut self, event: &Value, emit: &mut impl FnMut(&str)) -> Result<()> {
        let kind = event["type"].as_str().ok_or(Error::Response)?;
        let current_index = event["index"].as_u64() == Some(self.next_block);
        match kind {
            "error" => {
                return Err(match event["error"]["type"].as_str() {
                    Some("authentication_error" | "permission_error") => Error::Authentication,
                    Some("rate_limit_error") => Error::RateLimit,
                    Some("overloaded_error") => Error::Http(529),
                    _ => Error::Response,
                });
            }
            "message_start" if !self.started => self.started = true,
            "content_block_start"
                if self.started && !self.finished && self.block.is_none() && current_index =>
            {
                let block = &event["content_block"];
                self.block = Some(match block["type"].as_str() {
                    Some("text") => {
                        self.append(block["text"].as_str().ok_or(Error::Response)?, emit)?;
                        Block::Text
                    }
                    Some("thinking") => Block::Thinking,
                    Some("redacted_thinking") => Block::RedactedThinking,
                    _ => return Err(Error::Response),
                });
            }
            "content_block_delta" if current_index => {
                let delta = &event["delta"];
                match (self.block, delta["type"].as_str()) {
                    (Some(Block::Text), Some("text_delta")) => {
                        self.append(delta["text"].as_str().ok_or(Error::Response)?, emit)?;
                    }
                    (Some(Block::Text), Some("citations_delta"))
                    | (Some(Block::Thinking), Some("thinking_delta" | "signature_delta")) => {}
                    _ => return Err(Error::Response),
                }
            }
            "content_block_stop" if current_index && self.block.is_some() => {
                self.block = None;
                self.next_block += 1;
            }
            "message_delta" if self.started && self.block.is_none() && !self.finished => {
                match event["delta"]["stop_reason"].as_str() {
                    Some("end_turn" | "stop_sequence") => self.finished = true,
                    Some("max_tokens") => return Err(Error::Truncated),
                    _ => return Err(Error::Response),
                }
            }
            "message_stop" if self.finished => self.done = true,
            "message_start"
            | "content_block_start"
            | "content_block_delta"
            | "content_block_stop"
            | "message_delta"
            | "message_stop" => {
                return Err(Error::Response);
            }
            // Anthropic can add new event types. Unknown events and pings do
            // not contribute text or change the message state.
            _ => {}
        }
        Ok(())
    }

    pub fn finish(mut self, mut emit: impl FnMut(&str)) -> Result<String> {
        if self.plain_json == Some(true) {
            match self.protocol {
                Api::ChatCompletions => self.openai(decode(&self.line)?, true, &mut emit)?,
                Api::Messages | Api::Responses => {
                    let agent::Step::Done(text) = agent::parse(self.protocol, &self.line, &[])?
                    else {
                        return Err(Error::Response);
                    };
                    self.append(&text, &mut emit)?;
                }
            }
        } else {
            self.flush_line(&mut emit)?;
            self.flush_event(&mut emit)?;
            if !(self.done || self.protocol == Api::ChatCompletions && self.finished) {
                return Err(Error::Response);
            }
        }
        if self.output.trim().is_empty() {
            return Err(Error::Response);
        }
        Ok(self.output)
    }
}
