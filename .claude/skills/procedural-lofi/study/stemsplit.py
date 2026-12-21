"""Which split a track's stems are, where they are kept, which tracks a run
splits and the index it hands their readers, in the standard library alone so
`split.py`, every reader of the stems, and the study's tests name the same
split."""

import hashlib
import json
import os
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "judge"))
from corpus import verified

# what decides a stem's samples beside its audio: the code that splits it,
# its settings with it, and the packages that code runs on
SOURCES = (HERE / "separate.py", HERE / "split-requirements.txt")


def identity(sources):
    """The ID of the split `sources` make: each file's sha256, in turn."""
    digests = [hashlib.sha256(p.read_bytes()).hexdigest() for p in sources]
    return hashlib.sha256(json.dumps(digests).encode()).hexdigest()


# a measure records the ID its stems came from
ID = identity(SOURCES)
# a track's stems, under the split's ID and its audio's sha256: a take that
# renders as it did at another commit reads the stems it has, and a checkout
# reads only stems split its own way. A cache: deleting it costs a split
STORE = Path.home() / ".cache" / "lofi-stems" / ID
# what `split.py` writes into the directory it is given, the one each reader
# of the stems is given: the split's ID and each track's stems by key, a
# reference's `STYLE-NNN`, its manifest index, and a take's `take-NAME`
INDEX = "stems.json"
# each stem's power, which its split records beside it
POWERS = "powers.json"


def written_index(directory, split_id, stems):
    """Writes `directory`'s `INDEX`: `split_id` and each key's stems
    directory, as `stems` holds them."""
    index = {"split_id": split_id, "stems": {key: str(root) for key, root in sorted(stems.items())}}
    (directory / INDEX).write_text(json.dumps(index, indent=0) + "\n")


def indexed(directory):
    """The split ID and each key's stems directory `directory`'s `INDEX`
    holds."""
    index = json.loads((directory / INDEX).read_text())
    return index["split_id"], {key: Path(root) for key, root in index["stems"].items()}


def picked(stems, prefix):
    """The keys of `stems` that start with `prefix`, sorted; refuses none."""
    keys = sorted(k for k in stems if k.startswith(prefix))
    if not keys:
        raise SystemExit(f"no stems start with {prefix!r}: split.py splits them")
    return keys


def powers(root):
    """The powers of the stems in `root`, which their split recorded."""
    return json.loads((root / POWERS).read_text())


def corpus_tracks(corpus):
    """Each reference of `corpus` (`corpus.verified`) by its key,
    `STYLE-NNN`, its manifest index: its path and its sha256."""
    return {f"{corpus.name}-{i:03d}": track for i, track in enumerate(verified(corpus))}


def pending(tracks, store):
    """The tracks to split, `tracks` holding each key's audio and its sha256:
    one for each sha256 `store` lacks, keyed by it, with a key of its own and
    its audio."""
    return {sha: (key, path) for key, (path, sha) in sorted(tracks.items()) if not (store / sha).is_dir()}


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
        # a split already there is another run's; any other failure is this
        # run's own
        if not dest.is_dir():
            raise
