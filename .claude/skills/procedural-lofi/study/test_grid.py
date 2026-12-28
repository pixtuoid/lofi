#!/usr/bin/env python3
"""The beat grid's tests: `python3 -I test_grid.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from grid import STEPS, in_whole_bars, placed, placement, whole_bars, with_kick

# beats a second apart from a downbeat at 0, two bars of them
BEATS = [float(t) for t in range(9)]
BARS = [0, 4]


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
        self.assertEqual(whole_bars(BEATS, [0]), BARS)

    def test_a_beat_missed_or_heard_twice_costs_its_own_bar_alone(self):
        beats = range(18)
        self.assertEqual(whole_bars(beats, [0, 3, 7, 11]), [3, 7, 11])
        self.assertEqual(whole_bars(beats, [0, 5, 9, 13]), [0, 5, 9, 13])

    def test_the_last_beat_ends_a_bar_and_starts_none(self):
        self.assertEqual(whole_bars(BEATS[:-1], [0, 4]), [0])


class Placement(unittest.TestCase):
    def test_a_note_in_a_bar_the_track_cuts_off_is_in_no_bar(self):
        # a downbeat after the last whole bar, a note early enough to be it, and
        # a note before the first
        notes, beats = struck([-0.5, 0.0, 3.9, 4.0]), BEATS[:-1]
        bars = whole_bars(beats, [0])
        self.assertEqual([note for note, _ in in_whole_bars(notes, beats, bars)], [(0.0,)])
        made = placement(notes, beats, bars)
        self.assertEqual((made["notes_per_bar"], made["steps"][0]), (1.0, 1.0))

    def test_a_note_is_placed_from_its_own_bars_downbeat(self):
        # five beats to the second downbeat, and a note just before it, on it, and
        # on the beat no bar holds
        beats = [float(t) for t in range(10)]
        made = placement(struck([4.0, 4.9, 5.0]), beats, whole_bars(beats, [0, 5]))
        self.assertEqual((made["notes_per_bar"], made["steps"][0]), (1.0, 1.0))

    def test_each_start_counts_on_a_beat_an_off_eighth_or_neither(self):
        made = placement(struck([0.0, 1.0, 1.5, 2.25, 2.5, 3.0]), BEATS, BARS)
        self.assertEqual((made["on_beat_share"], made["off_eighth_share"]), (0.5, 0.333))

    def test_the_steps_are_onsets_a_bar_on_each_16th(self):
        made = placement(struck([0.0, 4.0, 1.5]), BEATS, BARS)
        self.assertEqual(len(made["steps"]), STEPS)
        self.assertEqual((made["steps"][0], made["steps"][6], sum(made["steps"])), (1.0, 0.5, 1.5))

    def test_a_start_is_with_a_kick_nearer_than_half_a_16th(self):
        starts, kicks = [0.0, 1.0, 2.0, 3.0], [0.01, 1.2, 2.12]
        self.assertEqual(with_kick(struck(starts), BEATS, BARS, kicks), 0.5)
        slower = [2 * beat for beat in BEATS]
        self.assertEqual(with_kick(struck(starts), slower, BARS, kicks), 0.75)

    def test_no_kick_puts_no_start_with_one(self):
        self.assertEqual(with_kick(struck([0.0, 1.0]), BEATS, BARS, []), 0.0)

    def test_starts_all_off_the_grid_have_no_shares(self):
        made = placement(struck([-1.0, 9.0]), BEATS, BARS)
        self.assertIsNone(made["on_beat_share"])
        self.assertIsNone(made["off_eighth_share"])
        self.assertIsNone(with_kick(struck([-1.0, 9.0]), BEATS, BARS, [0.0]))


if __name__ == "__main__":
    unittest.main()
