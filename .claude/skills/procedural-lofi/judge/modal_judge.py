"""The study's Modal image and Volumes: the judge's environment, the model
cache `stemfad.py`'s embedding mounts, and each style's reference corpus,
which `upload_refs` fills.

Usage, with modal-requirements.txt's client and a configured token:
  modal run modal_judge.py::upload_refs --refs-dir REFS --corpus STYLE
                                          STYLE's corpus, from REFS to the
                                          Volume's /STYLE

REFS holds each style's private corpus: its manifest's names and its audio
never leave Modal in anything this prints or returns, which names a reference
by its style and manifest index.
"""

import json
import re
import sys
from pathlib import Path

import modal

# where the image keeps ab_judge.py and the scripts it imports, and this
# directory beside them, where ab_judge finds judge_local
REMOTE_SCRIPTS, REMOTE_JUDGE = "/root/scripts", "/root/judge"
HERE = Path(__file__).resolve().parent
SCRIPTS = HERE.parent / "scripts" if modal.is_local() else Path(REMOTE_SCRIPTS)
JUDGE = HERE if modal.is_local() else Path(REMOTE_JUDGE)
MODELS, REFS = "/models", "/refs"
sys.path.insert(0, str(JUDGE))
from judge_local import JUDGE_VOLUME_VERSION, MODELS_VOLUME, REFS_VOLUME, replaced, sha256

# the uv the image runs, which modal-requirements.in pins where Dependabot
# moves it
UV_VERSION = re.search(r"^uv==(\S+)", (JUDGE / "modal-requirements.txt").read_text(), re.M)[1]
# the lock, baked in where uv reads it a second time as the build constraints:
# encodec, wget and progressbar publish only an sdist
# (https://pypi.org/pypi/encodec/0.1.1/json and wget's and progressbar's), and
# uv's `--require-build-hashes`, a preview feature, "only applies to build
# dependencies" (https://docs.astral.sh/uv/pip/compile/,
# /uv/concepts/preview/): under `--require-hashes` alone, uv 0.13.0 built
# them with the newest setuptools, unpinned
LOCK = HERE / "judge-requirements.txt"
REMOTE_LOCK = "/root/judge-requirements.txt"

image = (
    modal.Image.debian_slim(python_version="3.12")
    .add_local_file(LOCK, REMOTE_LOCK, copy=True)
    .uv_pip_install(
        requirements=[str(LOCK)],
        extra_options=f"--require-hashes --build-constraints {REMOTE_LOCK} --require-build-hashes",
        uv_version=UV_VERSION,
    )
    .env({"HF_HOME": MODELS})
    .add_local_dir(SCRIPTS, REMOTE_SCRIPTS, ignore=["**/__pycache__"])
    .add_local_dir(JUDGE, REMOTE_JUDGE, ignore=["**/__pycache__"])
)
# the judge's container, sized for its cache build and its batches, which the
# commit that set them records; `stemfad.py`'s embedding takes it too
CPU = 2.0
MEMORY_MIB = 12288

app = modal.App("lofi-judge", image=image)
models = modal.Volume.from_name(MODELS_VOLUME, version=JUDGE_VOLUME_VERSION, create_if_missing=True)
refs = modal.Volume.from_name(REFS_VOLUME, version=JUDGE_VOLUME_VERSION, create_if_missing=True)


@app.local_entrypoint()
def upload_refs(refs_dir: str, corpus: str):
    """Uploads from `refs_dir` every reference of `corpus`, once its sha256
    matches the manifest, then the manifest, last: the study never reads a
    manifest whose audio isn't there, and never over another selection of
    `corpus` (`judge_local.replaced`)."""
    local = Path(refs_dir)
    try:
        held = b"".join(refs.read_file(f"/{corpus}/manifest.json"))
    except FileNotFoundError:
        held = None
    refusal = replaced(corpus, held, (local / "manifest.json").read_bytes())
    if refusal:
        raise SystemExit(refusal)
    manifest = json.loads((local / "manifest.json").read_text())["tracks"]
    with refs.batch_upload(force=True) as upload:
        for i, t in enumerate(manifest):
            path = local / "audio" / t["file"]
            if sha256(path.read_bytes()) != t["sha256"]:
                raise SystemExit(f"reference {i} doesn't match its manifest sha256 here")
            upload.put_file(str(path), f"/{corpus}/audio/{t['file']}")
    with refs.batch_upload(force=True) as upload:
        upload.put_file(str(local / "manifest.json"), f"/{corpus}/manifest.json")
    print(f"uploaded {corpus}'s {len(manifest)} references and its manifest")
