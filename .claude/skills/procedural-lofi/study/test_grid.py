#!/usr/bin/env python3
"""The beat grid's tests: `python3 -I test_grid.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from grid import STEPS, in_whole_bars, likeness, placed, placement, with_kick

# beats a second apart from a downbeat at 0, two bars of them
BEATS = [float(t) for t in range(9)]


def struck(starts):
    """Notes that start at `starts`."""
    return [(start,) for start in starts]


class Placed(unittest.TestCase):
    def test_a_time_takes_its_nearest_16th_counted_from_the_first_downbeat(self):
        self.assertEqual(placed(1.5, BEATS)[0], 6)
        self.assertEqual(placed(2.0, BEATS)[0], 8)
        self.assertEqual(placed(4.0, BEATS)[0], STEPS)
        self.assertEqual(placed(0.3, BEATS)[0], 1)

    def test_a_time_just_before_a_downbeat_rounds_onto_it(self):
        self.assertEqual(placed(3.9, BEATS)[0], STEPS)

    def test_its_phase_and_beat_length_come_back_with_it(self):
        step, phase, span = placed(5.25, [0.0, 2.0, 4.0, 6.0, 8.0])
        self.assertEqual((step, phase, span), (10, 0.625, 2.0))

    def test_a_time_off_the_grid_has_no_place(self):
        self.assertIsNone(placed(-0.1, BEATS))
        self.assertIsNone(placed(8.0, BEATS))


class Placement(unittest.TestCase):
    def test_a_note_in_a_bar_the_track_cuts_off_is_in_no_bar(self):
        # a downbeat after the last whole bar, a note early enough to be it, and
        # a note before the first
        notes, beats = struck([-0.5, 0.0, 3.9, 4.0]), BEATS[:-1]
        self.assertEqual([note for note, _ in in_whole_bars(notes, beats)], [(0.0,)])
        made = placement(notes, beats)
        self.assertEqual((made["notes_per_bar"], made["steps"][0]), (1.0, 1.0))

    def test_each_start_counts_on_a_beat_an_off_eighth_or_neither(self):
        made = placement(struck([0.0, 1.0, 1.5, 2.25, 2.5, 3.0]), BEATS)
        self.assertEqual((made["on_beat_share"], made["off_eighth_share"]), (0.5, 0.333))

    def test_the_steps_are_onsets_a_bar_on_each_16th(self):
        made = placement(struck([0.0, 4.0, 1.5]), BEATS)
        self.assertEqual(len(made["steps"]), STEPS)
        self.assertEqual((made["steps"][0], made["steps"][6], sum(made["steps"])), (1.0, 0.5, 1.5))

    def test_a_start_is_with_a_kick_nearer_than_half_a_16th(self):
        starts, kicks = [0.0, 1.0, 2.0, 3.0], [0.01, 1.2, 2.12]
        self.assertEqual(with_kick(struck(starts), BEATS, kicks), 0.5)
        slower = [2 * beat for beat in BEATS]
        self.assertEqual(with_kick(struck(starts), slower, kicks), 0.75)

    def test_no_kick_puts_no_start_with_one(self):
        self.assertEqual(with_kick(struck([0.0, 1.0]), BEATS, []), 0.0)

    def test_starts_all_off_the_grid_have_no_shares(self):
        made = placement(struck([-1.0, 9.0]), BEATS)
        self.assertIsNone(made["on_beat_share"])
        self.assertIsNone(made["off_eighth_share"])
        self.assertIsNone(with_kick(struck([-1.0, 9.0]), BEATS, [0.0]))


class Likeness(unittest.TestCase):
    def test_a_bar_matched_lag_bars_later_reads_whole(self):
        line = [(0, 60), (6, 62), (16 * STEPS, 60), (16 * STEPS + 6, 62)]
        self.assertEqual(likeness(line, 16), [1.0])

    def test_two_bars_share_the_onsets_both_hold_over_those_either_holds(self):
        line = [(0, 60), (6, 62), (8 * STEPS, 60), (8 * STEPS + 4, 64)]
        self.assertEqual(likeness(line, 8), [1 / 3])

    def test_a_pitch_or_a_16th_moved_is_another_onset(self):
        line = [(0, 60), (STEPS, 61), (2 * STEPS, 60), (2 * STEPS + 1, 60)]
        self.assertEqual(likeness(line, 1), [0.0, 0.0])
        self.assertEqual(likeness(line, 2), [0.5])

    def test_a_bar_with_none_lag_before_counts_for_nothing(self):
        self.assertEqual(likeness([(0, 60), (STEPS, 60)], 16), [])


if __name__ == "__main__":
    unittest.main()
