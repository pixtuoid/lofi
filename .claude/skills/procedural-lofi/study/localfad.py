"""A style's takes' per-song FAD, stem by stem, from stems split on this
machine (`localsplit.py`) against the references' embeddings `stemfad.py::kept`
brought home, for `score.sh --fad`:

  localfad.py STYLE REFS STEMS PREFIX DIR

It runs in the judge's venv, whose ab_judge embeds the takes as `stemfad.py`
does on Modal, and writes the takes PREFIX picks into DIR's
`scorecard.LOCAL_STEMFAD`, beside the ID of the references' split. The
references' stems were split on Modal's GPU and the takes' here, so a row
reads near, not at, the full card's; and a take's drums row is kept or dropped
by its window's powers, the full card's by its whole take's.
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
from scorecard import LOCAL_STEMFAD
from stemdistance import distances, heard, printed, takes_of, without_kitless_drums
from stemsplit import ID


def main(style, refs, stems, prefix, out):
    with np.load(refs) as archive:
        frames = nested({name: archive[name].tolist() for name in archive.files})
    model = ab_judge.clap()
    takes = {d.name: heard(model, ab_judge, lambda name, d=d: sf.read(d / f"{name}.flac", dtype="float32"))
             for d in sorted(stems.iterdir()) if d.name.startswith(prefix)}
    frames |= without_kitless_drums(takes, lambda key: json.loads((stems / key / "done").read_text()))
    try:
        by_track, report = distances(frames, f"{style}-", prefix)
    except ValueError as e:
        sys.exit(f"localfad.py: {e}")
    printed(report)
    # the references' split, which `kept` read under this checkout's `ID`, so
    # `scorecard.py fad` refuses targets of another
    takes = {k: row | {"split_id": ID} for k, row in takes_of(by_track, prefix).items()}
    (out / LOCAL_STEMFAD).write_text(json.dumps(takes, indent=0) + "\n")


if __name__ == "__main__":
    if len(sys.argv) != 6:
        sys.exit(__doc__)
    style, refs, stems, prefix, out = sys.argv[1:]
    main(style, Path(refs), Path(stems), prefix, Path(out))
