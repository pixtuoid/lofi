#!/usr/bin/env python3
"""`bass_notes` read against a line whose notes are known, one played here:
`test_analyze.py`, in the venv `venv.sh` makes of `venvs/analyze`."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import analyze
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


def played(notes, path):
    """`notes`, (note, gain) pairs, written to `path`, each a decaying tone
    and its harmonics."""
    import numpy as np
    import soundfile as sf

    out = np.zeros(int((max(s + d for (s, d, _), _ in notes) + 0.5) * RATE))
    for (start, length, midi), gain in notes:
        t = np.arange(int(length * RATE)) / RATE
        hz = 440 * 2 ** ((midi - 69) / 12)
        tone = sum(np.sin(2 * np.pi * h * hz * t) / h for h in (1, 2, 3, 4)) * np.exp(-1.5 * t)
        edges = np.minimum(1, np.minimum(t / 0.01, (length - t) / 0.03))
        at = int(start * RATE)
        out[at : at + t.size] += gain * tone * edges
    sf.write(path, out, RATE)


class BassNotes(unittest.TestCase):
    def test_a_line_is_read_note_for_note_where_each_starts_and_ends(self):
        with tempfile.TemporaryDirectory() as tmp:
            stem = Path(tmp) / "bass.flac"
            played([(note, LINE_GAIN) for note in LINE] + [(RESIDUE, RESIDUE_GAIN)], stem)
            # in a worker, as `analyze.main` reads it: its numba cache is its own,
            # never the venv's, which every worktree on the lock shares
            with pool(1) as workers:
                read = workers.submit(analyze.bass_notes, stem).result()
        self.assertEqual([midi for _, _, midi, _ in read], [midi for _, _, midi in LINE])
        for (start, end, _, _), (true, length, _) in zip(read, LINE):
            self.assertAlmostEqual(start, true, delta=WITHIN_S)
            self.assertAlmostEqual(end, true + length, delta=WITHIN_S)


if __name__ == "__main__":
    unittest.main()
