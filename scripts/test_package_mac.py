"""Exercise the drag-to-install lifecycle without requiring Apple tools."""

import os
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch

from installers import mac_image


@unittest.skipIf(os.name == "nt", "Requires POSIX symlinks")
class MacImageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.root = self.base / "staging"
        self.apps = self.base / "Test Applications"
        self.mount = self.base / "mounted"
        self.binary = "Wrenna.app/Contents/MacOS/wrenna"
        source = self.root / self.binary
        source.parent.mkdir(parents=True)
        source.write_bytes(b"application")
        source.chmod(0o755)
        (self.root / "README.md").write_bytes(b"guide")
        self.notice = "Wrenna.app/Contents/Resources/Licenses/Notices.txt"
        (self.root / self.notice).parent.mkdir(parents=True)
        (self.root / self.notice).write_bytes(b"notices")
        self.files = {self.binary, self.notice, "README.md"}
        self.calls = []
        self.damage_copy = False

    def command(self, args, *, check):
        self.assertTrue(check)
        tool = args[0]
        self.calls.append(tool)
        if tool == "hdiutil" and args[1] == "create":
            self.assertEqual(os.readlink(self.root / "Applications"), "/Applications")
            shutil.copytree(self.root, self.base / "disk", symlinks=True)
        elif tool == "hdiutil" and args[1] == "attach":
            (self.base / "disk").rename(self.mount)
        elif tool == "ditto":
            self.assertEqual(args[1:], [self.mount / "Wrenna.app", self.apps / "Wrenna.app"])
            shutil.copytree(args[1], args[2])
            if self.damage_copy:
                (self.apps / self.binary).write_bytes(b"damaged")
        elif tool == "hdiutil" and args[1] == "detach":
            self.mount.rename(self.base / "ejected")
        elif tool == "codesign" and args[-1] == self.apps / "Wrenna.app":
            self.assertFalse(self.mount.exists())

    def build(self):
        with patch.dict(os.environ, {"WRENNA_MAC_SIGN_IDENTITY": ""}), \
                patch("installers.subprocess.run", side_effect=self.command):
            mac_image(self.root, self.base / "Wrenna.dmg", self.files, applications=self.apps)

    def test_copy_app_only_and_verify_again_after_eject(self):
        self.build()
        self.assertEqual(self.calls[-3:], ["ditto", "hdiutil", "codesign"])
        self.assertTrue(os.access(self.apps / self.binary, os.X_OK))
        self.assertEqual((self.apps / self.notice).read_bytes(), b"notices")
        self.assertFalse((self.apps / "README.md").exists())
        self.assertFalse((self.root / "Applications").is_symlink())

    def test_changed_installed_copy_is_rejected_after_eject(self):
        self.damage_copy = True
        with self.assertRaisesRegex(ValueError, "Installer payload mismatch"):
            self.build()
        self.assertFalse(self.mount.exists())

    def test_existing_destination_is_never_overwritten_and_image_is_ejected(self):
        self.apps.mkdir()
        with self.assertRaises(FileExistsError):
            self.build()
        self.assertFalse(self.mount.exists())
        self.assertNotIn("ditto", self.calls)
