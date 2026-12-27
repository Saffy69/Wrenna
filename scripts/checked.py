"""Run a CI check and surface the first useful failure in GitHub annotations."""

from collections import deque
import os
import subprocess
import sys


def annotation(lines):
    # Keep the assertion or compiler message even when later crates pass.
    failures = [
        i
        for i, line in enumerate(lines)
        if "panicked at" in line
        or line.startswith(("error[", "error C", "fatal error", "Traceback ("))
        or (line.startswith("error:") and not line.startswith(
            ("error: test failed", "error: could not compile", "error: could not execute")
        ))
    ]
    if not failures:
        failures = [max(0, len(lines) - 20)]
    excerpt = "\n".join(
        "\n".join(lines[start : start + 16])[:1600].strip() for start in failures[:3]
    )[:3800]
    return excerpt.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def run(args):
    with subprocess.Popen(
        args,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        errors="replace",
        encoding="utf-8",
    ) as process:
        recent = deque(maxlen=3000)
        for line in process.stdout:
            print(line, end="", flush=True)
            recent.append(line.rstrip())
        code = process.wait()
    if code and os.environ.get("GITHUB_ACTIONS") == "true":
        message = annotation(list(recent)) or f"Check exited with code {code}"
        print(f"::error::{message}", flush=True)
    return code


if __name__ == "__main__":
    sys.exit(run(sys.argv[1:]))
