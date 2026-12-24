"""The gate `ab_judge.py`'s scores pass through, in the standard library alone
so `test_verdict.py` runs it without the judge's venv."""

from itertools import count
from math import comb
from statistics import stdev

# the verdict's significance over every test it gates on (opinion)
ALPHA = 0.05

# the guard's margin, in the held-out references' standard deviation: Cohen's
# "small" effect, `0.2 <= d < 0.5 - Small` (`interpret_cohens_d`'s "cohen1988"
# rules, https://www.rdocumentation.org/packages/effectsize/versions/0.7.0/topics/interpret_cohens_d),
# so a move the corpus's own spread dwarfs leaves no genre (opinion)
SMALL_EFFECT = 0.2

# the styles a take plays, each read against its own corpus:
# `src/style.rs`'s records
STYLES = ("hiphop", "sleep")
# the groups the judge batch holds, a take's first name: a group of each
# style's own takes, then one of each of batch.rs's `JUDGE_SWEEPS`, which may
# hold several styles' takes
GROUPS = STYLES + ("twilight", "rain")

# from worst: a group's verdict, and the batch's, which alone can be REPLACED
RANKS = ("REGRESSION", "REPLACED", "INSUFFICIENT", "PASS", "UNCHANGED")


def tail_p(losses, untied):
    """The exact one-sided sign test's p: the chance of at least `losses`
    successes in `untied` fair coin flips, as `scipy.stats.binomtest(losses,
    untied, 0.5, alternative="greater")` computes it
    (https://docs.scipy.org/doc/scipy/reference/generated/scipy.stats.binomtest.html)."""
    return sum(comb(untied, k) for k in range(losses, untied + 1)) / 2**untied if untied else 1.0


def min_untied(alpha):
    """The fewest untied pairs a sign test can reject at `alpha` with: every
    one a loss, its most extreme outcome."""
    return next(n for n in count(1) if tail_p(n, n) < alpha)


# the fewest when every group is gated, the most tests a batch gates on: the
# take count the judge batch builds each group to
MIN_UNTIED = min_untied(ALPHA / len(GROUPS))


def sign_test(gains, alpha):
    """Whether cand does worse than base more often than chance allows at
    `alpha`, `gains` each pair's improvement from base to cand, ties dropped;
    and whether, the same way, it does better."""
    wins = sum(g > 0 for g in gains)
    losses = sum(g < 0 for g in gains)
    p = tail_p(losses, wins + losses)
    return {
        "wins": wins,
        "losses": losses,
        "ties": len(gains) - wins - losses,
        "p": p,
        "significant": p < alpha,
        "favours_cand": tail_p(wins, wins + losses) < alpha,
        "decidable": wins + losses >= min_untied(alpha),
    }


def margin(held):
    """How far a take may move from its corpus before the guard counts it:
    `SMALL_EFFECT` of the spread that corpus's held-out references' own FADs show."""
    return SMALL_EFFECT * stdev(held)


def grouped(pairs):
    """Each group's pairs, then every pair as "all": the changed ones, and how
    many were the same on both sides, which the judge doesn't score."""
    groups = {name: [p for p in pairs if p["group"] == name] for name in sorted({p["group"] for p in pairs})}
    groups["all"] = pairs
    return {
        group: {
            "changed": [p for p in members if not p["same"]],
            "same": sum(p["same"] for p in members),
        }
        for group, members in groups.items()
    }


def judged(pairs, held, replaced):
    """The verdict on `pairs`, each a dict of its `group`, its `style`,
    whether it is the `same` to the judge (`ab_judge.unmoved`), and otherwise
    its `gain`, its fall in per-song FAD to its style's corpus; `held` each
    style's held-out references' FADs; `replaced` whether cand plays takes in
    place of base's (`validate_batch.replaced`). A pair is read in its own
    style's units, since each style is judged against its own corpus.

    Each group with a changed pair gets the `guard`'s sign test, at ALPHA
    split Bonferroni over every such group: its gains past its style's
    `margin`, a test of the median against it as the sign test takes one. A
    significant one is a REGRESSION. A group with none is UNCHANGED. The
    pooled "all" group is tested alike but gates nothing, since it repeats
    the groups' pairs. The gains' own test, with no margin, is kept as `fad_test`,
    and the gating groups it significantly favours base in that the guard
    doesn't fail are the `dissent`, which the verdict names but doesn't fail
    on.

    A batch whose takes were `replaced` is REPLACED unless a group's pairs
    regress, since no pair shows that change, however the pairs left read."""
    groups = grouped(pairs)
    gating = [g for g in groups if g != "all"]
    tests = sum(bool(groups[g]["changed"]) for g in gating)
    alpha = ALPHA / tests if tests else ALPHA
    # only the styles a changed pair plays have held-out FADs: no other
    # loaded its corpus
    within = {style: margin(fads) for style, fads in held.items()}
    for group in groups.values():
        if not group["changed"]:
            group["verdict"] = "UNCHANGED"
            continue
        changed = group["changed"]
        group["fad_test"] = sign_test([p["gain"] for p in changed], alpha)
        guard = group["guard"] = sign_test([p["gain"] + within[p["style"]] for p in changed], alpha)
        group["verdict"] = (
            "REGRESSION" if guard["significant"] else "INSUFFICIENT" if not guard["decidable"] else "PASS"
        )
    verdicts = {groups[g]["verdict"] for g in gating} | ({"REPLACED"} if replaced else set())
    dissent = [
        g for g in gating if groups[g]["verdict"] in ("PASS", "INSUFFICIENT") and groups[g]["fad_test"]["significant"]
    ]
    return {
        "alpha": alpha,
        "min_untied": min_untied(alpha),
        "margin": within,
        "groups": groups,
        "dissent": dissent,
        "overall": next((r for r in RANKS if r in verdicts), "UNCHANGED"),
    }


def exit_message(result):
    """Why the batch fails, so the script exits non-zero, or None when it
    passes or changed nothing."""
    return {
        "REGRESSION": "cand scores worse than base",
        "REPLACED": "cand plays takes in place of base's, which no pair compares",
        "INSUFFICIENT": f"a group has fewer than {result['min_untied']} untied pairs in its guard's test,"
        f" too few to ever reject at {result['alpha']:.4g}",
    }.get(result["overall"])
