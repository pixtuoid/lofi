"""Splits tracks into drums, bass, other and vocals on this machine
(`separate`), into `stemsplit.STORE`, so what a mix hides can be measured stem
by stem, and writes DIR's `stemsplit.INDEX`, which its readers are given DIR
to read:

  split.py DIR [--corpus REFS/STYLE] [KEY=WAV ...]

--corpus names a style's private corpus (`corpus.verified`): each reference
is keyed `STYLE-NNN`, its manifest index, in everything this prints. KEY=WAV
names a take of our own, the control, keyed `take-NAME`. It runs in the venv
`venv.sh` makes of split-requirements.txt.

A track is split once for its audio's bytes: a take that renders as it did at
another commit reads the stems it already has. Apple's GPU splits two runs of
one take a little apart, where the CPU splits it bit for bit but far slower
(the commit that set `separate.DEVICE` records both), so the store keeps a
track's first split and a card reads the same stems on every run. Stems are
derived from copyrighted audio: they stay in the store, outside the repo.
"""

import argparse
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "judge")]
from corpus import digest
from separate import loaded, separated, written
from stemsplit import ID, STORE, corpus_tracks, kept, pending, written_index


def main():
    ap = argparse.ArgumentParser(description="Split tracks into stems.")
    ap.add_argument("dir", type=Path, help="where to write the stems' index")
    ap.add_argument("--corpus", type=Path, help="a style's corpus: audio/ and its manifest")
    ap.add_argument("takes", nargs="*", metavar="KEY=WAV", help="a take of our own")
    args = ap.parse_args()
    tracks = corpus_tracks(args.corpus) if args.corpus else {}
    for take in args.takes:
        key, _, path = take.partition("=")
        if (sha := digest(Path(path))) is None:
            sys.exit(f"split.py: {key}'s {path} is no file")
        tracks[key] = (Path(path), sha)
    STORE.mkdir(parents=True, exist_ok=True)
    model = None
    for sha, (key, path) in pending(tracks, STORE).items():
        model = model or loaded()
        partial = STORE / f".{sha}.{os.getpid()}"
        written(partial, separated(model, path), model.samplerate)
        kept(partial, STORE / sha)
        print(key, flush=True)
    written_index(args.dir, ID, {key: STORE / sha for key, (_, sha) in tracks.items()})


if __name__ == "__main__":
    main()
