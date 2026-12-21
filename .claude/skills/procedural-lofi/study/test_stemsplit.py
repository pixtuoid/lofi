#!/usr/bin/env python3
"""The split's ID, its store, and the index `split.py` hands its readers:
`python3 -I test_stemsplit.py`, with no venv."""

import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import stemsplit
from stemsplit import ID, LOCK, SPLIT, STORE, corpus_tracks, indexed, kept, picked


class Identity(unittest.TestCase):
    def test_the_id_names_the_locks_bytes_and_the_device(self):
        self.assertEqual(SPLIT["device"], stemsplit.DEVICE)
        self.assertEqual(len(SPLIT["lock"]), 64)
        self.assertTrue(LOCK.is_file())

    def test_the_store_is_the_ids_own(self):
        self.assertEqual(STORE.name, ID)


class Index(unittest.TestCase):
    def test_reads_the_split_and_each_keys_stems(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / stemsplit.INDEX
            path.write_text(json.dumps({"split_id": ID, "stems": {"sleep-000": "/store/aa"}}))
            self.assertEqual(indexed(path), (ID, {"sleep-000": Path("/store/aa")}))

    def test_picks_the_keys_a_prefix_names_and_refuses_none(self):
        stems = {"sleep-001": None, "take-a": None, "sleep-000": None}
        self.assertEqual(picked(stems, "sleep-"), ["sleep-000", "sleep-001"])
        with self.assertRaisesRegex(SystemExit, "split.py"):
            picked(stems, "hiphop-")


class Corpus(unittest.TestCase):
    def corpus(self, tmp, files, listed):
        corpus = Path(tmp) / "sleep"
        (corpus / "audio").mkdir(parents=True)
        for name, data in files.items():
            (corpus / "audio" / name).write_bytes(data)
        tracks = [{"file": name, "sha256": hashlib.sha256(data).hexdigest()} for name, data in listed.items()]
        (corpus / "manifest.json").write_text(json.dumps({"tracks": tracks}))
        return corpus

    def test_keys_each_reference_by_its_manifest_index(self):
        with tempfile.TemporaryDirectory() as tmp:
            corpus = self.corpus(tmp, {"b.flac": b"b", "a.flac": b"a"}, {"b.flac": b"b", "a.flac": b"a"})
            found = corpus_tracks(corpus)
        self.assertEqual(list(found), ["sleep-000", "sleep-001"])
        self.assertEqual(found["sleep-000"], (corpus / "audio" / "b.flac", hashlib.sha256(b"b").hexdigest()))

    def test_a_reference_unlike_its_manifest_is_refused_by_index_not_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            corpus = self.corpus(tmp, {"a.flac": b"a", "b.flac": b"changed"}, {"a.flac": b"a", "b.flac": b"b"})
            with self.assertRaisesRegex(SystemExit, "reference 1 ") as refused:
                corpus_tracks(corpus)
        self.assertNotIn("b.flac", str(refused.exception))

    def test_a_missing_reference_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            corpus = self.corpus(tmp, {}, {"a.flac": b"a"})
            with self.assertRaisesRegex(SystemExit, "reference 0 "):
                corpus_tracks(corpus)


class Store(unittest.TestCase):
    def split(self, tmp, name, data):
        partial = Path(tmp) / f".{name}"
        partial.mkdir()
        (partial / "bass.flac").write_bytes(data)
        return partial

    def test_a_split_lands_whole_under_its_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "sha"
            kept(self.split(tmp, "1", b"first"), dest)
            self.assertEqual((dest / "bass.flac").read_bytes(), b"first")
            self.assertEqual(sorted(p.name for p in Path(tmp).iterdir()), ["sha"])

    def test_a_second_split_of_one_track_leaves_the_first(self):
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "sha"
            kept(self.split(tmp, "1", b"first"), dest)
            kept(self.split(tmp, "2", b"second"), dest)
            self.assertEqual((dest / "bass.flac").read_bytes(), b"first")
            self.assertEqual(sorted(p.name for p in Path(tmp).iterdir()), ["sha"])


if __name__ == "__main__":
    unittest.main()
