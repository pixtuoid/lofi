#!/usr/bin/env python3
"""How a style's corpus is read: `python3 -I test_corpus.py`, with no venv."""

import hashlib
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import corpus
from corpus import digest, verified


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Verified(unittest.TestCase):
    def corpus(self, tmp, files, listed):
        root = Path(tmp) / "sleep"
        (root / "audio").mkdir(parents=True)
        for name, data in files.items():
            (root / "audio" / name).write_bytes(data)
        tracks = [{"file": name, "sha256": sha(data)} for name, data in listed.items()]
        (root / corpus.MANIFEST).write_text(json.dumps({"tracks": tracks}))
        return root

    def pinned(self, root):
        return mock.patch.dict(corpus.MANIFESTS, {root.name: digest(root / corpus.MANIFEST)})

    def test_each_track_its_manifest_lists_in_that_order_with_its_sha256(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.corpus(tmp, {"b.flac": b"b", "a.flac": b"a", "stray.flac": b"s"}, {"b.flac": b"b", "a.flac": b"a"})
            with self.pinned(root):
                found = verified(root)
            self.assertEqual(found, [(root / "audio" / "b.flac", sha(b"b")), (root / "audio" / "a.flac", sha(b"a"))])

    def test_a_track_unlike_its_manifest_is_refused_by_index_not_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.corpus(tmp, {"a.flac": b"a", "b.flac": b"changed"}, {"a.flac": b"a", "b.flac": b"b"})
            with self.pinned(root), self.assertRaisesRegex(SystemExit, "reference 1 .* doesn't match") as refused:
                verified(root)
        self.assertNotIn("b.flac", str(refused.exception))

    def test_a_missing_track_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.corpus(tmp, {}, {"a.flac": b"a"})
            with self.pinned(root), self.assertRaisesRegex(SystemExit, "reference 0 .* missing"):
                verified(root)

    def test_a_corpus_not_its_styles_is_refused_whatever_its_tracks(self):
        cases = {
            "another manifest": ({"sleep": sha(b"another")}, True),
            "a style with none": ({}, True),
            "a style with none, and no manifest": ({}, False),
        }
        for case, (pins, manifest) in cases.items():
            with self.subTest(case), tempfile.TemporaryDirectory() as tmp:
                root = self.corpus(tmp, {"a.flac": b"a"}, {"a.flac": b"a"})
                if not manifest:
                    (root / corpus.MANIFEST).unlink()
                with mock.patch.dict(corpus.MANIFESTS, pins, clear=True), self.assertRaisesRegex(SystemExit, "^sleep's manifest isn't"):
                    verified(root)

    def test_run_as_a_script_it_lists_each_tracks_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.corpus(tmp, {"b.flac": b"b", "a.flac": b"a"}, {"b.flac": b"b", "a.flac": b"a"})
            out = io.StringIO()
            with self.pinned(root), mock.patch("sys.argv", ["corpus.py", str(root)]), redirect_stdout(out):
                corpus.main()
        self.assertEqual(out.getvalue().splitlines(), [str(root / "audio" / "b.flac"), str(root / "audio" / "a.flac")])


class Digest(unittest.TestCase):
    def test_a_files_sha256_or_none_where_no_file_is(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "x"
            self.assertIsNone(digest(path))
            path.write_bytes(b"x")
            self.assertEqual(digest(path), sha(b"x"))


if __name__ == "__main__":
    unittest.main()
