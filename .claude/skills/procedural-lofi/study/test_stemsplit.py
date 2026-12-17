#!/usr/bin/env python3
"""Which takes `stems.py` splits, how a take's name reaches its stems, and the
ID a split on this machine names: `python3 -I test_stemsplit.py`, with no venv."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from stemsplit import ID, STEMS_DIR, TAKES_DIR, link_takes, local_id, to_split


class ToSplit(unittest.TestCase):
    def test_a_take_whose_bytes_were_split_before_is_not_split_again(self):
        takes = {"take-g1-card_a": "aa", "take-g2-card_a": "aa", "take-g2-card_b": "bb"}
        self.assertEqual(to_split(takes, {"aa"}), {"bb": "take-g2-card_b"})

    def test_takes_of_identical_bytes_split_once(self):
        takes = {"take-g1-card_a": "aa", "take-g1-card_b": "aa"}
        self.assertEqual(list(to_split(takes, set())), ["aa"])


class LocalId(unittest.TestCase):
    def test_a_split_on_this_machine_is_never_modals_and_names_its_device_and_window(self):
        ids = {local_id("mps", 60), local_id("cpu", 60), local_id("mps", 30)}
        self.assertEqual(len(ids), 3)
        self.assertNotIn(ID, ids)


class LinkTakes(unittest.TestCase):
    def test_each_takes_name_links_every_file_of_its_bytes_stems_replacing_what_was_there(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            takes = {"take-a": "aa", "take-b": "bb", "take-c": "aa"}
            for digest in ("aa", "bb"):
                split = root / TAKES_DIR / digest
                split.mkdir(parents=True)
                for name in ("drums.flac", "done"):
                    (split / name).write_text(digest + name)
            stale = root / STEMS_DIR / "take-a" / "drums.flac"
            stale.parent.mkdir(parents=True)
            stale.write_text("a copy")
            link_takes(root, takes)
            for key, digest in takes.items():
                for name in ("drums.flac", "done"):
                    self.assertTrue((root / STEMS_DIR / key / name).samefile(root / TAKES_DIR / digest / name), (key, name))


if __name__ == "__main__":
    unittest.main()
