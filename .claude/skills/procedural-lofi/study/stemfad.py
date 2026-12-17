"""Which stem sits furthest from a style's Lofi Girl playlist: per-song FAD
over ab_judge's CLAP embedding, one stem at a time, each take's stem against
the style's references'.

  modal run stemfad.py::run --corpus STYLE --out DIR [--prefix take-NAME_]

Held-out references say what a real track scores, stem by stem, so a take's
distance reads against that and not against a number on its own. A track
without a kit (`grid.has_kit`) has no drums to measure, in the references'
statistics or as a distance. What comes home is distances, the held-out
references' and the takes PREFIX picks, each track's beside the ID of the
split its stems came from; the stems stay on the Volume. The references'
embeddings stay there too, so a card embeds only its takes.
"""

import hashlib
import io
import json
import sys
from pathlib import Path

import modal

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "judge") if modal.is_local() else "/root/judge")
from judge_local import SHARDS, dealt
from modal_judge import CPU, MEMORY_MIB, MODELS, REMOTE_SCRIPTS, image, models, refs
from embedded import flattened, nested
from stemsplit import ID, STEMS_DIR, VOLUME, VOLUME_VERSION

STUDY = "/study"
STEMS = ("drums", "bass", "other")
# the middle of a track, where every stem plays, for a fraction of the whole
# track's embedding cost
MIDDLE_S = 60
LEVEL_LUFS = -23.0
HOLDOUT_EVERY = 9
TIMEOUT_S = 1800
COV_FLOOR = 1e-6

# Modal 1.0 mounts the App's own module alone
# (https://modal.com/docs/guide/modal-1-0-migration)
app = modal.App("lofi-study-stemfad", image=image.add_local_python_source("stemsplit", "embedded"))
study = modal.Volume.from_name(VOLUME, version=VOLUME_VERSION)
# the references' embeddings under the key of what decided them, as
# `ab_judge.stats_file` keeps a corpus's FAD statistics
EMBEDDED_DIR = "stemfad"


@app.function(timeout=TIMEOUT_S)
def embedded_file(manifest_sha):
    """Where the references of the corpus whose manifest hashes to
    `manifest_sha` keep their embeddings, keyed by the split (`stemsplit.ID`),
    the judge image's environment (`ab_judge.key`), and the bytes of this file,
    `ab_judge.py` and `embedded.py`, which decide how a stem is heard, embedded
    and stored: `ab_judge`'s mono, loudness and model make the takes'
    embeddings too."""
    sys.path.insert(0, REMOTE_SCRIPTS)
    import ab_judge
    import embedded

    code = hashlib.sha256(b"".join(Path(f).read_bytes() for f in (__file__, ab_judge.__file__, embedded.__file__))).hexdigest()
    built = ab_judge.key(ID, code)
    return f"/{EMBEDDED_DIR}/{manifest_sha}-{built}.npz"


@app.function(
    gpu="T4", cpu=CPU, memory=MEMORY_MIB, timeout=TIMEOUT_S, max_containers=SHARDS,
    volumes={MODELS: models.with_mount_options(read_only=True), STUDY: study.with_mount_options(read_only=True)},
)
def embed(keys):
    import os

    import numpy as np
    import soundfile as sf
    import torch
    import torchaudio

    os.environ["HF_HUB_OFFLINE"] = "1"
    sys.path.insert(0, REMOTE_SCRIPTS)
    import ab_judge

    model = ab_judge.clap()
    out = {}
    for key in keys:
        frames = {}
        for name in STEMS:
            x, sr = sf.read(Path(STUDY) / STEMS_DIR / key / f"{name}.flac", dtype="float32")
            mid = x.shape[0] // 2
            half = MIDDLE_S * sr // 2
            x = x[max(mid - half, 0) : mid + half]
            lufs = ab_judge.mono_lufs(x, sr)
            if not np.isfinite(lufs):
                continue
            heard = ab_judge.mono(x).astype(np.float64) * 10 ** ((LEVEL_LUFS - lufs) / 20)
            wav = torch.from_numpy(heard.astype(np.float32))[None]
            wav = torchaudio.transforms.Resample(sr, model.sr, **ab_judge.RESAMPLE)(wav)[0]
            frames[name] = model.get_embedding(wav.numpy()).astype(np.float32).tolist()
        out[key] = frames
    return out


@app.local_entrypoint()
def run(corpus: str, out: str, prefix: str = ""):
    import numpy as np
    from scipy import linalg

    refs_prefix = f"{corpus}-"
    keys = sorted(e.path.rsplit("/", 1)[1] for e in study.listdir(f"/{STEMS_DIR}"))
    keys = [k for k in keys if k.startswith(refs_prefix) or (prefix and k.startswith(prefix))]
    from grid import has_kit

    kept_file = embedded_file.remote(hashlib.sha256(b"".join(refs.read_file(f"/{corpus}/manifest.json"))).hexdigest())
    try:
        with np.load(io.BytesIO(b"".join(study.read_file(kept_file)))) as stored:
            frames = nested({name: stored[name].tolist() for name in stored.files}, keys)
    except FileNotFoundError:
        frames = {}
    todo = [k for k in keys if k not in frames]
    for part in embed.map(dealt(todo)):
        frames.update(part)
    embedded = [k for k in todo if k.startswith(refs_prefix)]
    print(f"{len(embedded)} references embedded, {len(keys) - len(todo)} kept")
    if embedded:
        saved = io.BytesIO()
        np.savez(saved, **{name: np.array(rows, dtype=np.float32) for name, rows in flattened(frames, refs_prefix).items()})
        saved.seek(0)
        with study.batch_upload(force=True) as upload:
            upload.put_file(saved, kept_file)
    for key in frames:
        if not has_kit(json.loads(b"".join(study.read_file(f"/{STEMS_DIR}/{key}/done")))):
            frames[key].pop("drums", None)
    references = sorted(k for k in frames if k.startswith(refs_prefix))
    if not references:
        raise SystemExit(f"stemfad.py: no stems of this split start with {refs_prefix!r}: targets.sh splits them")
    held = references[::HOLDOUT_EVERY]
    train = [k for k in references if k not in held]

    def stats(rows):
        return rows.mean(axis=0), np.cov(rows, rowvar=False)

    def distance(a, b):
        (mu1, cov1), (mu2, cov2) = a, b
        mean = linalg.sqrtm((cov1 + np.eye(cov1.shape[0]) * COV_FLOOR) @ (cov2 + np.eye(cov2.shape[0]) * COV_FLOOR))
        return float(((mu1 - mu2) ** 2).sum() + np.trace(cov1 + cov2 - 2 * mean.real))

    by_track = {}
    for name in STEMS:
        known = [np.array(frames[k][name]) for k in train if name in frames[k]]
        if not known:
            print(name, "no reference holds it")
            continue
        target = stats(np.concatenate(known))
        rows = {k: distance(target, stats(np.array(frames[k][name]))) for k in frames if k not in train and name in frames[k]}
        for key, value in rows.items():
            by_track.setdefault(key, {"split_id": ID})[name] = value
        groups = {"held": [v for k, v in rows.items() if k in held],
                  "takes": [v for k, v in rows.items() if prefix and k.startswith(prefix)]}
        print(name, {g: (round(float(np.median(v)), 3), len(v)) for g, v in groups.items() if v})
    Path(out, "stemfad.json").write_text(json.dumps(by_track, indent=0) + "\n")
