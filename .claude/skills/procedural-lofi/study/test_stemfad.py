#!/usr/bin/env python3
"""stemfad.py's tests that need the judge's venv: `$J -I test_stemfad.py`, $J
the venv's Python as SKILL.md's GENERATOR loop step 5 gets it."""

import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "scripts")]
import ab_judge
import hearing
import numpy as np
from fadtk.fad import calc_embd_statistics
from stemfad import against, kept_file

SPLIT = "s" * 64
REFS = {"hiphop-000": Path("/stems") / ("a" * 64)}


class KeptFile(unittest.TestCase):
    def test_references_kept_under_another_hearing_are_not_read(self):
        here = kept_file(SPLIT, REFS)
        with mock.patch("hearing.DIGEST", "another hearing"):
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
        pooled = calc_embd_statistics(np.concatenate([np.array(k) for k in known]))
        self.assertEqual(against(known)(rows), hearing.distance(pooled, np.array(rows)))
        self.assertNotEqual(against(known[:1])(rows), against(known)(rows))


if __name__ == "__main__":
    unittest.main()
