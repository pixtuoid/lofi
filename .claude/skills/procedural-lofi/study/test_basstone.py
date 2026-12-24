#!/usr/bin/env python3
"""What `basstone.py` reads of bass stems whose partials are known:
`$J -I test_basstone.py`, $J the venv's Python as SKILL.md's "Judging a
change" gets it."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np
import soundfile as sf
from basstone import one

RATE = 8000
SECONDS = 40


def tone(hz, power):
    return 0.1 * np.sqrt(power) * np.sin(2 * np.pi * hz * np.arange(SECONDS * RATE) / RATE)


def read(stem):
    # held by the two sides in opposite phase, so the mono mix cancels it
    side = tone(300, 5)
    with tempfile.TemporaryDirectory() as tmp:
        sf.write(Path(tmp) / "bass.flac", np.stack([stem + side, stem - side], axis=1), RATE)
        return one(Path(tmp), "a split")


class BassTone(unittest.TestCase):
    def test_power_is_shared_by_where_its_partials_sit(self):
        # a tone on each side of where the fundamentals and the overtones start and end
        below, fundamentals, overtones, above = {25: 1}, {37: 1, 75: 4, 110: 2}, {150: 2, 1700: 3}, {2300: 3}
        powers = below | fundamentals | overtones | above
        got = read(sum(tone(hz, power) for hz, power in powers.items()))
        total = sum(powers.values())
        self.assertAlmostEqual(got["shares"]["20-45"], 100 * (powers[25] + powers[37]) / total, delta=0.2)
        self.assertAlmostEqual(got["shares"]["62-90"], 100 * powers[75] / total, delta=0.2)
        self.assertAlmostEqual(got["centroid_hz"], sum(hz * power for hz, power in powers.items()) / total, delta=1)
        self.assertAlmostEqual(got["overtone_db"], 10 * np.log10(sum(overtones.values()) / sum(fundamentals.values())), delta=0.1)
        self.assertEqual(got["split_id"], "a split")

    def test_a_bass_occupies_the_time_it_sounds_in_and_not_its_residues(self):
        held = tone(60, 1)
        rests = np.arange(held.size) >= 0.75 * held.size
        got = read(np.where(rests, 0.01 * held, held))
        self.assertAlmostEqual(got["occupancy"], 0.75, delta=0.02)


if __name__ == "__main__":
    unittest.main()
