"""How a stem is heard and set against a style's references: per-song FAD over
ab_judge's CLAP embedding, which `stemfad.py` runs on Modal and `localfad.py`
on this machine, so one change to how a stem is measured reaches both. It
imports the standard library and `grid` alone, so its tests run without a
venv."""

from statistics import median

from grid import has_kit

STEMS = ("drums", "bass", "other")
# the middle of a track, where every stem plays, for a fraction of the whole
# track's embedding cost
MIDDLE_S = 60
LEVEL_LUFS = -23.0
HOLDOUT_EVERY = 9
COV_FLOOR = 1e-6


def middle(x, sr):
    """The middle `MIDDLE_S` of `x`, frames first at `sr`, or all of a shorter
    `x`."""
    mid, half = len(x) // 2, MIDDLE_S * sr // 2
    return x[max(mid - half, 0) : mid + half]


def embedding(model, ab_judge, x, sr):
    """The CLAP frames of the middle `MIDDLE_S` of `x`, a stem at `sr`, mono
    and resampled as `ab_judge.Fad.embed` hears a take, but at the fixed
    `LEVEL_LUFS`, not a run's shared level; None for a silent stem."""
    import numpy as np
    import torch
    import torchaudio

    x = middle(x, sr)
    lufs = ab_judge.mono_lufs(x, sr)
    if not np.isfinite(lufs):
        return None
    leveled = ab_judge.mono(x).astype(np.float64) * 10 ** ((LEVEL_LUFS - lufs) / 20)
    wav = torch.from_numpy(leveled.astype(np.float32))[None]
    wav = torchaudio.transforms.Resample(sr, model.sr, **ab_judge.RESAMPLE)(wav)[0]
    return model.get_embedding(wav.numpy()).astype(np.float32).tolist()


def heard(model, ab_judge, read):
    """A track's CLAP frames by stem, `read(name)` giving stem `name`'s audio
    and rate; a silent stem holds none."""
    frames = {}
    for name in STEMS:
        rows = embedding(model, ab_judge, *read(name))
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


def references(keys, refs_prefix):
    """The keys of `keys` that are references, `refs_prefix`'s."""
    found = [k for k in keys if k.startswith(refs_prefix)]
    if not found:
        raise ValueError(f"no stems of this split start with {refs_prefix!r}: targets.sh splits them")
    return found


def unembedded(frames, keys):
    """The tracks of `keys` that `frames` holds no embeddings of, a track left
    with no stem among them."""
    return [k for k in keys if not frames.get(k)]


def held_out(keys):
    """The references `keys` split into the held-out tracks, which say what a
    real track scores, and the rest, whose frames the distances read
    against."""
    keys = sorted(keys)
    held = keys[::HOLDOUT_EVERY]
    return held, [k for k in keys if k not in held]


def frechet(known):
    """The Fréchet distance from the statistics of `known`, the training
    references' frames, to a track's frames: fadtk's `score_individual`
    quantity, with `COV_FLOOR` on the covariances every time, where fadtk adds
    its own only when the product is singular
    (https://github.com/microsoft/fadtk/blob/6f815282007288a7165d037a95dacd6d783b6f32/fadtk/fad.py#L94-L99,
    the commit of fadtk 1.1.0, which `judge-requirements.in` pins). fadtk
    isn't called:
    `stemfad.py::run`'s entrypoint holds numpy and scipy alone (`score.sh`'s
    `modal_run`)."""
    import numpy as np
    from scipy import linalg

    def stats(rows):
        return rows.mean(axis=0), np.cov(rows, rowvar=False)

    mu1, cov1 = stats(np.concatenate([np.array(rows) for rows in known]))

    def distance(rows):
        mu2, cov2 = stats(np.array(rows))
        floor = np.eye(cov1.shape[0]) * COV_FLOOR
        mean = linalg.sqrtm((cov1 + floor) @ (cov2 + floor))
        return float(((mu1 - mu2) ** 2).sum() + np.trace(cov1 + cov2 - 2 * mean.real))

    return distance


def distances(frames, refs_prefix, prefix, against=frechet):
    """Each held-out reference's and take's distance, stem by stem, from the
    training references', `frames` holding each track's frames by stem; and,
    by stem, the median and count of the held-out tracks' and of the takes
    `prefix` picks, or None for a stem no training reference holds."""
    held, train = held_out(references(frames, refs_prefix))
    by_track, report = {}, {}
    for name in STEMS:
        known = [frames[k][name] for k in train if name in frames[k]]
        if not known:
            report[name] = None
            continue
        distance = against(known)
        rows = {k: distance(frames[k][name]) for k in frames if k not in train and name in frames[k]}
        for key, value in rows.items():
            by_track.setdefault(key, {})[name] = value
        groups = {"held": [v for k, v in rows.items() if k in held], "takes": [v for k, v in rows.items() if prefix and k.startswith(prefix)]}
        report[name] = {g: (round(median(v), 3), len(v)) for g, v in groups.items() if v}
    return by_track, report


def takes_of(by_track, prefix):
    """The rows of `by_track` for the takes `prefix` picks; the held-out
    references' rows, which say what a real track scores, are left out."""
    return {k: row for k, row in by_track.items() if prefix and k.startswith(prefix)}


def printed(report):
    """`report`, as `distances` gives it, a line a stem."""
    for name, groups in report.items():
        print(name, "no reference holds it" if groups is None else groups)
