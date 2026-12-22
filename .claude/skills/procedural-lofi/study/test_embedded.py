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
    }

    def test_each_track_and_stem_is_one_name(self):
        self.assertEqual(
            flattened(self.FRAMES),
            {"hiphop-000/drums": [[1.0]], "hiphop-000/bass": [[2.0]], "hiphop-001/other": [[3.0]]},
        )

    def test_a_flattened_track_reads_back_as_it_was(self):
        self.assertEqual(nested(flattened(self.FRAMES)), self.FRAMES)


if __name__ == "__main__":
    unittest.main()
