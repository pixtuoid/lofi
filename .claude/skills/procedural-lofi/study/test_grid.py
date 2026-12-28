#!/usr/bin/env python3
"""The beat grid's tests: `python3 -I test_grid.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from grid import STEPS, by_step, placed, placement, whole_bars, with_kick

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


class WholeBars(unittest.TestCase):
    def test_a_downbeat_that_was_missed_starts_its_bar(self):
        self.assertEqual(whole_bars(BEATS, [0]), [0, 4])

    def test_a_beat_missed_or_heard_twice_costs_its_own_bar_alone(self):
        beats = range(18)
        self.assertEqual(whole_bars(beats, [0, 3, 7, 11]), [3, 7, 11])
        self.assertEqual(whole_bars(beats, [0, 5, 9, 13]), [5, 9, 13])

    def test_the_last_beat_ends_a_bar_and_starts_none(self):
        self.assertEqual(whole_bars(BEATS[:-1], [0, 4]), [0])


class ByStep(unittest.TestCase):
    def test_a_step_holds_its_notes_a_bar(self):
        steps = by_step(struck([0.0, 4.0, 1.5]), BEATS, [0, 4])
        self.assertEqual(len(steps), STEPS)
        self.assertEqual((steps[0], steps[6], sum(steps)), (1.0, 0.5, 1.5))

    def test_a_note_is_placed_from_its_own_bars_downbeat(self):
        # a bar at the fourth beat, a note before it, one early enough to be on
        # it, one on the beat after it, and one past its end
        steps = by_step(struck([1.0, 2.9, 4.0, 7.0]), BEATS, [3])
        self.assertEqual((steps[0], steps[4], sum(steps)), (1.0, 1.0, 2.0))

    def test_a_track_with_no_whole_bar_has_no_steps(self):
        waltz = whole_bars(BEATS, [0, 3, 6])
        self.assertEqual((waltz, by_step(struck(BEATS), BEATS, waltz)), ([], []))


class Placement(unittest.TestCase):
    def test_the_notes_a_bar_are_those_four_beats_of_the_grid_hold(self):
        self.assertEqual(placement(struck([-0.5, 0.0, 1.0, 5.0]), BEATS[:7])["notes_per_bar"], 2.0)

    def test_each_start_counts_on_a_beat_an_off_eighth_or_neither(self):
        made = placement(struck([0.0, 1.0, 1.5, 2.25, 2.5, 3.0]), BEATS)
        self.assertEqual((made["on_beat_share"], made["off_eighth_share"]), (0.5, 0.333))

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


if __name__ == "__main__":
    unittest.main()
