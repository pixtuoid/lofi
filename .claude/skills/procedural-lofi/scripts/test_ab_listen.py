#!/usr/bin/env python3
"""The blind listen's tests: `python3 -I test_ab_listen.py`, with no venv."""

import array
import contextlib
import io
import json
import random
import re
import sys
import tempfile
import unittest
import wave
from argparse import Namespace
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from ab_listen import CLIP_S, EDGE_FADE_S, LISTENED, PAIRS, agree, agreement, drawn, frames, listen, main, offset, planned

sys.path.insert(0, str(HERE.parent / "judge"))
from judge_local import JUDGED, published
from validate_batch import check_wav, take_of, validate

# a rate low enough that a take of a minute stays under a hundred kilobytes,
# and high enough that `EDGE_FADE_S` spans more than one frame
RATE = 400
SHA = {"base": "a" * 40, "cand": "b" * 40}


def write_take(path, seconds, changed=(), level=0, step=0):
    """A stereo 16-bit take holding `level` in its first second and `step`
    more in each second after, but for one more on the left of each of the
    `changed` frames."""
    data = array.array("h", [level + step * (f // RATE) for f in range(seconds * RATE) for _ in range(2)])
    for f in changed:
        data[f * 2] += 1
    data = data.tobytes()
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
        order = [n for n, _ in drawn(names, random.Random(0), len)]
        groups = [n.split("_")[1] for n in order]
        self.assertEqual(sorted(order), sorted(names))
        self.assertEqual(sorted(groups[:3]), ["hiphop", "rain", "sleep"])
        self.assertEqual(sorted(groups[3:5]), ["hiphop", "rain"])
        self.assertEqual(groups[5:], ["hiphop", "hiphop"])

    def test_a_take_it_cant_cut_leaves_its_groups_turn_to_the_groups_next_take(self):
        names = [take("hiphop", s) for s in range(4)] + [take("rain", s) for s in range(4)]
        uncut = {take("hiphop", s) for s in range(3)}
        for seed in range(8):
            order = [n for n, _ in drawn(names, random.Random(seed), lambda n: None if n in uncut else n)]
            self.assertEqual(sorted(n.split("_")[1] for n in order[:2]), ["hiphop", "rain"], seed)
            self.assertEqual(sorted(order), sorted(set(names) - uncut))

    def test_shuffles_each_groups_takes(self):
        names = [take("hiphop", s) for s in range(4)]
        self.assertGreater(len({next(drawn(names, random.Random(seed), len))[0] for seed in range(8)}), 1)


class Offset(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def pair(self, seconds, changed, cand_seconds=None):
        write_take(self.dir / "base.wav", seconds)
        write_take(self.dir / "cand.wav", cand_seconds or seconds, changed)
        return frames(self.dir / "base.wav"), frames(self.dir / "cand.wav")

    def test_draws_at_random_a_span_that_holds_where_the_sides_differ(self):
        base, cand = self.pair(60, [30 * RATE])
        ats = [offset(base, cand, random.Random(seed)) for seed in range(20)]
        for at in ats:
            self.assertTrue(at <= 30 < at + CLIP_S, at)
        self.assertGreater(len(set(ats)), 1)

    def test_finds_none_where_no_span_differs(self):
        self.assertIsNone(offset(*self.pair(60, []), random.Random(0)))
        self.assertIsNone(offset(*self.pair(CLIP_S - 1, [0]), random.Random(0)))

    def test_draws_only_a_span_the_shorter_side_holds(self):
        for seconds, cand_seconds in ((60, 30), (30, 60)):
            self.assertIsNone(offset(*self.pair(seconds, [], cand_seconds), random.Random(0)))
            base, cand = self.pair(seconds, [20 * RATE], cand_seconds)
            for seed in range(20):
                at = offset(base, cand, random.Random(seed))
                self.assertTrue(at <= 20 < at + CLIP_S <= 30, (seconds, at))

    def test_counts_a_difference_only_where_the_fade_leaves_it_whole(self):
        n, last = int(EDGE_FADE_S * RATE), CLIP_S * RATE - 1
        for frame, at in ((n - 1, None), (n, 0), (last - n, 0), (last - n + 1, None)):
            self.assertEqual(offset(*self.pair(CLIP_S, [frame]), random.Random(0)), at, frame)


class Batch(unittest.TestCase):
    """A batch of a hiphop and a rain pair that differ, each a take holding
    `LEVEL`, and a sleep pair that doesn't."""

    LEVEL = 1000

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.batch = Path(self.tmp.name) / "batch"
        self.out = Path(self.tmp.name) / "out"
        for side in SHA:
            (self.batch / side).mkdir(parents=True)
            (self.batch / side / "COMMIT").write_text(SHA[side] + "\n")
            write_take(self.batch / side / take("sleep"), 60)
        for group in ("hiphop", "rain"):
            write_take(self.batch / "base" / take(group), 60, level=self.LEVEL)
            write_take(self.batch / "cand" / take(group), 60, [40 * RATE], self.LEVEL)

    def tearDown(self):
        self.tmp.cleanup()


class Planned(Batch):
    def setUp(self):
        super().setUp()
        self.out.mkdir()

    def test_cuts_each_drawn_pair_into_a_batch_the_judge_reads_and_leaves_out_the_identical(self):
        pairs = planned(self.batch, self.out, 5, random.Random(0))
        self.assertEqual(sorted(p["name"] for p in pairs), [take("hiphop"), take("rain")])
        takes = validate(self.out, SHA["base"], SHA["cand"])
        self.assertEqual(takes.differ, [take("hiphop"), take("rain")])
        for p in pairs:
            self.assertIn(p["cand_slot"], ("a", "b"))
            self.assertIsNone(p["verdict"])
            for side in SHA:
                clip = self.out / side / p["name"]
                check_wav(clip)
                with wave.open(str(clip)) as w:
                    self.assertEqual(w.getnframes(), CLIP_S * RATE)

    def test_cuts_both_takes_of_a_pair_from_one_second(self):
        for side in SHA:
            write_take(self.batch / side / take("hiphop"), 60, [40 * RATE] if side == "cand" else [], step=1)
        edge = int(EDGE_FADE_S * RATE)
        for seed in range(8):
            out = self.out / str(seed)
            out.mkdir()
            planned(self.batch, out, 5, random.Random(seed))
            base, cand = (array.array("h", frames(out / side / take("hiphop"))[1]) for side in SHA)
            at = base[2 * RATE] - 1
            self.assertTrue(at <= 40 < at + CLIP_S, (seed, at))
            self.assertEqual(list(base[2 * edge : -2 * edge : 2]), [at + f // RATE for f in range(edge, CLIP_S * RATE - edge)])
            self.assertEqual([i for i, (b, c) in enumerate(zip(base, cand)) if b != c], [2 * (40 - at) * RATE], seed)

    def test_plans_a_batch_whose_sides_name_no_commit(self):
        for side in SHA:
            (self.batch / side / "COMMIT").unlink()
        self.assertEqual(len(planned(self.batch, self.out, 5, random.Random(0))), 2)
        self.assertFalse((self.out / "base" / "COMMIT").exists())

    def test_puts_the_candidate_in_either_slot(self):
        slots = set()
        for seed in range(8):
            out = self.out / str(seed)
            out.mkdir()
            slots |= {p["cand_slot"] for p in planned(self.batch, out, 5, random.Random(seed))}
        self.assertEqual(slots, {"a", "b"})

    def test_stops_at_the_count(self):
        self.assertEqual(len(planned(self.batch, self.out, 1, random.Random(0))), 1)

    def test_a_clip_fades_in_and_out_as_a_take_does(self):
        name = planned(self.batch, self.out, 1, random.Random(0))[0]["name"]
        _, data = frames(self.out / "base" / name)
        samples = array.array("h", data)
        edge = int(EDGE_FADE_S * RATE)
        for channel in (samples[::2], samples[1::2]):
            self.assertEqual((channel[0], channel[-1]), (0, 0))
            self.assertTrue(0 < channel[edge // 2] < self.LEVEL, channel[: edge + 1])
            self.assertEqual(set(channel[edge:-edge]), {self.LEVEL})

    def test_fades_over_the_takes_own_edge(self):
        root = Path(__file__).resolve().parents[4]
        rust = re.search(r"const EDGE_FADE_S: f64 = ([\d.]+);", (root / "examples/common/batch.rs").read_text())
        self.assertIsNotNone(rust, "no EDGE_FADE_S in examples/common/batch.rs")
        self.assertEqual(EDGE_FADE_S, float(rust[1]))


class Listening(Batch):
    # one under which a sitting's two pairs put the candidate in either slot,
    # so a `listen` that ignores the slot it recorded fails the slot tests
    SEED = 3

    def sit(self, *answers, batch=None, pairs=5):
        """`listen` over the batch into `self.out`, drawing from `SEED`, each
        prompt answered in turn and each clip played kept in `self.played` by
        its slot's file name; an exception among the answers is raised at its
        prompt."""
        args = Namespace(dir=batch or self.batch, out=self.out, pairs=pairs)
        self.played = []
        quiet = contextlib.redirect_stdout(io.StringIO())
        seeded = mock.patch("ab_listen.random.SystemRandom", side_effect=lambda: random.Random(self.SEED))
        heard = mock.patch("ab_listen.play", side_effect=lambda _, path: self.played.append((path.name, path.read_bytes())))
        with quiet, seeded, heard, mock.patch("builtins.input", side_effect=answers) as asked:
            listen(args)
        return asked.call_count

    def listened(self):
        return json.loads((self.out / LISTENED).read_text())["pairs"]

    def test_records_each_verdict_unblinded(self):
        self.sit("a", "", "b", "warm")
        self.assertEqual({p["cand_slot"] for p in self.listened()}, {"a", "b"})
        for p, pick in zip(self.listened(), "ab"):
            self.assertEqual(p["verdict"], "cand" if pick == p["cand_slot"] else "base")
        self.assertEqual(self.listened()[1]["note"], "warm")

    def test_plays_the_candidate_in_its_recorded_slot(self):
        self.sit("a", "", "b", "")
        self.assertEqual({p["cand_slot"] for p in self.listened()}, {"a", "b"})
        for i, p in enumerate(self.listened()):
            slots = dict(self.played[2 * i : 2 * i + 2])
            self.assertEqual(sorted(slots), ["A.wav", "B.wav"])
            for slot, data in slots.items():
                side = "cand" if slot == f"{p['cand_slot'].upper()}.wav" else "base"
                self.assertEqual(data, (self.out / side / p["name"]).read_bytes(), (p["name"], slot))

    def test_a_rerun_asks_only_the_pairs_left(self):
        self.sit("s", "", KeyboardInterrupt())
        self.assertEqual(self.sit("s", ""), 2)
        self.assertEqual([p["verdict"] for p in self.listened()], ["same", "same"])

    def test_refuses_another_batchs_sitting(self):
        self.sit("s", "", "s", "")
        other = Path(self.tmp.name) / "other"
        self.batch.rename(other)
        with self.assertRaises(SystemExit):
            self.sit(batch=other)

    def test_a_plan_that_stops_leaves_no_sitting_behind(self):
        for group in ("hiphop", "rain"):
            (self.batch / "cand" / take(group)).unlink()
        with self.assertRaises(SystemExit):
            self.sit()
        self.assertEqual([p.name for p in self.out.parent.iterdir()], ["batch"])

    def test_draws_no_pair_a_sitting_beside_it_drew(self):
        self.sit("s", "", pairs=1)
        first = self.listened()[0]["name"]
        self.out = self.out.with_name("out2")
        self.sit("s", "", pairs=1)
        self.assertNotEqual(self.listened()[0]["name"], first)
        self.out = self.out.with_name("out3")
        with self.assertRaises(SystemExit):
            self.sit(pairs=1)

    def test_draws_a_pair_a_sitting_of_another_batch_beside_it_drew(self):
        other = self.out.with_name("other")
        other.mkdir()
        drew = [{"name": take(group)} for group in ("hiphop", "rain")]
        (other / LISTENED).write_text(json.dumps({"dir": str(Path(self.tmp.name) / "elsewhere"), "pairs": drew}))
        self.sit("s", "", "s", "")
        self.assertEqual(len(self.listened()), 2)

    def test_refuses_an_out_that_holds_no_sitting(self):
        self.out.mkdir()
        with self.assertRaises(SystemExit):
            self.sit()


class Cli(unittest.TestCase):
    def run_main(self, *argv):
        """`main` over `argv`, with each subcommand's handler a mock."""
        with mock.patch("sys.argv", ["ab_listen.py", *argv]), mock.patch("ab_listen.listen") as listen_mock, mock.patch("ab_listen.agree") as agree_mock:
            main()
        return listen_mock, agree_mock

    def test_a_sitting_hears_the_default_pairs_unless_told_how_many(self):
        listen_mock, agree_mock = self.run_main("listen", "batch", "--out", "out")
        self.assertEqual(listen_mock.call_args.args[0].pairs, PAIRS)
        agree_mock.assert_not_called()
        listen_mock, _ = self.run_main("listen", "batch", "--out", "out", "--pairs", "3")
        self.assertEqual(listen_mock.call_args.args[0].pairs, 3)

    def test_agreement_reads_the_sittings_named(self):
        listen_mock, agree_mock = self.run_main("agreement", "out1", "out2")
        self.assertEqual(agree_mock.call_args.args[0].outs, [Path("out1"), Path("out2")])
        listen_mock.assert_not_called()


class Agreement(unittest.TestCase):
    @staticmethod
    def judged(gains):
        return [{"take": take_of(take("hiphop", i)), "identical": False, "gains": g} for i, g in enumerate(gains)]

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
        result = agreement([("batch", *sitting)])
        self.assertEqual({j: (r["agree"], r["pairs"]) for j, r in result.items()}, {"audiobox_ce": (3, 3), "tunejury": (2, 3), "fad": (0, 2)})
        self.assertEqual({j: r["p"] for j, r in result.items()}, {"audiobox_ce": 1 / 8, "tunejury": 1 / 2, "fad": 1.0})

    def test_reads_each_batchs_sitting_against_its_own_judging_of_a_name_both_hold(self):
        cand = ("a", self.listened(["cand"]), self.judged([{"tunejury": 0.1}]))
        base = ("b", self.listened(["base"]), self.judged([{"tunejury": -0.1}]))
        self.assertEqual(agreement([cand, base])["tunejury"], {"agree": 2, "pairs": 2, "p": 1 / 4})

    def test_refuses_a_pair_two_sittings_of_its_batch_hold(self):
        sitting = ("batch", self.listened(["cand"]), self.judged([{"tunejury": 0.1}]))
        with self.assertRaises(SystemExit):
            agreement([sitting, sitting])

    def test_a_pair_the_judge_never_scored_is_an_error_not_a_skip(self):
        with self.assertRaises(KeyError):
            agreement([("batch", self.listened(["cand"]), self.judged([]))])

    def sitting(self, out, batch, verdict, gain):
        """A sitting of `batch` in `out`, its one pair heard as `verdict` and
        scored `gain` by the judge's record beside it."""
        out.mkdir()
        (out / LISTENED).write_text(json.dumps({"dir": batch, "pairs": self.listened([verdict])}))
        record = {"table": "", "overall": "INSUFFICIENT", "pairs": self.judged([{"audiobox_ce": gain}])}
        (out / JUDGED).write_text(json.dumps(published(record, {})))
        return out

    def test_reads_each_sitting_and_the_record_the_judge_wrote_beside_it(self):
        printed = io.StringIO()
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stdout(printed):
            outs = [self.sitting(Path(tmp) / "a", "a", "cand", 0.1), self.sitting(Path(tmp) / "b", "b", "base", -0.1)]
            agree(Namespace(outs=outs))
        self.assertRegex(printed.getvalue(), r"audiobox_ce +2/2 ")

    def test_refuses_two_sittings_of_one_batch_that_hold_one_pair(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stdout(io.StringIO()), self.assertRaises(SystemExit):
            agree(Namespace(outs=[self.sitting(Path(tmp) / str(i), "batch", "cand", 0.1) for i in range(2)]))


if __name__ == "__main__":
    unittest.main()
