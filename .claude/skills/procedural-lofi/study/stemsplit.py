"""How a track's audio splits into stems and where its stems are kept, in the
standard library alone so `split.py`, every reader of the stems, and the
study's tests name the same split."""

import hashlib
import json
import os
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent

# Rouard et al., ICASSP 2023; "achieves a SDR of 9.00 dB on the MUSDB HQ test
# set" (https://github.com/facebookresearch/demucs)
MODEL = "htdemucs_ft"
# apply_model offsets the mix by an unseeded random draw per shift and averages
# the shifts (https://github.com/facebookresearch/demucs/blob/v4.0.1/demucs/apply.py#L206-L218):
# one shift averages nothing, so it only made two splits of one take differ,
# and a card read the draw as the sound
SHIFTS = 0
OVERLAP = 0.25
# the split's environment, which makes the stems as much as its settings do
LOCK = HERE / "split-requirements.txt"
# Apple's GPU: it splits at 4.7x real time on this Mac, its CPU at 0.8x
# (measured), so a corpus takes an hour, not six
DEVICE = "mps"
SPLIT = {
    "model": MODEL,
    "shifts": SHIFTS,
    "overlap": OVERLAP,
    "lock": hashlib.sha256(LOCK.read_bytes()).hexdigest(),
    "device": DEVICE,
}
# a measure records the ID its stems came from
ID = hashlib.sha256(json.dumps(SPLIT, sort_keys=True).encode()).hexdigest()
# a track's stems, under the split's ID and its audio's sha256: a take that
# renders as it did at another commit reads the stems it has, and a checkout
# reads only stems split its own way. A cache: deleting it costs a split
STORE = Path.home() / ".cache" / "lofi-stems" / ID
# what `split.py` writes for its readers: the split's ID and each track's
# stems by key, a reference's `STYLE-NNN`, its manifest index, and a take's
# `take-NAME`
INDEX = "stems.json"


def indexed(path):
    """The split ID and each key's stems directory an `INDEX` file holds."""
    index = json.loads(Path(path).read_text())
    return index["split_id"], {key: Path(d) for key, d in index["stems"].items()}


def picked(stems, prefix):
    """The keys of `stems` that start with `prefix`, sorted; refuses none."""
    keys = sorted(k for k in stems if k.startswith(prefix))
    if not keys:
        raise SystemExit(f"no stems start with {prefix!r}: split.py splits them")
    return keys


def powers(root):
    """The powers of the stems in `root`, which their split recorded."""
    return json.loads((root / "done").read_text())


def digest(path):
    """`path`'s sha256, or None where no file is."""
    if not path.is_file():
        return None
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def corpus_tracks(corpus):
    """Each reference of `corpus`, its audio/ and manifest.json, by its key,
    `STYLE-NNN`, its manifest index: its path and its sha256, once its file
    matches the manifest's."""
    tracks = json.loads((corpus / "manifest.json").read_text())["tracks"]
    found = {}
    for i, t in enumerate(tracks):
        path = corpus / "audio" / t["file"]
        if digest(path) != t["sha256"]:
            # by index: the corpus's names are private
            sys.exit(f"reference {i} of {corpus.name}'s manifest is missing or doesn't match its sha256")
        found[f"{corpus.name}-{i:03d}"] = (path, t["sha256"])
    return found


def kept(partial, dest):
    """Moves the split in `partial` to `dest`, or drops it where another run
    put one there first: a split lands whole or not at all, so a concurrent
    run never reads half of one."""
    try:
        # a directory renamed onto a missing name, atomically on POSIX
        # (https://docs.python.org/3/library/os.html#os.rename)
        os.rename(partial, dest)
    except OSError:
        shutil.rmtree(partial)
