"""Open the packaged desktop with a disposable profile and verify Sierra."""

import argparse
import os
import re
import sqlite3
import subprocess
import tempfile
import tomllib
from contextlib import closing
from pathlib import Path


def open_window(binary, project, profile, *args, shortcuts=False):
    result = subprocess.run(
        [str(binary), "--smoke-exit", *args],
        cwd=project,
        env={
            **os.environ,
            "FORGE_SMOKE_DIR": str(profile),
            "FORGE_SMOKE_KEYS": "1" if shortcuts else "0",
            "RUST_BACKTRACE": "1",
            "RUST_LOG": "warn,forge=info,wrenna=info",
        },
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=60,
    )
    log = re.sub(r"\x1b\[[0-9;]*m", "", result.stdout)
    required = ["Wrenna first frame recorded", "Wrenna smoke test exiting cleanly"]
    if shortcuts:
        required.append("Wrenna workspace, palette and terminal shortcuts verified")
        required.append("Wrenna extension catalog and detail navigation verified")
        required.append("Wrenna assistant navigation and model setup verified")
        required.append("Wrenna HTML expansion and field navigation verified")
        required.append("Wrenna line selection, movement and undo verified")
        required.append("Wrenna unsaved changes guard verified")
    if (
        result.returncode
        or not all(marker in log for marker in required)
        or re.search(r"panicked at|ERROR .*(?:forge_|wrenna)|Could not register bundled", log)
    ):
        raise RuntimeError(f"Desktop startup failed ({result.returncode})\n{log[-4000:]}")
    timing = re.search(r"startup_ms=([0-9.]+)", log)
    rss = re.search(r"rss_kib=(?:Some\()?([0-9]+)", log)
    print(
        "First frame and clean exit verified", *args,
        f"{float(timing[1]):.1f} ms" if timing else "",
        f"{int(rss[1]) / 1024:.1f} MiB RSS" if rss else "",
        flush=True,
    )


def verify_database(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("PRAGMA quick_check").fetchall() != [("ok",)]:
            raise RuntimeError(f"Database check failed in {path.name}")


def check_explorer_details(binary, version):
    import ctypes
    import struct

    path = str(binary)
    if ctypes.windll.shell32.ExtractIconExW(path, -1, None, None, 0) != 1:
        raise RuntimeError("Missing Windows application icon")
    api = ctypes.windll.version
    size = api.GetFileVersionInfoSizeW(path, None)
    info = ctypes.create_string_buffer(size)
    if not size or not api.GetFileVersionInfoW(path, 0, size, info):
        raise RuntimeError("Missing Windows version resource")
    # The root record starts with the fixed version signature, structure
    # version, file version and product version (high and low DWORDs).
    start = ctypes.c_void_p()
    length = ctypes.c_uint()
    if not api.VerQueryValueW(info, "\\", ctypes.byref(start), ctypes.byref(length)) or length.value < 24:
        raise RuntimeError("Invalid Windows version resource")
    signature, _, *numbers = struct.unpack("<6I", ctypes.string_at(start, 24))
    major, minor, patch = map(int, version.split("."))
    if signature != 0xFEEF04BD or numbers != [major << 16 | minor, patch << 16] * 2:
        raise RuntimeError(f"Windows version resource does not match {version}")
    for field, expected in {
        "ProductName": "Wrenna",
        "FileDescription": "Wrenna code editor",
        "OriginalFilename": "wrenna.exe",
        "InternalName": "wrenna",
    }.items():
        key = rf"\StringFileInfo\040904b0\{field}"
        if not api.VerQueryValueW(info, key, ctypes.byref(start), ctypes.byref(length)):
            raise RuntimeError(f"Missing Windows metadata for {field}")
        if ctypes.wstring_at(start) != expected:
            raise RuntimeError(f"Incorrect Windows metadata for {field}")
    print("Verified Windows icon, application name and Explorer version", version)


def smoke(binary):
    with (Path(__file__).resolve().parents[1] / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    if os.name == "nt":
        check_explorer_details(binary, version)
    reported = subprocess.check_output([binary, "--version"], timeout=15, text=True).strip()
    if reported != f"Wrenna {version}":
        raise RuntimeError(f"Expected Wrenna {version}, got {reported!r}")
    help_text = subprocess.check_output([binary, "--help"], timeout=15, text=True)
    if f"Wrenna {version}" not in help_text or "Usage: wrenna " not in help_text:
        raise RuntimeError("The command-line help does not match the Wrenna executable")
    with tempfile.TemporaryDirectory(prefix="Wrenna checks ") as tmp:
        root = Path(tmp).resolve()
        profile, project = root / "profile", root / "test project"
        project.mkdir()
        (project / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
        open_window(binary, project, profile)
        verify_database(profile / "data" / "forge.db")
        if (profile / "data" / "Examples").exists() or (profile / "data" / "example").exists():
            raise RuntimeError("A regular launch installed an example")
        with closing(sqlite3.connect((profile / "data" / "forge.db").as_uri() + "?mode=ro", uri=True)) as db:
            if db.execute("SELECT name FROM recent_workspaces").fetchall() != [(project.name,)]:
                raise RuntimeError("The fresh profile includes an unexpected workspace")
        other = root / "Route planner"
        other.mkdir()
        selected = other / "trail notes.md"
        selected.write_bytes(b"# Trails\n")
        open_window(binary, project, profile, str(selected))
        with closing(sqlite3.connect((profile / "data" / "forge.db").as_uri() + "?mode=ro", uri=True)) as db:
            latest = db.execute(
                "SELECT name FROM recent_workspaces ORDER BY last_opened DESC LIMIT 1"
            ).fetchone()
            if latest != (other.name,):
                raise RuntimeError("Explicit file path did not override the previous project")
        if selected.read_bytes() != b"# Trails\n":
            raise RuntimeError("Opening the file changed its contents")
        open_window(binary, project, profile, "--sierra", shortcuts=True)
        print("Verified shortcuts, Assistant, model setup, HTML snippets, Extensions, theme, terminal and Quit")
        example = profile / "data" / "example"
        verify_database(example / "forge.db")
        source = example / "Examples" / "Sierra" / "src" / "main.rs"
        original = source.read_bytes()
        if not original:
            raise RuntimeError("The example project is empty")
        edited = original + b"\n// Saved change\n"
        source.write_bytes(edited)
        open_window(binary, project, profile, "--sierra")
        if source.read_bytes() != edited:
            raise RuntimeError("Reopening Sierra overwrote an edit")
        verify_database(example / "forge.db")
        print("Project and Sierra profiles verified, saved edit preserved")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    smoke(parser.parse_args().binary.resolve(strict=True))
