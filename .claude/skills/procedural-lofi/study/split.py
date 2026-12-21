"""Splits tracks into drums, bass, other and vocals on this machine, into
`stemsplit.STORE`, so what a mix hides can be measured stem by stem, and
writes INDEX, the `stemsplit.INDEX` its readers take:

  split.py INDEX [--corpus REFS/STYLE] [KEY=WAV ...]

--corpus names a style's private corpus, audio/ and its manifest.json of
sha256s: each reference is keyed `STYLE-NNN`, its manifest index, in
everything this prints. KEY=WAV names a take of our own, the control, keyed
`take-NAME`. It runs in the venv `venv.sh` makes of split-requirements.txt.

A track is split once for its audio's bytes: a take that renders as it did at
another commit reads the stems it already has. Apple's GPU splits two runs of
one take apart by about 1e-5 of each stem's energy, where the CPU splits it
bit for bit at a sixth of the speed (measured), so the store keeps a track's
first split and a card reads the same stems on every run. Stems are derived
from copyrighted audio: they stay in the store, outside the repo.
"""

import argparse
import json
import os
import sys
from pathlib import Path

import soundfile as sf
import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from separate import loaded, separated, written
from stemsplit import DEVICE, ID, STORE, corpus_tracks, digest, kept


def split(tracks):
    """Splits each of `tracks`, a key's audio and its sha256, the store lacks."""
    if not torch.backends.mps.is_available():
        sys.exit(f"split.py: no {DEVICE} here, and the split's ID names it (stemsplit.DEVICE)")
    model = None
    for key, (path, sha) in sorted(tracks.items()):
        dest = STORE / sha
        if dest.is_dir():
            continue
        model = model or loaded(DEVICE)
        data, rate = sf.read(path, dtype="float32", always_2d=True)
        partial = STORE / f".{sha}.{os.getpid()}"
        written(partial, separated(model, data, rate, DEVICE), model.samplerate)
        kept(partial, dest)
        print(key, flush=True)


def main():
    ap = argparse.ArgumentParser(description="Split tracks into stems.")
    ap.add_argument("index", type=Path, help="where to write the stems' index")
    ap.add_argument("--corpus", type=Path, help="a style's corpus: audio/ and manifest.json")
    ap.add_argument("takes", nargs="*", metavar="KEY=WAV", help="a take of our own")
    args = ap.parse_args()
    tracks = corpus_tracks(args.corpus) if args.corpus else {}
    for take in args.takes:
        key, _, path = take.partition("=")
        if (sha := digest(Path(path))) is None:
            sys.exit(f"split.py: {key}'s {path} is no file")
        tracks[key] = (Path(path), sha)
    STORE.mkdir(parents=True, exist_ok=True)
    split(tracks)
    index = {"split_id": ID, "stems": {key: str(STORE / sha) for key, (_, sha) in sorted(tracks.items())}}
    args.index.write_text(json.dumps(index, indent=0) + "\n")


if __name__ == "__main__":
    main()
