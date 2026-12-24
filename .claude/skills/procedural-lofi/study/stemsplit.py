"""Which split a track's stems are, where they are kept, which tracks a run
splits and the index it hands their readers, in the standard library alone so
`split.py`, every reader of the stems, and the study's tests name the same
split."""

import argparse
import contextlib
import json
import os
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SKILL = HERE.parent
sys.path.insert(0, str(HERE.parent / "judge"))
from corpus import MANIFESTS, digest, verified
import takestore
from record import identity, sha256

# what decides a stem's samples beside its audio: the code that splits it,
# its settings with it, and the packages that code runs on. macOS's build isn't
# among them, though its MetalPerformanceShadersGraph runs the split
# (https://github.com/actions/runner-images/issues/14380), so after an update a
# new take's stems are measured against references split before it
SOURCES = (HERE / "separate.py", SKILL / "venvs" / "split" / "uv.lock")


# a measure records the ID its stems came from
ID = identity(SOURCES)
# a track's stems, by its audio's sha256 under the split's ID, so a checkout
# reads only stems split its own way. Nothing drops a reference's. The take store
# drops a take's, which until then serve any take that renders to the same bytes
REFERENCE_STEMS = Path.home() / ".cache" / "lofi-stems" / ID
TAKE_STEMS = takestore.ROOT / f"stems-{ID}"
# what `split.py` writes into the directory it is given, the one each reader
# of the stems is given: the split's ID, what the run measures under
# (`provenance`), and each track's stems by key, a reference's `STYLE-NNN`,
# its manifest index, and a take's `take-NAME`
INDEX = "stems.json"
# each stem's power, which its split records beside it
POWERS = "powers.json"
# the study's modules that measure nothing: `ID` keys what `separate.py` does,
# `scorecard.py` turns measures into rows, and the rest hand files and frames on
MEASURE_NOTHING = ("embedded.py", "scorecard.py", "separate.py", "split.py", "stemsplit.py", "workers.py")
# every module a measure comes through: all the others, so a new one counts from
# the start, and the hearing `stemfad.py` measures by
MEASURING = (
    *sorted(p for p in HERE.glob("*.py") if p.name not in MEASURE_NOTHING and not p.name.startswith("test_")),
    SKILL / "scripts" / "hearing.py",
)


def locks():
    """Every lock `venv.sh` syncs a venv to, by its path in the skill, at its
    sha256: each one's packages make a measure, the split's through the stems
    its ID keys too."""
    return {str(lock.relative_to(SKILL)): sha256(lock.read_bytes()) for lock in sorted(SKILL.glob("venvs/*/uv.lock"))}


def provenance(pin):
    """What a run that splits the corpus `pin` names (`corpus.MANIFESTS`),
    None for takes alone, measures under: that pin, every lock the skill holds,
    whose venvs `venv.sh` built for the run before its split, and the code of
    the `MEASURING` modules."""
    return {"corpus": pin, "locks": locks(), "measuring": identity(MEASURING)}


def written_index(directory, pin, stems):
    """Writes `directory`'s `INDEX`: the split's `ID`, the `provenance` of a
    run that splits the corpus `pin` names, and each key's stems directory,
    as `stems` holds them."""
    index = {"split_id": ID, "provenance": provenance(pin), "stems": {key: str(root) for key, root in sorted(stems.items())}}
    (directory / INDEX).write_text(json.dumps(index, indent=0) + "\n")


def indexed(directory):
    """The split ID and each key's stems directory `directory`'s `INDEX`
    holds."""
    index = json.loads((directory / INDEX).read_text())
    return index["split_id"], {key: Path(root) for key, root in index["stems"].items()}


def indexed_provenance(directory):
    """The `provenance` of the run that split `directory`'s stems, as `INDEX`
    holds it, so the targets it measured name what measured them."""
    return json.loads((directory / INDEX).read_text())["provenance"]


def picked(stems, prefix):
    """The keys of `stems` that start with `prefix`, sorted; exits where none does."""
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


def requested(argv):
    """The DIR `split.py`'s arguments `argv` name, the pin of the corpus they
    name, None for none, and each track they name by its key, its path and its
    stems' directory: a corpus's references (`corpus_tracks`) and each take,
    KEY=WAV."""
    ap = argparse.ArgumentParser(prog="split.py", description="Split tracks into stems.")
    ap.add_argument("dir", type=Path, help="where to write the stems' index")
    ap.add_argument("--corpus", type=Path, help="a style's corpus: audio/ and its manifest")
    ap.add_argument("takes", nargs="*", metavar="KEY=WAV", help="a take of our own")
    # the takes follow --corpus, as score.sh passes them
    # (https://docs.python.org/3/library/argparse.html#intermixed-parsing)
    args = ap.parse_intermixed_args(argv)
    references = corpus_tracks(args.corpus) if args.corpus else {}
    tracks = {key: (path, REFERENCE_STEMS / sha) for key, (path, sha) in references.items()}
    for take in args.takes:
        key, _, path = take.partition("=")
        if (sha := digest(Path(path))) is None:
            sys.exit(f"split.py: {key}'s {path} is no file")
        tracks[key] = (Path(path), TAKE_STEMS / sha)
    return args.dir, MANIFESTS[args.corpus.name] if args.corpus else None, tracks


def pending(tracks):
    """The tracks to split, `tracks` holding each key's audio and its stems'
    directory, which the run then uses: one for each directory there isn't,
    keyed by it, with a key of its own and its audio."""
    return {root: (key, path) for key, (path, root) in sorted(tracks.items()) if not takestore.use(root)}


@contextlib.contextmanager
def kept(dest):
    """A directory to write a split into, moved to `dest` once it is written,
    or dropped where it fails or another run put one there first: a split
    lands whole or not at all, so a concurrent run never reads half of one."""
    # beside `dest`, since a rename may fail across filesystems
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        partial = Path(tmp, dest.name)
        partial.mkdir()
        yield partial
        try:
            # a directory renamed onto a missing name, atomically on POSIX
            # (https://docs.python.org/3/library/os.html#os.rename)
            os.rename(partial, dest)
        except OSError:
            # a split already there is another run's; any other failure is this
            # run's own
            if not dest.is_dir():
                raise
