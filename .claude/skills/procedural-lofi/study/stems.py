"""Splits a style's private corpus into drums, bass, other and vocals on
Modal's GPUs, into a Volume of its own under `stemsplit.STEMS_DIR`, so what a
mix hides can be measured stem by stem.

  modal run stems.py::split --corpus STYLE [--limit N]
  modal run stems.py::split_takes --takes DIR   the control: our own takes

A reference is named by its style and its manifest index, `STYLE-NNN`, on the
Volume and in everything this prints: the corpus's names stay private. Stems
are derived from copyrighted audio: they stay on the Volume. A take is split
once for its bytes, under `stemsplit.TAKES_DIR`, and its stems linked under its
own name, `take-NAME`, which its readers select by prefix.
"""

import hashlib
import json
import os
import sys
from pathlib import Path

import modal
from stemsplit import GPU, MODEL, OVERLAP, PACKAGES, SHIFTS, STEMS_DIR, TAKES_DIR, VOLUME, VOLUME_VERSION, to_split

REFS, STUDY = "/refs", "/study"
# `judge_local.py`'s SHARDS, for its reason: a job this GPU-bound queues past it
CONCURRENT = 8
TIMEOUT_S = 1800
CPU = 4.0
MEMORY_MIB = 16384

image = (
    # the newest Python `stemsplit.PACKAGES`'s torch has wheels for
    # (https://pypi.org/pypi/torch/2.0.1/json)
    modal.Image.debian_slim(python_version="3.11")
    .apt_install("ffmpeg", "libsndfile1")
    .pip_install(*PACKAGES)
    # torch.use_deterministic_algorithms's requirement for cuBLAS
    # (https://pytorch.org/docs/2.0/generated/torch.use_deterministic_algorithms.html)
    .env({"TORCH_HOME": f"{STUDY}/torch", "CUBLAS_WORKSPACE_CONFIG": ":4096:8"})
    # Modal 1.0 mounts the App's own module alone
    # (https://modal.com/docs/guide/modal-1-0-migration)
    .add_local_python_source("stemsplit")
)
app = modal.App("lofi-study", image=image)
refs = modal.Volume.from_name("lofi-judge-refs")
study = modal.Volume.from_name(VOLUME, version=VOLUME_VERSION, create_if_missing=True)


@app.function(
    gpu=GPU, cpu=CPU, memory=MEMORY_MIB, timeout=TIMEOUT_S, max_containers=CONCURRENT,
    volumes={REFS: refs.with_mount_options(read_only=True), STUDY: study},
)
def split_one(job):
    import numpy as np
    import soundfile as sf
    import torch
    from demucs.apply import apply_model
    from demucs.audio import convert_audio
    from demucs.pretrained import get_model

    key, source = job
    out = Path(STUDY) / key
    if (out / "done").exists():
        return {"key": key, "skipped": True}
    # the algorithm that cuDNN, or another CUDA op, runs "may be
    # nondeterministic" otherwise, so one take's stems would be too; an op with
    # no deterministic implementation raises
    # (https://pytorch.org/docs/2.0/notes/randomness.html)
    torch.use_deterministic_algorithms(True)
    model = get_model(MODEL)
    model.cuda().eval()
    data, rate = sf.read(source, dtype="float32", always_2d=True)
    wav = convert_audio(torch.from_numpy(data.T), rate, model.samplerate, model.audio_channels)
    ref = wav.mean(0)
    wav = (wav - ref.mean()) / ref.std()
    with torch.no_grad():
        sources = apply_model(model, wav[None], device="cuda", shifts=SHIFTS, split=True, overlap=OVERLAP)[0]
    sources = (sources * ref.std() + ref.mean()).cpu().numpy()
    out.mkdir(parents=True, exist_ok=True)
    powers = {}
    for stem, audio in zip(model.sources, sources):
        sf.write(out / f"{stem}.flac", audio.T, model.samplerate, subtype="PCM_24")
        powers[stem] = float(np.mean(audio**2))
    (out / "done").write_text(json.dumps(powers) + "\n")
    study.commit()
    return {"key": key, "powers": powers}


@app.function(timeout=TIMEOUT_S, volumes={STUDY: study})
def link(takes):
    """Links each take's key in `takes` to the stems of its bytes' sha256."""
    for key, digest in takes.items():
        out = Path(STUDY) / STEMS_DIR / key
        out.mkdir(parents=True, exist_ok=True)
        for stem in (Path(STUDY) / TAKES_DIR / digest).iterdir():
            (out / stem.name).unlink(missing_ok=True)
            os.link(stem, out / stem.name)
    study.commit()


def report(jobs):
    results = list(split_one.map(jobs, return_exceptions=True))
    good = [r for r in results if isinstance(r, dict)]
    print(f"{len(good)} of {len(jobs)} split")
    for job, r in zip(jobs, results):
        if not isinstance(r, dict):
            print("failed:", job[0], type(r).__name__)
    # a card over what survived would read like one over every take
    if len(good) != len(jobs):
        sys.exit(f"stems.py: {len(jobs) - len(good)} of {len(jobs)} failed")


@app.local_entrypoint()
def split(corpus: str, limit: int = 0):
    manifest = json.loads(b"".join(refs.read_file(f"/{corpus}/manifest.json")))["tracks"]
    jobs = [(f"{STEMS_DIR}/{corpus}-{i:03d}", f"{REFS}/{corpus}/audio/{t['file']}") for i, t in enumerate(manifest)]
    report(jobs[:limit] if limit else jobs)


@app.local_entrypoint()
def split_takes(takes: str):
    files = {f"take-{f.stem}": f for f in sorted(Path(takes).glob("*.wav"))}
    digests = {}
    for key, f in files.items():
        with f.open("rb") as audio:
            digests[key] = hashlib.file_digest(audio, "sha256").hexdigest()
    try:
        # `done` is the last file a split writes
        held = {e.path.split("/")[-2] for e in study.listdir(f"/{TAKES_DIR}", recursive=True) if e.path.endswith("/done")}
    except modal.exception.NotFoundError:
        held = set()
    todo = to_split(digests, held)
    with study.batch_upload(force=True) as upload:
        for digest, key in todo.items():
            upload.put_file(str(files[key]), f"/takes-in/{digest}.wav")
    report([(f"{TAKES_DIR}/{digest}", f"{STUDY}/takes-in/{digest}.wav") for digest in todo])
    link.remote(digests)
    print(f"{len(digests) - len(todo)} of {len(digests)} takes' bytes were split before")
