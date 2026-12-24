#!/usr/bin/env python3
"""What `timbre.py` reads of tracks whose stereo, levels and hits are known:
`$J -I test_timbre.py`, $J the venv's Python as SKILL.md's "Judging a change"
gets it."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np
import soundfile as sf
from timbre import EDGE_S, SR, features

SECONDS = 10
# a sine's peak over its RMS
SINE_DB = 20 * np.log10(np.sqrt(2))


def tone(hz, seconds=SECONDS):
    return np.sin(2 * np.pi * hz * np.arange(int(seconds * SR)) / SR)


def leveled(hz, levels):
    """A tone at `hz`, a second at each of `levels`, dB, None for silence."""
    gains = [0.0 if level is None else 10 ** (level / 20) for level in levels]
    return tone(hz, len(levels)) * np.repeat(gains, SR)


def clicks(per_s):
    out = np.zeros(SECONDS * SR)
    out[SR // 4 :: SR // per_s] = 1.0
    return out


def read(left, right):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "track.wav"
        sf.write(path, np.stack([left, right], axis=1), SR, subtype="FLOAT")
        return features(path)


class Timbre(unittest.TestCase):
    def test_each_bands_side_is_read_against_its_own_mid(self):
        want = {"<125": -30, "125-500": -24, "500-2k": -18, "2k-8k": -12}
        mid = [0.1 * tone(hz) for hz in (60, 250, 1000, 4000)]
        side = [0.1 * 10 ** (db / 20) * tone(hz + 7) for hz, db in zip((60, 250, 1000, 4000), want.values())]
        got = read(sum(mid) + sum(side), sum(mid) - sum(side))
        for name, db in want.items():
            self.assertAlmostEqual(got[f"side_mid_db {name}"], db, delta=0.3, msg=name)

    def test_two_sides_correlate_by_what_they_share(self):
        shared, left, right = (0.2 * tone(hz) for hz in (300, 400, 500))
        self.assertAlmostEqual(read(shared, shared)["lr_correlation"], 1, places=3)
        self.assertAlmostEqual(read(shared + left, shared + right)["lr_correlation"], 0.5, places=3)

    def test_a_peak_is_read_over_the_mids_rms(self):
        self.assertAlmostEqual(read(0.3 * tone(300), 0.3 * tone(300))["peak_rms_db"], SINE_DB, places=1)

    def test_a_punch_and_a_swing_are_read_where_their_band_sounds(self):
        # the low's top twentieth over its middle, the body's top tenth over its
        # bottom one, either read otherwise were its silence counted
        low = leveled(60, [None] * 6 + [-9] * 3 + [0])
        body = leveled(700, [None] * 2 + [-12] * 4 + [0] * 4)
        got = read(0.2 * (low + body), 0.2 * (low + body))
        self.assertAlmostEqual(got["low_punch_db"], 9, delta=0.3)
        self.assertAlmostEqual(got["body_swing_db"], 12, delta=0.3)

    def test_a_click_is_percussive_and_a_tone_is_not(self):
        for name, track, low, high in (("clicks", clicks(2), 95, 100), ("a tone", 0.3 * tone(300), 0, 5)):
            share = read(track, track)["perc_share_pct"]
            self.assertTrue(low <= share <= high, (name, share))

    def test_onsets_are_counted_a_second(self):
        for per_s in (1, 2, 4):
            # one at the track's end may go unheard
            self.assertAlmostEqual(read(clicks(per_s), clicks(per_s))["onsets_per_s"], per_s, delta=1.5 / SECONDS)

    def test_a_long_tracks_fades_are_left_out(self):
        faded = np.random.default_rng(0).normal(0, 0.3, int(EDGE_S * SR))
        held = 0.3 * tone(300, 2 * EDGE_S)
        got = read(np.concatenate([faded, held, faded]), np.concatenate([-faded, held, -faded]))
        self.assertAlmostEqual(got["lr_correlation"], 1, places=3)
        self.assertAlmostEqual(got["peak_rms_db"], SINE_DB, places=1)


if __name__ == "__main__":
    unittest.main()
