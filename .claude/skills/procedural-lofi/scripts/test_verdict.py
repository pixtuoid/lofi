#!/usr/bin/env python3
"""The verdict gate's tests: `python3 -I test_verdict.py`, with no venv."""

import re
import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from statistics import stdev

from verdict import (
    ALPHA,
    GROUPS,
    MIN_UNTIED,
    SMALL_EFFECT,
    STYLES,
    exit_message,
    grouped,
    judged,
    margin,
    min_untied,
    sign_test,
)

# where the judge batch's matrix and its groups are spelled in Rust
BATCH_RS = HERE.parents[3] / "tools" / "src" / "batch.rs"
STYLE_RS = HERE.parents[3] / "src" / "style.rs"

# a corpus's own FADs whose spread sets a margin far under a unit gain
FADS = [0.5, 0.6]
# each style's, alike
CALIBRATION = dict.fromkeys(STYLES, FADS)


def losses(n):
    return [-1.0] * n


def pair(group, gain=None, style=None, identical=False):
    """A pair whose FAD gain is `gain`, or one the judge didn't score, of
    `style`, or of the style `group` names."""
    return {"group": group, "style": style or group, "identical": identical} | ({} if gain is None else {"gain": gain})


def pairs(group, gains):
    return [pair(group, g) for g in gains]


class SignTest(unittest.TestCase):
    def test_p_is_the_exact_one_sided_binomial_tail(self):
        # scipy.stats.binomtest(k, n, 0.5, alternative="greater").pvalue, as
        # the judge used before this module: 3 of 12, 9 of 12, 4 of 4, 5 of 5
        for gains, p in [
            ([1.0] * 9 + [-1.0] * 3, 0.980712890625),
            ([1.0] * 3 + [-1.0] * 9, 0.072998046875),
            (losses(4), 0.0625),
            (losses(5), 0.03125),
        ]:
            self.assertAlmostEqual(sign_test(gains, ALPHA)["p"], p, places=12)

    def test_ties_are_dropped(self):
        t = sign_test([0.0, 0.0, 1.0, -1.0], ALPHA)
        self.assertEqual((t["wins"], t["losses"], t["ties"]), (1, 1, 2))
        # five losses out of five untied pairs, however many tie
        t = sign_test([0.0] * 7 + losses(5), ALPHA)
        self.assertEqual(t["p"], 0.03125)
        self.assertTrue(t["significant"])

    def test_min_untied_is_the_fewest_pairs_that_can_reject(self):
        for alpha in (ALPHA, ALPHA / 3, ALPHA / 6):
            n = min_untied(alpha)
            self.assertFalse(sign_test(losses(n - 1), alpha)["significant"])
            self.assertTrue(sign_test(losses(n), alpha)["significant"])

    def test_favours_cand_needs_min_untied_wins_at_its_alpha(self):
        for alpha in (ALPHA, ALPHA / 3, ALPHA / 6):
            n = min_untied(alpha)
            self.assertFalse(sign_test([1.0] * (n - 1), alpha)["favours_cand"])
            self.assertTrue(sign_test([1.0] * n, alpha)["favours_cand"])


class Grouping(unittest.TestCase):
    def test_groups_then_all_each_pair_scored_unheard_or_identical(self):
        batch = [pair("sleep", 1.0), pair("hiphop"), pair("hiphop", -1.0), pair("sleep", identical=True)]
        groups = grouped(batch)
        self.assertEqual(list(groups), ["hiphop", "sleep", "all"])
        self.assertEqual([len(g["scored"]) for g in groups.values()], [1, 1, 2])
        self.assertEqual([g["unheard"] for g in groups.values()], [1, 0, 1])
        self.assertEqual([g["identical"] for g in groups.values()], [0, 1, 1])


class Verdicts(unittest.TestCase):
    def test_a_group_with_no_scored_pair_ranks_below_pass(self):
        for identical, verdict in ((False, "UNHEARD"), (True, "UNCHANGED")):
            batch = [pair("hiphop", identical=identical)] * 12 + pairs("sleep", [1.0] * MIN_UNTIED)
            result = judged(batch, CALIBRATION, False)
            self.assertEqual(result["groups"]["hiphop"]["verdict"], verdict)
            self.assertEqual(result["groups"]["sleep"]["verdict"], "PASS")
            self.assertEqual(result["overall"], "PASS")

    def test_only_the_same_bytes_in_every_pair_read_unchanged_and_neither_that_nor_unheard_fails(self):
        same = [pair(g, identical=True) for g in ("hiphop", "sleep") for _ in range(3)]
        for batch, verdict in ((same, "UNCHANGED"), ([*same, pair("sleep")], "UNHEARD")):
            result = judged(batch, CALIBRATION, False)
            self.assertEqual(result["overall"], verdict)
            self.assertIsNone(exit_message(result))

    def test_a_batch_whose_takes_were_replaced_never_passes(self):
        # takes in place of others leave no pair of theirs, so the pairs left
        # can read as nothing changed
        for left in ([pair("sleep")], pairs("sleep", [1.0] * MIN_UNTIED), pairs("sleep", [1.0])):
            result = judged(left, CALIBRATION, True)
            self.assertEqual(result["overall"], "REPLACED")
            self.assertIsNotNone(exit_message(result))
        self.assertEqual(judged(pairs("sleep", losses(MIN_UNTIED)), CALIBRATION, True)["overall"], "REGRESSION")

    def test_alpha_splits_over_the_groups_with_a_scored_pair(self):
        # one such group is tested alone, one without beside it
        one = min_untied(ALPHA)
        self.assertEqual(judged(pairs("hiphop", losses(one)) + [pair("sleep")], CALIBRATION, False)["overall"], "REGRESSION")
        self.assertEqual(judged(pairs("hiphop", losses(one - 1)), CALIBRATION, False)["overall"], "INSUFFICIENT")
        # two such groups test twice as many, which a group's one-fewer
        # losses can't reach
        both = pairs("hiphop", losses(one)) + pairs("sleep", [1.0] * MIN_UNTIED)
        self.assertEqual(judged(both, CALIBRATION, False)["groups"]["hiphop"]["verdict"], "INSUFFICIENT")
        both = pairs("hiphop", losses(MIN_UNTIED)) + pairs("sleep", [1.0] * MIN_UNTIED)
        self.assertEqual(judged(both, CALIBRATION, False)["overall"], "REGRESSION")

    def test_the_pooled_group_is_reported_but_never_gates(self):
        # six losses of seven in each group: not enough for either group,
        # enough pooled
        each = losses(6) + [1.0]
        result = judged(pairs("hiphop", each) + pairs("sleep", each), CALIBRATION, False)
        self.assertEqual(result["groups"]["all"]["verdict"], "REGRESSION")
        self.assertEqual(result["overall"], "PASS")

    def test_too_few_untied_pairs_is_insufficient_never_pass(self):
        few = min_untied(ALPHA) - 1
        self.assertEqual(judged(pairs("hiphop", [1.0] * few), CALIBRATION, False)["overall"], "INSUFFICIENT")

    def test_a_detected_regression_outranks_too_few_pairs(self):
        two = min_untied(ALPHA / 2)
        batch = pairs("hiphop", losses(two)) + pairs("sleep", [1.0] * (two - 1))
        result = judged(batch, CALIBRATION, False)
        self.assertEqual(result["groups"]["sleep"]["verdict"], "INSUFFICIENT")
        self.assertEqual(result["overall"], "REGRESSION")

    def test_a_regression_and_too_few_pairs_exit_non_zero_and_a_pass_doesnt(self):
        self.assertIsNotNone(exit_message(judged(pairs("hiphop", losses(MIN_UNTIED)), CALIBRATION, False)))
        self.assertIsNotNone(exit_message(judged(pairs("hiphop", [1.0]), CALIBRATION, False)))
        self.assertIsNone(exit_message(judged(pairs("hiphop", [1.0] * MIN_UNTIED), CALIBRATION, False)))


class Guard(unittest.TestCase):
    N = MIN_UNTIED * 2

    def guarded(self, fad_gain):
        """The verdict on a group whose FAD gain is `fad_gain` on every pair."""
        return judged(pairs("hiphop", [fad_gain] * self.N), CALIBRATION, False)

    def test_the_margin_is_a_small_effect_in_the_corpuss_own_spread(self):
        self.assertAlmostEqual(margin(FADS), SMALL_EFFECT * stdev(FADS), places=12)

    def test_a_move_under_the_margin_passes_and_is_a_dissent(self):
        result = self.guarded(-margin(FADS) / 2)
        self.assertEqual(result["overall"], "PASS")
        self.assertEqual(result["dissent"], ["hiphop"])

    def test_each_group_that_dissents_at_the_split_alpha_is_named(self):
        under = -margin(FADS) / 2
        lost = [under] * self.N
        batch = pairs("hiphop", lost) + pairs("sleep", lost)
        self.assertEqual(judged(batch, CALIBRATION, False)["dissent"], ["hiphop", "sleep"])
        # 7 of 8 lost: p is 0.035, under one test's alpha and over each of two's
        most = [under] * 7 + [1.0]
        self.assertEqual(judged(pairs("hiphop", most), CALIBRATION, False)["dissent"], ["hiphop"])
        self.assertEqual(judged(pairs("hiphop", most) + pairs("sleep", lost), CALIBRATION, False)["dissent"], ["sleep"])

    def test_a_move_past_the_margin_is_a_regression_and_no_dissent(self):
        result = self.guarded(-2 * margin(FADS))
        self.assertEqual(result["overall"], "REGRESSION")
        self.assertEqual(result["dissent"], [])

    def test_a_move_toward_the_corpus_passes(self):
        result = self.guarded(margin(FADS))
        self.assertEqual(result["overall"], "PASS")
        self.assertEqual(result["dissent"], [])


class PerStyle(unittest.TestCase):
    """A group may hold several styles' takes, each judged in its own
    corpus's units."""

    N = MIN_UNTIED * 2

    def test_a_pairs_guard_reads_its_own_styles_margin(self):
        # a style whose references spread ten times another's: a FAD loss between
        # their margins is past the narrower margin and under the wider
        calibration = {"hiphop": FADS, "sleep": [10 * fad for fad in FADS]}
        loss = -2 * margin(FADS)
        for style, verdict in (("hiphop", "REGRESSION"), ("sleep", "PASS")):
            batch = [pair("twilight", loss, style) for _ in range(self.N)]
            self.assertEqual(judged(batch, calibration, False)["overall"], verdict, style)


class RustCopies(unittest.TestCase):
    """The values the Rust sources spell for the judge batch."""

    def test_the_judge_batch_is_built_to_this_min_untied(self):
        rust = re.search(r"const JUDGE_MIN_UNTIED: usize = (\d+);", BATCH_RS.read_text())
        self.assertIsNotNone(rust, f"no JUDGE_MIN_UNTIED in {BATCH_RS}")
        self.assertEqual(int(rust[1]), MIN_UNTIED)

    def test_the_styles_then_the_sweeps_are_the_judge_batchs_groups(self):
        text = BATCH_RS.read_text()
        sweeps = re.search(r"const JUDGE_SWEEPS: \[Sweep; \d+\] = \[(.*)\];", text)
        self.assertIsNotNone(sweeps, f"no JUDGE_SWEEPS in {BATCH_RS}")
        styles = re.findall(r'^    name: "([a-z]+)",$', STYLE_RS.read_text(), re.MULTILINE)
        self.assertEqual(tuple(styles), STYLES)
        # clap's derive spells a variant in kebab case
        # (https://docs.rs/clap/4.6.10/clap/_derive/index.html#valueenum-attributes),
        # so a one-word one in lower
        names = [variant.lower() for variant in re.findall(r"Sweep::(\w+)", sweeps[1])]
        self.assertEqual((*STYLES, *names), GROUPS)


if __name__ == "__main__":
    unittest.main()
