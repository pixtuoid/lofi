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
from workers import pool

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


class Timbre(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.workers = cls.enterClassContext(pool(1))

    def read(self, left, right):
        """`features` of a track, in a worker as `timbre.main` reads one: its
        numba cache is its own, never the venv's, which every worktree on the
        lock shares."""
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "track.wav"
            sf.write(path, np.stack([left, right], axis=1), SR, subtype="FLOAT")
            return self.workers.submit(features, path).result()

    def test_each_bands_side_is_read_against_its_own_mid(self):
        # a tone by each edge of its band, the upper one's side the wider, so an
        # edge moved over either tone moves the reading
        bands = {"<125": (30, 95, 0), "125-500": (165, 380, -3), "500-2k": (660, 1500, -6), "2k-8k": (2650, 6000, -9)}
        narrow, wide = -30, -12
        tones = [(tone(hz), db + width) for *edges, db in bands.values() for hz, width in zip(edges, (narrow, wide))]
        mid = 0.05 * sum(sine for sine, _ in tones)
        side = 0.05 * sum(10 ** (db / 20) * sine for sine, db in tones)
        got = self.read(mid + side, mid - side)
        for name, (*_, db) in bands.items():
            want = db + 10 * np.log10((10 ** (narrow / 10) + 10 ** (wide / 10)) / 2)
            self.assertAlmostEqual(got[f"side_mid_db {name}"], want, delta=0.4, msg=name)

    def test_two_sides_correlate_by_what_they_share(self):
        shared, left, right = (0.2 * tone(hz) for hz in (300, 400, 500))
        self.assertAlmostEqual(self.read(shared, shared)["lr_correlation"], 1, places=3)
        self.assertAlmostEqual(self.read(shared + left, shared + right)["lr_correlation"], 0.5, places=3)

    def test_a_peak_is_read_over_the_mids_rms(self):
        mid, side = 0.3 * tone(300), 0.2 * tone(400)
        self.assertAlmostEqual(self.read(mid + side, mid - side)["peak_rms_db"], SINE_DB, places=1)

    def test_a_punch_and_a_swing_are_read_where_their_band_sounds(self):
        # the low's top twentieth over its middle, the body's top tenth over its
        # bottom one, either read otherwise were its silence counted
        low = leveled(60, [None] * 6 + [-9] * 3 + [0])
        body = leveled(700, [None] * 2 + [-12] + [-6] * 6 + [0])
        # what lies past each band's edges, loud where it would close both gaps
        past = sum(leveled(hz, [None] * 2 + [0] + [None] * 3 + [0] * 3 + [None]) for hz in (22, 180, 3600))
        track = 0.15 * (low + body + past)
        got = self.read(track, track)
        self.assertAlmostEqual(got["low_punch_db"], 9, delta=0.3)
        self.assertAlmostEqual(got["body_swing_db"], 12, delta=0.3)

    def test_a_click_is_percussive_and_a_tone_is_not(self):
        hits = clicks(2)
        held = np.sqrt(2 * np.mean(hits**2)) * tone(300)
        for name, track, want in (("clicks", hits, 100), ("a tone", held, 0), ("both, at one power", hits + held, 50)):
            self.assertAlmostEqual(self.read(track, track)["perc_share_pct"], want, delta=5, msg=name)

    def test_onsets_are_counted_a_second(self):
        for per_s in (1, 2, 4):
            # one at the track's end may go unheard
            self.assertAlmostEqual(self.read(clicks(per_s), clicks(per_s))["onsets_per_s"], per_s, delta=1.5 / SECONDS)

    def test_a_long_tracks_fades_are_left_out(self):
        faded = np.random.default_rng(0).normal(0, 0.3, int(EDGE_S * SR))
        held = 0.3 * tone(300, 2 * EDGE_S)
        got = self.read(np.concatenate([faded, held, faded]), np.concatenate([-faded, held, -faded]))
        self.assertAlmostEqual(got["lr_correlation"], 1, places=3)
        self.assertAlmostEqual(got["peak_rms_db"], SINE_DB, places=1)


if __name__ == "__main__":
    unittest.main()
