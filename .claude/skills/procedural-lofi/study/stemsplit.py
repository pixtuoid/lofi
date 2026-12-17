"""How `stems.py` splits a take into stems, where the Volume keeps them, and
what `stemfad.py` keeps of them, in the standard library alone so every reader
of the stems, and the study's tests, name the same split."""

import hashlib
import json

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
GPU = "T4"
SPLIT = {"model": MODEL, "shifts": SHIFTS, "overlap": OVERLAP, "packages": PACKAGES, "gpu": GPU}
# a measure records the ID its stems came from
ID = hashlib.sha256(json.dumps(SPLIT, sort_keys=True).encode()).hexdigest()
# the Volume keeps a split's stems under its ID, as `modal_judge.py` keeps a
# verdict under the key of what decided it: a checkout reads only stems split
# its own way, whatever another one splits
STEMS_DIR = f"stems/{ID}"
# a take's stems under its bytes' sha256, so a take that renders as it did at
# another commit reads the stems it already has instead of taking a GPU again
TAKES_DIR = f"takes/{ID}"


def to_split(takes, held):
    """The takes to split, `takes` mapping a take's key to its bytes' sha256:
    one for each sha256 `held` lacks, keyed by it."""
    return {digest: key for key, digest in sorted(takes.items()) if digest not in held}


def to_keep(frames, prefix):
    """The embeddings `frames`, by track and stem, of the tracks whose keys
    start with `prefix`, keyed `KEY/STEM`, as one file holds them."""
    return {f"{key}/{stem}": rows for key, stems in frames.items() if key.startswith(prefix) for stem, rows in stems.items()}


def kept(stored, keys):
    """`to_keep`'s `stored` back by track and stem, the tracks `keys` lists."""
    frames = {}
    for name, rows in stored.items():
        key, stem = name.rsplit("/", 1)
        if key in keys:
            frames.setdefault(key, {})[stem] = rows
    return frames
