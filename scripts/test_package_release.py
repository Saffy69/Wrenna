"""Offline rehearsal of release promotion using a complete native package set."""

from contextlib import redirect_stdout
import io
import os
from pathlib import Path
import re
import shutil
import tempfile
import tomllib
import unittest

from installers import suffix as installer_suffix
from package import GUIDES, MAC_NOTICES, ROOT, TARGETS, package_layout
from package_archive import checksums, make_archive, sha256, write_archive
from package_licenses import ASSET_LICENSES
from release_assets import collect
from test_package import native_header


class PromotionTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home = Path(tmp.name)
        self.dest, self.incoming = home / "assets", home / "incoming"
        self.incoming.mkdir()
        self.version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
        self.tag = f"v{self.version}"
        self.sha = "2" * 40
        self.packages = {}
        self.installers = {}
        self.staging = {}
        lock = sha256(ROOT / "Cargo.lock")
        toolchain = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
        for triple, platform in TARGETS.items():
            folder = self.incoming / f"wrenna-{platform}-test-1"
            folder.mkdir()
            root = home / f"wrenna-{self.version}-{platform}"
            root.mkdir()
            executable, files = package_layout(platform)
            for name in files - {"BUILD.txt"} - set(MAC_NOTICES):
                (root / name).parent.mkdir(exist_ok=True, parents=True)
                if name == executable:
                    (root / name).write_bytes(native_header(platform))
                elif name in GUIDES:
                    shutil.copyfile(ROOT / name, root / name)
                elif name.startswith("licenses/") and Path(name).name in ASSET_LICENSES:
                    shutil.copyfile(ROOT / ASSET_LICENSES[Path(name).name], root / name)
                else:
                    (root / name).write_text(f"fixture {name}\n", encoding="utf-8")
            if platform.startswith("macos-"):
                for bundled, original in MAC_NOTICES.items():
                    (root / bundled).parent.mkdir(exist_ok=True, parents=True)
                    shutil.copyfile(root / original, root / bundled)
            (root / "BUILD.txt").write_text(
                f"Wrenna {self.version}\nTarget {triple}\nCommit {self.sha}\n"
                f"rustc {toolchain} (fixture)\ncargo {toolchain} (fixture)\nCargo.lock SHA-256  {lock}\n",
                encoding="utf-8",
            )
            suffix = ".tar.gz" if platform.startswith("linux-") else ".zip"
            archive = folder / (root.name + suffix)
            make_archive(archive, root, executable, files, home / (root.name + "-check"))
            self.packages[platform] = archive
            self.staging[platform] = root
            if ext := installer_suffix(platform):
                asset = folder / (root.name + ext)
                sample = b"MZ\xef\xbe\xad\xdeNullsoftInst" if ext == ".exe" else b"koly" + bytes(508)
                asset.write_bytes(sample)
                (folder / (asset.name + ".sha256")).write_bytes(checksums(folder, [asset.name]))
                self.installers[platform] = asset

    def rewrite(self, platform, operation):
        archive = self.packages[platform]
        root = self.staging[platform]
        executable, files = package_layout(platform)
        archive.unlink()
        operation(archive, root, executable, files | {"SHA256SUMS"})
        (archive.parent / (archive.name + ".sha256")).write_bytes(checksums(archive.parent, [archive.name]))

    def test_promote_only_verified_payloads(self):
        with redirect_stdout(io.StringIO()):
            collect(self.incoming, self.dest, self.tag, self.sha)
        names = [p.name for p in (*self.packages.values(), *self.installers.values())]
        self.assertEqual((self.dest / "SHA256SUMS").read_bytes(), checksums(self.dest, names))
        self.assertEqual(len(list(self.dest.iterdir())), 2 * (len(TARGETS) + 4) + 1)
        for package in (*self.packages.values(), *self.installers.values()):
            self.assertEqual((self.dest / package.name).read_bytes(), package.read_bytes())

    def test_public_download_links_match_the_packages(self):
        repository = "Saffy69/Wrenna"
        # Detect a rename on the upstream workflow without failing builds on forks.
        if os.environ.get("GITHUB_REPOSITORY_ID") == "1504500637":
            self.assertEqual(os.environ["GITHUB_REPOSITORY"], repository)
        prefix = f"https://github.com/{repository}/releases/download/{self.tag}/"
        expected = [prefix + path.name for path in (*self.packages.values(), *self.installers.values())] + [prefix + "SHA256SUMS"]
        for guide in ("README.md", f"docs/releases/{self.version}.md"):
            with self.subTest(guide=guide):
                text = (ROOT / guide).read_text(encoding="utf-8")
                urls = re.findall(r"\]\((https://github\.com/[^/]+/[^/]+/releases/download/[^)]+)\)", text)
                self.assertCountEqual(urls, expected)

    def test_reject_changed_installer_or_missing_installer(self):
        for item in self.installers.values():
            original = item.read_bytes()
            sidecar = item.with_name(item.name + ".sha256")
            item.write_bytes(b"unexpected")
            with self.assertRaisesRegex(ValueError, "installer checksum"):
                collect(self.incoming, self.dest, self.tag, self.sha)
            sidecar.write_bytes(checksums(item.parent, [item.name]))
            with self.assertRaisesRegex(ValueError, "installer format"):
                collect(self.incoming, self.dest, self.tag, self.sha)
            item.unlink()
            with self.assertRaisesRegex(ValueError, "packages and checksums"):
                collect(self.incoming, self.dest, self.tag, self.sha)
            item.write_bytes(original)
            sidecar.write_bytes(checksums(item.parent, [item.name]))

    def test_reject_changed_source_or_tag(self):
        with self.assertRaisesRegex(ValueError, "Tag"):
            collect(self.incoming, self.dest, self.tag + "-rc1", self.sha)
        with self.assertRaisesRegex(ValueError, "source"):
            collect(self.incoming, self.dest, self.tag, "3" * 40)
        self.assertFalse(self.dest.exists())

    def test_reject_missing_packages_or_bad_checksums(self):
        package = self.packages["windows-x86_64"]
        package.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "checksum"):
            collect(self.incoming, self.dest, self.tag, self.sha)
        package.parent.rename(self.dest.parent / "excluded")
        with self.assertRaisesRegex(ValueError, "Missing package"):
            collect(self.incoming, self.dest, self.tag, self.sha)
        self.assertFalse(self.dest.exists())

    def test_reject_incomplete_archive_with_valid_outer_checksum(self):
        for platform in ("linux-x86_64", "macos-arm64", "windows-arm64"):
            with self.subTest(platform=platform):
                self.rewrite(
                    platform,
                    lambda archive, root, executable, files:
                    write_archive(archive, root, executable, files - {executable}),
                )
                with self.assertRaisesRegex(ValueError, "Missing archive members"):
                    collect(self.incoming, self.dest, self.tag, self.sha)
                self.assertFalse(self.dest.exists())
                archive = self.packages[platform]
                archive.unlink()
                self.rewrite_complete(platform)

    def rewrite_complete(self, platform):
        archive, root = self.packages[platform], self.staging[platform]
        executable, files = package_layout(platform)
        write_archive(archive, root, executable, files | {"SHA256SUMS"})
        (archive.parent / (archive.name + ".sha256")).write_bytes(checksums(archive.parent, [archive.name]))

    def test_reject_modified_payload_with_valid_outer_checksum(self):
        platform = "windows-x86_64"
        (self.staging[platform] / "docs/INSTALL.md").write_bytes(b"changed")
        self.rewrite(platform, write_archive)
        with self.assertRaisesRegex(ValueError, "Incorrect payload manifest"):
            collect(self.incoming, self.dest, self.tag, self.sha)
        self.assertFalse(self.dest.exists())

    def test_reject_mislabeled_package_even_with_valid_inner_and_outer_checksums(self):
        def replace(platform, name, data):
            root = self.staging[platform]
            _, files = package_layout(platform)
            (root / name).write_bytes(data)
            (root / "SHA256SUMS").write_bytes(checksums(root, files))
            self.rewrite(platform, write_archive)

        cases = [
            ("windows-arm64", "wrenna.exe", native_header("windows-x86_64"), "native windows-arm64"),
            ("linux-x86_64", "wrenna", native_header("linux-arm64"), "native linux-x86_64"),
            ("macos-arm64", "Wrenna.app/Contents/MacOS/wrenna", native_header("macos-x86_64"), "native macos-arm64"),
            ("linux-arm64", "licenses/Extension-art.txt", b"old notice", "Extension-art.txt"),
            ("macos-x86_64", "docs/INSTALL.md", b"old instructions", "INSTALL.md"),
            ("macos-arm64", "Wrenna.app/Contents/Resources/Licenses/Notices.txt", b"old", "Notices.txt"),
        ]
        for platform, name, data, message in cases:
            with self.subTest(platform=platform, name=name):
                previous = (self.staging[platform] / name).read_bytes()
                replace(platform, name, data)
                with self.assertRaisesRegex(ValueError, message):
                    collect(self.incoming, self.dest, self.tag, self.sha)
                self.assertFalse(self.dest.exists())
                replace(platform, name, previous)

    def test_reject_build_record_with_incorrect_toolchain_or_lock(self):
        platform = "linux-x86_64"
        root = self.staging[platform]
        _, files = package_layout(platform)
        record = root / "BUILD.txt"
        previous = record.read_text()
        for header in ("rustc ", "cargo ", "Cargo.lock SHA-256  "):
            with self.subTest(header=header):
                record.write_text(previous.replace(header, header + "unexpected "), encoding="utf-8")
                (root / "SHA256SUMS").write_bytes(checksums(root, files))
                self.rewrite(platform, write_archive)
                with self.assertRaisesRegex(ValueError, "source"):
                    collect(self.incoming, self.dest, self.tag, self.sha)
                self.assertFalse(self.dest.exists())

    def test_select_latest_successful_archives_in_repeated_run(self):
        older = self.packages["macos-x86_64"].parent
        shutil.copytree(older, older.with_name("wrenna-macos-x86_64-test-2"))
        self.packages["macos-x86_64"].write_bytes(b"outdated")
        with redirect_stdout(io.StringIO()):
            collect(self.incoming, self.dest, self.tag, self.sha)
        self.assertNotEqual(
            (self.dest / self.packages["macos-x86_64"].name).read_bytes(),
            self.packages["macos-x86_64"].read_bytes(),
        )
