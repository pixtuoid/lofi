#!/usr/bin/env python3
"""What `basstone.py` reads of bass stems whose partials are known:
`$J -I test_basstone.py`, $J the venv's Python as SKILL.md's "Judging a
change" gets it."""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np
import soundfile as sf
from basstone import one
from stemsplit import POWERS

RATE = 44100
SECONDS = 40


def tone(hz, power):
    # quiet enough that every tone of a test summed stays under full scale
    return 0.04 * np.sqrt(power) * np.sin(2 * np.pi * hz * np.arange(SECONDS * RATE) / RATE)


def read(bass, other=None):
    """`basstone.one` of the stem `bass` in a track whose other stem is `other`,
    a silent one if None."""
    # held by the two sides in opposite phase, so the mono mix cancels it
    side = tone(300, 5)
    with tempfile.TemporaryDirectory() as tmp:
        sf.write(Path(tmp) / "bass.flac", np.stack([bass + side, bass - side], axis=1), RATE, subtype="PCM_24")
        sf.write(Path(tmp) / "other.flac", 0 * bass if other is None else other, RATE)
        (Path(tmp) / POWERS).write_text(json.dumps({"bass": 1.0, "other": 1.0}))
        return one(Path(tmp), "a split")


class BassTone(unittest.TestCase):
    def test_power_is_shared_by_where_its_partials_sit(self):
        # a tone close on each side of every edge, the two nearest notes where the
        # edge lies between notes: of the bands whose share is read, of the
        # fundamentals and of the overtones
        a_sharp0, b0, f1, f_sharp1 = 29.14, 30.87, 43.65, 46.25
        b1, c2, f2, f_sharp2, b2, c3 = 61.74, 65.41, 87.31, 92.5, 123.47, 130.81
        below = {15: 2, 25: 1, a_sharp0: 3}
        fundamentals = {b0: 1, f1: 2, f_sharp1: 3, b1: 2, c2: 4, f2: 3, f_sharp2: 5, b2: 2}
        overtones, above = {c3: 2, 1950: 3}, {2050: 3}
        powers = below | fundamentals | overtones | above
        got = read(sum(tone(hz, power) for hz, power in powers.items()))
        total = sum(powers.values())
        self.assertAlmostEqual(got["shares"]["20-45"], 100 * sum(powers[hz] for hz in (25, a_sharp0, b0, f1)) / total, delta=0.2)
        self.assertAlmostEqual(got["shares"]["63.5-90"], 100 * (powers[c2] + powers[f2]) / total, delta=0.2)
        self.assertAlmostEqual(got["centroid_hz"], sum(hz * power for hz, power in powers.items()) / total, delta=1)
        self.assertAlmostEqual(got["overtone_db"], 10 * np.log10(sum(overtones.values()) / sum(fundamentals.values())), delta=0.1)
        self.assertEqual(got["split_id"], "a split")

    def test_a_bass_occupies_the_time_it_sounds_in_and_not_its_residues(self):
        held = tone(60, 1)
        rests = np.arange(held.size) >= 0.75 * held.size
        got = read(np.where(rests, 0.01 * held, held))
        self.assertAlmostEqual(got["occupancy"], 0.75, delta=0.02)

    def test_a_faint_bass_does_not_occupy_the_time_the_mix_would_hide_it_in(self):
        # 25 dB under the mix, and its residue 20 under it
        held = tone(60, 1)
        rests = np.arange(held.size) >= 0.75 * held.size
        got = read(np.where(rests, 0.1 * held, held), tone(440, 10**2.5))
        self.assertAlmostEqual(got["occupancy"], 0.75, delta=0.02)

    def test_a_stem_of_residue_alone_has_no_bass_to_describe(self):
        got = read(tone(400, 10**-2), tone(440, 10**2.5))
        self.assertEqual(got, {"shares": None, "centroid_hz": None, "occupancy": 0.0, "overtone_db": None, "split_id": "a split"})


if __name__ == "__main__":
    unittest.main()
