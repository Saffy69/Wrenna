"""Run a debug Wrenna window against a disposable, local tool-calling server.

Usage: python scripts/smoke_agent.py target/debug/wrenna

Requires a desktop display. All fixture files and the app profile are created
under target and removed on exit. No model service, account or API key needed.
"""

import argparse
import json
import os
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


SOURCE = b'fn main() { println!("before"); } // local-only-note\n'
STATUS = "pub const READY: bool = true;\n"
MODEL = "forge-agent-smoke"
TOOLS = {
    "plan", "read_file", "open_file", "outline_file", "search_code",
    "diagnostics", "list_files", "edit_files", "inspect_editor",
}
STEPS = [
    ("plan", {"steps": "Check the sample, update two files, verify changes."}, "Plan updated."),
    ("inspect_editor", {"view": "tabs"}, "Active  ·  main.rs  ·  Rust  ·  saved"),
    ("inspect_editor", {"view": "selection"}, "Cursor 1:1"),
    ("read_file", {"path": "main.rs", "start": "1"}, "User withheld the result."),
    ("edit_files", {"changes": [
        {"path": "main.rs", "before": "before", "after": "after"},
        {"path": "src/status.rs", "before": "", "after": STATUS},
    ]}, "Saved main.rs, src/status.rs"),
    ("outline_file", {"path": "src/status.rs"}, "Constant  READY"),
    ("search_code", {"query": "READY", "filter": "src/"}, "src/status.rs:1  pub const READY"),
    ("open_file", {"path": "main.rs", "line": "1"}, "User denied this action."),
]


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def response(body, step):
    require(step <= len(STEPS), "Unexpected extra model request")
    require(body["model"] == MODEL and body["stream"] is False, "Wrong model or mode")
    require(body["parallel_tool_calls"] is False, "Expected single tool calls")
    names = {tool["function"]["name"] for tool in body["tools"]}
    require(names == TOOLS, "Available tools differ from selected permissions")
    require("local-only-note" not in json.dumps(body), "A withheld file escaped the review")
    messages = body["messages"]
    require(len(messages) == 2 + 2 * step, "Missing or duplicated tool turn")
    require(messages[0]["role"] == "system" and messages[1]["role"] == "user", "Wrong roles")
    require(messages[1]["content"].endswith("test"), "Prompt was not typed into the composer")
    for i, (name, args, expected) in enumerate(STEPS[:step]):
        assistant, result = messages[2 + 2 * i:4 + 2 * i]
        call, = assistant["tool_calls"]
        require(call["id"] == result["tool_call_id"] == f"call_{i}", "Tool result lost its ID")
        require(call["function"]["name"] == name, "Unexpected tool name")
        require(json.loads(call["function"]["arguments"]) == args, "Tool arguments changed")
        require(result["role"] == "tool", "Wrong result role")
        require(expected in result["content"].replace("\\", "/"), f"Unexpected {name} result")
    message = {"role": "assistant", "content": "Verified two changes."}
    finish = "stop"
    if step < len(STEPS):
        name, args, _ = STEPS[step]
        message["content"] = None
        message["tool_calls"] = [{
            "id": f"call_{step}", "type": "function",
            "function": {"name": name, "arguments": json.dumps(args)},
        }]
        finish = "tool_calls"
    return {"choices": [{"index": 0, "finish_reason": finish, "message": message}]}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        self.connection.settimeout(5)
        try:
            require(self.path == "/v1/chat/completions", "Unexpected endpoint")
            require("authorization" not in self.headers and "x-api-key" not in self.headers,
                    "The request included a credential")
            size = int(self.headers["Content-Length"])
            require(0 < size <= 128 * 1024, "Unexpected request size")
            request = json.loads(self.rfile.read(size))
            data = json.dumps(response(request, self.server.step)).encode()
            self.server.step += 1
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        except Exception as error:
            self.server.error = error
            self.send_error(400)


def run(binary):
    target = Path(__file__).resolve().parents[1] / "target"
    target.mkdir(exist_ok=True)
    with (
        tempfile.TemporaryDirectory(dir=target, prefix="wrenna-agent-") as tmp,
        HTTPServer(("127.0.0.1", 0), Handler) as server,
    ):
        root = Path(tmp).resolve()
        project = root / "fixture"
        project.mkdir()
        source = project / "main.rs"
        source.write_bytes(SOURCE)
        env = {k: v for k, v in os.environ.items() if not k.startswith(("FORGE_", "WRENNA_"))}
        env.update({
            "FORGE_SMOKE_DIR": str(root / "profile"),
            "FORGE_SMOKE_AGENT": "1",
            "FORGE_AI_BASE_URL": f"http://127.0.0.1:{server.server_port}/v1",
            "FORGE_AI_MODEL": MODEL,
            "RUST_LOG": "warn,forge=info,wrenna=info",
            "RUST_BACKTRACE": "1",
        })
        server.step, server.error = 0, None
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            process = subprocess.run(
                [str(binary), "--smoke-exit", str(project)], cwd=project, env=env,
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                text=True, encoding="utf-8", errors="replace", timeout=90,
            )
        finally:
            server.shutdown()
            worker.join()
        if server.error is not None:
            raise RuntimeError("Invalid agent request") from server.error
        log = process.stdout
        require(process.returncode == 0 and "Wrenna smoke test exiting cleanly" in log,
                f"Desktop agent check failed ({process.returncode})\n{log[-4000:]}")
        require("Wrenna agent plan, permissions, two-file edit and result review verified" in log,
                "Agent smoke did not run. Use the debug build.")
        require(server.step == len(STEPS) + 1, "Agent stopped before the final answer")
        require(source.read_bytes() == SOURCE.replace(b"before", b"after"), "Existing file mismatch")
        require((project / "src/status.rs").read_bytes() == STATUS.encode(), "Created file mismatch")
        require({p.relative_to(project).as_posix() for p in project.rglob("*")} ==
                {"main.rs", "src", "src/status.rs"}, "Unexpected workspace changes")
        print("Verified planning, tabs, cursor, withholding, two-file edit, outline, search and decline.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    run(parser.parse_args().binary.resolve(strict=True))
