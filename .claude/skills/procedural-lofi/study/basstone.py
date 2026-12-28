"""What the bass stem is made of, track by track: where its power sits, how its
notes hold, and how much of it is overtones you can hear on a small speaker.

  basstone.py DIR PREFIX

DIR holds `split.py`'s index, and PREFIX picks the stems, as `analyze.py`'s
do. It runs in the judge's venv, and writes DIR's basstone.json: numbers,
each beside the ID of the split its stems came from.
"""

import json
import sys
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy import signal

sys.path.insert(0, str(Path(__file__).resolve().parent))
from form import levels_in, silence_of
from stemdistance import middle
from stemsplit import indexed, picked

FRAME = 4096
HOP = 512
LOG_FLOOR = 1e-12
# under its loudest by this, a bass rests; so does one under the mix's silence,
# since a stem of residue alone has a loudest too
VOICED_DB = -30
PITCH_LO_HZ, PITCH_HI_HZ = 30, 125
OVERTONE_LO_HZ, OVERTONE_HI_HZ = 125, 2000
# each edge past the first midway between two notes, F1 and F♯1, B1 and C2, F2 and F♯2
BANDS = ((20, 45), (63.5, 90))


def one(root, split_id):
    x, sr = sf.read(root / "bass.flac", dtype="float32")
    x = x.mean(axis=1) if x.ndim > 1 else x
    x = middle(x, sr)
    window = signal.get_window("hann", FRAME) ** 2
    level = signal.oaconvolve(x**2, window / window.sum(), mode="same")[::HOP]
    voiced = level > max(level.max() * 10 ** (VOICED_DB / 10), silence_of(levels_in(root)))
    if not voiced.any():
        return {"shares": None, "centroid_hz": None, "occupancy": 0.0, "overtone_db": None, "split_id": split_id}
    # the whole of it at once, since a bass's notes stand as little as 2 Hz apart
    # and a short frame's bins, 1 / its seconds wide, put one's power in the next's
    # band
    f, power = signal.periodogram(x, sr)
    total = power.sum()
    shares = {f"{lo}-{hi}": float(100 * power[(f >= lo) & (f < hi)].sum() / total) for lo, hi in BANDS}
    centroid = float((f * power).sum() / total)
    pitch_band = (f >= PITCH_LO_HZ) & (f < PITCH_HI_HZ)
    fundamental = power[pitch_band].sum()
    overtones = power[(f >= OVERTONE_LO_HZ) & (f < OVERTONE_HI_HZ)].sum()
    return {
        "shares": shares, "centroid_hz": centroid, "occupancy": float(voiced.mean()),
        "overtone_db": float(10 * np.log10((overtones + LOG_FLOOR) / (fundamental + LOG_FLOOR))),
        "split_id": split_id,
    }


def main(directory, prefix):
    split_id, stems = indexed(directory)
    rows = {key: one(stems[key], split_id) for key in picked(stems, prefix)}
    (directory / "basstone.json").write_text(json.dumps(rows, indent=0) + "\n")
    print(len(rows), "read")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), sys.argv[2])
