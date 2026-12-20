#!/usr/bin/env python3
"""The judge's standard-library logic's tests: `python3 -I test_judge_local.py`, with no venv."""

import json
import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from judge_local import (
    RECORD,
    SHARDS,
    UNSCORED,
    batch_key,
    dealt,
    judged_pairs,
    replaced,
    summary,
    verdict_key,
)
from test_validate_batch import write_wav

PAIRS = ["gen_hiphop_empty_hiphop_000.wav", "gen_sleep_busy_sleep_001.wav"]
BASE, CAND = "a" * 40, "b" * 40


class Keys(unittest.TestCase):
    """A verdict is kept under the bytes that decide it, so a push that
    renders them again reads it instead of scoring them again."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.batch = self.dir / "batch"
        for side, sha in (("base", BASE), ("cand", CAND)):
            (self.batch / side).mkdir(parents=True)
            (self.batch / side / "COMMIT").write_text(sha + "\n")
            for i, name in enumerate(PAIRS):
                write_wav(self.batch / side / name, frames=8 + i + (side == "cand"))
        self.code = [self.dir / "scripts", self.dir / "judge"]
        for d in self.code:
            d.mkdir()
            (d / f"{d.name}.py").write_text("x = 1\n")

    def tearDown(self):
        self.tmp.cleanup()

    def key(self, batch=None, paired=PAIRS, sent=PAIRS):
        return batch_key(batch or self.batch, paired, sent, self.code)

    def test_the_same_bytes_anywhere_keep_one_key(self):
        moved = self.dir / "moved"
        shutil.copytree(self.batch, moved)
        self.assertEqual(self.key(), self.key(moved))

    def test_a_byte_of_either_side_of_a_sent_take_moves_the_key(self):
        before = self.key()
        for side in ("base", "cand"):
            take = self.batch / side / PAIRS[1]
            data = take.read_bytes()
            take.write_bytes(data[:-1] + bytes([data[-1] ^ 1]))
            self.assertNotEqual(self.key(), before, side)
            take.write_bytes(data)

    def test_a_commit_the_bytes_rendered_at_keeps_the_key(self):
        before = self.key()
        (self.batch / "cand" / "COMMIT").write_text("c" * 40 + "\n")
        self.assertEqual(self.key(), before)

    def test_another_pairing_or_another_set_sent_moves_the_key(self):
        before = self.key()
        self.assertNotEqual(self.key(paired=[*PAIRS, "gen_rain_busy_hiphop_002.wav"]), before)
        self.assertNotEqual(self.key(sent=PAIRS[1:]), before)

    def test_an_edit_to_the_judge_moves_the_key_and_its_bytecode_doesnt(self):
        before = self.key()
        cache = self.code[0] / "__pycache__"
        cache.mkdir()
        (cache / "scripts.cpython-312.pyc").write_bytes(b"\0")
        self.assertEqual(self.key(), before)
        (self.code[1] / "judge.py").write_text("x = 2\n")
        self.assertNotEqual(self.key(), before)

    def test_a_file_moved_between_the_judges_directories_moves_the_key(self):
        before = self.key()
        (self.code[0] / "scripts.py").rename(self.code[1] / "scripts.py")
        self.assertNotEqual(self.key(), before)

    def test_another_selection_of_a_corpus_or_environment_moves_the_key_and_their_order_doesnt(self):
        key = self.key()
        manifests = {"hiphop": b'{"tracks": [1]}', "sleep": b'{"tracks": [2]}'}
        installed = ["3.12.15", "torch==2.14.1"]
        before = verdict_key(key, manifests, installed)
        self.assertEqual(verdict_key(key, dict(reversed(manifests.items())), installed), before)
        self.assertNotEqual(verdict_key(key, {**manifests, "sleep": b'{"tracks": [3]}'}, installed), before)
        self.assertNotEqual(verdict_key(key, manifests, ["3.12.16", "torch==2.14.1"]), before)
        self.assertNotEqual(verdict_key("0" * 64, manifests, installed), before)


# a record `summary` reads, a reference name and path in it
JUDGED = {
    "commits": {"base": BASE, "cand": CAND},
    "judge": {"package": "1.1.0", "torch": "2.14.1", "device": "cpu"},
    "corpora": {"hiphop": {"refs": "/refs/hiphop", "fad_calibration": {"Some-Artist-Some-Title.mp3": 0.4}}},
    "overall": "PASS",
    "dissent": [],
    "table": "take dFAD\nhiphop_empty_hiphop_000 +0.01",
    "new": [],
    "gone": [],
}


class Summary(unittest.TestCase):
    def test_names_the_outcome_the_commits_the_seat_and_the_table_and_no_reference(self):
        text = summary(JUDGED)
        self.assertTrue(text.startswith("**lofi judge: PASS**\n"))
        self.assertIn(f"cand `{CAND}` · base `{BASE}`", text)
        self.assertIn("judged on cpu: fadtk 1.1.0, torch 2.14.1", text)
        self.assertIn("```\ntake dFAD\nhiphop_empty_hiphop_000 +0.01\n```", text)
        self.assertIn(UNSCORED, text)
        self.assertNotIn("Some-Artist", text)
        self.assertNotIn("/refs", text)
        self.assertNotIn("DISSENT", text)

    def test_names_a_dissent_and_the_takes_on_one_side(self):
        record = {**JUDGED, "dissent": ["hiphop"], "new": ["gen_rain_busy_hiphop_002.wav"], "gone": ["gen_hiphop_empty_hiphop_003.wav"]}
        text = summary(record)
        self.assertIn("**DISSENT: hiphop.**", text)
        self.assertIn("New at cand, unscored: `gen_rain_busy_hiphop_002.wav`", text)
        self.assertIn("Gone at cand, unscored: `gen_hiphop_empty_hiphop_003.wav`", text)

    def test_a_batch_that_scored_nothing_names_no_seat(self):
        record = {key: value for key, value in JUDGED.items() if key not in ("judge", "corpora")}
        self.assertNotIn("judged on", summary({**record, "overall": "UNCHANGED"}))


class Reading(unittest.TestCase):
    def test_reads_the_pairs_of_the_record_the_judge_wrote_into_a_batch(self):
        pairs = [{"take": "gen_hiphop_busy_hiphop_000", "identical": False, "gain": 0.1}]
        with tempfile.TemporaryDirectory() as batch:
            (Path(batch) / RECORD).write_text(json.dumps({"overall": "PASS", "pairs": pairs}))
            self.assertEqual(judged_pairs(batch), pairs)

    def test_a_batch_no_judge_read_ends_the_reader(self):
        with tempfile.TemporaryDirectory() as batch, self.assertRaisesRegex(SystemExit, "judge"):
            judged_pairs(batch)


class Dealing(unittest.TestCase):
    def test_every_pair_goes_to_one_shard_of_the_most_a_batch_takes(self):
        pairs = [f"gen_hiphop_empty_hiphop_{i:03}.wav" for i in range(95)]
        shards = dealt(pairs)
        self.assertEqual(len(shards), SHARDS)
        self.assertEqual(sorted(name for shard in shards for name in shard), pairs)

    def test_the_shards_of_a_batch_differ_by_at_most_one_pair(self):
        sizes = [len(shard) for shard in dealt(list(range(95)))]
        self.assertLessEqual(max(sizes) - min(sizes), 1)

    def test_a_batch_smaller_than_the_shards_takes_one_each_and_no_empty_one(self):
        self.assertEqual(dealt(PAIRS), [PAIRS[:1], PAIRS[1:]])


class RustCopies(unittest.TestCase):
    def test_the_warm_up_take_is_at_lofis_rate(self):
        root = Path(__file__).resolve().parents[4]
        rust = re.search(r"pub const SAMPLE_RATE: u32 = ([\d_]+);", (root / "src" / "dsp.rs").read_text())
        py = re.search(r"^WARMUP_RATE = (\d+)$", (root / ".claude/skills/procedural-lofi/scripts/ab_judge.py").read_text(), re.M)
        self.assertIsNotNone(rust, "no SAMPLE_RATE in src/dsp.rs")
        self.assertIsNotNone(py, "no WARMUP_RATE in ab_judge.py")
        self.assertEqual(int(py[1]), int(rust[1].replace("_", "")))


class Replaced(unittest.TestCase):
    def test_a_corpus_the_volume_lacks_or_holds_alike_uploads(self):
        self.assertIsNone(replaced("sleep", None, b"{}"))
        self.assertIsNone(replaced("sleep", b"{}", b"{}"))

    def test_a_corpus_the_volume_holds_otherwise_is_refused_and_says_what_to_clear(self):
        refusal = replaced("sleep", b'{"tracks": [1]}', b'{"tracks": [2]}')
        self.assertIn("/sleep", refusal)
        self.assertIn("/stems/*/sleep-*", refusal)


if __name__ == "__main__":
    unittest.main()
