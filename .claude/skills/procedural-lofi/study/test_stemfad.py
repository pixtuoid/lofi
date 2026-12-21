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
from stemfad import kept_file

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


if __name__ == "__main__":
    unittest.main()
