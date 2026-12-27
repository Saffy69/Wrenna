"""Check or regenerate the FORGE catalog from reviewed, immutable JSON files."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1] / "extensions"
INDEX = ROOT / "index.json"
# Retire an entire package by adding its ID here. Keep its published files.
RETIRED = frozenset()


def version(value):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", value):
        raise ValueError(f"Expected a stable version, got {value!r}")
    return tuple(int(n) for n in value.split("."))


def listing(path):
    if path.is_symlink() or not path.is_file() or path.stat().st_size > 65536:
        raise ValueError(f"Expected a regular JSON file up to 64 KiB at {path}")
    raw = path.read_bytes()
    if b"\r" in raw:
        raise ValueError(f"Use LF line endings in {path}")
    package = json.loads(raw.decode("utf-8"))
    meta = package["metadata"]
    if (package["schema"] != 1 or meta["id"] != path.parent.name
            or path.name != f'{meta["version"]}.json'):
        raise ValueError(f"Schema or name mismatch in {path}")
    actions = package["contributions"]
    return {
        "metadata": meta,
        "bytes": len(raw),
        "sha256": hashlib.sha256(raw).hexdigest(),
        "snippets": [
            {k: item[k] for k in ("title", "language", "prefix")}
            for item in actions["snippets"]
        ],
        "templates": [
            {k: item[k] for k in ("title", "name")} for item in actions["templates"]
        ],
        "prompts": [item["title"] for item in actions["prompts"]],
    }


def generate():
    if INDEX.is_symlink() or (ROOT / "packages").is_symlink():
        raise ValueError("The extensions index and packages must be local files.")
    original = INDEX.read_bytes() if INDEX.exists() else b"{}"
    old = json.loads(original.decode("utf-8"))
    latest = []
    known = {}
    for folder in sorted((ROOT / "packages").iterdir()):
        if folder.is_symlink() or not folder.is_dir():
            raise ValueError(f"Expected a directory at {folder}")
        versions = {}
        for path in folder.iterdir():
            row = listing(path)
            number = row["metadata"]["version"]
            versions[version(number)] = row
            known[folder.name, number] = row
        if not versions:
            raise ValueError(f"Missing package in {folder}")
        if folder.name not in RETIRED:
            latest.append(versions[max(versions)])
    for previous in old.get("extensions", []):
        meta = previous["metadata"]
        key = meta["id"], meta["version"]
        if known.get(key) != previous:
            raise ValueError(f"Keep published {key} intact. Create a new version instead.")
    if not latest:
        raise ValueError("No active packages.")
    revision = old.get("revision", 0) + (latest != old.get("extensions"))
    result = {"schema": 1, "revision": revision, "extensions": latest}
    encoded = (json.dumps(result, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    if len(encoded) > 512 * 1024:
        raise ValueError("Catalog exceeds 512 KiB.")
    return original, encoded, len(latest), revision


def check_history(previous, current, changes):
    if changes:
        raise ValueError(
            "Published packs must stay byte-for-byte intact. Add a new version instead. "
            f"Changed path: {changes[0]}"
        )
    changed = previous["extensions"] != current["extensions"]
    if current["revision"] < previous["revision"] + int(changed):
        raise ValueError("Catalog revision is stale. Regenerate on top of the target branch.")
    if not changed and current["revision"] != previous["revision"]:
        raise ValueError("Keep the catalog revision unchanged when the listings are identical.")


def check_base(commit, encoded):
    """Compare the merge result to the PR base, including older and retired versions."""
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise ValueError("Expected a full Git commit ID for --base.")

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=ROOT.parent)

    # Lowercase 'a' excludes additions. No rename detection means a moved
    # version is correctly reported as a deletion of its original path.
    paths = git("diff", "--no-renames", "--diff-filter=a", "--name-only",
                commit, "--", "extensions/packages").decode("utf-8").splitlines()
    previous = git("show", f"{commit}:extensions/index.json")
    check_history(json.loads(previous), json.loads(encoded), paths)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--write", action="store_true", help="update extensions/index.json")
    mode.add_argument("--base", help="check published versions against the target commit")
    args = parser.parse_args()
    original, encoded, count, revision = generate()
    if original != encoded:
        if not args.write:
            raise ValueError("Catalog is out of date. Run with --write, then test the workspace.")
        INDEX.write_bytes(encoded)
    if args.base is not None:
        check_base(args.base, encoded)
    print(f"Catalog revision {revision} · {count} active packages")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, TypeError, KeyError) as error:
        sys.exit(str(error))
