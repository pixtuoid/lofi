"""Which split makes a take's stems, on Modal (`stems.py`) or this machine
(`localsplit.py`), where the Volume keeps them and how a take's name reaches
them, in the standard library alone so every reader of the stems, and the
study's tests, name the same split."""

import hashlib
import json
import os

# Rouard et al., ICASSP 2023; "achieves a SDR of 9.00 dB on the MUSDB HQ test
# set" (https://github.com/facebookresearch/demucs)
MODEL = "htdemucs_ft"
# apply_model offsets the mix by an unseeded random draw per shift and averages
# the shifts (https://github.com/facebookresearch/demucs/blob/v4.0.1/demucs/apply.py#L206-L218):
# one shift averages nothing, so it only made two splits of one take differ,
# and a card read the draw as the sound
SHIFTS = 0
OVERLAP = 0.25
# the image's packages and GPU make the stems too: deterministic kernels give
# the same stems only on one release and platform
# (https://pytorch.org/docs/2.0/notes/randomness.html)
PACKAGES = ["torch==2.0.1", "torchaudio==2.0.2", "demucs==4.0.1", "soundfile==0.12.1", "numpy<2"]
# `PACKAGES` on this machine: torch 2.0.1 reads `packaging` from pkg_resources
# when packaging isn't installed
# (https://github.com/pytorch/pytorch/blob/v2.0.1/torch/torch_version.py#L22-L28),
# which demucs's einops reaches by comparing torch's version
# (https://github.com/arogozhnikov/einops/blob/v0.8.2/einops/_torch_specific.py#L108,
# the einops `PACKAGES` resolved to); observed: `PACKAGES` alone raised
# `ModuleNotFoundError: No module named 'pkg_resources'` there. Modal's split
# runs on `PACKAGES`, so `ID` stays its.
LOCAL_PACKAGES = [*PACKAGES, "packaging==26.4"]
# the newest Python `PACKAGES`'s torch has wheels for
# (https://pypi.org/pypi/torch/2.0.1/json)
PYTHON = "3.11"
GPU = "T4"
SPLIT = {"model": MODEL, "shifts": SHIFTS, "overlap": OVERLAP, "packages": PACKAGES, "gpu": GPU}
# a measure records the ID its stems came from
ID = hashlib.sha256(json.dumps(SPLIT, sort_keys=True).encode()).hexdigest()
# the Volume keeps a split's stems under its ID, as `modal_judge.py` keeps a
# verdict under the key of what decided it: a checkout reads only stems split
# its own way, whatever another one splits
STEMS_DIR = f"stems/{ID}"
# the Volume the study's scripts mount: v2, where "multiple paths can
# point to the same inode" (https://modal.com/docs/guide/volumes), so a take's
# name links the stems its bytes split into rather than copy them
VOLUME = "lofi-study"
VOLUME_VERSION = 2
# `judge_local`'s, which `stems.py`'s image, holding no `judge/`, can't import
REFS_VOLUME = "lofi-judge-refs"
REFS_VERSION = 2
# a take's stems under its bytes' sha256, so a take that renders as it did at
# another commit reads the stems it already has instead of taking a GPU again
TAKES_DIR = f"takes/{ID}"


def local_id(device, window_s):
    """The ID of a split on this machine's `device`, of the middle `window_s`
    of each take: never `ID`, so a card never reads such stems as Modal's."""
    local = {**SPLIT, "gpu": device, "window_s": window_s}
    return hashlib.sha256(json.dumps(local, sort_keys=True).encode()).hexdigest()


def to_split(takes, held):
    """The takes to split, `takes` mapping a take's key to its bytes' sha256:
    one for each sha256 `held` lacks, keyed by it."""
    return {digest: key for key, digest in sorted(takes.items()) if digest not in held}


def link_takes(root, takes):
    """Links each take's key in `takes` to the stems of its bytes' sha256,
    under `root`, the Volume's mount, replacing what its key held."""
    for key, digest in takes.items():
        out = root / STEMS_DIR / key
        out.mkdir(parents=True, exist_ok=True)
        for stem in (root / TAKES_DIR / digest).iterdir():
            (out / stem.name).unlink(missing_ok=True)
            os.link(stem, out / stem.name)
