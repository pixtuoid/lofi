#!/usr/bin/env python3
"""Which takes `stems.py` splits, and what `stemfad.py` keeps of the
references' stems: `python3 -I test_stemsplit.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from stemsplit import kept, to_keep, to_split


class ToSplit(unittest.TestCase):
    def test_a_take_whose_bytes_were_split_before_is_not_split_again(self):
        takes = {"take-g1-card_a": "aa", "take-g2-card_a": "aa", "take-g2-card_b": "bb"}
        self.assertEqual(to_split(takes, {"aa"}), {"bb": "take-g2-card_b"})

    def test_takes_of_identical_bytes_split_once(self):
        takes = {"take-g1-card_a": "aa", "take-g1-card_b": "aa"}
        self.assertEqual(list(to_split(takes, set())), ["aa"])


class Kept(unittest.TestCase):
    FRAMES = {
        "hiphop-000": {"drums": [[1.0]], "bass": [[2.0]]},
        "hiphop-001": {"other": [[3.0]]},
        "take-g1-card_gen_hiphop_0": {"drums": [[4.0]]},
    }

    def test_only_the_references_are_kept(self):
        self.assertEqual(
            to_keep(self.FRAMES, "hiphop-"),
            {"hiphop-000/drums": [[1.0]], "hiphop-000/bass": [[2.0]], "hiphop-001/other": [[3.0]]},
        )

    def test_a_kept_track_reads_back_as_it_was_and_only_if_listed(self):
        stored = to_keep(self.FRAMES, "hiphop-")
        self.assertEqual(kept(stored, ["hiphop-000", "take-g1-card_gen_hiphop_0"]), {"hiphop-000": self.FRAMES["hiphop-000"]})


if __name__ == "__main__":
    unittest.main()
