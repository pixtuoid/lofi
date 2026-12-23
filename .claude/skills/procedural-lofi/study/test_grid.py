#!/usr/bin/env python3
"""The beat grid's tests: `python3 -I test_grid.py`, with no venv."""

import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from grid import STEPS, has_kit, in_whole_bars, likeness, placed, placement, with_kick, without_grid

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


class WithoutGrid(unittest.TestCase):
    ROW = {
        "powers": {"drums": 0.0005, "bass": 0.5, "other": 0.4995},
        "tempo": 79.5,
        "beats": 200,
        "downbeat": 1,
        "four_four": 0.9,
        "grid_from": "beat-this",
        "drums": {"kick": {"per_bar": 8.3}},
        "kick": {"decay_ms": 168.0},
        "snare": {"centroid_hz": 184.0},
        "hat": {"centroid_hz": 187.0},
        "harmony": {"qualities": {"maj": 3}, "roots": {"0": 3}, "beats_per_chord": 30.2, "cycle_bars": 1, "bar_tokens": {"0:maj": 3}},
        "bass": {"register": [40.0], "legato": 0.8, "notes_per_bar": 0.7, "on_beat_share": 0.3},
        "melody": {"register": [50.0, 54.5, 59.0], "pentatonic_share": 0.96, "notes_per_bar": 6.9, "repeat_at_bars": {"4": 0.05}},
        "polyphony": 3.2,
    }

    def test_a_drums_stem_of_residue_holds_no_kit_and_a_beat_holds_one(self):
        self.assertFalse(has_kit(self.ROW["powers"]))
        self.assertTrue(has_kit({"drums": 0.1, "bass": 0.4, "other": 0.5}))

    def test_a_track_without_a_kit_counts_nothing_by_its_grid_or_its_hits(self):
        row = without_grid(self.ROW)
        for field in ("tempo", "beats", "downbeat", "four_four", "grid_from", "drums", "kick", "snare", "hat"):
            self.assertIsNone(row[field], field)
        self.assertIsNone(row["harmony"]["beats_per_chord"])
        self.assertIsNone(row["harmony"]["cycle_bars"])
        self.assertIsNone(row["harmony"]["bar_tokens"])
        self.assertIsNone(row["bass"]["notes_per_bar"])
        self.assertIsNone(row["bass"]["on_beat_share"])
        self.assertIsNone(row["melody"]["notes_per_bar"])
        self.assertIsNone(row["melody"]["repeat_at_bars"])

    def test_what_needs_no_grid_stays(self):
        row = without_grid(self.ROW)
        self.assertEqual(row["harmony"]["qualities"], {"maj": 3})
        self.assertEqual(row["harmony"]["roots"], {"0": 3})
        self.assertEqual(row["bass"]["legato"], 0.8)
        self.assertEqual(row["melody"]["pentatonic_share"], 0.96)
        self.assertEqual(row["melody"]["register"], [50.0, 54.5, 59.0])
        self.assertEqual(row["polyphony"], 3.2)

    def test_a_missing_line_stays_missing(self):
        row = without_grid({**self.ROW, "bass": None, "melody": None})
        self.assertIsNone(row["bass"])
        self.assertIsNone(row["melody"])


if __name__ == "__main__":
    unittest.main()
