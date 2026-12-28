"""Collect target-specific notices from locked Cargo archives, offline."""

from collections import defaultdict
import hashlib
import io
import json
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
NOTICES = Path(__file__).resolve().with_name("notices")
ASSET_LICENSES = {
    "Inter-OFL.txt": "assets/fonts/Inter-OFL.txt",
    "JetBrainsMono-OFL.txt": "assets/fonts/JetBrainsMono-OFL.txt",
    "Extension-art.txt": "assets/extension-art/NOTICES.txt",
}


def load_notices(folder):
    """Validate the offline copies once, even for other platforms' crates."""
    with (folder / "sources.toml").open("rb") as stream:
        index = tomllib.load(stream)
    texts, sources = {}, {}
    for name, (path, checksum) in index["texts"].items():
        data = (folder / f"{name}.txt").read_bytes()
        if not data.strip() or hashlib.sha256(data).hexdigest() != checksum:
            raise ValueError(f"Mismatched upstream notice {name}")
        texts[name] = path, data.decode("utf-8").rstrip()
    for source in index["source"]:
        if set(source["texts"]) - texts.keys() or (
            "review" in source and source["review"] not in index["review"]
        ):
            raise ValueError(f"Unknown notice or review for {source['crates']}")
        for stem in source["crates"]:
            if stem in sources:
                raise ValueError(f"Duplicate notice source for {stem}")
            sources[stem] = source
    return texts, sources, index["review"]


UPSTREAM, SOURCES, REVIEW = load_notices(NOTICES)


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

    source = SOURCES.get(stem)
    texts, manifest, git = {}, None, {}
    copyrights = set()
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for member in archive:
            path = PurePosixPath(member.name).relative_to(stem)
            if not member.isfile():
                continue
            if path.name == "Cargo.toml" and len(path.parts) == 1:
                manifest = tomllib.load(archive.extractfile(member))["package"]
            if source and str(path) == ".cargo_vcs_info.json":
                git = json.load(archive.extractfile(member))["git"]
            if source and source.get("copyright") and path.suffix == ".rs":
                # AccessKit and Pathfinder carry additional file-level attributions.
                for line in archive.extractfile(member):
                    if line.startswith(b"// Copyright "):
                        copyrights.add(line.decode("utf-8").rstrip())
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
    if source:
        repository = source["repository"]
        revision = git.get("sha1", package["checksum"])
        if (
            manifest.get("name") != package["name"]
            or manifest.get("version") != package["version"]
            or manifest.get("repository") != repository
            or git.get("dirty")
            or revision != source["revision"]
        ):
            raise ValueError(f"Mismatched upstream notice source for {stem}")
        for key in source["texts"]:
            path, text = UPSTREAM[key]
            url = path if path.startswith("https://") else f"{repository}/blob/{revision}/{path}"
            texts[url] = text
        if source.get("copyright"):
            if not copyrights:
                raise ValueError(f"Missing source copyright lines for {stem}")
            texts["Rust source headers"] = "\n".join(sorted(copyrights))
    if not texts and not (source and source.get("review")):
        raise ValueError(f"Unreviewed declaration for {stem}. Check scripts/notices/sources.toml")
    return declared or "See Notices.txt", texts


def copy_asset_licenses(root, out):
    for filename, source in ASSET_LICENSES.items():
        data = (root / source).read_bytes()
        if not data.strip():
            raise ValueError(f"Empty asset notice {source}")
        (out / filename).write_bytes(data)


def write_licenses(root, out, target, version):
    out.mkdir()
    copy_asset_licenses(root, out)
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], cwd=root, encoding="utf-8")
    rust_notices = Path(sysroot.strip()) / "share/doc/rust/COPYRIGHT-library.html"
    shutil.copyfile(rust_notices, out / "Rust-library.html")

    # Cargo resolves relative CARGO_HOME from the directory where cargo tree runs.
    cache = root / os.environ.get("CARGO_HOME", Path.home() / ".cargo") / "registry/cache"
    crates, review = [], defaultdict(list)
    notices = defaultdict(list)
    for package in dependencies(root, target):
        name, number = package["name"], package["version"]
        declared, texts = crate_notices(cache, package)
        crates.append(f"{name} {number}\n{declared}\nhttps://crates.io/crates/{name}/{number}")
        if reason := SOURCES.get(f"{name}-{number}", {}).get("review"):
            review[reason].append(f"{name} {number} {declared}")
        for filename, body in sorted(texts.items()):
            notices[body].append(f"{name} {number}  {filename}")
    if not notices:
        raise ValueError("Empty dependency notice set")
    with (out / "Crates.txt").open("w", encoding="utf-8", newline="\n") as stream:
        stream.write(f"Wrenna {version} normal and build dependencies for {target}\n\n")
        stream.write("\n\n".join(crates) + "\n")
    with (out / "Notices.txt").open("w", encoding="utf-8", newline="\n") as stream:
        stream.write("License texts and notices grouped by content. See Crates.txt for sources.\n")
        for body, sources in sorted(notices.items(), key=lambda pair: -len(pair[1])):
            stream.write("\n" + "=" * 72 + "\n" + "\n".join(sources) + "\n\n" + body + "\n")
    with (out / "Declared-only.txt").open("w", encoding="utf-8", newline="\n") as stream:
        stream.write("Declarations requiring review. See Crates.txt and Notices.txt for sources.\n")
        for reason, packages in sorted(review.items()):
            stream.write("\n" + REVIEW[reason] + "\n" + "\n".join(packages) + "\n")
    count = sum(map(len, review.values()))
    print(f"{len(crates)} crates, {len(notices)} distinct notices, {count} declarations for review")
