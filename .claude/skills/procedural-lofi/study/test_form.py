#!/usr/bin/env python3
"""How a track's form is read off its stems: `$J -I test_form.py`, $J the
venv's Python as SKILL.md's GENERATOR loop step 5 gets it."""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import numpy as np
import soundfile as sf
from form import SOUNDS_DB, STEP_S, WINDOW_S, laid_out, levels_of, main
from stemsplit import INDEX, POWERS

BAR = round(WINDOW_S / STEP_S)
SILENT = [0.0] * BAR
LOUD = [1.0] * BAR
RATE = 8000


def track(drums, bass, other):
    """A track's stems, each written as its bars' levels one after another."""
    return {name: [level for bar in bars for level in bar] for name, bars in (("drums", drums), ("bass", bass), ("other", other))}


class Form(unittest.TestCase):
    def test_a_part_plays_the_share_of_the_track_its_bars_sound_in(self):
        row = laid_out(track([SILENT] * 5 + [LOUD] * 15, [SILENT] * 10 + [LOUD] * 10, [LOUD] * 20), kit=True)
        self.assertAlmostEqual(row["kit_pct"], 75, delta=100 / 20 / 2)
        self.assertAlmostEqual(row["bass_pct"], 50, delta=100 / 20 / 2)
        self.assertAlmostEqual(row["kit_enters_s"], 5 * WINDOW_S, delta=WINDOW_S / 2)
        self.assertEqual(row["length_s"], 20 * WINDOW_S)

    def test_a_hit_a_bar_sounds_through_its_bar(self):
        hit = [1.0] + [0.0] * (BAR - 1)
        row = laid_out(track([hit] * 20, [LOUD] * 20, [LOUD] * 20), kit=True)
        self.assertEqual(row["kit_pct"], 100)

    def test_a_track_runs_from_its_first_sound_to_its_last(self):
        hiss, tail = ([10 ** ((SOUNDS_DB + db) / 10)] * BAR for db in (-3, 3))
        padded = [hiss] + [LOUD] * 9 + [tail] + [hiss] * 2
        row = laid_out(track([SILENT] * 13, [SILENT] * 13, padded), kit=False)
        self.assertEqual(row["length_s"], 10 * WINDOW_S)

    def test_a_part_is_placed_from_the_tracks_first_sound(self):
        padded = [SILENT] + [LOUD] * 10 + [SILENT] * 2
        row = laid_out(track(padded, padded, padded), kit=True)
        self.assertEqual(row["kit_enters_s"], 0)
        self.assertEqual(row["kit_pct"], 100)

    def test_a_residue_under_a_part_that_left_is_no_part(self):
        leak = [0.01] * BAR
        row = laid_out(track([LOUD] * 10 + [leak] * 10, [LOUD] * 20, [LOUD] * 20), kit=True)
        self.assertAlmostEqual(row["kit_pct"], 50, delta=100 / 20 / 2)

    def test_a_stem_of_residue_alone_plays_nowhere(self):
        residue = [10 ** ((SOUNDS_DB - 3) / 10)] * BAR
        row = laid_out(track([LOUD] * 20, [residue] * 20, [LOUD] * 20), kit=True)
        self.assertEqual(row["bass_pct"], 0)

    def test_a_track_without_a_kit_has_no_kit_to_place(self):
        row = laid_out(track([SILENT] * 20, [LOUD] * 20, [LOUD] * 20), kit=False)
        self.assertEqual((row["kit_pct"], row["kit_enters_s"]), (None, None))
        self.assertEqual(row["bass_pct"], 100)

    def test_a_kit_that_cancels_in_the_mono_never_enters(self):
        row = laid_out(track([SILENT] * 20, [LOUD] * 20, [LOUD] * 20), kit=True)
        self.assertEqual((row["kit_pct"], row["kit_enters_s"]), (0, None))


def sounded(path, *steps):
    """A stereo stem at `path` whose steps each hold their (left, right)."""
    sf.write(path, np.repeat(np.array(steps), round(STEP_S * RATE), axis=0), RATE)


class Stems(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.dir = Path(held.name)

    def test_a_stems_level_is_the_power_of_its_mono_a_step(self):
        path = self.dir / "bass.flac"
        # a step alike on both sides, one that cancels, one on a side alone
        sounded(path, (0.5, 0.5), (0.5, -0.5), (0.5, 0.0))
        for level, power in zip(levels_of(path), [0.25, 0.0, 0.0625], strict=True):
            self.assertAlmostEqual(level, power, places=4)

    def test_a_steps_level_is_its_mean_power_and_not_its_means(self):
        path = self.dir / "bass.flac"
        half = round(STEP_S * RATE) // 2
        sf.write(path, np.array([0.5] * half + [-0.5] * half + [0.5] * half), RATE)
        self.assertEqual(len(levels_of(path)), 1, "a part of a step counts for none")
        self.assertAlmostEqual(levels_of(path)[0], 0.25, places=4)

    def test_each_picked_tracks_row_is_written_beside_its_split(self):
        quiet, loud = [(0.0, 0.0)] * BAR, [(0.5, 0.5)] * BAR
        for name, steps in (("drums", quiet * 4 + loud * 12), ("bass", loud * 16), ("other", loud * 16)):
            sounded(self.dir / f"{name}.flac", *steps)
        (self.dir / POWERS).write_text(json.dumps({"drums": 0.2, "bass": 0.25, "other": 0.25}))
        (self.dir / INDEX).write_text(json.dumps({"split_id": "a split", "stems": {"hiphop-000": str(self.dir), "take-a": str(self.dir)}}))
        main(self.dir, "take-")
        rows = json.loads((self.dir / "form.json").read_text())
        self.assertEqual(list(rows), ["take-a"])
        row = rows["take-a"]
        self.assertEqual((row["split_id"], row["length_s"], row["bass_pct"]), ("a split", 16 * WINDOW_S, 100))
        self.assertAlmostEqual(row["kit_enters_s"], 4 * WINDOW_S, delta=WINDOW_S / 2)


if __name__ == "__main__":
    unittest.main()
