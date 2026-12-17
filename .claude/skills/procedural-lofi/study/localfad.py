"""A style's takes' per-song FAD, stem by stem, from stems split on this
machine (`localsplit.py`) against the references' embeddings `stemfad.py::kept`
brought home, for `score.sh --fad`:

  localfad.py STYLE REFS STEMS PREFIX DIR

It runs in the judge's venv, whose ab_judge embeds the takes as `stemfad.py`
does on Modal, and writes the takes PREFIX picks into DIR's
`scorecard.LOCAL_STEMFAD`, beside the ID of the split their stems came from.
The references' stems were split on Modal's GPU and the takes' here, so a row
reads near, not at, the full card's.
"""

import json
import sys
from pathlib import Path

import numpy as np
import soundfile as sf

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "scripts")]
import ab_judge
from embedded import nested
from grid import has_kit
from scorecard import LOCAL_STEMFAD
from stemdistance import STEMS, distances, embedding, printed


def main(style, refs, stems, prefix, out):
    with np.load(refs) as held:
        frames = nested({name: held[name].tolist() for name in held.files}, {n.rsplit("/", 1)[0] for n in held.files})
    model = ab_judge.clap()
    for take in sorted(d for d in stems.iterdir() if d.name.startswith(prefix)):
        rows = {}
        for name in STEMS:
            x, sr = sf.read(take / f"{name}.flac", dtype="float32")
            heard = embedding(model, ab_judge, x, sr)
            if heard is not None:
                rows[name] = heard
        if not has_kit(json.loads((take / "done").read_text())):
            rows.pop("drums", None)
        frames[take.name] = rows
    try:
        by_track, report = distances(frames, f"{style}-", prefix)
    except ValueError as e:
        sys.exit(f"localfad.py: {e}")
    printed(report)
    split_id = (stems / "split_id").read_text().strip()
    takes = {k: row | {"split_id": split_id} for k, row in by_track.items() if k.startswith(prefix)}
    (out / LOCAL_STEMFAD).write_text(json.dumps(takes, indent=0) + "\n")


if __name__ == "__main__":
    if len(sys.argv) != 6:
        sys.exit(__doc__)
    style, refs, stems, prefix, out = sys.argv[1:]
    main(style, Path(refs), Path(stems), prefix, Path(out))
