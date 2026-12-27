"""Offline rehearsal of release promotion using a complete native package set."""

from contextlib import redirect_stdout
import io
from pathlib import Path
import re
import tempfile
import tomllib
import unittest

from package import ROOT, TARGETS
from package_archive import checksums, sha256, write_archive
from release_assets import collect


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
        lock = sha256(ROOT / "Cargo.lock")
        for triple, platform in TARGETS.items():
            folder = self.incoming / f"forge-{platform}-test-1"
            folder.mkdir()
            root = home / f"forge-{self.version}-{platform}"
            root.mkdir()
            (root / "BUILD.txt").write_text(
                f"FORGE {self.version}\nTarget {triple}\nCommit {self.sha}\nCargo.lock SHA-256  {lock}\n",
                encoding="utf-8",
            )
            suffix = ".tar.gz" if platform.startswith("linux-") else ".zip"
            archive = folder / (root.name + suffix)
            write_archive(archive, root, "forge", {"BUILD.txt"})
            (folder / (archive.name + ".sha256")).write_bytes(checksums(folder, [archive.name]))
            self.packages[platform] = archive

    def test_promote_only_verified_payloads(self):
        with redirect_stdout(io.StringIO()):
            collect(self.incoming, self.dest, self.tag, self.sha)
        names = [p.name for p in self.packages.values()]
        self.assertEqual((self.dest / "SHA256SUMS").read_bytes(), checksums(self.dest, names))
        self.assertEqual(len(list(self.dest.iterdir())), 2 * len(TARGETS) + 1)
        for package in self.packages.values():
            self.assertEqual((self.dest / package.name).read_bytes(), package.read_bytes())

    def test_public_download_links_match_the_packages(self):
        prefix = f"https://github.com/Saffy69/forge/releases/download/{self.tag}/"
        expected = [prefix + path.name for path in self.packages.values()] + [prefix + "SHA256SUMS"]
        for guide in ("README.md", f"docs/releases/{self.version}.md"):
            with self.subTest(guide=guide):
                text = (ROOT / guide).read_text(encoding="utf-8")
                urls = re.findall(r"\]\((https://github\.com/Saffy69/forge/releases/download/[^)]+)\)", text)
                self.assertCountEqual(urls, expected)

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
