#!/usr/bin/env python3
"""ab_judge.py's tests that need its venv: `$J/bin/python -I test_ab_judge.py`,
$J set up as SKILL.md's GENERATOR loop step 5 says."""

import contextlib
import errno
import io
import json
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import numpy as np
import soundfile as sf
from ab_judge import (
    FLOOR_CALIBRATED_DBFS,
    FLOOR_CALIBRATED_LUFS,
    cached_quietest,
    floored,
    main,
    mono_lufs,
    quietest_file,
    smoke,
    stats_file,
)
from judge_local import RECORD, environment

SR = 44100
NAME = "gen_hiphop_empty_hiphop_000.wav"


def take(seconds=10):
    return (0.1 * np.random.default_rng(1).standard_normal((seconds * SR, 2))).astype(np.float32)


class Floor(unittest.TestCase):
    def test_a_gain_scales_the_take_and_its_floor_together(self):
        x = take()
        gain = np.float32(10 ** (-0.5 / 20))
        quiet = gain * x
        want = gain * floored(x, NAME, mono_lufs(x, SR))
        # an absolute floor misses this by its own level times 1 − gain
        np.testing.assert_allclose(floored(quiet, NAME, mono_lufs(quiet, SR)), want, rtol=0, atol=1e-6)

    def test_a_take_at_the_calibration_loudness_gets_the_calibrated_floor(self):
        x = take()
        floor = floored(x, NAME, FLOOR_CALIBRATED_LUFS) - x
        rms_dbfs = 20 * np.log10(np.sqrt(np.mean(floor.astype(np.float64) ** 2)))
        self.assertAlmostEqual(rms_dbfs, FLOOR_CALIBRATED_DBFS, places=1)

    def test_both_sides_of_a_pair_draw_the_same_floor(self):
        x = take()
        self.assertTrue(np.array_equal(floored(x, NAME, -20.0), floored(x, NAME, -20.0)))
        self.assertFalse(np.array_equal(floored(x, NAME, -20.0), floored(x, "gen_hiphop_empty_hiphop_001.wav", -20.0)))


class CorpusCache(unittest.TestCase):
    SHA = "c" * 64
    QUIETEST = -20.0

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.caches = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def cache_quietest(self):
        quietest_file(self.caches, self.SHA).write_text(json.dumps({"lufs": self.QUIETEST}) + "\n")

    def refused(self, takes_lufs):
        """`cached_quietest`'s exit message over a cache that refuses every write."""
        with mock.patch("tempfile.TemporaryFile", side_effect=OSError(errno.EROFS, "Read-only file system")):
            with self.assertRaises(SystemExit) as refused:
                cached_quietest(self.caches, self.SHA, takes_lufs)
        return str(refused.exception.code)

    def test_a_read_only_cache_without_the_corpus_loudness_asks_for_provision(self):
        self.assertIn("run provision", self.refused(self.QUIETEST + 1))

    def test_a_read_only_cache_without_the_corpus_statistics_asks_for_provision(self):
        self.cache_quietest()
        self.assertIn("run provision", self.refused(self.QUIETEST + 1))

    def test_a_read_only_cache_refuses_a_batch_quieter_than_the_corpus_locally(self):
        self.cache_quietest()
        stats_file(self.caches, self.SHA, self.QUIETEST).write_bytes(b"")
        self.assertIn("quieter than the corpus's quietest reference, so judge it locally", self.refused(self.QUIETEST - 1))

    def test_a_cache_holding_the_batch_level_is_read_without_a_probe(self):
        self.cache_quietest()
        stats_file(self.caches, self.SHA, self.QUIETEST).write_bytes(b"")
        with mock.patch("tempfile.TemporaryFile") as probe:
            self.assertEqual(cached_quietest(self.caches, self.SHA, self.QUIETEST + 1), self.QUIETEST)
        probe.assert_not_called()

    def test_a_writable_cache_is_let_through_and_keeps_no_probe(self):
        self.assertIsNone(cached_quietest(self.caches, self.SHA, self.QUIETEST))
        self.assertEqual(list(self.caches.iterdir()), [])

    def test_a_cache_not_yet_made_is_made_and_keeps_no_probe(self):
        caches = self.caches / "fad-cache"
        self.assertIsNone(cached_quietest(caches, self.SHA, self.QUIETEST))
        self.assertEqual(list(caches.iterdir()), [])

    def test_no_cache_built_under_other_packages_is_read(self):
        def files():
            return (
                quietest_file(self.caches, self.SHA),
                stats_file(self.caches, self.SHA, self.QUIETEST),
            )

        def installed(version):
            torch = mock.Mock(version=version, metadata={"Name": "Torch"})
            return mock.patch("judge_local.distributions", return_value=[torch])

        with installed("1"):
            self.assertIn("torch==1", environment())
            here = files()
        with installed("2"):
            elsewhere = files()
        self.assertTrue(all(a != b for a, b in zip(here, elsewhere, strict=True)), elsewhere)


class Smoke(unittest.TestCase):
    RATE = 48000

    def smoke(self, distance=None):
        """`smoke` over a fake embedding, and fadtk's distance `distance`
        (its own when None)."""
        frames = np.random.default_rng(0).standard_normal((8, 4))
        model = mock.Mock(sr=self.RATE, get_embedding=mock.Mock(return_value=frames))
        patches = [
            mock.patch("ab_judge.clap", return_value=model),
        ]
        if distance is not None:
            patches.append(mock.patch("ab_judge.calc_frechet_distance", return_value=distance))
        with contextlib.ExitStack() as stack:
            for p in patches:
                stack.enter_context(p)
            return smoke(np.zeros((self.RATE, 2), dtype=np.float32), self.RATE, 0.5)

    def test_the_smoke_take_scores_a_finite_distance(self):
        self.assertIsInstance(self.smoke(), float)

    def test_a_distance_that_isnt_finite_fails_the_smoke(self):
        with self.assertRaises(ValueError):
            self.smoke(distance=float("nan"))


class Shards(unittest.TestCase):
    NAMES = ["gen_hiphop_empty_hiphop_000.wav", "gen_hiphop_empty_hiphop_001.wav", "gen_sleep_busy_sleep_002.wav"]
    # each corpus's FAD of every take read against it, so a row shows which
    # corpus scored it
    FAD = {"hiphop": 1.0, "sleep": 2.0}

    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.batch = Path(self.dir.name)
        for gain, side in ((1.0, "base"), (0.5, "cand")):
            (self.batch / side).mkdir()
            (self.batch / side / "COMMIT").write_text("0" * 40 + "\n")
            for i, name in enumerate(self.NAMES):
                x = np.random.default_rng(i).standard_normal((SR, 2)) / 8
                sf.write(self.batch / side / name, x * gain, SR, subtype="PCM_16")
        # each `Fad` built, by its corpus's style, with the takes' level it got
        self.levels = {}
        # every pair's base and cand FADs, when a test sets them
        self.pair_fads = None

    def fad(self, refs, takes_lufs, caches):
        """A corpus's fake `Fad`, which scores a pair `pair_fads`, else each
        take its style's `FAD`."""
        self.levels[refs.name] = takes_lufs
        distance = self.FAD[refs.name]
        return mock.Mock(
            refs=refs,
            lufs=-20.0,
            calibration={f"{refs.name}-reference.mp3": 0.1, f"{refs.name}-other.mp3": 0.2},
            score_pair=lambda base, cand: list(self.pair_fads or (distance, distance)),
        )

    def run_judge(self, *flags):
        """`main` over a fake corpus, each score a function of the take
        alone, as a shard's must be for the merge to change nothing."""
        model = mock.Mock()
        model.name = "clap"
        argv = ["ab_judge", str(self.batch), "--refs", "/refs", "--corpus-cache", "/cache", *flags]
        with (
            mock.patch("sys.argv", argv),
            mock.patch("ab_judge.judge_device", return_value="cpu"),
            mock.patch("ab_judge.clap", return_value=model),
            mock.patch("ab_judge.Fad", side_effect=self.fad),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            try:
                main()
            except SystemExit:
                pass  # too few pairs to pass, which `RECORD` still records

    def test_shards_merged_judge_what_one_run_judges(self):
        self.run_judge()
        whole = json.loads((self.batch / RECORD).read_text())
        (self.batch / RECORD).unlink()
        rows = [self.batch.parent / f"{self.batch.name}-{i}.json" for i in range(2)]
        self.addCleanup(lambda: [r.unlink(missing_ok=True) for r in rows])
        self.run_judge("--shard", str(rows[0]), self.NAMES[2], self.NAMES[0])
        self.run_judge("--shard", str(rows[1]), self.NAMES[1])
        plan = self.batch.parent / f"{self.batch.name}-plan.json"
        self.addCleanup(lambda: plan.unlink(missing_ok=True))
        shards = [json.loads(r.read_text()) for r in rows]
        plan.write_text(json.dumps({"paired": self.NAMES, "changed": self.NAMES, "shards": shards}))
        self.run_judge("--merge", str(plan))
        self.assertEqual(json.loads((self.batch / RECORD).read_text()), whole)

    def test_a_cand_farther_from_its_corpus_loses(self):
        self.pair_fads = (1.0, 1.5)
        self.run_judge()
        record = json.loads((self.batch / RECORD).read_text())
        self.assertEqual({(p["delta"], p["gain"]) for p in record["pairs"]}, {(0.5, -0.5)})

    def test_a_shard_scores_its_takes_and_judges_nothing(self):
        rows = self.batch / "rows.json"
        self.run_judge("--shard", str(rows), self.NAMES[0])
        shard = json.loads(rows.read_text())
        self.assertEqual(list(shard["rows"]), self.NAMES[:1])
        self.assertFalse((self.batch / RECORD).exists())

    def test_each_take_is_read_against_its_styles_corpus(self):
        self.run_judge()
        record = json.loads((self.batch / RECORD).read_text())
        self.assertEqual(set(record["corpora"]), set(self.FAD))
        for p in record["pairs"]:
            self.assertEqual(p["base"]["fad"], self.FAD[p["style"]], p["take"])
            self.assertEqual(record["corpora"][p["style"]]["refs"], str(Path("/refs", p["style"]).resolve()))

    def test_each_corpus_takes_its_own_styles_takes_level(self):
        # the sleep take twice as loud on both sides, so a level pooled over
        # the styles would move the hiphop corpus's
        for side in ("base", "cand"):
            path = self.batch / side / self.NAMES[2]
            x, sr = sf.read(path, dtype="float32")
            sf.write(path, 2 * x, sr, subtype="PCM_16")
        self.run_judge()
        for style in self.FAD:
            taken = [n for n in self.NAMES if f"_{style}_" in n]
            want = np.median([mono_lufs(*sf.read(self.batch / side / n, dtype="float32")) for n in taken for side in ("base", "cand")])
            self.assertAlmostEqual(self.levels[style], want, places=9, msg=style)


if __name__ == "__main__":
    unittest.main()
