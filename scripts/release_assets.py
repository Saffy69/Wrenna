"""Select verified native packages from one desktop workflow run, without rebuilding."""

import argparse
import hashlib
import re
import shutil
import stat
import tarfile
import tomllib
import zipfile
from pathlib import Path

from installers import suffix, verify_installer
from package import GUIDES, MAC_NOTICES, ROOT, TARGETS, matches_target, package_layout
from package_archive import checksums, sha256
from package_licenses import ASSET_LICENSES


def verify_payload(archive, folder, platform):
    """Check the complete package and return its build record without extracting it."""
    executable, files = package_layout(platform)
    pending = {f"{folder}/{name}": name for name in files | {"SHA256SUMS"}}
    digests = {}
    records = {}

    def check(member, mode, size, stream):
        name = pending.pop(member, None)
        if name is None:
            raise ValueError(f"Unexpected or duplicate member {member!r}")
        if mode != (0o755 if name == executable else 0o644) or size <= 0:
            raise ValueError(f"Incorrect size or permissions for {name}")
        h = hashlib.sha256()
        if name in {"BUILD.txt", "SHA256SUMS"}:
            if size > 65536:
                raise ValueError(f"Oversized {name}")
            data = records[name] = stream.read(size)
            if len(data) != size:
                raise ValueError(f"Incomplete {name}")
            h.update(data)
        else:
            remaining = size
            while chunk := stream.read(1024 * 1024):
                # Recheck the actual executable, not just the target printed in BUILD.txt.
                if name == executable and remaining == size and not matches_target(chunk, platform):
                    raise ValueError(f"Expected a native {platform} executable")
                h.update(chunk)
                remaining -= len(chunk)
            if remaining:
                raise ValueError(f"Incomplete {name}")
        if name != "SHA256SUMS":
            digests[name] = h.hexdigest()

    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as package:
            for member in package.infolist():
                mode = member.external_attr >> 16
                if member.create_system != 3 or not stat.S_ISREG(mode):
                    raise ValueError(f"Expected a regular file for {member.orig_filename}")
                with package.open(member) as stream:
                    check(member.orig_filename, stat.S_IMODE(mode), member.file_size, stream)
    else:
        with tarfile.open(archive, "r|gz") as package:
            for member in package:
                if member.type != tarfile.REGTYPE:
                    raise ValueError(f"Expected a regular file for {member.name}")
                with package.extractfile(member) as stream:
                    check(member.name, member.mode, member.size, stream)
    if pending:
        raise ValueError(f"Missing archive members {sorted(pending)}")
    expected = "".join(f"{digests[name]}  {name}\n" for name in sorted(files)).encode("ascii")
    if records["SHA256SUMS"] != expected:
        raise ValueError(f"Incorrect payload manifest for {platform}")
    source_files = {name: name for name in GUIDES}
    source_files.update({f"licenses/{name}": path for name, path in ASSET_LICENSES.items()})
    for name, path in source_files.items():
        if digests[name] != sha256(ROOT / path):
            raise ValueError(f"Packaged {name} does not match the release source for {platform}")
    if platform.startswith("macos-"):
        for bundled, original in MAC_NOTICES.items():
            if digests[bundled] != digests[original]:
                raise ValueError(f"Installed {bundled} does not match {original}")
    return records["BUILD.txt"].decode("utf-8").splitlines()


def collect(incoming, dest, tag, revision):
    with (ROOT / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag) or tag != "v" + version:
        raise ValueError("Tag must match the workspace version")
    if not re.fullmatch(r"[a-f0-9]{40}", revision):
        raise ValueError("Expected the full source revision")

    with (ROOT / "rust-toolchain.toml").open("rb") as stream:
        toolchain = tomllib.load(stream)["toolchain"]["channel"]
    lock = "Cargo.lock SHA-256  " + sha256(ROOT / "Cargo.lock")
    selected = {}
    for directory in incoming.iterdir():
        match = re.fullmatch(r"wrenna-([a-z0-9_-]+)-test-([1-9][0-9]*)", directory.name)
        if not match or match[1] not in TARGETS.values() or directory.is_symlink() or not directory.is_dir():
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
        stem = f"wrenna-{version}-{platform}"
        archive = folder / (stem + (".tar.gz" if platform.startswith("linux-") else ".zip"))
        sidecar = folder / (archive.name + ".sha256")
        expected = {archive, sidecar}
        if suffix(platform):
            installer = folder / (stem + suffix(platform))
            installer_hash = folder / (installer.name + ".sha256")
            expected.update((installer, installer_hash))
        if set(folder.iterdir()) != expected or not all(
            f.is_file() and not f.is_symlink() for f in expected
        ):
            raise ValueError(f"Expected only the packages and checksums for {platform}")
        if suffix(platform):
            if checksums(folder, [installer.name]) != installer_hash.read_bytes():
                raise ValueError(f"Incorrect installer checksum for {platform}")
            verify_installer(installer, platform)
            assets.extend((installer, installer_hash))
        if checksums(folder, [archive.name]) != sidecar.read_bytes():
            raise ValueError(f"Incorrect checksum for {platform}")
        details = verify_payload(archive, stem, platform)
        if (
            len(details) < 6
            or details[:3] != [f"Wrenna {version}", f"Target {triple}", f"Commit {revision}"]
            or not details[3].startswith(f"rustc {toolchain} ")
            or not details[4].startswith(f"cargo {toolchain} ")
            or details[5] != lock
        ):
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
