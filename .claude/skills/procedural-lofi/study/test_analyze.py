#!/usr/bin/env python3
"""The bass's and the lead's readings against lines whose notes are known, each
played here, and what is counted over a track's bars against notes and hits laid
on known beats: `test_analyze.py`, in the venv `venv.sh` makes of `venvs/analyze`."""

import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import analyze
from lead import HARMONICS, MIN_CLASS, best_line, height, lead_among, log_odds, sounds, tops
from workers import pool

RATE = 44100
# mir_eval's default onset tolerance, held to the ends too
# (https://github.com/mir-evaluation/mir_eval/blob/main/mir_eval/transcription.py)
WITHIN_S = 0.05
# (start s, length s, MIDI): a root low in a bass's range, damped and struck
# again; a step of a semitone and one of an octave, each held into the next; a
# rest; a pickup as short as a 16th at a slow tempo; and a root struck again
# after a dip too short to lose the pitch or fall under the floor, so its level
# alone splits it
LINE = [
    (0.50, 0.90, 28),
    (1.50, 0.80, 28),
    (2.30, 0.70, 29),
    (3.00, 0.90, 41),
    (4.60, 0.25, 40),
    (4.85, 0.97, 33),
    (5.85, 0.60, 33),
]
# half a second past the last note, for its end to be heard in
LINE_S = max(start + length for start, length, _ in LINE) + 0.5
# a pitch in the line's rest, as a separation leaves one, under `BASS_FLOOR_DB`
RESIDUE = (4.00, 0.50, 45)
LINE_GAIN = 0.2
RESIDUE_GAIN = LINE_GAIN * 10 ** (-50 / 20)
# each voice's gain at each of its harmonics
BASS = {h: 1 / h for h in (1, 2, 3, 4)}
KEYS = {1: 1.0, 2: 0.5, 3: 0.3}
MALLET = {1: 1.0, 4: 0.2}
# a comp's chords, a bar of 1 s each, struck twice a bar, and a lead over them,
# passed often enough for a voice to be learned. The lead rests in bars 4, 5
# and 10, where the chord's top is the highest note sounding, and in bars 7 and
# 8 it steps down as low as other bars' chords reach
CHORDS = [(48, 52, 55, 59), (45, 52, 55, 60), (50, 53, 57, 60), (43, 55, 59, 65)] * 3
COMP = [(bar + half, 0.45, midi) for bar, chord in enumerate(CHORDS) for half in (0, 0.5) for midi in chord]
LEAD = [
    (0.25, 0.2, 72), (0.75, 0.2, 76), (1.25, 0.2, 74), (1.75, 0.2, 72), (2.25, 0.2, 71), (2.75, 0.2, 74), (3.25, 0.2, 79),
    (6.25, 0.2, 72), (6.75, 0.2, 69), (7.25, 0.2, 67), (7.75, 0.2, 66), (8.25, 0.2, 65), (8.75, 0.2, 69), (9.25, 0.2, 72),
    (11.25, 0.2, 74), (11.75, 0.2, 72),
]
PASSES = 4
PASS_S = len(CHORDS)


def passed(notes):
    """`notes` over every pass of the chords."""
    return [(start + PASS_S * n, length, midi) for n in range(PASSES) for start, length, midi in notes]


def played(notes, harmonics, seconds, rate=RATE):
    """`notes`, (note, gain) pairs, over `seconds`, each a decaying tone of
    `harmonics`."""
    import numpy as np

    out = np.zeros(int(seconds * rate))
    for (start, length, midi), gain in notes:
        t = np.arange(int(length * rate)) / rate
        hz = 440 * 2 ** ((midi - 69) / 12)
        tone = sum(at_h * np.sin(2 * np.pi * h * hz * t) for h, at_h in harmonics.items()) * np.exp(-1.5 * t)
        edges = np.minimum(1, np.minimum(t / 0.01, (length - t) / 0.03))
        at = int(start * rate)
        out[at : at + t.size] += gain * tone * edges
    return out


def in_a_worker(read, *args):
    """`read` of `args` in a worker, as `analyze.main` reads a track: its numba
    cache is its own, never the venv's, which every worktree on the lock
    shares."""
    with pool(1) as workers:
        return workers.submit(read, *args).result()


class BassNotes(unittest.TestCase):
    def test_a_line_is_read_note_for_note_where_each_starts_and_ends(self):
        import soundfile as sf

        with tempfile.TemporaryDirectory() as tmp:
            stem = Path(tmp) / "bass.flac"
            sf.write(stem, played([(note, LINE_GAIN) for note in LINE] + [(RESIDUE, RESIDUE_GAIN)], BASS, LINE_S), RATE)
            read = in_a_worker(analyze.bass_notes, stem)
        self.assertEqual([midi for _, _, midi, _ in read], [midi for _, _, midi in LINE])
        for (start, end, _, _), (true, length, _) in zip(read, LINE):
            self.assertAlmostEqual(start, true, delta=WITHIN_S)
            self.assertAlmostEqual(end, true + length, delta=WITHIN_S)


class BassLine(unittest.TestCase):
    def test_a_line_is_counted_over_whole_bars(self):
        import numpy as np

        # two bars of 2 s and a cut-off one: a pickup, a note on every beat and
        # one in the cut bar, over a kick on each downbeat and under that note
        starts = [0.2, *np.arange(0.5, 4.5, 0.5), 4.75]
        line = [(start, start + 0.4, 40, 1.0) for start in starts]
        read = analyze.bass_line(line, 0.5 + np.arange(2 * 4 + 3) / 2, np.array([0.5, 2.5, 4.75]))
        self.assertEqual((read["notes_per_bar"], read["on_beat_share"], read["off_eighth_share"], read["with_kick_share"]), (4.0, 1.0, 0.0, 0.25))


class Lead(unittest.TestCase):
    def test_a_lead_is_picked_from_its_comp_and_its_rests_are_kept(self):
        import numpy as np

        comp = passed(COMP)
        for name, line in (("a tune", LEAD), ("one pitch", [(start, length, 76) for start, length, _ in LEAD])):
            lead = passed(line)
            audio = np.zeros(PASSES * PASS_S * analyze.SR)
            for notes, voice in ((comp, KEYS), (lead, MALLET)):
                audio += played([(note, LINE_GAIN) for note in notes], voice, PASSES * PASS_S, analyze.SR)
            sounding = sorted((start, start + length, midi, 1.0) for start, length, midi in comp + lead)
            with self.subTest(name):
                self.assertEqual([(start, midi) for start, _, midi, _ in in_a_worker(lead_among, sounding, audio, analyze.SR)], [(start, midi) for start, _, midi in lead])

    def test_notes_too_few_to_learn_a_sound_from_are_read_by_their_register(self):
        import numpy as np

        silence, high, low = np.zeros(3 * analyze.SR), (0.0, 0.5, 72, 1.0), (1.0, 1.5, 60, 1.0)
        self.assertEqual(in_a_worker(lead_among, [high, low], silence, analyze.SR), [high])
        self.assertEqual(lead_among([high, (1.0, 1.5, 72, 1.0)], silence, analyze.SR), [high, (1.0, 1.5, 72, 1.0)])

    def test_notes_that_all_sound_alike_are_read_by_their_register(self):
        import numpy as np

        notes = [(float(n), n + 0.5, 72 if n % 2 else 48, 1.0) for n in range(2 * MIN_CLASS)]
        alike = np.zeros((len(notes), HARMONICS - 1))
        with mock.patch("lead.sounds", lambda *_: alike):
            self.assertEqual(lead_among(notes, None, analyze.SR), notes[1::2])

    def test_a_lead_is_read_in_the_other_and_the_vocals_stems_together(self):
        import numpy as np
        import soundfile as sf

        sung = {"other": ((0.5, 0.4, 72), LINE_GAIN), "vocals": ((1.5, 0.4, 76), LINE_GAIN)}
        stems = {name: played([note], MALLET, 3) for name, note in {**sung, "bass": ((0.5, 0.4, 40), LINE_GAIN)}.items()}
        first, second = (0.5, 0.9, 72, 0.5), (1.5, 1.9, 76, 0.5)

        def predict(path, _, **settings):
            np.testing.assert_allclose(sf.read(path)[0], stems["other"] + stems["vocals"], atol=1e-3)
            self.assertEqual(settings, analyze.LEAD_READ)
            # the last first, as basic-pitch gives them, each with its bends
            # (https://github.com/spotify/basic-pitch/blob/v0.4.0/basic_pitch/note_creation.py#L390-L391)
            return None, None, [(*second, []), (*first, [])]

        with tempfile.TemporaryDirectory() as tmp, mock.patch("basic_pitch.inference.predict", predict), mock.patch("analyze.lead_among") as picked:
            for name, audio in stems.items():
                sf.write(Path(tmp) / f"{name}.flac", audio, RATE)
            self.assertIs(analyze.lead_notes(Path(tmp), Path(tmp) / "melodic.wav"), picked.return_value)
        notes, audio, rate = picked.call_args.args
        self.assertEqual((notes, rate), ([first, second], analyze.SR))
        np.testing.assert_allclose(audio, played(sung.values(), MALLET, 3, analyze.SR), atol=1e-3)

    def test_a_notes_sound_is_its_overtones_rise_over_what_already_sounds(self):
        import numpy as np

        # held an octave over the note, where the note itself has no harmonic
        held, note = (0.0, 2.0, 72), (1.0, 0.5, 60)
        audio = played([(held, LINE_GAIN), (note, LINE_GAIN)], {1: 1.0, 3: 0.5}, 2.5, analyze.SR)
        ((second, third, *_),) = in_a_worker(sounds, [(1.0, 1.5, 60, 1.0)], audio, analyze.SR)
        self.assertAlmostEqual(third, 20 * np.log10(0.5), delta=1.5)
        self.assertLess(second, -40)

    def test_a_note_at_either_end_of_the_audio_is_heard_as_any_other(self):
        import numpy as np

        # one with nothing before it, and one that ends the audio before it
        # has spoken, whose own sound the first mustn't be read against
        first, last = (0.0, 0.5, 60), (2.95, 0.05, 60)
        audio = played([(first, LINE_GAIN), (last, 4 * LINE_GAIN)], {1: 1.0, 3: 0.5}, 3, analyze.SR)
        thirds = in_a_worker(sounds, [(start, start + length, midi, 1.0) for start, length, midi in (first, last)], audio, analyze.SR)[:, 1]
        np.testing.assert_allclose(thirds, 20 * np.log10(0.5), atol=1.5)

    def test_a_sound_halfway_between_two_is_as_likely_either_however_many_notes_each_has(self):
        import numpy as np

        few, many = 10, 100
        sung = np.arange(few + many) < few
        heard = np.random.default_rng(0).normal(size=(few + many, 3)) + sung[:, None]
        weights = log_odds(heard, sung)
        # linear in the sound, so 0 halfway between the two means
        self.assertAlmostEqual(weights[sung].mean(), -weights[~sung].mean())
        self.assertGreater(weights[sung].mean(), 0)

    def test_shrinkage_lessens_what_a_few_notes_chance_differences_weigh(self):
        import numpy as np

        # notes of one sound, split at random, which a fit without shrinkage
        # weighs past this
        draw, sung = np.random.default_rng(0), np.arange(2 * MIN_CLASS) < MIN_CLASS
        weights = [np.abs(log_odds(draw.normal(size=(sung.size, HARMONICS - 1)), sung)).mean() for _ in range(100)]
        self.assertLess(np.median(weights), 2.5)

    def test_a_height_is_over_the_middle_of_two_registers_and_at_most_their_distance(self):
        import numpy as np

        # centered on 46.5 and 74, so over 60.25
        heights = height(np.array([30, 52, 52, 52, 72, 74, 76]))
        np.testing.assert_allclose(heights * 27.5, [-27.5, -8.25, -8.25, -8.25, 11.75, 13.75, 15.75])

    def test_a_line_steps_through_a_pentatonic_for_free_and_leaps_only_to_a_note_worth_it(self):
        import numpy as np

        worth = np.array([1.0, 0.1, 1.0])
        self.assertEqual(best_line(np.array([72, 75, 72]), worth).tolist(), [True, True, True])
        self.assertEqual(best_line(np.array([72, 84, 72]), worth).tolist(), [True, False, True])

    def test_a_note_is_no_top_note_soon_after_or_just_before_a_higher_one_it_sounds_with(self):
        low = (1.0, 2.0, 60, 1.0)
        for start, end, hidden in ((0.7, 3.0, True), (0.7, 0.9, False), (0.6, 3.0, False), (1.04, 3.0, True), (1.1, 3.0, False)):
            self.assertEqual(low not in tops([(start, end, 72, 1.0), low]), hidden, (start, end))


class DrumGrid(unittest.TestCase):
    def test_a_voices_hits_are_counted_over_whole_bars(self):
        import numpy as np

        # two bars of 2 s and a cut-off one, a kick on each downbeat and one
        # before the first, and the fewest hats that give an `off_eighth`, were
        # the last of them, in the cut bar, counted
        kicks, hats = [0.2, 0.5, 2.5, 4.5], [0.75 + n / 2 for n in range(analyze.MIN_OFF_EIGHTHS - 1)] + [4.75]
        voices = np.repeat([analyze.KICK, analyze.HAT], [len(kicks), len(hats)])
        read = analyze.drum_grid(np.array(kicks + hats), voices, np.zeros(voices.size), 0.5 + np.arange(2 * 4 + 3) / 2, 0)
        self.assertEqual((read["kick"]["per_bar"], read["kick"]["steps"][0]), (1.0, 1.0))
        self.assertIsNone(read["off_eighth"])

    def test_an_off_eighth_and_a_snare_are_read_where_they_sit_in_their_beat(self):
        import numpy as np

        # a bar of 2 s each: a kick on the first beat, a snare 20 ms behind the
        # second, and a hat 60% through each of the four
        bars = 2.0 * np.arange(max(analyze.MIN_ON_BEATS, analyze.MIN_OFF_EIGHTHS))
        hats = np.add.outer(bars, 0.5 * (np.arange(4) + 0.6)).ravel()
        voices = np.repeat([analyze.KICK, analyze.SNARE, analyze.HAT], [bars.size, bars.size, hats.size])
        read = analyze.drum_grid(np.concatenate([bars, bars + 0.52, hats]), voices, np.zeros(voices.size), np.arange(4 * bars.size + 1) / 2, 0)
        self.assertEqual((read["off_eighth"], read["snare_behind_kick_ms"]), (0.6, 20.0))


class Polyphony(unittest.TestCase):
    def test_only_what_sounds_within_the_span_counts(self):
        # before it, into it, throughout it and after it
        notes = [(0.0, 1.0, 60, 1.0), (1.0, 3.0, 64, 1.0), (2.0, 6.0, 67, 1.0), (7.0, 9.0, 60, 1.0)]
        self.assertEqual(analyze.polyphony(notes, 2.0, 6.0), 1.25)


class Melody(unittest.TestCase):
    def test_a_line_is_counted_over_whole_bars_and_moves_within_a_phrase(self):
        import numpy as np

        # eight bars of 2 s, then a cut-off one: sung in the first two alike,
        # after a rest in the fifth with one pitch another, and in the cut one
        beats = np.arange(8 * 4 + 3) / 2
        bars = {0: (72, 74, 79), 1: (72, 74, 79), 4: (72, 74, 77), 8: (72, 74, 79)}
        notes = [(2.0 * bar + 0.5 * beat, 2.0 * bar + 0.5 * beat + 0.4, midi, 1.0) for bar, sung in bars.items() for beat, midi in enumerate(sung)]
        read = analyze.melody(notes, 0, "major", beats)
        self.assertEqual((read["bars_sung_share"], read["notes_per_bar"], read["steps"][0]), (0.375, 1.12, 0.375))
        self.assertEqual(read["repeat_at_bars"]["4"], 0.5)
        # the one bar with another eight before it is cut off, so counts as none
        self.assertIsNone(read["repeat_at_bars"]["8"])
        # C D G, C D G, C D F, C D G: 2 5 7 2 5, 2 3, 2 5
        self.assertEqual((read["step_share"], read["pentatonic_share"]), (0.444, 0.917))

    def test_notes_all_a_phrase_apart_make_no_step(self):
        import numpy as np

        apart = [(3.0 * n, 3.0 * n + 1.0, 72, 1.0) for n in range(8)]
        self.assertIsNone(analyze.melody(apart, 0, "major", np.arange(48) / 2)["step_share"])


if __name__ == "__main__":
    unittest.main()
