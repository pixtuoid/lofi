#!/usr/bin/env python3
"""The take store: `python3 -I test_takestore.py`, with no venv."""

import contextlib
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import takestore

LIMIT = 100_000


class Store(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for name, value in (("ROOT", self.root), ("LIMIT_BYTES", LIMIT)):
            patch = mock.patch.object(takestore, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def entry(self, name, used, share=0.4):
        """An entry of `share` of the limit, last used at `used`."""
        entry = self.root / name
        (entry / "takes").mkdir(parents=True)
        (entry / "takes" / "a.wav").write_bytes(bytes(int(share * LIMIT)))
        os.utime(entry, (used, used))
        return entry

    def left(self):
        return sorted(f"{e.parent.name}/{e.name}" for e in self.root.glob("*/*"))

    def test_past_its_limit_a_run_drops_what_was_used_longest_ago_whatever_its_kind(self):
        self.entry("renders/a", 3)
        self.entry("stems/b", 1)
        self.entry("renders/c", 2)
        with takestore.held():
            self.assertEqual(len(self.left()), 3)
        self.assertEqual(self.left(), ["renders/a", "renders/c"])

    def test_within_its_limit_nothing_is_dropped(self):
        self.entry("renders/a", 1)
        self.entry("renders/b", 2)
        with takestore.held():
            pass
        self.assertEqual(self.left(), ["renders/a", "renders/b"])

    def test_an_entry_that_is_one_file_counts_and_goes(self):
        frames = self.root / "frames" / "a.npy"
        frames.parent.mkdir()
        frames.write_bytes(bytes(LIMIT + 1))
        with takestore.held():
            pass
        self.assertEqual(self.left(), [])

    def test_nothing_is_dropped_while_a_run_holds_the_store_and_the_last_to_end_drops(self):
        self.entry("renders/a", 1, share=2)
        with takestore.held():
            with takestore.held():
                pass
            self.assertEqual(self.left(), ["renders/a"])
        self.assertEqual(self.left(), [])

    def test_a_run_that_fails_drops_too_and_still_fails(self):
        self.entry("renders/a", 1, share=2)
        with self.assertRaisesRegex(ValueError, "its own"), takestore.held():
            raise ValueError("its own")
        self.assertEqual(self.left(), [])

    def test_a_run_killed_as_it_drops_leaves_no_half_an_entry_and_the_next_clears_it(self):
        self.entry("renders/a", 1, share=2)
        def never_cleared(dir):
            return contextlib.nullcontext(tempfile.mkdtemp(dir=dir))

        with mock.patch("takestore.tempfile.TemporaryDirectory", never_cleared), takestore.held():
            pass
        self.assertFalse((self.root / "renders" / "a").exists())
        self.assertEqual(len(self.left()), 1)
        with takestore.held():
            pass
        self.assertEqual(self.left(), [])


if __name__ == "__main__":
    unittest.main()
