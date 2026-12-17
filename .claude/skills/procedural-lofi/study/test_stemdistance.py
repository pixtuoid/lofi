#!/usr/bin/env python3
"""Which tracks a stem's per-song FAD reads against which: `python3 -I
test_stemdistance.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from stemdistance import HOLDOUT_EVERY, distances, held_out, takes_of


def by_count(known):
    """A distance that reads how many frames the references and a track hold,
    so a test sees which tracks each side drew from."""
    return lambda rows: float(sum(len(r) for r in known) * 100 + len(rows))


class HeldOut(unittest.TestCase):
    def test_every_ninth_reference_is_held_out_and_the_rest_train(self):
        refs = [f"sleep-{i:03d}" for i in range(2 * HOLDOUT_EVERY + 1)]
        held, train = held_out(list(reversed(refs)))
        self.assertEqual(held, refs[::HOLDOUT_EVERY])
        self.assertEqual(sorted(held + train), refs)
        self.assertFalse(set(held) & set(train))


class Distances(unittest.TestCase):
    REFS = {f"sleep-{i:03d}": {"bass": [[0.0]] * 2, "other": [[0.0]]} for i in range(HOLDOUT_EVERY + 1)}

    def test_a_take_and_a_held_out_reference_read_against_the_training_references_alone(self):
        frames = self.REFS | {"take-a": {"bass": [[0.0]] * 3}}
        by_track, report = distances(frames, "sleep-", "take-", by_count)
        train = HOLDOUT_EVERY - 1
        self.assertEqual(set(by_track), {"sleep-000", "sleep-009", "take-a"})
        self.assertEqual(by_track["take-a"], {"bass": train * 2 * 100 + 3})
        self.assertEqual(report["bass"], {"held": (train * 2 * 100 + 2, 2), "takes": (train * 2 * 100 + 3, 1)})

    def test_a_stem_no_reference_holds_reads_as_none(self):
        frames = self.REFS | {"take-a": {"drums": [[0.0]]}}
        by_track, report = distances(frames, "sleep-", "take-", by_count)
        self.assertIsNone(report["drums"])
        self.assertNotIn("take-a", by_track)

    def test_only_the_takes_rows_are_ours_each_beside_its_split(self):
        frames = self.REFS | {"take-a": {"bass": [[0.0]] * 3}}
        by_track, _ = distances(frames, "sleep-", "take-", by_count)
        self.assertEqual(takes_of(by_track, "take-", "l"), {"take-a": by_track["take-a"] | {"split_id": "l"}})

    def test_with_no_reference_there_is_nothing_to_read_against(self):
        with self.assertRaisesRegex(ValueError, "sleep-"):
            distances({"take-a": {"bass": [[0.0]]}}, "sleep-", "take-", by_count)


if __name__ == "__main__":
    unittest.main()
