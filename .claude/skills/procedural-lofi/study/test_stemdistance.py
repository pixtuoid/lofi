#!/usr/bin/env python3
"""How a stem's per-song FAD is read: its window, its kit rule, which
references it reads, and which tracks read against which: `python3 -I
test_stemdistance.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from grid import MIN_KIT_SHARE
from stemdistance import HOLDOUT_EVERY, MIDDLE_S, distances, held_out, middle, references, takes_of, unembedded, without_kitless_drums


def by_count(known):
    """A distance that reads how many frames the references and a track hold,
    so a test sees which tracks each side drew from."""
    return lambda rows: float(sum(len(r) for r in known) * 100 + len(rows))


class HeldOut(unittest.TestCase):
    def test_one_reference_in_each_holdout_every_is_held_out_and_the_rest_train(self):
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

    def test_a_groups_report_is_its_median(self):
        # four held-out tracks, so the median differs from the first track's
        # value, median_low, median_high, the mean, the min and the max
        refs = [f"sleep-{i:03d}" for i in range(3 * HOLDOUT_EVERY + 1)]
        held, _ = held_out(refs)
        counts = dict(zip(held, (2, 5, 9, 3)))
        frames = {k: {"bass": [[0.0]] * counts.get(k, 2)} for k in refs}
        _, report = distances(frames, "sleep-", "take-", by_count)
        train = len(refs) - len(held)
        self.assertEqual(report["bass"]["held"], (train * 2 * 100 + 4, len(held)))

    def test_a_stem_no_reference_holds_reads_as_none(self):
        frames = self.REFS | {"take-a": {"drums": [[0.0]]}}
        by_track, report = distances(frames, "sleep-", "take-", by_count)
        self.assertIsNone(report["drums"])
        self.assertNotIn("take-a", by_track)

    def test_the_takes_rows_leave_out_the_held_out_references(self):
        frames = self.REFS | {"take-a": {"bass": [[0.0]] * 3}}
        by_track, _ = distances(frames, "sleep-", "take-", by_count)
        self.assertEqual(takes_of(by_track, "take-"), {"take-a": by_track["take-a"]})
        self.assertEqual(takes_of(by_track, ""), {})

    def test_with_no_reference_there_is_nothing_to_read_against(self):
        with self.assertRaisesRegex(ValueError, "sleep-"):
            distances({"take-a": {"bass": [[0.0]]}}, "sleep-", "take-", by_count)


class References(unittest.TestCase):
    def test_a_split_with_no_reference_names_the_script_that_splits_them(self):
        self.assertEqual(references(["take-a", "sleep-001", "sleep-000"], "sleep-"), ["sleep-001", "sleep-000"])
        with self.assertRaisesRegex(ValueError, "targets.sh"):
            references(["take-a"], "sleep-")

    def test_a_reference_with_stems_but_no_embedding_is_named(self):
        frames = {"sleep-000": {"bass": [[0.0]]}}
        self.assertEqual(unembedded(frames, ["sleep-000", "sleep-001"]), ["sleep-001"])
        self.assertEqual(unembedded(frames, ["sleep-000"]), [])
        self.assertEqual(unembedded(frames | {"sleep-001": {}}, ["sleep-000", "sleep-001"]), ["sleep-001"])


class Middle(unittest.TestCase):
    RATE = 2

    def test_a_track_longer_than_the_window_keeps_its_middle(self):
        x = list(range(MIDDLE_S * self.RATE + 4))
        self.assertEqual(middle(x, self.RATE), x[2:-2])

    def test_a_track_shorter_than_the_window_keeps_all_of_itself(self):
        x = list(range(MIDDLE_S * self.RATE // 2))
        self.assertEqual(middle(x, self.RATE), x)


class KitlessDrums(unittest.TestCase):
    def test_only_a_track_whose_powers_hold_no_kit_loses_its_drums(self):
        kit = {"drums": MIN_KIT_SHARE, "bass": 1.0 - MIN_KIT_SHARE}
        no_kit = {"drums": 0.0, "bass": 1.0}
        frames = {"a": {"drums": [[0.0]], "bass": [[0.0]]}, "b": {"drums": [[0.0]], "bass": [[0.0]]}}
        kept = without_kitless_drums(frames, {"a": kit, "b": no_kit}.get)
        self.assertEqual(kept, {"a": {"drums": [[0.0]], "bass": [[0.0]]}, "b": {"bass": [[0.0]]}})


if __name__ == "__main__":
    unittest.main()
