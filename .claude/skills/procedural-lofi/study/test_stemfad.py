#!/usr/bin/env python3
"""stemfad.py's tests that need the judge's venv: `$J -I test_stemfad.py`, $J
the venv's Python as SKILL.md's "Judging a change" gets it."""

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
import hearing
import numpy as np
import stemdistance
import stemfad
from stemfad import against, kept_file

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
            for module in (stemfad, stemdistance, embedded):
                with self.subTest(module.__name__), mock.patch.object(module, "__file__", edited.name):
                    self.assertNotEqual(kept_file(SPLIT, REFS), here)

    def test_an_edit_to_the_judge_outside_its_hearing_keeps_them(self):
        here = kept_file(SPLIT, REFS)
        with tempfile.NamedTemporaryFile("w", suffix=".py") as judge:
            judge.write("# another judge\n")
            judge.flush()
            with mock.patch.object(ab_judge, "__file__", judge.name):
                self.assertEqual(kept_file(SPLIT, REFS), here)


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
