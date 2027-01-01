//! Formatting reads a snapshot and applies one undoable edit, never a disk write.
use super::*;
use std::{
    io::{self, Write},
    process::Stdio,
};

fn format_json(input: &str) -> io::Result<String> {
    // Validate first, then only touch whitespace outside strings. Deserializing
    // into Value and re-serializing can reorder keys or round large numbers.
    serde_json::from_str::<serde::de::IgnoredAny>(input)?;
    let mut depth = 0;
    let mut out = String::new();
    let mut quoted = false;
    let mut escape = false;
    let mut prev = ' ';
    let newline = |out: &mut String, depth| {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    };
    for ch in input.chars() {
        if quoted {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                quoted = false;
                prev = ch;
            }
            continue;
        }
        if ch.is_ascii_whitespace() {
            continue;
        }
        if out.len() > files::MAX_BYTES as usize || depth > 128 {
            return Err(io::Error::other(
                "Formatted document would exceed editor limits",
            ));
        }
        let opened = matches!(prev, '[' | '{');
        if matches!(ch, ']' | '}') {
            depth -= 1;
            if !opened {
                newline(&mut out, depth);
            }
        } else if opened || prev == ',' {
            newline(&mut out, depth);
        }
        out.push(ch);
        match ch {
            '[' | '{' => depth += 1,
            ':' => out.push(' '),
            '"' => quoted = true,
            _ => (),
        }
        prev = ch;
    }
    out.push('\n');
    Ok(out)
}

fn format_source(lang: &str, text: &str) -> io::Result<String> {
    let mut command = match lang {
        "JSON" => return format_json(text),
        "Rust" => {
            let mut c = project_tools::quiet_command("rustfmt");
            c.args([
                "--emit",
                "stdout",
                "--edition",
                "2024",
                "--config",
                "skip_children=true",
            ]);
            c
        }
        "Go" => project_tools::quiet_command("gofmt"),
        _ => {
            return Err(io::Error::other(
                "Formatting is available for Rust, Go and JSON, and for TypeScript and JavaScript with language support.",
            ));
        }
    };
    let tool = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| io::Error::other(format!("{tool}: {err}")))?;
    let mut stdin = child.stdin.take().unwrap();
    let result = std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(text.as_bytes()));
        let output = child.wait_with_output()?;
        let written = writer
            .join()
            .map_err(|_| io::Error::other("Formatter input failed"))?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "{tool}  ·  {}",
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(400)
                    .collect::<String>()
            )));
        }
        written?;
        Ok(output.stdout)
    })?;
    if result.len() as u64 > files::MAX_BYTES || (result.is_empty() && !text.trim().is_empty()) {
        return Err(io::Error::other(
            "Formatter returned an invalid buffer size",
        ));
    }
    String::from_utf8(result).map_err(io::Error::other)
}

impl ForgeShell {
    pub(super) fn format_document(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(tab) = self.workspace.current() else {
            return;
        };
        let Some(state) = tab.state.clone() else {
            return;
        };
        let lang = tab.language();
        if !matches!(lang, "Rust" | "Go" | "JSON") && self.format_with_server(cx) {
            return;
        }
        let Some(tab) = self.workspace.current() else {
            return;
        };
        let before = state.read(cx).text().clone();
        if before.len() > 1024 * 1024 || tab.endings == editor::Endings::Mixed {
            self.file_error("Format files up to 1 MiB with consistent line endings.");
            return;
        }
        if self.ui.formatting {
            return;
        }
        self.ui.formatting = true;
        cx.spawn_in(window, async move |this, cx| {
            let input = before.clone();
            let result = cx
                .background_executor()
                .spawn(async move { format_source(lang, &input.to_string()) })
                .await;
            let _ = this.update_in(cx, |s, window, cx| {
                s.ui.formatting = false;
                cx.notify();
                if s.workspace.current().and_then(|t| t.state.as_ref()) != Some(&state)
                    || state.read(cx).text() != &before
                    || s.ui.sheet.is_some()
                {
                    return;
                }
                match result {
                    Ok(after) if before != after.as_str() => state.update(cx, |v, cx| {
                        let pos = v.cursor_position();
                        v.replace_all(after, window, cx);
                        v.set_cursor_position(pos, window, cx);
                    }),
                    Ok(_) => (),
                    Err(e) => s.file_error(e),
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_formatting_keeps_number_spelling_key_order_and_escapes() {
        let original = r#"{"z":[1e100,9007199254740993],"a":"\"{} ,:","a":{}}"#;
        let pretty = format_json(original).unwrap();
        assert_eq!(
            pretty,
            "{\n  \"z\": [\n    1e100,\n    9007199254740993\n  ],\n  \"a\": \"\\\"{} ,:\",\n  \"a\": {}\n}\n"
        );
        assert_eq!(format_json(&pretty).unwrap(), pretty);
        assert!(format_json("{incomplete").is_err());
    }
}
