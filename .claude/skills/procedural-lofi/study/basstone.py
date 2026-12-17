"""What the bass stem is made of, track by track: where its power sits, how its
notes hold, and how much of it is overtones you can hear on a small speaker.

  modal run basstone.py::run --prefix PREFIX --out DIR

PREFIX picks the stems, as `analyze.py`'s does.

What comes home is numbers and the ID of the split they came from; the stems
stay on the Volume.
"""

import json
from pathlib import Path

import modal
from stemsplit import ID, STEMS_DIR, VOLUME, VOLUME_VERSION

STUDY = "/study"
# as `stemfad.py`'s, so a track's rows read the same minute
MIDDLE_S = 60
FRAME = 4096
HOP = 512
CONCURRENT = 8
CPU = 2.0
MEMORY_MIB = 4096
TIMEOUT_S = 900
LOG_FLOOR = 1e-12
VOICED_DB = -30
PITCH_LO_HZ, PITCH_HI_HZ = 30, 125
OVERTONE_LO_HZ, OVERTONE_HI_HZ = 125, 2000

app = modal.App("lofi-study-basstone")
image = (
    # the newest Python Modal supports (https://modal.com/docs/reference/changelog,
    # "1.6.2"): numpy and scipy have wheels for it (https://pypi.org/pypi/numpy/json,
    # https://pypi.org/pypi/scipy/json), and nothing here pins lower
    modal.Image.debian_slim(python_version="3.15")
    .apt_install("libsndfile1")
    .pip_install("numpy", "scipy", "soundfile==0.12.1")
    # Modal 1.0 mounts the App's own module alone
    # (https://modal.com/docs/guide/modal-1-0-migration)
    .add_local_python_source("stemsplit")
)
study = modal.Volume.from_name(VOLUME, version=VOLUME_VERSION)
BANDS = ((20, 45), (45, 62), (62, 90), (90, 125), (125, 250), (250, 500), (500, 2000))


@app.function(image=image, cpu=CPU, memory=MEMORY_MIB, timeout=TIMEOUT_S, max_containers=CONCURRENT,
              volumes={STUDY: study.with_mount_options(read_only=True)})
def one(key):
    import numpy as np
    import soundfile as sf
    from scipy import signal

    x, sr = sf.read(Path(STUDY) / STEMS_DIR / key / "bass.flac", dtype="float32")
    x = x.mean(axis=1) if x.ndim > 1 else x
    mid, half = len(x) // 2, MIDDLE_S * sr // 2
    x = x[max(mid - half, 0) : mid + half]
    f, t, s = signal.stft(x, sr, nperseg=FRAME, noverlap=FRAME - HOP)
    power = np.abs(s) ** 2
    total = power.sum() or 1.0
    shares = {f"{lo}-{hi}": float(100 * power[(f >= lo) & (f < hi)].sum() / total) for lo, hi in BANDS}
    centroid = float((f[None].T * power).sum() / total)
    env = np.sqrt(np.maximum(power.sum(axis=0), LOG_FLOOR))
    db = 20 * np.log10(env / env.max())
    voiced = db > VOICED_DB
    pitch_band = (f >= PITCH_LO_HZ) & (f < PITCH_HI_HZ)
    fundamental = power[pitch_band].sum()
    overtones = power[(f >= OVERTONE_LO_HZ) & (f < OVERTONE_HI_HZ)].sum()
    return key, {
        "shares": shares, "centroid_hz": centroid, "occupancy": float(voiced.mean()),
        "overtone_db": float(10 * np.log10((overtones + LOG_FLOOR) / (fundamental + LOG_FLOOR))),
        "split_id": ID,
    }


@app.local_entrypoint()
def run(prefix: str, out: str):
    keys = sorted(k for k in (e.path.rsplit("/", 1)[1] for e in study.listdir(f"/{STEMS_DIR}")) if k.startswith(prefix))
    if not keys:
        raise SystemExit(f"basstone.py: no stems of this split start with {prefix!r}: stems.py splits them")
    rows = dict(one.map(keys))
    Path(out, "basstone.json").write_text(json.dumps(rows, indent=0) + "\n")
    print(len(rows), "read")
