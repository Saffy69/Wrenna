//! Decode both chat completions JSON and incremental server-sent events.
//! Network chunk boundaries can occur inside UTF-8 sequences or CRLF pairs.
use super::{Error, MAX_ANSWER, Result, valid_model};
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

#[derive(Default)]
pub struct Decoder {
    received: usize,
    plain_json: Option<bool>,
    line: Vec<u8>,
    event: Vec<u8>,
    output: String,
    cr: bool,
    finished: bool,
    done: bool,
}

impl Decoder {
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
            if data == b"[DONE]" {
                self.done = true;
            } else {
                self.message(decode(data)?, false, emit)?;
            }
        }
        self.event.clear();
        Ok(())
    }

    fn message(&mut self, value: Value, plain: bool, emit: &mut impl FnMut(&str)) -> Result<()> {
        let choices = value
            .get("choices")
            .and_then(Value::as_array)
            .ok_or(Error::Response)?;
        // A trailing usage event can contain no choices.
        if !plain && choices.is_empty() && value.get("usage").is_some() {
            return Ok(());
        }
        let first = choices.first().ok_or(Error::Response)?;
        match first.get("finish_reason").and_then(Value::as_str) {
            Some("stop") => self.finished = true,
            Some("length") => return Err(Error::Truncated),
            Some(_) => return Err(Error::Response),
            None => {}
        }
        let channel = if plain { "message" } else { "delta" };
        if let Some(text) = first
            .get(channel)
            .and_then(|c| c.get("content"))
            .and_then(Value::as_str)
        {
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
        }
        Ok(())
    }

    pub fn finish(mut self, mut emit: impl FnMut(&str)) -> Result<String> {
        if self.plain_json == Some(true) {
            self.message(decode(&self.line)?, true, &mut emit)?;
        } else {
            self.flush_line(&mut emit)?;
            self.flush_event(&mut emit)?;
            if !self.done && !self.finished {
                return Err(Error::Response);
            }
        }
        if self.output.trim().is_empty() {
            return Err(Error::Response);
        }
        Ok(self.output)
    }
}
