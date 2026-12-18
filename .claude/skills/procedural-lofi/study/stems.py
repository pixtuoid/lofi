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
import sys
from pathlib import Path

import modal
from stemsplit import GPU, PACKAGES, PYTHON, REFS_VERSION, REFS_VOLUME, STEMS_DIR, TAKES_DIR, VOLUME, VOLUME_VERSION, link_takes, to_split

REFS, STUDY = "/refs", "/study"
# `judge_local.py`'s SHARDS, for its reason: a job this GPU-bound queues past it
CONCURRENT = 8
TIMEOUT_S = 1800
CPU = 4.0
MEMORY_MIB = 16384

image = (
    modal.Image.debian_slim(python_version=PYTHON)
    .apt_install("ffmpeg", "libsndfile1")
    .pip_install(*PACKAGES)
    # torch.use_deterministic_algorithms's requirement for cuBLAS
    # (https://pytorch.org/docs/2.0/generated/torch.use_deterministic_algorithms.html)
    .env({"TORCH_HOME": f"{STUDY}/torch", "CUBLAS_WORKSPACE_CONFIG": ":4096:8"})
    # Modal 1.0 mounts the App's own module alone
    # (https://modal.com/docs/guide/modal-1-0-migration)
    .add_local_python_source("stemsplit", "separate")
)
app = modal.App("lofi-study", image=image)
refs = modal.Volume.from_name(REFS_VOLUME, version=REFS_VERSION)
study = modal.Volume.from_name(VOLUME, version=VOLUME_VERSION, create_if_missing=True)


@app.function(
    gpu=GPU, cpu=CPU, memory=MEMORY_MIB, timeout=TIMEOUT_S, max_containers=CONCURRENT,
    volumes={REFS: refs.with_mount_options(read_only=True), STUDY: study},
)
def split_one(job):
    import soundfile as sf
    import torch
    from separate import loaded, separated, written

    dest, source = job
    out = Path(STUDY) / dest
    if (out / "done").exists():
        return {"skipped": True}
    # the algorithm that cuDNN, or another CUDA op, runs "may be
    # nondeterministic" otherwise, so one take's stems would be too; an op with
    # no deterministic implementation raises
    # (https://pytorch.org/docs/2.0/notes/randomness.html)
    torch.use_deterministic_algorithms(True)
    model = loaded("cuda")
    data, rate = sf.read(source, dtype="float32", always_2d=True)
    powers = written(out, separated(model, data, rate, "cuda"), model.samplerate)
    study.commit()
    return {"powers": powers}


@app.function(timeout=TIMEOUT_S, volumes={STUDY: study})
def link(takes):
    """`stemsplit.link_takes` on the Volume."""
    link_takes(Path(STUDY), takes)
    study.commit()


def report(jobs):
    """Splits each of `jobs`, a track's name mapped to its split's job."""
    results = list(split_one.map(jobs.values(), return_exceptions=True))
    good = [r for r in results if isinstance(r, dict)]
    print(f"{len(good)} of {len(jobs)} split")
    for name, r in zip(jobs, results):
        if not isinstance(r, dict):
            print("failed:", name, type(r).__name__)
    # a card over what survived would read like one over every take
    if len(good) != len(jobs):
        sys.exit(f"stems.py: {len(jobs) - len(good)} of {len(jobs)} failed")


@app.local_entrypoint()
def split(corpus: str, limit: int = 0):
    manifest = json.loads(b"".join(refs.read_file(f"/{corpus}/manifest.json")))["tracks"]
    tracks = manifest[:limit] if limit else manifest
    report({f"{corpus}-{i:03d}": (f"{STEMS_DIR}/{corpus}-{i:03d}", f"{REFS}/{corpus}/audio/{t['file']}") for i, t in enumerate(tracks)})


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
    report({key: (f"{TAKES_DIR}/{digest}", f"{STUDY}/takes-in/{digest}.wav") for digest, key in todo.items()})
    link.remote(digests)
    print(f"{len(digests) - len(todo)} of {len(digests)} takes' bytes were split before")
