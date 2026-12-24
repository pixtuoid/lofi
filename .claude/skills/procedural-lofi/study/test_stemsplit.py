#!/usr/bin/env python3
"""The split's ID, how a track's stems land whole, which tracks a run splits,
and the index `split.py` hands its readers: `python3 -I test_stemsplit.py`, with no venv."""

import hashlib
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "judge")]

import takestore
from record import identity
from stemsplit import (
    ID,
    INDEX,
    READERS,
    REFERENCE_STEMS,
    SOURCES,
    TAKE_STEMS,
    corpus_tracks,
    indexed,
    indexed_provenance,
    kept,
    locks,
    pending,
    picked,
    requested,
    written_index,
)


class Identity(unittest.TestCase):
    def test_an_edit_to_any_source_of_the_split_is_another_split(self):
        with tempfile.TemporaryDirectory() as tmp:
            copies = [Path(tmp, p.name) for p in SOURCES]
            for source, copy in zip(SOURCES, copies, strict=True):
                copy.write_bytes(source.read_bytes())
            self.assertEqual(identity(copies), ID)
            seen = {ID}
            for copy in copies:
                copy.write_bytes(copy.read_bytes() + b"\n")
                seen.add(identity(copies))
        self.assertEqual(len(seen), len(SOURCES) + 1)

    def test_each_kind_of_track_keeps_its_stems_under_the_ids_own_name(self):
        self.assertEqual(REFERENCE_STEMS.name, ID)
        self.assertIn(ID, TAKE_STEMS.name)

    def test_the_take_store_drops_takes_and_never_references(self):
        self.assertEqual(TAKE_STEMS.parent, takestore.ROOT)
        self.assertFalse(REFERENCE_STEMS.is_relative_to(takestore.ROOT))


class Pending(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.store = Path(tmp.name)
        own = mock.patch("takestore.ROOT", self.store)
        own.start()
        self.addCleanup(own.stop)
        # of no run the tests themselves are started in
        env = mock.patch.dict(os.environ, {takestore.TAKE_RUN_FILE: ""})
        env.start()
        self.addCleanup(env.stop)

    def pending(self, tracks):
        with takestore.run():
            found = pending(tracks)
            self.used = Path(os.environ[takestore.TAKE_RUN_FILE]).read_text().split()
            return found

    def test_every_track_is_used_and_only_one_with_no_stems_directory_is_split(self):
        held, missing = self.store / "stems" / "aa", self.store / "stems" / "bb"
        held.mkdir(parents=True)
        os.utime(held, (1, 1))
        tracks = {"take-g1-card_a": (Path("a.wav"), held), "take-g2-card_b": (Path("b.wav"), missing)}
        self.assertEqual(self.pending(tracks), {missing: ("take-g2-card_b", Path("b.wav"))})
        self.assertGreater(held.stat().st_mtime, 1)
        self.assertEqual(sorted(self.used), ["aa", "bb"])

    def test_tracks_of_identical_bytes_split_once(self):
        root = self.store / "stems" / "aa"
        tracks = {"take-g1-card_a": (Path("a.wav"), root), "take-g1-card_b": (Path("b.wav"), root)}
        self.assertEqual(list(self.pending(tracks)), [root])


class Index(unittest.TestCase):
    def test_what_split_writes_is_what_its_readers_read(self):
        with tempfile.TemporaryDirectory() as tmp:
            stems = {"sleep-000": Path("/stems/aa"), "take-a": Path("/stems/bb")}
            written_index(Path(tmp), "p", stems)
            self.assertTrue((Path(tmp) / INDEX).is_file())
            self.assertEqual(indexed(Path(tmp)), (ID, stems))
            self.assertEqual(indexed_provenance(Path(tmp)), {"corpus": "p", "locks": locks(), "readers": identity(READERS)})

    def test_a_run_names_every_module_a_measure_comes_through(self):
        through = {"analyze", "basstone", "form", "grid", "hearing", "lead", "stemdistance", "stemfad", "stemsplit", "timbre"}
        self.assertLessEqual(through, {source.stem for source in READERS})

    def test_picks_the_keys_a_prefix_names_and_exits_where_none_does(self):
        stems = {"sleep-001": None, "take-a": None, "sleep-000": None}
        self.assertEqual(picked(stems, "sleep-"), ["sleep-000", "sleep-001"])
        with self.assertRaisesRegex(SystemExit, "split.py"):
            picked(stems, "hiphop-")


class Corpus(unittest.TestCase):
    def test_keys_each_reference_by_its_manifest_index(self):
        with tempfile.TemporaryDirectory() as tmp:
            corpus = Path(tmp) / "sleep"
            (corpus / "audio").mkdir(parents=True)
            tracks = []
            for name in ("b.flac", "a.flac"):
                (corpus / "audio" / name).write_bytes(name.encode())
                tracks.append({"file": name, "sha256": hashlib.sha256(name.encode()).hexdigest()})
            (corpus / "manifest.json").write_text(json.dumps({"tracks": tracks}))
            with mock.patch.dict("corpus.MANIFESTS", {"sleep": hashlib.sha256((corpus / "manifest.json").read_bytes()).hexdigest()}):
                found = corpus_tracks(corpus)
        self.assertEqual(list(found), ["sleep-000", "sleep-001"])
        self.assertEqual(found["sleep-000"], (corpus / "audio" / "b.flac", tracks[0]["sha256"]))


class Locks(unittest.TestCase):
    def test_the_locks_are_every_lock_the_skill_holds_each_at_its_own_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            skill = Path(tmp)
            for lock in ("venvs/a/uv.lock", "venvs/b/uv.lock"):
                Path(skill, lock).parent.mkdir(parents=True)
                Path(skill, lock).write_text("x==1\n")
            Path(skill, "venvs/a/pyproject.toml").write_text("x\n")
            with mock.patch("stemsplit.SKILL", skill):
                before = locks()
                Path(skill, "venvs/a/uv.lock").write_text("x==2\n")
                after = locks()
        self.assertEqual(set(before), {"venvs/a/uv.lock", "venvs/b/uv.lock"})
        self.assertNotEqual(before["venvs/a/uv.lock"], after["venvs/a/uv.lock"])
        self.assertEqual(before["venvs/b/uv.lock"], after["venvs/b/uv.lock"])


class Requested(unittest.TestCase):
    def corpus(self, tmp):
        corpus = Path(tmp) / "sleep"
        (corpus / "audio").mkdir(parents=True)
        (corpus / "audio" / "a.flac").write_bytes(b"a")
        track = {"file": "a.flac", "sha256": hashlib.sha256(b"a").hexdigest()}
        (corpus / "manifest.json").write_text(json.dumps({"tracks": [track]}))
        pins = {"sleep": hashlib.sha256((corpus / "manifest.json").read_bytes()).hexdigest()}
        return corpus, pins, mock.patch.dict("corpus.MANIFESTS", pins)

    def test_takes_may_follow_the_corpus_as_score_sh_passes_them(self):
        with tempfile.TemporaryDirectory() as tmp:
            corpus, pins, pinned = self.corpus(tmp)
            take = Path(tmp) / "t.wav"
            take.write_bytes(b"t")
            with pinned:
                directory, pin, tracks = requested([tmp, "--corpus", str(corpus), f"take-t={take}"])
            alone = requested([tmp, f"take-t={take}"])[1]
        self.assertEqual(directory, Path(tmp))
        self.assertEqual(pin, pins["sleep"])
        self.assertIsNone(alone)
        self.assertEqual(tracks, {
            "sleep-000": (corpus / "audio" / "a.flac", REFERENCE_STEMS / hashlib.sha256(b"a").hexdigest()),
            "take-t": (take, TAKE_STEMS / hashlib.sha256(b"t").hexdigest()),
        })

    def test_a_take_that_is_no_file_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp, self.assertRaisesRegex(SystemExit, "take-t's .* is no file"):
            requested([tmp, f"take-t={Path(tmp) / 'missing.wav'}"])


class Kept(unittest.TestCase):
    def split(self, dest, data):
        with kept(dest) as partial:
            (partial / "bass.flac").write_bytes(data)

    def test_a_split_lands_whole_under_its_name(self):
        with tempfile.TemporaryDirectory() as parent:
            dest = Path(parent, "sha")
            self.split(dest, b"first")
            self.assertEqual((dest / "bass.flac").read_bytes(), b"first")
            self.assertEqual(list(Path(parent).iterdir()), [dest])

    def test_a_second_split_of_one_track_leaves_the_first(self):
        with tempfile.TemporaryDirectory() as parent:
            dest = Path(parent, "sha")
            self.split(dest, b"first")
            self.split(dest, b"second")
            self.assertEqual((dest / "bass.flac").read_bytes(), b"first")
            self.assertEqual(list(Path(parent).iterdir()), [dest])

    def test_a_split_that_fails_midway_leaves_nothing(self):
        with tempfile.TemporaryDirectory() as parent:
            with self.assertRaises(OSError), kept(Path(parent, "sha")) as partial:
                (partial / "bass.flac").write_bytes(b"half")
                raise OSError("no space left")
            self.assertEqual(list(Path(parent).iterdir()), [])

    def test_a_split_that_cannot_land_fails_rather_than_reading_as_kept(self):
        with tempfile.TemporaryDirectory() as parent:
            dest = Path(parent, "sha")
            dest.write_bytes(b"no directory")
            self.assertRaises(OSError, self.split, dest, b"first")
            self.assertEqual(list(Path(parent).iterdir()), [dest])


if __name__ == "__main__":
    unittest.main()
