#!/usr/bin/env python3
"""The blind listen's tests: `python3 -I test_ab_listen.py`, with no venv."""

import random
import sys
import tempfile
import unittest
import wave
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from ab_listen import CLIP_S, agreement, drawn, frames, offset, planned

sys.path.insert(0, str(HERE.parent / "judge"))
from validate_batch import check_wav, validate

# a rate low enough that a take of a minute stays a few kilobytes
RATE = 100
SHA = {"base": "a" * 40, "cand": "b" * 40}


def write_take(path, seconds, changed=()):
    """A stereo 16-bit take of silence, but for one frame a second in each of
    the `changed` seconds."""
    data = bytearray(seconds * RATE * 4)
    for s in changed:
        data[s * RATE * 4] = 1
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(data))


def take(group, seed=0):
    return f"gen_{group}_busy_{group}_{seed:03d}.wav"


class Drawn(unittest.TestCase):
    def test_takes_each_group_in_turn_until_one_runs_out(self):
        names = [take("hiphop", s) for s in range(4)] + [take("sleep", 0)] + [take("rain", s) for s in range(2)]
        order = drawn(names, random.Random(0))
        groups = [n.split("_")[1] for n in order]
        self.assertEqual(sorted(order), sorted(names))
        self.assertEqual(sorted(groups[:3]), ["hiphop", "rain", "sleep"])
        self.assertEqual(sorted(groups[3:5]), ["hiphop", "rain"])
        self.assertEqual(groups[5:], ["hiphop", "hiphop"])


class Offset(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def pair(self, seconds, changed):
        write_take(self.dir / "base.wav", seconds)
        write_take(self.dir / "cand.wav", seconds, changed)
        return frames(self.dir / "base.wav"), frames(self.dir / "cand.wav")

    def test_lands_a_clip_over_where_the_sides_differ(self):
        base, cand = self.pair(60, [30])
        for seed in range(20):
            at = offset(base, cand, random.Random(seed))
            self.assertTrue(at <= 30 < at + CLIP_S, at)

    def test_finds_none_where_no_clip_differs(self):
        self.assertIsNone(offset(*self.pair(60, []), random.Random(0)))
        self.assertIsNone(offset(*self.pair(CLIP_S - 1, [0]), random.Random(0)))


class Planned(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.batch = Path(self.tmp.name) / "batch"
        self.out = Path(self.tmp.name) / "out"
        for side in SHA:
            (self.batch / side).mkdir(parents=True)
            (self.batch / side / "COMMIT").write_text(SHA[side] + "\n")
            write_take(self.batch / side / take("sleep"), 60)
        for group in ("hiphop", "rain"):
            write_take(self.batch / "base" / take(group), 60)
            write_take(self.batch / "cand" / take(group), 60, [40])

    def tearDown(self):
        self.tmp.cleanup()

    def test_cuts_each_drawn_pair_into_a_batch_the_judge_reads_and_leaves_out_the_identical(self):
        pairs = planned(self.batch, self.out, 5, random.Random(0))
        self.assertEqual(sorted(p["name"] for p in pairs), [take("hiphop"), take("rain")])
        takes = validate(self.out, SHA["base"], SHA["cand"])
        self.assertEqual(takes.differ, [take("hiphop"), take("rain")])
        for p in pairs:
            self.assertIn(p["cand_side"], ("a", "b"))
            self.assertIsNone(p["verdict"])
            for side in SHA:
                clip = self.out / side / p["name"]
                check_wav(clip)
                with wave.open(str(clip)) as w:
                    self.assertEqual(w.getnframes(), CLIP_S * RATE)

    def test_stops_at_the_count(self):
        self.assertEqual(len(planned(self.batch, self.out, 1, random.Random(0))), 1)


class Agreement(unittest.TestCase):
    @staticmethod
    def judged(gains):
        return [{"take": take("hiphop", i).removesuffix(".wav"), "identical": False, "gains": g} for i, g in enumerate(gains)]

    @staticmethod
    def listened(verdicts):
        return [{"name": take("hiphop", i), "verdict": v} for i, v in enumerate(verdicts)]

    def test_counts_a_judge_with_the_listener_where_its_gain_points_to_the_side_picked(self):
        sitting = (
            self.listened(["cand", "base", "cand", "same", None]),
            self.judged(
                [
                    {"audiobox_ce": 0.1, "tunejury": -0.2, "fad": 0.0},
                    {"audiobox_ce": -0.1, "tunejury": -0.2, "fad": 0.3},
                    {"audiobox_ce": 0.2, "tunejury": 0.1, "fad": -0.1},
                    {"audiobox_ce": 0.2, "tunejury": 0.1, "fad": 0.1},
                    {"audiobox_ce": 0.2, "tunejury": 0.1, "fad": 0.1},
                ]
            ),
        )
        result = agreement([sitting])
        self.assertEqual({j: (r["agree"], r["pairs"]) for j, r in result.items()}, {"audiobox_ce": (3, 3), "tunejury": (2, 3), "fad": (0, 2)})
        self.assertEqual(result["audiobox_ce"]["p"], 1 / 8)

    def test_reads_each_sitting_against_its_own_judging(self):
        cand = (self.listened(["cand"]), self.judged([{"tunejury": 0.1}]))
        base = (self.listened(["base"]), self.judged([{"tunejury": -0.1}]))
        self.assertEqual(agreement([cand, base])["tunejury"]["agree"], 2)


if __name__ == "__main__":
    unittest.main()
