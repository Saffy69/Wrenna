"""Offline checks for reviewed upstream supplements. Run with python -B scripts/test_package_licenses.py."""

import hashlib
import io
import json
from pathlib import Path
import shutil
import tarfile
import tempfile
import tomllib
import unittest

import package_licenses as licenses


class NoticeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cache = Path(tmp.name)
        (self.cache / "index").mkdir()

    def archive(self, name="tree-sitter-go", version="0.23.4", **changes):
        stem = f"{name}-{version}"
        source = licenses.SOURCES.get(stem, {})
        repository = changes.get("repository", source.get("repository", ""))
        git = {"sha1": source.get("revision", ""), "dirty": False}
        git.update(changes)
        files = {
            "Cargo.toml": (
                f'[package]\nname="{name}"\nversion="{version}"\nlicense="MIT"\n'
                f'repository="{repository}"\n'
            ).encode(),
            ".cargo_vcs_info.json": json.dumps({"git": git}).encode(),
            "src/lib.rs": b"// Copyright 2023 fixture\n",
        }
        if name == "iroh":
            files["LICENSE-BSD3"] = b"nested notice"
        path = self.cache / "index" / f"{stem}.crate"
        with tarfile.open(path, "w:gz") as archive:
            for key, data in files.items():
                member = tarfile.TarInfo(f"{stem}/{key}")
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))
        return {"name": name, "version": version, "checksum": hashlib.sha256(path.read_bytes()).hexdigest()}

    def test_inventory_is_locked_and_all_texts_referenced(self):
        with (Path(__file__).resolve().parents[1] / "Cargo.lock").open("rb") as stream:
            packages = tomllib.load(stream)["package"]
        locked = {f"{p['name']}-{p['version']}" for p in packages}
        self.assertFalse(licenses.SOURCES.keys() - locked)
        self.assertEqual(
            {k for s in licenses.SOURCES.values() for k in s["texts"]}, licenses.UPSTREAM.keys()
        )
        self.assertTrue(all(s["texts"] for s in licenses.SOURCES.values()))

    def test_locked_source_and_existing_third_party_notices(self):
        _, texts = licenses.crate_notices(self.cache, self.archive())
        url = "https://github.com/tree-sitter/tree-sitter-go/blob/3c3775faa968158a8b4ac190a7fda867fd5fb748/LICENSE"
        self.assertIn("Copyright (c) 2014 Max Brunsfeld", texts[url])
        _, texts = licenses.crate_notices(self.cache, self.archive("iroh", "1.7.0"))
        self.assertEqual(texts["LICENSE-BSD3"], "nested notice")
        self.assertEqual(len(texts), 3)
        _, texts = licenses.crate_notices(self.cache, self.archive("accesskit", "0.24.1"))
        self.assertTrue(any(k.endswith("/LICENSE.chromium") for k in texts))
        self.assertEqual(texts["Rust source headers"], "// Copyright 2023 fixture")

    def test_no_guessing_for_unknown_or_mismatched_releases(self):
        for changes in ({"sha1": "a" * 40}, {"dirty": True}, {"repository": "other"}):
            with self.subTest(changes=changes), self.assertRaisesRegex(ValueError, "source"):
                licenses.crate_notices(self.cache, self.archive(**changes))
        with self.assertRaisesRegex(ValueError, "Unreviewed declaration"):
            licenses.crate_notices(self.cache, self.archive(version="0.23.5"))

    def test_supplements_keep_sources_and_attribution_distinct(self):
        _, texts = licenses.crate_notices(self.cache, self.archive("seahash", "4.1.0"))
        [(source, body)] = texts.items()
        self.assertIn("deb.debian.org", source)
        self.assertIn("2019-2021 ticki", body)
        self.assertIn("Permission is hereby granted", body)
        self.assertIn("Debian", licenses.REVIEW["seahash"])
        _, texts = licenses.crate_notices(self.cache, self.archive("objc2", "0.6.5"))
        self.assertIn("Permission is hereby granted", texts["https://opensource.org/license/mit"])
        self.assertTrue(any("Apple SDKs" in t for t in texts.values()))

    def test_corrupt_local_notice(self):
        folder = shutil.copytree(licenses.NOTICES, self.cache / "copies")
        (folder / "taffy.txt").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "Mismatched upstream notice taffy"):
            licenses.load_notices(folder)

    def test_asset_notices_are_complete_and_byte_identical(self):
        root = Path(__file__).resolve().parents[1]
        licenses.copy_asset_licenses(root, self.cache)
        self.assertEqual(licenses.ASSET_LICENSES["Extension-art.txt"], "assets/extension-art/NOTICES.txt")
        for name, source in licenses.ASSET_LICENSES.items():
            with self.subTest(notice=name):
                self.assertEqual((root / source).read_bytes(), (self.cache / name).read_bytes())
        fixture = self.cache / "source"
        for source in licenses.ASSET_LICENSES.values():
            (fixture / source).parent.mkdir(exist_ok=True, parents=True)
            (fixture / source).write_bytes(b"test")
        (fixture / "assets/extension-art/NOTICES.txt").write_bytes(b"  \n")
        with self.assertRaisesRegex(ValueError, "Empty asset notice"):
            licenses.copy_asset_licenses(fixture, self.cache)


if __name__ == "__main__":
    unittest.main()
