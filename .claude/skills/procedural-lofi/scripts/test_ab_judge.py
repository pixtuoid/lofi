#!/usr/bin/env python3
"""The judge's tests that need its venv: `$J -I test_ab_judge.py`, $J the
venv's Python as SKILL.md's "Judging a change" gets it."""

import contextlib
import fcntl
import hashlib
import io
import json
import os
import shutil
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import numpy as np
import soundfile as sf
from ab_judge import (
    BANDS_HZ,
    FLOOR_CALIBRATED_DBFS,
    FLOOR_CALIBRATED_LUFS,
    FULL_SCALE_STEPS,
    TO_EXPLAIN_DB,
    Fad,
    corpus_file,
    floored,
    frames_file,
    lock_file,
    main,
    mono_lufs,
    quietest_file,
    smoke,
    to_explain,
)
from hearing import against, windows
from record import RECORD, SUMMARY, environment, system
from takestore import TAKE_RUN_FILE, run
from verdict import MIN_UNTIED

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


class Caches(unittest.TestCase):
    SHA = "c" * 64
    QUIETEST = -20.0

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.caches = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def files(self):
        return (
            quietest_file(self.caches, self.SHA),
            corpus_file(self.caches, self.SHA, self.QUIETEST),
            frames_file(take(1), SR, self.QUIETEST),
        )

    def test_no_cache_built_under_another_build_of_one_system_version_is_read(self):
        def running(build):
            return mock.patch("record.system", return_value=f"ProductVersion: 27.4\nBuildVersion: {build}\n")

        self.assertIn("BuildVersion", system())
        with running("26D1"):
            here = self.files()
        with running("26D2"):
            elsewhere = self.files()
        self.assertTrue(all(a != b for a, b in zip(here, elsewhere, strict=True)), elsewhere)

    def test_no_cache_built_under_other_packages_is_read(self):
        def installed(version):
            torch = mock.Mock(version=version, metadata={"Name": "Torch"})
            return mock.patch("record.distributions", return_value=[torch])

        with installed("1"):
            self.assertIn("torch==1", environment())
            here = self.files()
        with installed("2"):
            elsewhere = self.files()
        self.assertTrue(all(a != b for a, b in zip(here, elsewhere, strict=True)), elsewhere)

    def test_no_cache_built_under_another_hearing_is_read(self):
        here = self.files()
        with mock.patch("ab_judge.DIGEST", "another hearing"):
            elsewhere = self.files()
        self.assertTrue(all(a != b for a, b in zip(here, elsewhere, strict=True)), elsewhere)


class Corpus(unittest.TestCase):
    """A style's references, which `Fad` hears and keeps in its caches."""

    HELD = 2

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.caches, self.refs = Path(tmp.name) / "caches", Path(tmp.name) / "hiphop"
        (self.refs / "audio").mkdir(parents=True)
        rng = np.random.default_rng(0)
        # no two tracks as long or about one middle
        self.frames = [(rng.standard_normal((6 + i, 3)) + i**2).astype(np.float32) for i in range(4)]
        tracks = []
        for i in range(len(self.frames)):
            path = self.refs / "audio" / f"{i}.wav"
            sf.write(path, np.full((SR, 2), self.height(i)) * np.sign(take(1)), SR, subtype="PCM_16")
            tracks.append({"file": path.name, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()})
        # the lowest sha256s last, so a choice by the manifest's order takes others
        tracks.sort(key=lambda track: track["sha256"], reverse=True)
        (self.refs / "manifest.json").write_text(json.dumps({"tracks": tracks}))
        self.shas = {track["file"]: track["sha256"] for track in tracks}
        self.sha = hashlib.sha256((self.refs / "manifest.json").read_bytes()).hexdigest()
        self.quietest = min(mono_lufs(*sf.read(self.refs / "audio" / track["file"], dtype="float32")) for track in tracks)
        self.probe = rng.standard_normal((9, 3)).astype(np.float32)
        self.heard = []

    @staticmethod
    def height(i):
        return (i + 1) / 8

    def hear(self, model, x, sr, lufs):
        self.heard.append(lufs)
        [frames] = (f for i, f in enumerate(self.frames) if np.abs(x).max() == self.height(i))
        return frames

    def fad(self, takes_lufs=-40.0):
        with (
            mock.patch("ab_judge.clap"),
            mock.patch.dict("corpus.MANIFESTS", {"hiphop": self.sha}),
            mock.patch("ab_judge.heard", side_effect=self.hear),
            mock.patch("ab_judge.HOLDOUT", self.HELD),
        ):
            return Fad(self.refs, takes_lufs, self.caches)

    def test_every_track_is_heard_at_the_takes_level_or_at_the_quietest_tracks_where_that_is_under_it(self):
        for takes, level in ((self.quietest - 3, self.quietest - 3), (self.quietest + 3, self.quietest)):
            self.heard = []
            self.assertAlmostEqual(self.fad(takes).lufs, level, places=6)
            np.testing.assert_allclose(self.heard, [level] * len(self.frames))

    def test_the_tracks_of_the_lowest_sha256s_are_held_out_and_read_against_the_rest_as_a_take_is(self):
        fad = self.fad()
        lowest = sorted(self.shas, key=self.shas.get)[: self.HELD]
        rest = against(np.concatenate([f for i, f in enumerate(self.frames) if f"{i}.wav" not in lowest]))
        self.assertAlmostEqual(fad.distance(self.probe), rest(self.probe), places=5)
        self.assertEqual(list(fad.calibration), sorted(lowest))
        for track, distance in fad.calibration.items():
            self.assertAlmostEqual(distance, rest(self.frames[int(track[0])]), places=5, msg=track)

    def test_a_judge_waits_for_another_building_its_corpus_then_reads_what_it_kept(self):
        other = self.fad()
        kept = self.caches.rename(self.caches.with_name("kept"))
        self.caches.mkdir()
        built = []
        with lock_file(self.caches, self.sha).open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            judge = threading.Thread(target=lambda: built.append(self.fad()))
            judge.start()
            judge.join(timeout=1)
            self.assertTrue(judge.is_alive(), "didn't wait for the other judge's build")
            for file in (quietest_file, lambda *args: corpus_file(*args, other.lufs)):
                file(kept, self.sha).rename(file(self.caches, self.sha))
            with mock.patch("ab_judge.quietest", side_effect=AssertionError("measured again")):
                fcntl.flock(lock, fcntl.LOCK_UN)
                judge.join()
        self.assertEqual(len(self.heard), len(self.frames), "heard again")
        self.assertEqual(built[0].calibration, other.calibration)
        self.assertEqual(built[0].distance(self.probe), other.distance(self.probe))


class KeptFrames(unittest.TestCase):
    """A take's frames, which `Fad` keeps in the take store."""

    LUFS = -20.0

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.caches = Path(tmp.name)
        self.heard = []

    def hear(self, model, x, sr, lufs):
        # a float32 no float16 holds
        frames = np.full((4, 3), len(self.heard) + 1 / 3, dtype=np.float32)
        self.heard.append(frames)
        return frames

    def embed(self, x, sr=SR, lufs=LUFS):
        """`x`'s frames, as a judge started anew at `lufs` reads them."""
        with (
            mock.patch("takestore.ROOT", self.caches / "takes"),
            # of no run the tests themselves are started in
            mock.patch.dict(os.environ, {TAKE_RUN_FILE: ""}),
            run(),
            mock.patch("ab_judge.clap"),
            mock.patch("ab_judge.verified"),
            mock.patch("ab_judge.digest", return_value="c" * 64),
            mock.patch("ab_judge.quietest", return_value=0.0),
            mock.patch("ab_judge.Fad.corpus", return_value={i: np.eye(4, 3, dtype=np.float32) for i in range(2)}),
            mock.patch("ab_judge.heard", side_effect=self.hear),
        ):
            frames = Fad(Path("hiphop"), lufs, self.caches).embed(x, sr)
            self.used = Path(os.environ[TAKE_RUN_FILE]).read_text().split()
            return frames

    def test_a_take_heard_before_is_read_and_not_heard_again(self):
        for frames in (self.embed(take(1)), self.embed(take(1))):
            np.testing.assert_array_equal(frames, self.heard[0], strict=True)
        self.assertEqual(len(self.heard), 1)

    def test_a_take_heard_or_read_is_used_so_no_other_run_drops_it_and_it_goes_last(self):
        self.embed(take(1))
        [kept] = (self.caches / "takes" / "frames").iterdir()
        self.assertEqual(self.used, [kept.name])
        os.utime(kept, (1, 1))
        self.embed(take(1))
        self.assertGreater(kept.stat().st_mtime, 1)

    def test_other_samples_or_another_rate_or_level_are_heard(self):
        self.embed(take(1))
        self.embed(take(1) / 2)
        self.embed(take(1), sr=48000)
        # under the hundredth a corpus's frames are named to
        self.embed(take(1), lufs=self.LUFS - 0.001)
        self.assertEqual(len(self.heard), 4)


class ScorePair(unittest.TestCase):
    def test_a_pairs_scores_are_bases_then_cands_on_as_many_frames_spread_over_each(self):
        fad = mock.Mock(embed=lambda x, sr: x, distance=lambda frames: frames.tolist())
        base, cand = np.arange(100, 103), np.arange(9)
        self.assertEqual(Fad.score_pair(fad, (base, SR), (cand, SR)), [[100, 101, 102], [0, 4, 8]])


class ToExplain(unittest.TestCase):
    def test_a_band_is_named_whichever_way_it_moves_past_the_threshold(self):
        past = TO_EXPLAIN_DB + 1
        deltas = np.zeros((3, len(BANDS_HZ)))
        deltas[0, 2] = past
        deltas[:2, 5] = -past
        deltas[2, 7] = TO_EXPLAIN_DB
        rows = to_explain([{"bands_delta_db": pair} for pair in deltas])
        self.assertEqual(
            [tuple(row.values()) for row in rows],
            [(round(BANDS_HZ[2]), 1, 3, 0, 0, past), (round(BANDS_HZ[5]), 2, 3, -past, -past, 0)],
        )


class Windows(unittest.TestCase):
    def test_a_window_starts_each_hop_and_is_zeros_past_the_take(self):
        got = windows(np.full(5, 0.5, dtype=np.float32), size=4, hop=2)
        np.testing.assert_array_equal(np.array(got) > 0, [[1, 1, 1, 1], [1, 1, 1, 0], [1, 0, 0, 0]])
        self.assertEqual(got[0].dtype, np.float32)

    def test_a_sample_is_clipped_at_full_scale_and_quantized_toward_zero(self):
        step = 1 / 32767
        (got,) = windows(np.array([2, -2, 0.6 * step, -1.6 * step], dtype=np.float32), size=4, hop=4)
        np.testing.assert_allclose(got, [1, -1, 0, -step], rtol=1e-6)


class Smoke(unittest.TestCase):
    RATE = 48000

    def smoke(self, distance=None):
        """`smoke` over a fake embedding, and the distance `distance` (its own
        when None)."""
        frames = np.random.default_rng(0).standard_normal((8, 4))
        model = mock.Mock(sr=self.RATE, frames=mock.Mock(return_value=frames))
        self.clap = mock.Mock(return_value=model)
        patches = [mock.patch("ab_judge.clap", self.clap)]
        if distance is not None:
            patches.append(mock.patch("ab_judge.against", return_value=lambda frames: distance))
        with contextlib.ExitStack() as stack:
            for p in patches:
                stack.enter_context(p)
            return smoke("cpu")

    def test_the_smoke_take_scores_a_finite_distance(self):
        self.assertIsInstance(self.smoke(), float)

    def test_the_smoke_runs_on_the_device_it_is_given(self):
        self.smoke()
        self.clap.assert_called_once_with("cpu")

    def test_a_distance_that_isnt_finite_fails_the_smoke(self):
        with self.assertRaises(ValueError):
            self.smoke(distance=float("nan"))


class Judging(unittest.TestCase):
    NAMES = ["gen_hiphop_empty_hiphop_000.wav", "gen_hiphop_empty_hiphop_001.wav", "gen_sleep_busy_sleep_002.wav"]
    # each corpus's FAD of every take read against it, so a row shows which
    # corpus scored it
    FAD = {"hiphop": 1.0, "sleep": 2.0}

    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.batch = Path(self.dir.name)
        for side in ("base", "cand"):
            (self.batch / side).mkdir()
            (self.batch / side / "COMMIT").write_text("0" * 40 + "\n")
        # each cand is another take than its base
        for i, name in enumerate(self.NAMES):
            for side, x in zip(("base", "cand"), np.random.default_rng(i).standard_normal((2, SR, 2)) / 8):
                sf.write(self.batch / side / name, x, SR, subtype="PCM_16")
        self.refs = Path(self.dir.name) / "refs"
        self.verdicts = Path(self.dir.name) / "verdicts"
        # each `Fad` built, by its corpus's style, with the takes' level it got
        self.levels = {}
        # the base and cand FADs of every pair `fad` finds far apart, when a test sets them
        self.pair_fads = None
        # each pair's takes, as they reached its `Fad`
        self.handed = []

    def fad(self, refs, takes_lufs, caches):
        """A corpus's fake `Fad`, which gives each take its style's `FAD`, but
        a pair `far_apart` its `pair_fads`."""
        self.levels[refs.name] = takes_lufs
        distance = self.FAD[refs.name]

        def score_pair(base, cand):
            self.handed.append((base, cand))
            far_apart = len(base[0]) != len(cand[0]) or np.abs(base[0] - cand[0]).max() > 0.1
            return list(self.pair_fads if self.pair_fads and far_apart else (distance, distance))

        return mock.Mock(
            refs=refs,
            lufs=-20.0,
            calibration={f"{refs.name}-reference.mp3": 0.1, f"{refs.name}-other.mp3": 0.2},
            score_pair=score_pair,
        )

    def run_judge(self):
        """`main` over a fake corpus, each score a function of the take
        alone; returns how many corpora it built, and keeps what it printed
        and what it exited with."""
        model = mock.Mock()
        model.device = "cpu"
        argv = ["ab_judge", str(self.batch), "--refs", str(self.refs), "--cache", "/cache", "--verdicts", str(self.verdicts)]
        self.exited = None
        with (
            mock.patch("sys.argv", argv),
            mock.patch("ab_judge.clap", return_value=model),
            mock.patch("ab_judge.Fad", side_effect=self.fad) as built,
            contextlib.redirect_stdout(io.StringIO()) as printed,
        ):
            try:
                main()
            except SystemExit as e:
                self.exited = e.code
        self.printed = printed.getvalue()
        return built.call_count

    def assert_said(self, verdict, fails):
        """The record, the summary, what was printed and the exit all give
        `verdict`."""
        self.assertEqual(json.loads((self.batch / RECORD).read_text())["overall"], verdict)
        self.assertIn(f"lofi judge: {verdict}*", (self.batch / SUMMARY).read_text())
        self.assertIn(f"\nverdict: {verdict} ", self.printed)
        # one that fails is followed by why
        self.assertEqual(self.printed.splitlines()[-1].startswith("verdict: "), not fails)
        self.assertEqual(self.exited, 1 if fails else None)

    def test_the_same_bytes_judged_again_read_the_kept_verdict_and_score_nothing(self):
        self.assertEqual(self.run_judge(), len(self.FAD))
        first = json.loads((self.batch / RECORD).read_text())
        (self.batch / RECORD).unlink()
        for side in ("base", "cand"):
            (self.batch / side / "COMMIT").write_text("1" * 40 + "\n")
        self.assertEqual(self.run_judge(), 0)
        kept = json.loads((self.batch / RECORD).read_text())
        self.assertEqual(kept["commits"], {"base": "1" * 40, "cand": "1" * 40})
        self.assertEqual({**kept, "commits": first["commits"]}, first)

    def test_the_summary_a_pr_body_carries_is_written_beside_the_record(self):
        self.run_judge()
        text = (self.batch / SUMMARY).read_text()
        self.assertIn(f"cand `{'0' * 40}`", text)
        self.assertNotIn("reference.mp3", text)

    def test_a_take_gone_leaves_a_batch_unchanged_and_another_in_its_place_fails_it(self):
        for name in self.NAMES[1:]:
            shutil.copyfile(self.batch / "base" / name, self.batch / "cand" / name)
        gone = self.batch / "cand" / self.NAMES[0]
        gone.unlink()
        self.run_judge()
        self.assert_said("UNCHANGED", fails=False)
        self.assertNotIn("\nmoved: ", self.printed)
        # the pairs stay the same, so a verdict kept under them alone answers
        shutil.copyfile(self.batch / "base" / self.NAMES[0], gone.with_name("gen_hiphop_empty_hiphop_999.wav"))
        self.run_judge()
        self.assert_said("REPLACED", fails=True)

    def test_a_group_that_dissents_is_named_above_the_verdict(self):
        for i in range(MIN_UNTIED):
            for side in ("base", "cand"):
                shutil.copyfile(self.batch / side / self.NAMES[0], self.batch / side / f"gen_hiphop_busy_hiphop_{i:03}.wav")
        # each hiphop pair worse, and under the guard's margin
        self.pair_fads = (1.0, 1.001)
        self.run_judge()
        self.assertRegex(self.printed, r"(?s)\nDISSENT hiphop: .*\nverdict: ")

    def test_a_pair_is_scored_base_then_cand_each_over_its_own_floor(self):
        self.run_judge()
        for name, takes in zip(self.NAMES, self.handed, strict=True):
            for side, (x, sr) in zip(("base", "cand"), takes, strict=True):
                rendered, _ = sf.read(self.batch / side / name, dtype="float32")
                np.testing.assert_array_equal(x, floored(rendered, name, mono_lufs(rendered, sr)), f"{side} {name}")

    def cand(self, name, of_base):
        """Makes `name`'s cand what `of_base` makes of its base, cut to 16 bits
        as `lofi_audition` cuts a take."""
        x, sr = sf.read(self.batch / "base" / name)
        sf.write(self.batch / "cand" / name, np.trunc(of_base(x) * FULL_SCALE_STEPS).astype(np.int16), sr)

    def pairs(self):
        self.run_judge()
        return json.loads((self.batch / RECORD).read_text())["pairs"]

    def test_a_bands_move_is_cands_from_base_with_neither_takes_level_in_it(self):
        tone = 0.1 * np.sin(2 * np.pi * BANDS_HZ[20] * np.arange(SR) / SR)
        for name in self.NAMES:
            self.cand(name, lambda x: x / 2 + (tone[:, None] if name == self.NAMES[0] else 0))
        toned, *others = (np.array(p["bands_delta_db"]) for p in self.pairs())
        self.assertEqual(toned.argmax(), 20)
        self.assertGreater(toned[20], TO_EXPLAIN_DB)
        for moved in others:
            np.testing.assert_allclose(moved, 0, atol=0.01)

    def scored(self):
        return ["gain" in p for p in self.pairs()]

    @staticmethod
    def a_step_off(x):
        """`x` with each sample a step of 16 bits up or down, or as it was."""
        return x + np.random.default_rng(9).integers(-1, 2, len(x))[:, None] / FULL_SCALE_STEPS

    def test_a_pair_is_scored_once_one_sample_parts_by_more_than_rounding_does(self):
        def clicked(steps):
            return lambda x: x + (np.arange(len(x)) == SR // 3)[:, None] * steps / FULL_SCALE_STEPS

        for name, steps in zip(self.NAMES, (-1, 3, -3), strict=True):
            self.cand(name, clicked(steps))
        self.assertEqual(self.scored(), [False, True, True])

    def test_a_pair_that_moves_in_its_last_bits_or_in_width_and_level_alone_is_unheard(self):
        def wider(x):
            mid, side = x.mean(axis=1), (x[:, 0] - x[:, 1]) / 2
            return 0.25 * np.stack([mid + 2 * side, mid - 2 * side], axis=1)

        for name, moved in zip(self.NAMES, (wider, self.a_step_off, np.flip), strict=True):
            self.cand(name, moved)
        self.assertEqual(self.scored(), [False, False, True])

    def test_a_take_turned_down_is_unheard_though_its_loudness_leaves_out_what_it_counted(self):
        noise = np.random.default_rng(0).uniform(-0.25, 0.25, SR)
        tone = np.sin(2 * np.pi * BANDS_HZ[20] * np.arange(SR) / SR)

        def take(quiet):
            return np.trunc(np.concatenate([noise, quiet * tone]) * FULL_SCALE_STEPS) / FULL_SCALE_STEPS

        # the least of a tone that counts towards the loudness, which it brings
        # down: a cut to 16 bits at a lower level takes more off it
        without = mono_lufs(take(0), SR)
        out, counted = 0, 1 / 8
        while counted - out > 0.1 / FULL_SCALE_STEPS:
            middle = (out + counted) / 2
            out, counted = (out, middle) if mono_lufs(take(middle), SR) < without - 1 else (middle, counted)
        name = self.NAMES[0]
        sf.write(self.batch / "base" / name, np.stack([take(counted)] * 2, axis=1), SR, subtype="PCM_16")
        self.cand(name, lambda x: x * 0.7)
        self.assertEqual(self.scored()[0], False)

    def test_a_pair_of_two_lengths_is_scored(self):
        self.cand(self.NAMES[0], lambda x: np.concatenate([x, x[:1]]))
        self.pair_fads = (1.0, 1.5)
        self.assertEqual(self.scored(), [True] * len(self.NAMES))
        self.assertRegex(self.printed, r"\nhiphop_empty_hiphop_000 +\+0\.500 +none ")

    def test_a_take_the_embedding_would_hear_as_silent_stops_the_run(self):
        for case, silenced in {"silent": np.zeros_like, "its sides cancel": lambda x: x[:, :1] * [1, -1]}.items():
            for side in ("base", "cand"):
                take = self.batch / side / self.NAMES[1]
                rendered = take.read_bytes()
                with self.subTest(case, side=side):
                    sf.write(take, silenced(sf.read(take)[0]), SR, subtype="PCM_16")
                    self.run_judge()
                    self.assertRegex(str(self.exited), f"^{side}/{self.NAMES[1]} .*silent")
                    self.assertFalse((self.batch / RECORD).exists())
                take.write_bytes(rendered)

    def test_an_unheard_pair_still_names_the_bands_it_moved(self):
        # a tone far under the take, in a band the take leaves empty
        low, high = (np.sin(2 * np.pi * BANDS_HZ[k] * np.arange(SR) / SR)[:, None] for k in (10, 28))
        for side, x in (("base", low / 4), ("cand", low / 4 + 1.5 * high / FULL_SCALE_STEPS)):
            sf.write(self.batch / side / self.NAMES[0], x, SR, subtype="FLOAT")
        for name in self.NAMES[1:]:
            shutil.copyfile(self.batch / "base" / name, self.batch / "cand" / name)
        self.assertEqual(self.scored(), [False] * len(self.NAMES))
        self.assert_said("UNHEARD", fails=False)
        self.assertRegex(self.printed, rf"TO-EXPLAIN hiphop: {round(BANDS_HZ[28])} Hz, 1 of 1 pairs")
        self.assertNotIn("TO-EXPLAIN sleep", self.printed)
        self.assertRegex(self.printed, r"\nhiphop_empty_hiphop_000 +unheard +1\.5 ")
        self.assertRegex(self.printed, r"\nhiphop_empty_hiphop_001 +identical")
        self.assertRegex(self.printed, r"\nhiphop +0 +1 +1 +UNHEARD")
        self.assertRegex(self.printed, r"\nsleep +0 +0 +1 +UNCHANGED")
        # `study/ab.sh` leaves the takes out down to the blank line
        self.assertRegex(self.printed, r"\ntake .*\n([a-z]+_.*\n)+\nmoved: ")

    def test_pairs_the_judge_hears_no_move_in_dont_outvote_those_that_got_worse(self):
        for name in self.NAMES[:2]:
            shutil.copyfile(self.batch / "base" / name, self.batch / "cand" / name)
        for i in range(3 * MIN_UNTIED):
            name = f"gen_hiphop_busy_hiphop_{i:03}.wav"
            shutil.copyfile(self.batch / "base" / self.NAMES[0], self.batch / "base" / name)
            self.cand(name, np.flip if i < MIN_UNTIED else self.a_step_off)
        self.pair_fads = (1.0, 1.5)
        self.run_judge()
        self.assert_said("REGRESSION", fails=True)
        hiphop = json.loads((self.batch / RECORD).read_text())["verdict"]["hiphop"]
        self.assertEqual([hiphop[k] for k in ("scored", "unheard", "identical")], [MIN_UNTIED, 2 * MIN_UNTIED, 2])

    def test_a_cand_farther_from_its_corpus_loses(self):
        self.pair_fads = (1.0, 1.5)
        self.run_judge()
        record = json.loads((self.batch / RECORD).read_text())
        self.assertEqual({(p["delta"], p["gain"]) for p in record["pairs"]}, {(0.5, -0.5)})

    def test_each_take_is_read_against_its_styles_corpus(self):
        self.run_judge()
        record = json.loads((self.batch / RECORD).read_text())
        self.assertEqual(set(record["corpora"]), set(self.FAD))
        for p in record["pairs"]:
            self.assertEqual(p["base"]["fad"], self.FAD[p["style"]], p["take"])
            self.assertEqual(record["corpora"][p["style"]]["refs"], str((self.refs / p["style"]).resolve()))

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
