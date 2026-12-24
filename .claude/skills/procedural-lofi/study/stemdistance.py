"""How a stem is heard and set against a style's references: per-song FAD over
the judge's hearing (scripts/hearing.py), which `stemfad.py` runs. It imports
the standard library alone, so its tests run without a venv."""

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
    gives a track's distance from the frames `known`."""
    by_track = {}
    for name in STEMS:
        known = {ref: frames[ref][name] for ref in refs if name in frames[ref]}
        for key in takes or refs:
            if name in frames[key]:
                distance = against([rows for ref, rows in known.items() if ref != key])
                by_track.setdefault(key, {})[name] = distance(frames[key][name])
    return by_track
