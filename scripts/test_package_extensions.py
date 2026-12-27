"""Check catalog publication rules independently of network access."""

import unittest

from extension_index import check_history


class ExtensionHistoryTests(unittest.TestCase):
    def setUp(self):
        self.old = {"revision": 4, "extensions": ["one", "two"]}

    def test_updates_and_retirements_advance_the_index(self):
        check_history(self.old, self.old, [])
        for listings in (["one", "two", "three"], ["one"], ["one", "two v2"]):
            with self.subTest(listings=listings):
                check_history(self.old, {"revision": 5, "extensions": listings}, [])
                for revision in (3, 4):
                    with self.assertRaisesRegex(ValueError, "stale"):
                        check_history(self.old, {"revision": revision, "extensions": listings}, [])

    def test_rejects_an_edited_older_file_even_with_a_new_index(self):
        with self.assertRaisesRegex(ValueError, "pack/1.0.0.json"):
            check_history(self.old, {"revision": 5, "extensions": ["one"]},
                          ["extensions/packages/pack/1.0.0.json"])

    def test_revision_needs_a_real_change(self):
        with self.assertRaisesRegex(ValueError, "identical"):
            check_history(self.old, {**self.old, "revision": 5}, [])
