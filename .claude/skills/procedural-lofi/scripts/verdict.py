"""The gate `ab_judge.py`'s scores pass through, in the standard library alone
so `test_verdict.py` runs it without the judges' venv."""

from itertools import count
from math import comb
from statistics import stdev

# the verdict's significance over every test it gates on (opinion)
ALPHA = 0.05

# the genre guard, the one judge: nearness to a take's style's corpus by
# per-song FAD
GUARD = "fad"
JUDGES = (GUARD,)
# what each group gates on
GATES = ("guard",)

# the guard's margin, in the held-out references' standard deviation: Cohen's
# "small" effect, `0.2 <= d < 0.5 - Small` (`interpret_cohens_d`'s "cohen1988"
# rules, https://www.rdocumentation.org/packages/effectsize/versions/0.7.0/topics/interpret_cohens_d),
# so a move the corpus's own spread dwarfs leaves no genre (opinion)
SMALL_EFFECT = 0.2

# the styles a take plays, each read against its own corpus:
# `examples/common/batch.rs`'s `STYLES`
STYLES = ("hiphop", "sleep")
# the groups the judge batch holds, a take's first name: a group of each
# style's own takes, then one of each of batch.rs's `JUDGE_SWEEPS`, which may
# hold several styles' takes
GROUPS = STYLES + ("twilight", "rain")

# from worst: a group's verdict, and the batch's
RANKS = ("REGRESSION", "INSUFFICIENT", "PASS", "UNCHANGED")
# the verdicts that fail a batch
FAILING = RANKS[:2]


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
MIN_UNTIED = min_untied(ALPHA / (len(GATES) * len(GROUPS)))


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
    many were byte-identical, which no judge scores."""
    groups = {name: [p for p in pairs if p["group"] == name] for name in sorted({p["group"] for p in pairs})}
    groups["all"] = pairs
    return {
        group: {
            "changed": [p for p in members if not p["identical"]],
            "identical": sum(p["identical"] for p in members),
        }
        for group, members in groups.items()
    }


def judged(pairs, held):
    """The verdict on `pairs`, each a dict of its `group`, its `style`,
    whether it is `identical`, and otherwise its `gains` on each judge; `held`
    each style's held-out references' FADs. A pair is read in its own style's
    units, since each style is judged against its own corpus.

    Each group with a changed pair gets a sign test on each of `GATES`, at
    ALPHA split Bonferroni over every such test: the guard's FAD gains past
    its style's `margin`, a test of the median against it as the sign test
    takes one. A significant one is a REGRESSION. A group with none is
    UNCHANGED. The pooled "all" group is tested alike but gates nothing,
    since it repeats the groups' pairs. Each judge's own test, with no
    margin, is kept, and the judges that significantly favour base on theirs
    in a gating group no gate fails are its `dissent`, which the verdict names
    but doesn't fail on."""
    groups = grouped(pairs)
    gating = [g for g in groups if g != "all"]
    tests = len(GATES) * sum(bool(groups[g]["changed"]) for g in gating)
    alpha = ALPHA / tests if tests else ALPHA
    # only the styles a changed pair plays have held-out FADs: no other
    # loaded its corpus
    within = {style: margin(fads) for style, fads in held.items()}
    for group in groups.values():
        if not group["changed"]:
            group["verdict"] = "UNCHANGED"
            continue
        changed = group["changed"]
        group["judges"] = {j: sign_test([p["gains"][j] for p in changed if j in p["gains"]], alpha) for j in JUDGES}
        gains = {"guard": [p["gains"][GUARD] + within[p["style"]] for p in changed]}
        group["tests"] = {g: sign_test(gains[g], alpha) for g in GATES}
        group["verdict"] = (
            "REGRESSION"
            if any(t["significant"] for t in group["tests"].values())
            else "INSUFFICIENT"
            if not all(t["decidable"] for t in group["tests"].values())
            else "PASS"
        )
    verdicts = {groups[g]["verdict"] for g in gating}
    dissent = {
        g: against
        for g in gating
        if groups[g]["verdict"] != "REGRESSION"
        and (against := [j for j, t in groups[g].get("judges", {}).items() if t["significant"]])
    }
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
        "INSUFFICIENT": f"a group has fewer than {result['min_untied']} untied pairs in some test,"
        f" too few to ever reject at {result['alpha']:.4g}",
    }.get(result["overall"])
