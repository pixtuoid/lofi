"""How a stem is heard and set against a style's references: per-song FAD over
the judge's hearing (scripts/hearing.py), which `stemfad.py` runs. It imports
the standard library and `grid` alone, so its tests run without a venv."""

from statistics import median

from grid import has_kit

STEMS = ("drums", "bass", "other")
# the middle of a track, where every stem plays, for a fraction of the whole
# track's embedding cost
MIDDLE_S = 60
LEVEL_LUFS = -23.0
HOLDOUT_EVERY = 9


def middle(x, sr):
    """The middle `MIDDLE_S` of `x`, frames first at `sr`, or all of a shorter
    `x`."""
    mid, half = len(x) // 2, MIDDLE_S * sr // 2
    return x[max(mid - half, 0) : mid + half]


def embedding(model, hearing, x, sr):
    """The CLAP frames of the middle `MIDDLE_S` of `x`, a stem at `sr`, as
    `hearing` hears a take, but at the fixed `LEVEL_LUFS`, not a run's shared
    level; None for a silent stem."""
    import numpy as np

    x = middle(x, sr)
    if not np.isfinite(hearing.mono_lufs(x, sr)):
        return None
    return hearing.heard(model, x, sr, LEVEL_LUFS).astype(np.float32).tolist()


def heard(model, hearing, read):
    """A track's CLAP frames by stem, `read(name)` giving stem `name`'s audio
    and rate; a silent stem holds none."""
    frames = {}
    for name in STEMS:
        rows = embedding(model, hearing, *read(name))
        if rows is not None:
            frames[name] = rows
    return frames


def without_kitless_drums(frames, powers):
    """`frames`, by track, with no drums for a track whose stems' `powers(key)`
    hold no kit (`grid.has_kit`)."""
    for key, rows in frames.items():
        if not has_kit(powers(key)):
            rows.pop("drums", None)
    return frames


def held_out(keys):
    """The references `keys` split into the held-out tracks, which say what a
    real track scores, and the rest, whose frames the distances read
    against."""
    keys = sorted(keys)
    held = keys[::HOLDOUT_EVERY]
    return held, [k for k in keys if k not in held]


def distances(frames, refs, takes, against):
    """Each held-out reference's and each take's distance, stem by stem, from
    the training references', `frames` holding each track's frames by stem
    and `against(known)` giving a track's distance from the frames `known`;
    and, by stem, the median and count of the held-out references' and of
    the takes', or None for a stem no training reference holds."""
    held, train = held_out(refs)
    by_track, report = {}, {}
    for name in STEMS:
        known = [frames[k][name] for k in train if name in frames[k]]
        if not known:
            report[name] = None
            continue
        distance = against(known)
        rows = {k: distance(frames[k][name]) for k in [*held, *takes] if name in frames[k]}
        for key, value in rows.items():
            by_track.setdefault(key, {})[name] = value
        groups = {"held": [rows[k] for k in held if k in rows], "takes": [rows[k] for k in takes if k in rows]}
        report[name] = {g: (round(median(v), 3), len(v)) for g, v in groups.items() if v}
    return by_track, report


def printed(report):
    """`report`, as `distances` gives it, a line a stem."""
    for name, groups in report.items():
        print(name, "no reference holds it" if groups is None else groups)
