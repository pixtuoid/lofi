"""Splits tracks into drums, bass, other and vocals on this machine
(`separate`), so what a mix hides can be measured stem by stem, and writes DIR's
`stemsplit.INDEX`, which its readers are given DIR to read:

  split.py DIR [--corpus REFS/STYLE] [KEY=WAV ...]

--corpus names a style's private corpus (`corpus.verified`): each reference
is keyed `STYLE-NNN`, its manifest index, in everything this prints. KEY=WAV
names a take of our own, the control, keyed `take-NAME`. It runs in the venv
`venv.sh` makes of `venvs/split`.

A track is split once for its audio's bytes: a reference's stems stay
(`stemsplit.REFERENCE_STEMS`), and a take's (`stemsplit.TAKE_STEMS`) until the
take store drops them, which it can once the run this is part of ends
(`takestore.run`). Stems are derived from copyrighted audio: both are outside
the repo.
"""

import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from separate import loaded, separated, written
from stemsplit import kept, pending, requested, written_index
from takestore import run


def main():
    directory, pin, tracks = requested(sys.argv[1:])
    model = None
    for root, (key, path) in pending(tracks).items():
        model = model or loaded()
        root.parent.mkdir(parents=True, exist_ok=True)
        with kept(root) as partial:
            written(partial, separated(model, path), model.samplerate)
        print(key, flush=True)
    written_index(directory, pin, {key: root for key, (_, root) in tracks.items()})


if __name__ == "__main__":
    with run():
        main()
