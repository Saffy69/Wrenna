"""Run a CI check and surface the first useful failure in GitHub annotations."""

from collections import deque
import os
import subprocess
import sys


def annotation(lines):
    # Cargo's final "could not compile" line usually obscures the actual error.
    failure = next(
        (
            i
            for i, line in enumerate(lines)
            if line.startswith(("error:", "error[", "error C", "fatal error", "failures:"))
            or "panicked at" in line
            or "FAILED" in line
        ),
        max(0, len(lines) - 12),
    )
    excerpt = "\n".join(lines[failure : failure + 24])[:2800].strip()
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
        recent = deque(maxlen=240)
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
