#!/usr/bin/env python3
"""The file of the references' embeddings `stemfad.py` keeps: `python3 -I
test_embedded.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from embedded import flattened, nested


class Embedded(unittest.TestCase):
    FRAMES = {
        "hiphop-000": {"drums": [[1.0]], "bass": [[2.0]]},
        "hiphop-001": {"other": [[3.0]]},
        "take-g1-card_gen_hiphop_0": {"drums": [[4.0]]},
    }

    def test_only_the_references_are_flattened(self):
        self.assertEqual(
            flattened(self.FRAMES, "hiphop-"),
            {"hiphop-000/drums": [[1.0]], "hiphop-000/bass": [[2.0]], "hiphop-001/other": [[3.0]]},
        )

    def test_a_flattened_track_reads_back_as_it_was_and_only_if_listed(self):
        stored = flattened(self.FRAMES, "hiphop-")
        self.assertEqual(nested(stored, ["hiphop-000", "take-g1-card_gen_hiphop_0"]), {"hiphop-000": self.FRAMES["hiphop-000"]})

    def test_with_no_list_every_flattened_track_reads_back(self):
        stored = flattened(self.FRAMES, "hiphop-")
        self.assertEqual(nested(stored), {k: v for k, v in self.FRAMES.items() if k.startswith("hiphop-")})


if __name__ == "__main__":
    unittest.main()
