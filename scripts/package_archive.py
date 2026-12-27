"""Write a deterministic desktop archive and check a fresh extraction against staging."""

import gzip
import hashlib
import shutil
import stat
import tarfile
import zipfile


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def checksums(root, files):
    return "".join(f"{sha256(root / name)}  {name}\n" for name in sorted(files)).encode()


def write_archive(path, root, executable, files):
    """Normalize timestamps, ownership and modes, including ZIP files written on Windows."""
    if path.suffix == ".zip":
        with zipfile.ZipFile(path, "x") as archive:
            for name in sorted(files):
                info = zipfile.ZipInfo(f"{root.name}/{name}")
                info.create_system = 3  # Unix attributes carry the macOS executable bit.
                info.external_attr = (stat.S_IFREG | (0o755 if name == executable else 0o644)) << 16
                info.compress_type = zipfile.ZIP_DEFLATED
                with archive.open(info, "w") as output, (root / name).open("rb") as source:
                    shutil.copyfileobj(source, output)
    else:
        with (
            path.open("xb") as output,
            gzip.GzipFile(filename="", mode="wb", fileobj=output, compresslevel=6, mtime=0) as data,
            tarfile.open(fileobj=data, mode="w") as archive,
        ):
            for name in sorted(files):
                info = tarfile.TarInfo(f"{root.name}/{name}")
                info.size = (root / name).stat().st_size
                info.mode = 0o755 if name == executable else 0o644
                with (root / name).open("rb") as source:
                    archive.addfile(info, source)


def extract_verified(path, root, executable, files, dest):
    """Only write known regular files once. Never use archive names as destination paths."""
    sidecar = path.with_name(path.name + ".sha256")
    if sidecar.read_bytes() != checksums(path.parent, [path.name]):
        raise ValueError("Archive checksum mismatch")
    pending = {f"{root.name}/{name}": name for name in files}
    pending[f"{root.name}/SHA256SUMS"] = "SHA256SUMS"
    dest.mkdir()

    def unpack(member, size, mode, data):
        name = pending.pop(member, None)
        if name is None:
            raise ValueError(f"Unexpected or duplicate member {member!r}")
        if size != (root / name).stat().st_size or mode != (0o755 if name == executable else 0o644):
            raise ValueError(f"Incorrect size or permissions for {name}")
        output = dest / name
        output.parent.mkdir(parents=True, exist_ok=True)
        with output.open("xb") as stream:
            shutil.copyfileobj(data, stream)
        output.chmod(mode)

    if path.suffix == ".zip":
        with zipfile.ZipFile(path) as archive:
            for info in archive.infolist():
                mode = info.external_attr >> 16
                if info.create_system != 3 or not stat.S_ISREG(mode):
                    raise ValueError(f"Expected a regular file for {info.filename}")
                with archive.open(info) as data:
                    unpack(info.orig_filename, info.file_size, stat.S_IMODE(mode), data)
    else:
        with tarfile.open(path, "r:gz") as archive:
            for info in archive:
                if info.type != tarfile.REGTYPE:
                    raise ValueError(f"Expected a regular file for {info.name}")
                with archive.extractfile(info) as data:
                    unpack(info.name, info.size, info.mode, data)
    if pending:
        raise ValueError(f"Missing archive members {sorted(pending)}")
    expected = (root / "SHA256SUMS").read_bytes()
    if (dest / "SHA256SUMS").read_bytes() != expected or checksums(dest, files) != expected:
        raise ValueError("Extracted payload checksum mismatch")


def make_archive(path, root, executable, files, dest):
    (root / "SHA256SUMS").write_bytes(checksums(root, files))
    write_archive(path, root, executable, files | {"SHA256SUMS"})
    sidecar = path.with_name(path.name + ".sha256")
    sidecar.write_bytes(checksums(path.parent, [path.name]))
    extract_verified(path, root, executable, files, dest)
    return sidecar
