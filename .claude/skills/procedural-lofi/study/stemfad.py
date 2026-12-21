"""Which stem sits furthest from a style's Lofi Girl playlist: per-song FAD
over the judge's hearing (`hearing.heard`), one stem at a time, each take's
stem against the style's references'.

  stemfad.py INDEX STYLE PREFIX DIR

INDEX is `split.py`'s, holding STYLE's references, `STYLE-NNN`, and the takes
PREFIX picks, none for an empty PREFIX. It runs in the judge's venv and writes
DIR's stemfad.json: the held-out references' distances and the takes', each
track's beside the ID of the split its stems came from.

Held-out references say what a real track scores, stem by stem, so a take's
distance reads against that and not against a number on its own. A track
without a kit (`grid.has_kit`) has no drums to measure, in the references'
statistics or as a distance. The references' embeddings are kept in the venv
under the key of what decided them, so a card embeds only its takes.
"""

import hashlib
import json
import sys
from pathlib import Path

import numpy as np
import soundfile as sf

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "scripts")]
import ab_judge
import embedded
import hearing
import stemdistance
from embedded import flattened, nested
from record import written
from stemdistance import distances, heard, printed, without_kitless_drums
from stemsplit import indexed, picked, powers

# the references' embeddings, as `ab_judge.stats_file` keeps a corpus's FAD
# statistics: in the venv, whose packages compute them as much as the model
KEPT = Path(sys.prefix) / "stemfad"


def kept_file(split_id, refs):
    """Where the references `refs`, each key's stems directory, keep their
    embeddings: keyed by the stems, their split, the venv (`ab_judge.key`), the
    judge's hearing (`hearing.DIGEST`), and the bytes of this file,
    `stemdistance.py` and `embedded.py`, which decide which part of a stem is
    heard and how its frames are stored."""
    sources = (__file__, stemdistance.__file__, embedded.__file__)
    code = hashlib.sha256(b"".join(Path(f).read_bytes() for f in sources)).hexdigest()
    return KEPT / f"{ab_judge.key(split_id, hearing.DIGEST, code, {key: root.name for key, root in refs.items()})}.npz"


def embedded_frames(stems):
    """The CLAP frames of each of `stems`, a key's stems directory, by stem."""
    return {
        key: heard(hearing.clap(), hearing, lambda name, root=root: sf.read(root / f"{name}.flac", dtype="float32"))
        for key, root in stems.items()
    }


def references(split_id, refs):
    """The references' frames, kept or embedded now and kept."""
    kept = kept_file(split_id, refs)
    if kept.is_file():
        with np.load(kept) as archive:
            return nested({name: archive[name].tolist() for name in archive.files})
    frames = embedded_frames(refs)

    def save(partial):
        with partial.open("wb") as f:
            np.savez(f, **{name: np.array(rows, dtype=np.float32) for name, rows in flattened(frames).items()})

    KEPT.mkdir(parents=True, exist_ok=True)
    written(kept, save)
    print(f"{len(refs)} references embedded")
    return frames


def main(index, style, prefix, out):
    split_id, stems = indexed(index)
    refs = {key: stems[key] for key in picked(stems, f"{style}-")}
    frames = references(split_id, refs)
    if prefix:
        frames |= embedded_frames({key: stems[key] for key in picked(stems, prefix)})
    try:
        by_track, report = distances(without_kitless_drums(frames, lambda key: powers(stems[key])), f"{style}-", prefix)
    except ValueError as e:
        sys.exit(f"stemfad.py: {e}")
    printed(report)
    for row in by_track.values():
        row["split_id"] = split_id
    (out / "stemfad.json").write_text(json.dumps(by_track, indent=0) + "\n")


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), sys.argv[2], sys.argv[3], Path(sys.argv[4]))
