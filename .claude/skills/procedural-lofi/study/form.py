"""How a track is laid out in time: how long it plays, how much of it its kit
and its bass play in, and when the kit enters.

  form.py DIR PREFIX

DIR holds `split.py`'s index, and PREFIX picks the stems, as `analyze.py`'s
do. It runs in the judge's venv, and writes DIR's form.json: numbers, each
beside the ID of the split its stems came from. The reading itself is in the
standard library, so `test_form.py` runs it without the venv.
"""

import json
import sys
from pathlib import Path
from statistics import fmean, quantiles

sys.path.insert(0, str(Path(__file__).resolve().parent))
from grid import has_kit
from stemsplit import indexed, picked, powers

STEP_S = 0.5
# a bar at 60 BPM, so at any faster tempo a kit that strikes once a bar plays
# through it. The width and the depth were set against the forms our own takes
# were written with, as the commit that set them records
WINDOW_S = 4.0
PLAYS_DB = -15
# what a level is read against: a stem's loud tenth, and the mix's loud
# twentieth for the level under which nothing sounds, which says where the
# track starts and ends and that a stem has no part in it
LOUD_TENTH, LOUD_TWENTIETH = 10, 20
SOUNDS_DB = -40


def under(levels, parts, db):
    """The power `db` from where the loudest of `parts` equal parts of
    `levels` starts."""
    return quantiles(levels, n=parts, method="inclusive")[-1] * 10 ** (db / 10)


def plays(levels, silence):
    """Whether a stem plays at each step of its `levels`, each the power of
    `STEP_S` of it: its mean over the `WINDOW_S` around the step, or the first
    or last of the track, is near its loud ones' and over `silence`, which a
    stem with no part in the track stays under."""
    width = round(WINDOW_S / STEP_S)
    last = max(len(levels) - width, 0)
    around = [fmean(levels[(at := min(max(i - width // 2, 0), last)) : at + width]) for i in range(len(levels))]
    floor = max(under(around, LOUD_TENTH, PLAYS_DB), silence)
    return [level > floor for level in around]


def laid_out(levels, kit):
    """A track's form from its stems' `levels`, each stem's as `plays` reads
    them; without a `kit`, none to place."""
    mix = [sum(step) for step in zip(*levels.values())]
    silence = under(mix, LOUD_TWENTIETH, SOUNDS_DB)
    sounding = [i for i, level in enumerate(mix) if level > silence]
    start, end = sounding[0], sounding[-1] + 1
    drums, bass = (plays(levels[name][start:end], silence) for name in ("drums", "bass"))
    return {
        "length_s": (end - start) * STEP_S,
        "kit_pct": 100 * fmean(drums) if kit else None,
        "kit_enters_s": drums.index(True) * STEP_S if kit else None,
        "bass_pct": 100 * fmean(bass),
    }


def levels_of(path):
    """The power of each `STEP_S` of the stem at `path`, heard as a mono."""
    import soundfile as sf

    x, sr = sf.read(path, dtype="float32", always_2d=True)
    step = round(STEP_S * sr)
    steps = len(x) // step
    return (x[: steps * step].mean(axis=1).reshape(steps, step) ** 2).mean(axis=1).tolist()


def one(root, split_id):
    held = powers(root)
    levels = {name: levels_of(root / f"{name}.flac") for name in held}
    return {**laid_out(levels, has_kit(held)), "split_id": split_id}


def main(directory, prefix):
    split_id, stems = indexed(directory)
    rows = {key: one(stems[key], split_id) for key in picked(stems, prefix)}
    (directory / "form.json").write_text(json.dumps(rows, indent=0) + "\n")
    print(len(rows), "read")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), sys.argv[2])
