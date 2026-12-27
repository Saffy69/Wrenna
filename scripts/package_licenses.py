"""Collect target-specific notices from locked Cargo archives, offline."""

from collections import defaultdict
import hashlib
import io
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import tarfile
import tomllib


NOTICE = re.compile(
    r"^(?:THIRD[-_. ]?PARTY[-_. ]?)?"
    r"(LICEN[CS]ES?|COPYING|COPYRIGHT|NOTICES?|UNLICENSE|AUTHORS|PATENTS)($|[._-])", re.I
)
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def dependencies(root, target):
    # cargo metadata may resolve extra optional features and dev dependencies.
    tree = subprocess.check_output(
        [
            "cargo", "tree", "--locked", "--offline", "-p", "forge-desktop",
            "--target", target, "--edges", "normal,build", "--prefix", "none",
            "--format", "{p}", "--color", "never",
        ],
        cwd=root, encoding="utf-8",
    )
    with (root / "Cargo.lock").open("rb") as stream:
        packages = tomllib.load(stream)["package"]
    locked = {(p["name"], p["version"]): p for p in packages}
    if len(locked) != len(packages):
        raise ValueError("Ambiguous package versions from multiple Cargo sources")
    selected = set()
    for line in tree.splitlines():
        name, version, *_ = line.split()
        selected.add((name, version.removeprefix("v")))
    for key in sorted(selected):
        package = locked[key]
        if "source" not in package and key[0].startswith("forge-"):
            continue  # First-party workspace member.
        if package.get("source") != REGISTRY:
            raise ValueError(f"Unsupported dependency source for {key}")
        yield package


def notice_text(archive, member):
    data = archive.extractfile(member).read().replace(b"\r\n", b"\n")
    try:
        return data.decode("utf-8-sig").rstrip()
    except UnicodeDecodeError:
        return data.decode("latin-1").rstrip()


def crate_notices(cache, package):
    # Use the original crate instead of scanning a possibly modified source tree.
    stem = f"{package['name']}-{package['version']}"
    for path in cache.glob(f"*/{stem}.crate"):
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() == package["checksum"]:
            break
    else:
        raise ValueError(f"Missing or mismatched locked archive for {stem} in Cargo's cache")

    texts, manifest = {}, None
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for member in archive:
            path = PurePosixPath(member.name).relative_to(stem)
            if not member.isfile():
                continue
            if path.name == "Cargo.toml" and len(path.parts) == 1:
                manifest = tomllib.load(archive.extractfile(member))["package"]
            # Some crates put individual SPDX texts in LICENSES/ instead.
            in_licenses = path.parent.name.lower() in {"licenses", "licences"}
            if (NOTICE.match(path.name) or in_licenses) and path.suffix.lower() not in {
                ".rs", ".c", ".h", ".py", ".png", ".js", ".svg", ".yml", ".yaml",
            }:
                if body := notice_text(archive, member):
                    texts[str(path)] = body
        if manifest is None:
            raise ValueError(f"Missing Cargo.toml for {stem}")
        if "license-file" in manifest:
            filename = str(PurePosixPath(manifest["license-file"]))
            texts[filename] = notice_text(archive, f"{stem}/{filename}")
        declared = manifest.get("license")
        if not declared and not texts:
            raise ValueError(f"No license information for {stem}")
    return declared or "See Notices.txt", texts


def write_licenses(root, out, target, version):
    out.mkdir()
    for font in ("Inter", "JetBrainsMono"):
        filename = f"{font}-OFL.txt"
        shutil.copyfile(root / "assets/fonts" / filename, out / filename)
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], cwd=root, encoding="utf-8")
    rust_notices = Path(sysroot.strip()) / "share/doc/rust/COPYRIGHT-library.html"
    shutil.copyfile(rust_notices, out / "Rust-library.html")

    # Cargo resolves relative CARGO_HOME from the directory where cargo tree runs.
    cache = root / os.environ.get("CARGO_HOME", Path.home() / ".cargo") / "registry/cache"
    crates, missing = [], []
    notices = defaultdict(list)
    for package in dependencies(root, target):
        name, number = package["name"], package["version"]
        declared, texts = crate_notices(cache, package)
        crates.append(f"{name} {number}\n{declared}\nhttps://crates.io/crates/{name}/{number}")
        if not texts:
            missing.append(f"{name} {number} {declared}")
        for filename, body in sorted(texts.items()):
            notices[body].append(f"{name} {number}  {filename}")
    if not notices:
        raise ValueError("Empty dependency notice set")
    with (out / "Crates.txt").open("w", encoding="utf-8", newline="\n") as stream:
        stream.write(f"FORGE {version} normal and build dependencies for {target}\n\n")
        stream.write("\n\n".join(crates) + "\n")
    with (out / "Notices.txt").open("w", encoding="utf-8", newline="\n") as stream:
        stream.write("Upstream notices grouped by text. See Crates.txt for sources.\n")
        for body, sources in sorted(notices.items(), key=lambda pair: -len(pair[1])):
            stream.write("\n" + "=" * 72 + "\n" + "\n".join(sources) + "\n\n" + body + "\n")
    with (out / "Declared-only.txt").open("w", encoding="utf-8", newline="\n") as stream:
        stream.write("No separate notice found in these crates. See Crates.txt for sources.\n\n")
        stream.write("\n".join(missing) + "\n")
    print(f"{len(crates)} crates, {len(notices)} distinct notices, {len(missing)} declarations only")
