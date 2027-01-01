#!/usr/bin/env python3
"""stemfad.py's tests that need the judge's venv: `$J -I test_stemfad.py`, $J
the venv's Python as SKILL.md's "Judging a change" gets it."""

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "scripts")]
import ab_judge
import embedded
import form
import hearing
import numpy as np
import soundfile as sf
import stemdistance
import stemfad
from stemdistance import MIDDLE_S, STEMS
from stemfad import against, embedded_frames, kept_file
from stemsplit import POWERS

SPLIT = "s" * 64
REFS = {"hiphop-000": Path("/stems") / ("a" * 64)}


class KeptFile(unittest.TestCase):
    def test_references_kept_under_another_hearing_are_not_read(self):
        here = kept_file(SPLIT, REFS)
        with mock.patch("hearing.DIGEST", "another hearing"):
            self.assertNotEqual(kept_file(SPLIT, REFS), here)

    def test_references_split_or_picked_otherwise_are_not_read(self):
        here = kept_file(SPLIT, REFS)
        self.assertNotEqual(kept_file("t" * 64, REFS), here)
        self.assertNotEqual(kept_file(SPLIT, {"hiphop-000": Path("/stems") / ("b" * 64)}), here)
        self.assertNotEqual(kept_file(SPLIT, {"hiphop-001": REFS["hiphop-000"]}), here)

    def test_an_edit_to_any_source_of_what_is_heard_is_another_file(self):
        here = kept_file(SPLIT, REFS)
        with tempfile.NamedTemporaryFile("w", suffix=".py") as edited:
            edited.write("# another source\n")
            edited.flush()
            for module in (stemfad, stemdistance, form, embedded):
                with self.subTest(module.__name__), mock.patch.object(module, "__file__", edited.name):
                    self.assertNotEqual(kept_file(SPLIT, REFS), here)

    def test_an_edit_to_the_judge_outside_its_hearing_keeps_them(self):
        here = kept_file(SPLIT, REFS)
        with tempfile.NamedTemporaryFile("w", suffix=".py") as judge:
            judge.write("# another judge\n")
            judge.flush()
            with mock.patch.object(ab_judge, "__file__", judge.name):
                self.assertEqual(kept_file(SPLIT, REFS), here)


class EmbeddedFrames(unittest.TestCase):
    RATE = 8000
    # outside the middle on either side
    EDGE_S = 10

    def stems_heard(self, bass_db):
        """The stems that hold frames in a track whose drums and other each hold
        a tone at one level, and whose bass holds one `bass_db` over it, a level
        for each second."""
        seconds = MIDDLE_S + 2 * self.EDGE_S
        tone = 0.5 * np.sin(2 * np.pi * 100 * np.arange(seconds * self.RATE) / self.RATE)
        bass = tone * np.repeat(10 ** (np.array(bass_db) / 20), self.RATE)
        with tempfile.TemporaryDirectory() as tmp:
            for name, audio in {"drums": tone, "bass": bass, "other": tone}.items():
                sf.write(Path(tmp) / f"{name}.flac", np.stack([audio, audio], axis=1), self.RATE, subtype="PCM_24")
            (Path(tmp) / POWERS).write_text(json.dumps(dict.fromkeys(STEMS, 1.0)))
            with mock.patch.object(hearing, "clap"), mock.patch.object(hearing, "heard", return_value=np.zeros((1, 2))):
                return tuple(embedded_frames({"take-0": Path(tmp)})["take-0"])

    def test_a_stem_the_mix_hides_all_through_the_middle_is_not_heard(self):
        faint, residue = -30, -50
        edge = [0] * self.EDGE_S
        self.assertEqual(self.stems_heard(edge + [residue] * MIDDLE_S + edge), ("drums", "other"))
        self.assertEqual(self.stems_heard(edge + [residue] * (MIDDLE_S - 1) + [faint] + edge), STEMS)


class Against(unittest.TestCase):
    def test_a_track_reads_against_the_references_frames_pooled_by_the_judges_distance(self):
        rng = np.random.default_rng(0)
        known = [rng.standard_normal((40, 3)).tolist() for _ in range(2)]
        rows = rng.standard_normal((40, 3)).tolist()
        pooled = hearing.against(np.concatenate([np.array(k) for k in known]))
        self.assertEqual(against(known)(rows), pooled(np.array(rows)))
        self.assertNotEqual(against(known[:1])(rows), against(known)(rows))


if __name__ == "__main__":
    unittest.main()
