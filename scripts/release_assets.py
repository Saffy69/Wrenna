"""Select verified native packages from one desktop workflow run, without rebuilding."""

import argparse
import re
import shutil
import tarfile
import tomllib
import zipfile
from pathlib import Path

from package import ROOT, TARGETS
from package_archive import checksums, sha256


def build_info(archive, folder):
    """Read the single build record directly, without extracting or executing the app."""
    member = folder + "/BUILD.txt"
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as package:
            [record] = [item for item in package.infolist() if item.filename == member]
            if record.file_size > 65536:
                raise ValueError("Oversized build record")
            data = package.read(record)
    else:
        with tarfile.open(archive, "r:gz") as package:
            [record] = [item for item in package if item.name == member]
            if not record.isfile() or record.size > 65536:
                raise ValueError("Invalid build record")
            with package.extractfile(record) as stream:
                data = stream.read()
    return data.decode("utf-8").splitlines()


def collect(incoming, dest, tag, revision):
    with (ROOT / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag) or tag != "v" + version:
        raise ValueError("Tag must match the workspace version")
    if not re.fullmatch(r"[a-f0-9]{40}", revision):
        raise ValueError("Expected the full source revision")

    lock = "Cargo.lock SHA-256  " + sha256(ROOT / "Cargo.lock")
    selected = {}
    for directory in incoming.iterdir():
        match = re.fullmatch(r"forge-([a-z0-9_-]+)-test-([1-9][0-9]*)", directory.name)
        if not match or match[1] not in TARGETS.values() or not directory.is_dir():
            raise ValueError(f"Unexpected artifact {directory.name}")
        # Actions can retain successful jobs from a previous attempt of the same run.
        platform, attempt = match[1], int(match[2])
        if platform not in selected or selected[platform][0] < attempt:
            selected[platform] = (attempt, directory)

    assets = []
    for triple, platform in TARGETS.items():
        if platform not in selected:
            raise ValueError(f"Missing package for {platform}")
        folder = selected[platform][1]
        stem = f"forge-{version}-{platform}"
        archive = folder / (stem + (".tar.gz" if platform.startswith("linux-") else ".zip"))
        sidecar = folder / (archive.name + ".sha256")
        if set(folder.iterdir()) != {archive, sidecar} or not all(
            f.is_file() and not f.is_symlink() for f in (archive, sidecar)
        ):
            raise ValueError(f"Expected only the package and checksum for {platform}")
        if checksums(folder, [archive.name]) != sidecar.read_bytes():
            raise ValueError(f"Incorrect checksum for {platform}")
        details = build_info(archive, stem)
        if details[:3] != [f"FORGE {version}", f"Target {triple}", f"Commit {revision}"] or lock not in details:
            raise ValueError(f"Build does not match the release source for {platform}")
        assets.extend((archive, sidecar))

    dest.mkdir()
    for asset in assets:
        shutil.copyfile(asset, dest / asset.name)
    names = [p.name for p in assets if p.suffix != ".sha256"]
    (dest / "SHA256SUMS").write_bytes(checksums(dest, names))
    print(f"Verified {len(names)} native packages for {tag} at {revision}")
    print((dest / "SHA256SUMS").read_text(encoding="ascii"), end="")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("incoming", type=Path, help="Artifact directories from gh run download")
    parser.add_argument("dest", type=Path, help="New folder to hold release assets")
    parser.add_argument("tag")
    parser.add_argument("revision")
    collect(**vars(parser.parse_args()))
