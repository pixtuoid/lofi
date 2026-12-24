"""Pairs an A/B batch's takes before the judge reads them, in the standard
library alone, so every tool that pairs a batch's takes pairs them here:
`ab_judge.py`, and `ab_listen.py`'s sittings."""

import re
import sys
from collections import namedtuple

sys.dont_write_bytecode = True

# lofi_audition's unshuffled names, gen_<group>_<tier, sweep start or solo
# lane>_<style>_<seed or written song>.wav: a --shuffle run draws its own
# take_XX order, so equal names there would pair two takes
NAME = re.compile(r"gen_(?P<group>[a-z]+)_(?P<mix>[a-z]+)_(?P<style>[a-z]+)_(\d+|[a-z][a-z0-9-]*)\.wav")


def take_of(name):
    """The take a judge's record names for the wav `name`."""
    return name.removesuffix(".wav")


# a valid batch's take names, each sorted: on both sides, then on cand's or
# base's alone, as a run of seeds that changed length leaves them, or takes
# that were `replaced`; then the pairs whose sides differ, which a judge scores
# and a listener hears, since a byte-identical pair can only tie
Takes = namedtuple("Takes", "paired new gone differ")


class Invalid(Exception):
    pass


def validate(batch):
    """The batch's `Takes`; raises `Invalid` on anything else. Each side's
    COMMIT, which the judge's record reads, is no take."""
    names = {}
    for side in ("base", "cand"):
        d = batch / side
        if not d.is_dir():
            raise Invalid(f"{side}/ is not a directory")
        entries = {p.name for p in d.iterdir()} - {"COMMIT"}
        for name in sorted(entries):
            if not NAME.fullmatch(name):
                raise Invalid(f"{side}/{name} is not a lofi_audition take")
        names[side] = entries
    base, cand = names["base"], names["cand"]
    paired = sorted(base & cand)
    if not paired:
        raise Invalid("no take on both sides")
    return Takes(
        paired,
        sorted(cand - base),
        sorted(base - cand),
        [n for n in paired if (batch / "base" / n).read_bytes() != (batch / "cand" / n).read_bytes()],
    )


def replaced(takes):
    """Whether cand plays `takes` in place of base's, which no pair compares:
    each side holds some the other lacks, past those a change of length leaves.
    A group's mix is played over a run of seeds that a pool's weights lengthen
    or shorten (`tools/src/batch.rs`'s `floor_seeds`), so one that still pairs
    and only gained takes, or only lost some, replaced none."""

    def mixes(names):
        return {NAME.fullmatch(n).group("group", "mix") for n in names}

    new, gone = mixes(takes.new), mixes(takes.gone)
    resized = mixes(takes.paired) & (new ^ gone)
    return bool(new - resized and gone - resized)
