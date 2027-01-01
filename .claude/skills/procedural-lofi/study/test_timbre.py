#!/usr/bin/env python3
"""What `timbre.py` reads of tracks whose stereo, levels and hits are known:
`$J -I test_timbre.py`, $J the venv's Python as SKILL.md's "Judging a change"
gets it."""

import json
import re
import sys
import tempfile
import unittest
from itertools import pairwise
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np
import soundfile as sf
import timbre
from spectrum import SLOPE_BANDS_PER_OCTAVE, SLOPE_HZ
from timbre import EDGE_S, EDGES_MIN, SR, features
from workers import pool

CORPUS_RS = Path(__file__).resolve().parents[4] / "tools/src/bin/lofi_measure/corpus.rs"
SECONDS = 10
SINE_PEAK_RMS_DB = 20 * np.log10(np.sqrt(2))


def tone(hz, seconds=SECONDS):
    return np.sin(2 * np.pi * hz * np.arange(int(seconds * SR)) / SR)


def stepped(*steps):
    """A second of each of `steps`: its tone's frequency and level, dB, or None
    for silence."""
    return np.concatenate([np.zeros(SR) if step is None else 10 ** (step[1] / 20) * tone(step[0], 1) for step in steps])


def clicks(per_s):
    out = np.zeros(SECONDS * SR)
    out[SR // (2 * per_s) :: SR // per_s] = 1.0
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
        # wide past either end, where no band should hear it
        past = tone(14) + tone(11000)
        mid = 0.05 * sum(sine for sine, _ in tones)
        side = 0.05 * (past + sum(10 ** (db / 20) * sine for sine, db in tones))
        got = self.read(mid + side, mid - side)
        for name, (*_, db) in bands.items():
            want = db + 10 * np.log10((10 ** (narrow / 10) + 10 ** (wide / 10)) / 2)
            self.assertAlmostEqual(got[f"side_mid_db {name}"], want, delta=0.4, msg=name)

    def test_a_centroid_weighs_each_frequency_of_the_whole_mono_by_its_power(self):
        # the ends, which the other readings leave out, hold the higher tone; the
        # sides cancel, and an offset is no frequency
        ends, held = 0.1 * tone(1500, EDGE_S), 0.1 * tone(300, EDGES_MIN * EDGE_S)
        mid = np.concatenate([ends, held, ends]) + 0.2
        side = 0.3 * tone(5000, (EDGES_MIN + 2) * EDGE_S)
        want = (2 * 1500 + EDGES_MIN * 300) / (2 + EDGES_MIN)
        self.assertAlmostEqual(self.read(mid + side, mid - side)["centroid_hz"], want, delta=1)

    def test_a_slope_is_fitted_over_the_density_of_each_third_of_an_octave(self):
        lo, hi = 250, 4000
        edges = lo * 2 ** (np.arange(13) / 3)
        # off one line, so a band more, less or moved fits another
        density_db = -9.0 * np.arange(12) / 3
        density_db[[2, 11]] += 12
        # a tone by each edge of its band, and louder ones past the span's
        track = 10 * (tone(0.96 * lo) + tone(1.04 * hi))
        for (low, high), db in zip(pairwise(edges), density_db):
            track += np.sqrt(10 ** (db / 10) * (high - low) / lo) * (tone(round(1.03 * low)) + tone(round(0.97 * high)))
        want = np.polyfit(np.arange(12) / 3, density_db, 1)[0]
        self.assertAlmostEqual(self.read(0.01 * track, 0.01 * track)["slope_db_per_octave"], want, delta=0.05)

    def test_a_slopes_bands_are_the_ones_lofi_measure_reads_a_take_by(self):
        axes = CORPUS_RS.read_text()
        span = re.search(r"LTAS_SPAN_HZ: \[f64; 2\] = \[([\d.]+), ([\d.]+)\];", axes).groups()
        self.assertEqual(SLOPE_HZ, tuple(map(float, span)))
        self.assertEqual(SLOPE_BANDS_PER_OCTAVE, float(re.search(r"LTAS_BANDS_PER_OCTAVE: f64 = ([\d.]+);", axes)[1]))

    def test_two_channels_correlate_by_what_they_share(self):
        shared, left, right = (0.2 * tone(hz) for hz in (300, 400, 500))
        self.assertAlmostEqual(self.read(shared, shared)["lr_correlation"], 1, places=3)
        self.assertAlmostEqual(self.read(shared + left, shared + right)["lr_correlation"], 0.5, places=3)

    def test_a_peak_is_read_over_the_mids_rms(self):
        mid, side = 0.3 * tone(300), 0.2 * tone(400)
        # one sample, below zero, which no percentile and no positive peak reads,
        # and at another height in each channel
        mid[SR], side[SR] = -0.6, 0.2
        want = 20 * np.log10(0.6 / np.sqrt(np.mean(mid**2)))
        self.assertAlmostEqual(self.read(mid + side, mid - side)["peak_rms_db"], want, places=1)

    def test_a_punch_and_a_swing_are_read_where_their_band_sounds(self):
        # the low's `PUNCH_HI_PCT` over its `PUNCH_MID_PCT`, the body's
        # `SWING_HI_PCT` over its `SWING_LO_PCT`, either read otherwise were its
        # silence counted; the loud by one edge of its band and the quiet by the
        # other, so an edge moved over either moves the reading
        low = stepped(*[None] * 6, *[(90, -9)] * 3, (56, 0))
        body = stepped(*[None] * 2, (1250, -12), *[(700, -6)] * 6, (400, 0))
        # what lies past each band's edges, loud where it would close both gaps
        past = sum(stepped(*[None] * 2, (hz, 0), *[None] * 3, *[(hz, 0)] * 3, None) for hz in (22, 180, 3600))
        track = 0.15 * (low + body + past)
        got = self.read(track, track)
        self.assertAlmostEqual(got["low_punch_db"], 9, delta=0.3)
        self.assertAlmostEqual(got["body_swing_db"], 12, delta=0.3)

    def test_a_loudness_range_counts_a_long_tracks_soft_ends(self):
        soft, full = 10 ** (-30 / 20) * tone(1000, EDGE_S), 10 ** (-20 / 20) * tone(1000, EDGES_MIN * EDGE_S)
        track = np.concatenate([soft, full, soft])
        # the tones and the tolerance of the first of the EBU's test signals
        # (https://tech.ebu.ch/docs/tech/tech3342.pdf, table 1)
        self.assertAlmostEqual(self.read(track, track)["loudness_range_lu"], 10, delta=1)

    def test_a_click_is_percussive_and_a_tone_is_not(self):
        hits = clicks(2)
        held = np.sqrt(2 * np.mean(hits**2)) * tone(300)
        for name, track, want in (("clicks", hits, 100), ("a tone", held, 0), ("both, at one power", hits + held, 50)):
            self.assertAlmostEqual(self.read(track, track)["perc_share_pct"], want, delta=5, msg=name)

    def test_onsets_are_counted_a_second(self):
        for per_s in (1, 2, 4):
            # one click may go unheard
            self.assertAlmostEqual(self.read(clicks(per_s), clicks(per_s))["onsets_per_s"], per_s, delta=1.5 / SECONDS)

    def test_a_long_tracks_fades_are_left_out(self):
        faded = np.random.default_rng(0).normal(0, 0.3, int(EDGE_S * SR))
        held = 0.3 * tone(300, EDGES_MIN * EDGE_S)
        got = self.read(np.concatenate([faded, held, faded]), np.concatenate([-faded, held, -faded]))
        self.assertAlmostEqual(got["lr_correlation"], 1, places=3)
        self.assertAlmostEqual(got["peak_rms_db"], SINE_PEAK_RMS_DB, places=1)

    def test_a_file_that_wont_read_fails_the_run_and_its_row_says_why(self):
        with tempfile.TemporaryDirectory() as tmp:
            out, junk = Path(tmp, "timbre.json"), Path(tmp, "junk.wav")
            junk.write_bytes(b"not audio")
            with mock.patch.object(sys, "argv", ["timbre.py", str(out), str(junk)]), self.assertRaisesRegex(SystemExit, str(out)):
                timbre.main()
            # the key `scorecard.py` refuses a playlist's row by
            self.assertEqual(json.loads(out.read_text())[str(junk)].keys(), {"error"})


if __name__ == "__main__":
    unittest.main()
