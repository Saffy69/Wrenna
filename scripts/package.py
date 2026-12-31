"""Package the native release build, verify a clean extraction and optionally smoke-test it."""

import argparse
import mmap
import os
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib

from installers import make_installer, sign_windows, suffix, test_windows_install
from package_archive import make_archive, sha256
from package_licenses import ASSET_LICENSES, write_licenses


ROOT = Path(__file__).resolve().parents[1]
BRAND = ROOT / "assets/appearance/wrenna.png"
TARGETS = {
    "x86_64-unknown-linux-gnu": "linux-x86_64",
    "aarch64-unknown-linux-gnu": "linux-arm64",
    "x86_64-apple-darwin": "macos-x86_64",
    "aarch64-apple-darwin": "macos-arm64",
    "x86_64-pc-windows-msvc": "windows-x86_64",
    "aarch64-pc-windows-msvc": "windows-arm64",
}
MAC_EXECUTABLE = "Wrenna.app/Contents/MacOS/wrenna"
MAC_RESOURCES = {
    "Wrenna.app/Contents/Info.plist",
    "Wrenna.app/Contents/Resources/Wrenna.icns",
    "Wrenna.app/Contents/_CodeSignature/CodeResources",
}
GUIDES = {"LICENSE", "docs/INSTALL.md", "docs/LIVE_SESSIONS.md", "docs/WORKBENCH.md"}
LICENSES = {
    *ASSET_LICENSES, "Rust-library.html",
    "Crates.txt", "Notices.txt", "Declared-only.txt",
}
# A Finder install retains only the app. Keep a signed copy of every notice
# inside it in addition to the readable files at the root of the ZIP and DMG.
MAC_NOTICES = {
    "Wrenna.app/Contents/Resources/Licenses/LICENSE": "LICENSE",
    **{f"Wrenna.app/Contents/Resources/Licenses/{name}": f"licenses/{name}" for name in LICENSES},
}


def run_text(*args):
    return subprocess.check_output(
        args, cwd=ROOT, encoding="utf-8", env={**os.environ, "LC_ALL": "C"}
    ).strip()


def matches_target(data, platform):
    """Check the executable header before labeling the archive with rustc's host."""
    if len(data) < 64 or platform not in TARGETS.values():
        return False
    system, cpu = platform.split("-")
    if system == "linux":
        machine = {"x86_64": 62, "arm64": 183}[cpu]
        kind, arch = struct.unpack_from("<HH", data, 16)
        return data[:6] == b"\x7fELF\x02\x01" and kind in (2, 3) and arch == machine
    if system == "macos":
        machine = {"x86_64": 0x01000007, "arm64": 0x0100000C}[cpu]
        return struct.unpack_from("<II4xI", data) == (0xFEEDFACF, machine, 2)
    pe = struct.unpack_from("<I", data, 60)[0]
    return (
        data[:2] == b"MZ"
        and 64 <= pe <= len(data) - 94
        and data[pe : pe + 4] == b"PE\x00\x00"
        and data[pe + 4 : pe + 6] == (b"\x64\x86" if cpu == "x86_64" else b"\x64\xaa")
        and struct.unpack_from("<H", data, pe + 22)[0] & 0x2002 == 0x0002  # executable, no DLL
        and data[pe + 24 : pe + 26] == b"\x0b\x02"
        and struct.unpack_from("<H", data, pe + 24 + 68)[0] == 2  # Windows GUI subsystem
    )


def private_path(data):
    # Stock hosted runner paths contain no developer names.
    allowed = {b"runner", b"runneradmin", b"Public", b"Shared"}
    # /build/home/ is the destination of the release build's --remap-path-prefix.
    pattern = rb"(?:/build/home/|(?:/home/|/Users/|\\Users\\)([^\\/\x00:\r\n]{1,128})[\\/])"
    for match in re.finditer(pattern, data):
        if match[1] and match[1] not in allowed:
            return True
    home = Path.home()
    if home.parent != home and home.name.encode() not in allowed:
        for prefix in (str(home) + os.sep, home.as_posix() + "/"):
            if data.find(prefix.encode()) >= 0 or data.find(prefix.encode("utf-16-le")) >= 0:
                return True
    return False


def embedded_files():
    # Match the UI resources, both examples and the offline catalog. Use
    # explicit paths for examples so local edits and build outputs stay out.
    assets = ROOT / "assets"
    sample = ROOT / "examples/Sierra"
    for name in (
        "Inter-Regular", "Inter-Medium", "Inter-SemiBold", "Inter-Bold", "JetBrainsMono-Regular",
    ):
        yield assets / "fonts" / f"{name}.ttf"
    for index in range(7):
        yield assets / f"person{index}.png"
    for folder in ("appearance", "icons", "symbols", "extension-art"):
        for path in (assets / folder).iterdir():
            if path.suffix in {".svg", ".png", ".webp"} and not path.name.endswith("-inlay.svg"):
                yield path
    for name in (
        "Cargo.toml", "README.md", ".gitignore", "sierra.json",
        "assets/alpine.webp", "assets/alpine-night.webp",
        "src/main.rs", "src/trails.rs", "src/TrailMap.tsx", "src/theme.css", "src/profile.ts",
        "tests/routes.rs",
    ):
        yield sample / name
    for name in (
        "Cargo.toml", "README.md", "src/main.rs", "src/ui.rs",
        "src/core/mod.rs", "src/core/pace.rs",
    ):
        yield ROOT / "examples/Compass" / name
    yield ROOT / "extensions/index.json"


def check_binary(binary, platform):
    with binary.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
        if not matches_target(data, platform):
            raise ValueError(f"Expected a native {platform} executable")
        if private_path(data):
            raise ValueError("Embedded personal path found. Rebuild with source paths remapped.")
        embedded = list(embedded_files())
        for asset in embedded:
            if data.find(asset.read_bytes()) < 0:
                raise ValueError(f"Missing embedded resource {asset.relative_to(ROOT)}")
        print(f"Verified {len(embedded)} embedded fonts, images, example files and catalogs", flush=True)


def mac_bundle(root, binary, version):
    app = root / "Wrenna.app"
    contents = app / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources/Licenses").mkdir(parents=True)
    for bundled, original in MAC_NOTICES.items():
        shutil.copyfile(root / original, root / bundled)
    shutil.copyfile(binary, root / MAC_EXECUTABLE)
    (root / MAC_EXECUTABLE).chmod(0o755)
    info = {
        "CFBundleIdentifier": "io.github.saffy69.wrenna",
        "CFBundleName": "Wrenna",
        "CFBundleDisplayName": "Wrenna",
        "CFBundleExecutable": "wrenna",
        "CFBundleIconFile": "Wrenna.icns",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "LSApplicationCategoryType": "public.app-category.developer-tools",
        "NSHighResolutionCapable": True,
        "NSLocalNetworkUsageDescription": "Connect with teammates on your network in Live Sessions.",
    }
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    icons = root.parent / "Wrenna.iconset"
    icons.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale, suffix in ((1, ""), (2, "@2x")):
            pixels = str(size * scale)
            name = icons / f"icon_{size}x{size}{suffix}.png"
            run_text("sips", "-z", pixels, pixels, BRAND, "--out", name)
    run_text("iconutil", "-c", "icns", icons, "-o", contents / "Resources/Wrenna.icns")
    identity = os.getenv("WRENNA_MAC_SIGN_IDENTITY")
    if identity:
        run_text("codesign", "--force", "--options", "runtime", "--sign", identity, "--timestamp", app)
    else:
        run_text("codesign", "--force", "--sign", "-", "--timestamp=none", app)
    run_text("codesign", "--verify", "--strict", app)


def build_details(version, revision, target, binary):
    lines = [f"Wrenna {version}", f"Target {target}"]
    if revision:
        lines.append(f"Commit {revision}")
    lines += [
        run_text("rustc", "-V"), run_text("cargo", "-V"),
        f"Cargo.lock SHA-256  {sha256(ROOT / 'Cargo.lock')}",
    ]
    if "linux" in target:
        elf = run_text("readelf", "--wide", "--dynamic", "--version-info", binary)
        libraries = sorted(set(re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", elf)))
        versions = re.findall(r"GLIBC_([0-9.]+)", elf)
        highest = max(versions, key=lambda v: tuple(map(int, v.split("."))))
        lines += ["", f"Highest glibc symbol version {highest}", "Direct dependencies", *libraries]
    if "apple" in target and not os.getenv("WRENNA_MAC_SIGN_IDENTITY"):
        lines.append("The app uses a local ad hoc signature. No Developer ID signing or notarization.")
    if "windows" in target and not os.getenv("WRENNA_WINDOWS_SIGN_SHA1"):
        lines.append("The Windows executable is unsigned.")
    return "\n".join(lines) + "\n"


def package_layout(platform):
    system = platform.split("-")[0]
    executable = {"linux": "wrenna", "macos": MAC_EXECUTABLE, "windows": "wrenna.exe"}[system]
    files = GUIDES | {executable, "README.md", "BUILD.txt"} | {f"licenses/{name}" for name in LICENSES}
    if system == "macos":
        files |= MAC_RESOURCES | set(MAC_NOTICES)
    return executable, files


def stage(root, binary, target, version, revision):
    root.mkdir()
    platform = "windows-x86_64" if target == "x86_64-pc-windows-gnu" else TARGETS[target]
    system = platform.split("-")[0]
    executable, files = package_layout(platform)
    for name in GUIDES:
        (root / name).parent.mkdir(exist_ok=True)
        shutil.copyfile(ROOT / name, root / name)
    write_licenses(ROOT, root / "licenses", target, version)
    if system == "macos":
        mac_bundle(root, binary, version)
    else:
        shutil.copyfile(binary, root / executable)
        (root / executable).chmod(0o755)
    if system == "windows":
        sign_windows(root / executable)
    check_binary(root / executable, platform)

    details = build_details(version, revision, target, root / executable)
    (root / "BUILD.txt").write_text(details, encoding="utf-8", newline="\n")
    launch = {"linux": "./wrenna", "windows": r".\wrenna.exe", "macos": "./" + MAC_EXECUTABLE}[system]
    open_app = {
        "macos": "Drag **Wrenna.app** to Applications, then open it from there.",
        "windows": "Open **wrenna.exe** from the extracted folder.",
        "linux": "Open **wrenna** from the extracted folder.",
    }[system]
    readme = f"""# Wrenna {version} · {platform}

{open_app} Press **F1** for shortcuts.
Run `{launch} --sierra` to try a private copy of the example. Wrenna keeps your edits.

See [installation and upgrades](docs/INSTALL.md) for platform requirements and backup locations.
The [workbench guide](docs/WORKBENCH.md) covers projects and tools.
Read [Live Sessions](docs/LIVE_SESSIONS.md) before sharing history or files with others.
Local history and exports are stored in plain text.

See [build details](BUILD.txt), the [Wrenna license](LICENSE), [extension artwork](licenses/Extension-art.txt),
[dependencies](licenses/Crates.txt), [notices](licenses/Notices.txt) and [declared licenses](licenses/Declared-only.txt).
SHA256SUMS covers the files in this folder.
"""
    (root / "README.md").write_text(readme, encoding="utf-8", newline="\n")
    return executable, files


def windows_icon(binary):
    """Use artwork from one complete build, ignoring obsolete icon-only outputs."""
    build = binary.parent / "build"
    candidates = [
        icon for pattern in ("forge-desktop/*/out/wrenna.ico", "forge-desktop-*/out/wrenna.ico")
        for icon in build.glob(pattern)
        if icon.is_file() and icon.with_name("wrenna-setup.bmp").is_file()
    ]
    artwork = {(sha256(icon), sha256(icon.with_name("wrenna-setup.bmp"))) for icon in candidates}
    if len(artwork) != 1:
        raise ValueError("Select the .ico beside the latest wrenna-setup.bmp with --icon")
    return candidates[0]


def package(args):
    target = re.search(r"^host: (\S+)$", run_text("rustc", "-vV"), re.M)[1]
    if getattr(args, "windows_gnu", False):
        if not args.binary or args.smoke:
            raise ValueError("Cross-packaging requires an explicit Windows binary and a native smoke test later")
        target = "x86_64-pc-windows-gnu"
    if target not in TARGETS and target != "x86_64-pc-windows-gnu":
        raise ValueError(f"Unsupported Rust host {target}")
    with (ROOT / "Cargo.toml").open("rb") as stream:
        version = tomllib.load(stream)["workspace"]["package"]["version"]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError("Expected a numeric major.minor.patch release version")
    if args.revision and not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        raise ValueError("Expected a full Git commit SHA")
    platform = "windows-x86_64" if target == "x86_64-pc-windows-gnu" else TARGETS[target]
    binary = args.binary or ROOT / "target/release" / ("wrenna.exe" if "windows" in target else "wrenna")
    binary = binary.resolve(strict=True)
    name = f"wrenna-{version}-{platform}"
    filename = name + (".tar.gz" if "linux" in target else ".zip")
    out = args.output_dir.resolve()
    out.mkdir(parents=True, exist_ok=True)
    extract = args.extract_dir.resolve() if args.extract_dir else out
    extract.mkdir(parents=True, exist_ok=True)
    installer = getattr(args, "installer", False)
    if getattr(args, "install_test", False) and (not installer or "windows" not in target):
        raise ValueError("--install-test requires --installer on Windows")
    outputs = [out / filename, out / (filename + ".sha256"), extract / name]
    if installer and suffix(platform):
        outputs += [out / (name + suffix(platform) + ext) for ext in ("", ".sha256")]
    for path in outputs:
        if path.exists() or path.is_symlink():
            raise FileExistsError(f"Choose a fresh output location for {path.name}")

    with (
        tempfile.TemporaryDirectory(dir=out) as build,
        tempfile.TemporaryDirectory(dir=extract, prefix="Wrenna check ") as clean,
    ):
        root, archive = Path(build) / name, Path(build) / filename
        unpacked = Path(clean) / name
        executable, files = stage(root, binary, target, version, args.revision)
        sidecar = make_archive(archive, root, executable, files, unpacked)
        if "apple" in target:
            run_text("codesign", "--verify", "--strict", unpacked / "Wrenna.app")
        elif sha256(root / executable) != sha256(unpacked / executable):
            raise ValueError("Extracted executable differs from the native build")
        if not os.access(unpacked / executable, os.X_OK):
            raise ValueError("Extracted binary is not executable")
        print("Verified archive, extracted files and executable", flush=True)
        if args.smoke:
            subprocess.run([sys.executable, ROOT / "scripts/smoke.py", unpacked / executable], check=True)
        extra = ()
        if installer and suffix(platform):
            icon = None
            if platform.startswith("windows-"):
                icon = getattr(args, "icon", None) or windows_icon(binary)
            applications = Path(clean) / "Test Applications" if args.smoke and "apple" in target else None
            extra = make_installer(root, platform, version, files, icon, applications=applications)
            if applications is not None:
                # Run after the image has been detached. The app must work
                # independently of the DMG, the ZIP and adjacent documents.
                subprocess.run([sys.executable, ROOT / "scripts/smoke.py", applications / executable],
                               check=True)
                print("Verified installed Wrenna.app after ejecting the disk image", flush=True)
            if getattr(args, "install_test", False):
                test_windows_install(extra[0], root, files)
            print(f"Verified {extra[0].name} against all staged files", flush=True)
        if args.extract_dir:
            unpacked.rename(extract / name)
            print(f"Extracted executable {extract / name / executable}")
        for artifact in extra:
            artifact.rename(out / artifact.name)
        archive.rename(out / filename)
        sidecar.rename(out / sidecar.name)
        print((out / sidecar.name).read_text(encoding="ascii").strip())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, help="Native executable (default target/release/wrenna[.exe])")
    parser.add_argument("--revision", default=os.getenv("GITHUB_SHA"), help="Full Git SHA (default GITHUB_SHA)")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "target/packages", help="Archive and checksum folder")
    parser.add_argument("--extract-dir", type=Path, help="Keep the verified folder below this directory")
    parser.add_argument("--smoke", action="store_true", help="Run scripts/smoke.py on the verified extraction")
    parser.add_argument("--installer", action="store_true", help="Also build and verify a Windows setup or macOS DMG")
    parser.add_argument("--install-test", action="store_true", help="Test install, launch and removal in Windows CI")
    parser.add_argument("--windows-gnu", action="store_true", help="Verify an explicit x86_64-pc-windows-gnu cross-build")
    parser.add_argument("--icon", type=Path, help="Windows build's .ico beside wrenna-setup.bmp")
    package(parser.parse_args())
