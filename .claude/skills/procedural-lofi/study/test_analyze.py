#!/usr/bin/env python3
"""`bass_notes` and `tune` read against lines whose notes are known, each played
here: `test_analyze.py`, in the venv `venv.sh` makes of `venvs/analyze`."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import analyze
from tune import tune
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
# a pitch in the line's rest, as a separation leaves one, under `BASS_FLOOR_DB`
RESIDUE = (4.00, 0.50, 45)
LINE_GAIN = 0.2
RESIDUE_GAIN = LINE_GAIN * 10 ** (-50 / 20)
# each voice's harmonics, by their gains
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


def played(notes, partials, seconds, rate=RATE):
    """`notes`, (note, gain) pairs, over `seconds`, each a decaying tone of
    `partials`."""
    import numpy as np

    out = np.zeros(int(seconds * rate))
    for (start, length, midi), gain in notes:
        t = np.arange(int(length * rate)) / rate
        hz = 440 * 2 ** ((midi - 69) / 12)
        tone = sum(level * np.sin(2 * np.pi * h * hz * t) for h, level in partials.items()) * np.exp(-1.5 * t)
        edges = np.minimum(1, np.minimum(t / 0.01, (length - t) / 0.03))
        at = int(start * rate)
        out[at : at + t.size] += gain * tone * edges
    return out


class BassNotes(unittest.TestCase):
    def test_a_line_is_read_note_for_note_where_each_starts_and_ends(self):
        import soundfile as sf

        with tempfile.TemporaryDirectory() as tmp:
            stem = Path(tmp) / "bass.flac"
            sf.write(stem, played([(note, LINE_GAIN) for note in LINE] + [(RESIDUE, RESIDUE_GAIN)], BASS, 6.95), RATE)
            # in a worker, as `analyze.main` reads it: its numba cache is its own,
            # never the venv's, which every worktree on the lock shares
            with pool(1) as workers:
                read = workers.submit(analyze.bass_notes, stem).result()
        self.assertEqual([midi for _, _, midi, _ in read], [midi for _, _, midi in LINE])
        for (start, end, _, _), (true, length, _) in zip(read, LINE):
            self.assertAlmostEqual(start, true, delta=WITHIN_S)
            self.assertAlmostEqual(end, true + length, delta=WITHIN_S)


class Tune(unittest.TestCase):
    def test_a_lead_is_picked_from_its_comp_and_a_comp_alone_is_no_lead(self):
        comp, lead = passed(COMP), passed(LEAD)
        audio = sum(played([(note, LINE_GAIN) for note in notes], voice, PASSES * PASS_S, analyze.SR) for notes, voice in ((comp, KEYS), (lead, MALLET)))
        sounding = sorted((start, start + length, midi, 1.0) for start, length, midi in comp + lead)
        self.assertEqual([(start, midi) for start, _, midi, _ in tune(sounding, audio, analyze.SR)], [(start, midi) for start, _, midi in lead])


if __name__ == "__main__":
    unittest.main()
