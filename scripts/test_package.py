"""Offline tests for the native packaging scripts. Run with python -B scripts/test_package.py."""

from contextlib import redirect_stdout
import io
import os
from pathlib import Path
import plistlib
import stat
import struct
import subprocess
import tarfile
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import DEFAULT, Mock, patch
import zipfile

import package
from installers import _wait_for_uninstaller, silent_command
from package_archive import checksums, extract_verified, make_archive, sha256, write_archive
from package_licenses import crate_notices


class WindowsInstallerTests(unittest.TestCase):
    @patch("installers.time.sleep")
    def test_uninstaller_can_be_repaired_then_removed_after_transient_locks(self, sleep):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "Uninstall.exe"
            path.write_bytes(b"original")
            locked = Mock(wraps=path)
            locked.open.side_effect = [PermissionError(), DEFAULT]
            _wait_for_uninstaller(locked)
            locked.open.assert_called_with("r+b")
            self.assertEqual(path.read_bytes(), b"original")
            locked.unlink.side_effect = [PermissionError(), PermissionError(), DEFAULT]
            _wait_for_uninstaller(locked, remove=True)
            self.assertFalse(path.exists())
            self.assertEqual(sleep.call_count, 3)
            _wait_for_uninstaller(path, remove=True)  # Already deleted by setup.

    @patch("installers.time.sleep")
    def test_uninstaller_persistent_lock_fails_after_bounded_wait(self, sleep):
        locked = Mock()
        locked.unlink.side_effect = PermissionError("locked")
        with self.assertRaisesRegex(PermissionError, "locked"):
            _wait_for_uninstaller(locked, remove=True)
        self.assertGreater(sleep.call_count, 0)
        self.assertLessEqual(sum(call.args[0] for call in sleep.call_args_list), 10)


class WindowsIconTests(unittest.TestCase):
    def test_nsis_directory_switch_consumes_an_unquoted_path_with_spaces(self):
        target = r"C:\User Data\Installed Wrenna"
        self.assertEqual(
            silent_command(r"C:\Build Area\Wrenna.exe", target),
            r'"C:\Build Area\Wrenna.exe" /S /D=C:\User Data\Installed Wrenna',
        )
        self.assertEqual(
            silent_command(target + r"\Uninstall.exe", target, uninstall=True),
            r'"C:\User Data\Installed Wrenna\Uninstall.exe" /S _?=C:\User Data\Installed Wrenna',
        )

    def test_cargo_build_layouts_and_stale_artwork(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "wrenna.exe"
            with self.assertRaisesRegex(ValueError, "--icon"):
                package.windows_icon(binary)
            for folder in ["forge-desktop/0123", "forge-desktop-4567"]:
                icon = binary.parent / "build" / folder / "out/wrenna.ico"
                icon.parent.mkdir(parents=True)
                icon.write_bytes(b"artwork")
                panel = icon.with_name("wrenna-setup.bmp")
                panel.write_bytes(b"sierra")
                self.assertEqual(package.windows_icon(binary).read_bytes(), b"artwork")
            panel.write_bytes(b"old sierra")
            with self.assertRaisesRegex(ValueError, "--icon"):
                package.windows_icon(binary)
            panel.write_bytes(b"sierra")
            icon.write_bytes(b"different artwork")
            with self.assertRaisesRegex(ValueError, "--icon"):
                package.windows_icon(binary)
            panel.unlink()
            self.assertEqual(package.windows_icon(binary).read_bytes(), b"artwork")


def native_header(platform):
    system, cpu = platform.split("-")
    if system == "linux":
        arch = 62 if cpu == "x86_64" else 183
        return struct.pack("<6s10xHH44x", b"\x7fELF\x02\x01", 3, arch)
    if system == "macos":
        arch = 0x01000007 if cpu == "x86_64" else 0x0100000C
        return struct.pack("<II4xI48x", 0xFEEDFACF, arch, 2)
    arch = 0x8664 if cpu == "x86_64" else 0xAA64
    return struct.pack("<2s58xI4sH16xHH66xH", b"MZ", 64, b"PE", arch, 2, 0x20B, 2)


class PackageTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="Wrenna tests ")
        self.addCleanup(temporary.cleanup)
        self.base = Path(temporary.name)
        self.root = self.base / "release"
        self.root.mkdir()

    def test_round_trip_and_modes(self):
        for suffix, exe in [
            (".tar.gz", "wrenna"), (".zip", package.MAC_EXECUTABLE), (".zip", "wrenna.exe"),
        ]:
            with self.subTest(exe=exe):
                binary = self.root / exe
                binary.parent.mkdir(parents=True, exist_ok=True)
                binary.write_bytes(b"desktop")
                (self.root / "LICENSE").write_bytes(b"license")
                (self.root / ".local").write_bytes(b"excluded")
                files = {"LICENSE", exe}
                archive = self.base / (exe.split("/")[0] + suffix)
                dest = self.base / (archive.name + ".unpacked")
                make_archive(archive, self.root, exe, files, dest)
                self.assertEqual((dest / exe).read_bytes(), b"desktop")
                self.assertFalse((dest / ".local").exists())
                if os.name != "nt":
                    self.assertEqual(stat.S_IMODE((dest / exe).stat().st_mode), 0o755)
                    self.assertEqual(stat.S_IMODE((dest / "LICENSE").stat().st_mode), 0o644)
                repeated = self.base / ("again-" + archive.name)
                write_archive(repeated, self.root, exe, files | {"SHA256SUMS"})
                self.assertEqual(sha256(archive), sha256(repeated))

    def test_bad_archive_and_payload_checksums(self):
        (self.root / "wrenna").write_bytes(b"good")
        path = self.base / "archive.zip"
        make_archive(path, self.root, "wrenna", {"wrenna"}, self.base / "ok")
        path.write_bytes(b"corrupt")
        dest = self.base / "bad"
        with self.assertRaisesRegex(ValueError, "Archive checksum"):
            extract_verified(path, self.root, "wrenna", {"wrenna"}, dest)
        self.assertFalse(dest.exists())
        # Recomputing the outer digest cannot hide a changed file.
        (self.root / "wrenna").write_bytes(b"oops")
        altered = self.base / "altered.zip"
        write_archive(altered, self.root, "wrenna", {"wrenna", "SHA256SUMS"})
        sidecar = self.base / "altered.zip.sha256"
        sidecar.write_bytes(checksums(self.base, [altered.name]))
        with self.assertRaisesRegex(ValueError, "payload checksum"):
            extract_verified(altered, self.root, "wrenna", {"wrenna"}, dest)

    def test_rejects_path_escape_and_links(self):
        path = self.base / "archive.zip"
        with zipfile.ZipFile(path, "x") as archive:
            info = zipfile.ZipInfo("../outside")
            info.create_system = 3
            info.external_attr = (stat.S_IFREG | 0o644) << 16
            archive.writestr(info, b"bad")
        (self.base / "archive.zip.sha256").write_bytes(checksums(self.base, [path.name]))
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            extract_verified(path, self.root, "wrenna", {"wrenna"}, self.base / "zip")
        self.assertFalse((self.base / "outside").exists())
        path = self.base / "archive.tar.gz"
        with tarfile.open(path, "x:gz") as archive:
            info = tarfile.TarInfo("release/wrenna")
            info.type = tarfile.SYMTYPE
            info.linkname = "../outside"
            archive.addfile(info)
        (self.base / "archive.tar.gz.sha256").write_bytes(checksums(self.base, [path.name]))
        with self.assertRaisesRegex(ValueError, "regular file"):
            extract_verified(path, self.root, "wrenna", {"wrenna"}, self.base / "tar")

    def test_native_headers(self):
        for platform in package.TARGETS.values():
            for expected in package.TARGETS.values():
                self.assertEqual(package.matches_target(native_header(expected), platform), expected == platform)
            self.assertFalse(package.matches_target(native_header(platform)[:63], platform))
        dll = bytearray(native_header("windows-x86_64"))
        struct.pack_into("<H", dll, 64 + 22, 0x2002)
        self.assertFalse(package.matches_target(dll, "windows-x86_64"))
        console = bytearray(native_header("windows-arm64"))
        struct.pack_into("<H", console, 64 + 24 + 68, 3)
        self.assertFalse(package.matches_target(console, "windows-arm64"))
        obj = bytearray(native_header("linux-x86_64"))
        struct.pack_into("<H", obj, 16, 1)
        self.assertFalse(package.matches_target(obj, "linux-x86_64"))

    def test_mac_layout_without_calling_native_tools(self):
        binary = self.base / "wrenna"
        binary.write_bytes(b"desktop")
        (self.root / "LICENSE").write_bytes(b"Wrenna license")
        (self.root / "licenses").mkdir()
        for name in package.LICENSES:
            (self.root / "licenses" / name).write_text(name, encoding="utf-8")
        with patch.object(package, "run_text") as command:
            package.mac_bundle(self.root, binary, "1.2.3")
        contents = self.root / "Wrenna.app/Contents"
        licenses = contents / "Resources/Licenses"
        self.assertEqual((licenses / "LICENSE").read_bytes(), b"Wrenna license")
        for name in package.LICENSES:
            self.assertEqual((licenses / name).read_text(encoding="utf-8"), name)
        info = plistlib.loads((contents / "Info.plist").read_bytes())
        self.assertEqual(info["CFBundleIdentifier"], "io.github.saffy69.wrenna")
        self.assertEqual(info["CFBundleName"], "Wrenna")
        self.assertEqual(info["CFBundleDisplayName"], "Wrenna")
        self.assertEqual(info["CFBundleExecutable"], "wrenna")
        self.assertEqual(info["CFBundleVersion"], "1.2.3")
        self.assertEqual(info["CFBundleIconFile"], "Wrenna.icns")
        self.assertEqual((contents / "MacOS" / info["CFBundleExecutable"]).read_bytes(), b"desktop")
        self.assertEqual([c.args[0] for c in command.call_args_list], [
            *(["sips"] * 10), "iconutil", "codesign", "codesign",
        ])
        self.assertIn("-", command.call_args_list[-2].args)
        self.assertIn("--verify", command.call_args_list[-1].args)

    def test_private_build_paths(self):
        for path in (b"/home/person/dev/", b"/Users/person/src", rb"C:\Users\person\src"):
            self.assertTrue(package.private_path(path))
        for path in (
            b"/home/runner/work/", b"/Users/runner/dev/", rb"C:\Users\runneradmin\src",
            b"/build/home/.cargo/registry", b"/build/home/.rustup/toolchains",
        ):
            self.assertFalse(package.private_path(path))
        self.assertTrue(package.private_path(b"/build/home/.cargo/registry\0/home/person/project"))

    def test_missing_embedded_asset(self):
        binary = self.base / "wrenna"
        binary.write_bytes(native_header("linux-x86_64"))
        with patch.object(package, "embedded_files", return_value=[package.BRAND]):
            with self.assertRaisesRegex(ValueError, "Missing embedded resource assets[/\\\\]appearance"):
                package.check_binary(binary, "linux-x86_64")

    def test_bundled_examples_and_offline_catalog(self):
        assets = [path.relative_to(package.ROOT).as_posix() for path in package.embedded_files()]
        self.assertEqual(len(assets), len(set(assets)))
        self.assertIn("extensions/index.json", assets)
        self.assertIn("examples/Sierra/assets/alpine.webp", assets)
        self.assertEqual(
            {name for name in assets if name.startswith("examples/Compass/")},
            {f"examples/Compass/{name}" for name in (
                "Cargo.toml", "README.md", "src/main.rs", "src/ui.rs",
                "src/core/mod.rs", "src/core/pace.rs",
            )},
        )
        for name in assets:
            with self.subTest(name=name):
                self.assertGreater((package.ROOT / name).stat().st_size, 0)

    def test_extension_artwork_is_embedded_once_and_distinct(self):
        # Additional community packs can use the neutral fallback. These eight
        # launch packs have their own artwork compiled into the desktop.
        names = {
            "fallback", "forge.css-layout", "forge.go-services", "forge.javascript-collections",
            "forge.markdown-team", "forge.python-data", "forge.review-lab", "forge.rust-tools",
            "forge.typescript-models",
        }
        art = package.ROOT / "assets/extension-art"
        bundled = [path for path in package.embedded_files() if path.parent == art]
        self.assertCountEqual(bundled, list(art.glob("*.png")))
        self.assertTrue({art / (name + ".png") for name in names}.issubset(bundled))
        self.assertEqual(len({sha256(path) for path in bundled}), len(bundled))
        for path in bundled:
            with self.subTest(icon=path.name):
                signature, width, height = struct.unpack(">16sII", path.read_bytes()[:24])
                self.assertEqual(signature, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
                self.assertEqual(width, height)
                self.assertGreaterEqual(width, 176)  # 88-point detail icon on a 2x screen

    def test_smoke_runs_from_verified_archive(self):
        for target, platform in package.TARGETS.items():
            with self.subTest(platform=platform):
                self.exercise_package(target, platform)

    def exercise_package(self, target, platform):
        # Exercise staging, both archive formats and publication without native SDKs.
        args = SimpleNamespace(
            binary=self.base / "build", output_dir=self.base / platform,
            revision="a" * 40, extract_dir=self.base / "extracted", smoke=True,
        )
        source = native_header(platform) + package.BRAND.read_bytes()
        args.binary.write_bytes(source)
        executable = "wrenna"
        if platform.startswith("macos"):
            executable = package.MAC_EXECUTABLE
        elif platform.startswith("windows"):
            executable = "wrenna.exe"
        expected = source + b"signed" if platform.startswith("macos") else source

        def run_text(program, *params):
            if program == "rustc" and params == ("-vV",):
                return f"host: {target}"
            if program == "readelf":
                self.assertTrue(os.access(params[-1], os.X_OK))
                return "(NEEDED) Shared library: [libc.so.6]\nGLIBC_2.9 GLIBC_2.34"
            if program == "iconutil":
                params[-1].write_bytes(b"icon")
            if program == "codesign" and "--sign" in params:
                contents = params[-1] / "Contents"
                self.assertEqual((contents / "Resources/Licenses/Notices.txt").read_bytes(), b"license")
                (contents / "_CodeSignature").mkdir()
                (contents / "_CodeSignature/CodeResources").write_bytes(b"resources")
                (contents / "MacOS/wrenna").write_bytes(expected)
            return "test"

        def licenses(root, out, host, version):
            self.assertEqual(host, target)
            out.mkdir()
            for name in package.LICENSES:
                (out / name).write_bytes(b"license")

        def smoke(command, check):
            self.assertTrue(check)
            self.assertEqual(command[1], package.ROOT / "scripts/smoke.py")
            path = command[-1]
            self.assertTrue(path.is_relative_to(args.extract_dir.resolve()))
            self.assertEqual(path.read_bytes(), expected)
            self.assertFalse(list(args.output_dir.glob("*.sha256")))
            root = path.parents[len(Path(executable).parts) - 1]
            files = package.GUIDES | {executable, "BUILD.txt", "README.md"}
            files |= {f"licenses/{name}" for name in package.LICENSES}
            manifest = (root / "SHA256SUMS").read_bytes().splitlines()
            for line in checksums(root, files).splitlines():
                self.assertIn(line, manifest)
            details = (root / "BUILD.txt").read_text(encoding="utf-8")
            self.assertIn(args.revision, details)
            if platform.startswith("linux"):
                self.assertIn("Highest glibc symbol version 2.34", details)

        with (
            patch.object(package, "run_text", side_effect=run_text),
            patch.object(package, "embedded_files", return_value=[package.BRAND]),
            patch.object(package, "write_licenses", side_effect=licenses),
            patch.object(subprocess, "run", side_effect=smoke) as runner,
            redirect_stdout(io.StringIO()),
        ):
            if platform == "linux-x86_64":
                runner.side_effect = subprocess.CalledProcessError(1, "smoke")
                with self.assertRaises(subprocess.CalledProcessError):
                    package.package(args)
                self.assertEqual(list(args.output_dir.iterdir()), [])
                self.assertEqual(list(args.extract_dir.iterdir()), [])
                runner.side_effect = smoke
                runner.reset_mock()
            package.package(args)
            runner.assert_called_once()
            self.assertEqual(args.binary.read_bytes(), source)
            [folder] = args.extract_dir.glob(f"wrenna-*-{platform}")
            self.assertEqual((folder / executable).read_bytes(), expected)
            [sidecar] = args.output_dir.glob("*.sha256")
            self.assertEqual(sidecar.read_bytes(), checksums(args.output_dir, [sidecar.stem]))
            with self.assertRaises(FileExistsError):
                package.package(args)

    def test_only_locked_notices(self):
        path = self.root / "project-1.0.0.crate"
        files = {
            "Cargo.toml": b'[package]\nlicense-file="Terms.txt"\n',
            "Terms.txt": b"custom terms",
            "vendor/LICENSE": b"nested terms",
            "vendor/NOTICES.md": b"nested notice\r\n",
            "THIRD_PARTY_NOTICES.md": b"other notice",
            "LICENSES/MIT.txt": b"SPDX terms",
            ".github/workflows/license.yml": b"unrelated",
        }
        with tarfile.open(path, "x:gz") as archive:
            for name, data in files.items():
                info = tarfile.TarInfo(f"project-1.0.0/{name}")
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
        entry = {"name": "project", "version": "1.0.0", "checksum": sha256(path)}
        _, texts = crate_notices(self.base, entry)
        self.assertEqual(texts, {
            "Terms.txt": "custom terms",
            "vendor/LICENSE": "nested terms",
            "vendor/NOTICES.md": "nested notice",
            "THIRD_PARTY_NOTICES.md": "other notice",
            "LICENSES/MIT.txt": "SPDX terms",
        })
        path.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "mismatched"):
            crate_notices(self.base, entry)


if __name__ == "__main__":
    unittest.main()
