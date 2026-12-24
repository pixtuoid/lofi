#!/usr/bin/env python3
"""How a stem's per-song FAD is read: its window, and which tracks read against
which: `python3 -I test_stemdistance.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from stemdistance import MIDDLE_S, distances, middle


def by_count(known):
    """A distance that reads how many frames the references and a track hold,
    so a test sees which tracks each side drew from."""
    return lambda rows: float(sum(len(r) for r in known) * 100 + len(rows))


class Distances(unittest.TestCase):
    REFS = {f"sleep-{i}": {"bass": [[0.0]] * i, "other": [[0.0]]} for i in range(1, 5)}

    def test_with_no_takes_every_reference_reads_against_all_the_others(self):
        by_track, report = distances(self.REFS, list(self.REFS), [], by_count)
        # each holds as many frames as its number, 10 in all
        self.assertEqual({k: row["bass"] for k, row in by_track.items()}, {f"sleep-{i}": (10 - i) * 100 + i for i in range(1, 5)})
        self.assertEqual({row["other"] for row in by_track.values()}, {301})
        self.assertEqual(report["other"], (301, 4))

    def test_a_take_reads_against_every_reference_and_no_reference_is_read(self):
        frames = self.REFS | {"take-a": {"bass": [[0.0]] * 5}}
        by_track, report = distances(frames, list(self.REFS), ["take-a"], by_count)
        self.assertEqual(by_track, {"take-a": {"bass": 1005}})
        self.assertEqual(report, {"bass": (1005, 1)})

    def test_a_stems_report_is_its_median(self):
        # four takes, so the median differs from the first one's value,
        # median_low, median_high, the mean, the min and the max
        takes = {f"take-{i}": {"bass": [[0.0]] * n} for i, n in enumerate((2, 5, 9, 3))}
        _, report = distances(self.REFS | takes, list(self.REFS), list(takes), by_count)
        self.assertEqual(report["bass"], (1004, 4))

    def test_a_track_named_neither_a_reference_nor_a_take_is_not_read(self):
        frames = self.REFS | {"take-a": {"bass": [[0.0]]}, "take-b": {"bass": [[0.0]]}}
        by_track, _ = distances(frames, list(self.REFS), ["take-a"], by_count)
        self.assertEqual(by_track, {"take-a": {"bass": 1001}})


class Middle(unittest.TestCase):
    RATE = 2

    def test_a_track_longer_than_the_window_keeps_its_middle(self):
        x = list(range(MIDDLE_S * self.RATE + 4))
        self.assertEqual(middle(x, self.RATE), x[2:-2])

    def test_a_track_shorter_than_the_window_keeps_all_of_itself(self):
        x = list(range(MIDDLE_S * self.RATE // 2))
        self.assertEqual(middle(x, self.RATE), x)


if __name__ == "__main__":
    unittest.main()
