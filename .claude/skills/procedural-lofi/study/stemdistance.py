"""How a stem is heard and set against a style's references: per-song FAD over
the judge's hearing (scripts/hearing.py), which `stemfad.py` runs. It imports
the standard library alone, so its tests run without a venv."""

from statistics import median

STEMS = ("drums", "bass", "other")
# the middle of a track, where every stem plays, for a fraction of the whole
# track's embedding cost
MIDDLE_S = 60
LEVEL_LUFS = -23.0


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
    return hearing.heard(model, x, sr, LEVEL_LUFS).tolist()


def heard(model, hearing, read):
    """A track's CLAP frames by stem, `read(name)` giving stem `name`'s audio
    and rate; a silent stem holds none."""
    frames = {}
    for name in STEMS:
        rows = embedding(model, hearing, *read(name))
        if rows is not None:
            frames[name] = rows
    return frames


def distances(frames, refs, takes, against):
    """Each take's distance, stem by stem, from all the references', or, with
    no takes, each reference's from all the others', which is what a real track
    scores: `frames` holds each track's frames by stem, and `against(known)`
    gives a track's distance from the frames `known`. And, by stem, the median
    of those distances and their count."""
    by_track, report = {}, {}
    for name in STEMS:
        known = {k: frames[k][name] for k in refs if name in frames[k]}
        if takes:
            distance = against(list(known.values()))
            rows = {k: distance(frames[k][name]) for k in takes if name in frames[k]}
        else:
            rows = {k: against([known[other] for other in known if other != k])(known[k]) for k in known}
        for key, value in rows.items():
            by_track.setdefault(key, {})[name] = value
        if rows:
            report[name] = (round(median(rows.values()), 3), len(rows))
    return by_track, report


def printed(report):
    """`report`, as `distances` gives it, a line a stem."""
    for name, (typical, count) in report.items():
        print(f"{name}: median {typical} over {count}")
