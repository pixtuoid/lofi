#!/usr/bin/env python3
"""Which takes `stems.py` splits: `python3 -I test_stemsplit.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from stemsplit import to_split


class ToSplit(unittest.TestCase):
    def test_a_take_whose_bytes_were_split_before_is_not_split_again(self):
        takes = {"take-g1-card_a": "aa", "take-g2-card_a": "aa", "take-g2-card_b": "bb"}
        self.assertEqual(to_split(takes, {"aa"}), {"bb": "take-g2-card_b"})

    def test_takes_of_identical_bytes_split_once(self):
        takes = {"take-g1-card_a": "aa", "take-g1-card_b": "aa"}
        self.assertEqual(list(to_split(takes, set())), ["aa"])


if __name__ == "__main__":
    unittest.main()
