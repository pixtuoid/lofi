"""Which stem sits furthest from a style's Lofi Girl playlist: per-song FAD
over ab_judge's CLAP embedding, one stem at a time, each take's stem against
the style's references'.

  modal run stemfad.py::run --corpus STYLE --out DIR [--prefix take-NAME_]
  modal run stemfad.py::kept --corpus STYLE --out FILE

Held-out references say what a real track scores, stem by stem, so a take's
distance reads against that and not against a number on its own. A track
without a kit (`grid.has_kit`) has no drums to measure, in the references'
statistics or as a distance. What comes home is distances, the held-out
references' and the takes PREFIX picks, each track's beside the ID of the
split its stems came from; the stems stay on the Volume. The references'
embeddings stay there too, so a card embeds only its takes, and `kept` brings
them home for `localfad.py`.
"""

import hashlib
import io
import json
import sys
from pathlib import Path

import modal

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "judge") if modal.is_local() else "/root/judge")
from judge_local import SHARDS, dealt
from modal_judge import CPU, MEMORY_MIB, MODELS, REMOTE_SCRIPTS, image, models, refs
from embedded import flattened, nested
from stemdistance import distances, heard, printed, references, unembedded, without_kitless_drums
from stemsplit import ID, STEMS_DIR, VOLUME, VOLUME_VERSION

STUDY = "/study"
TIMEOUT_S = 1800

# Modal 1.0 mounts the App's own module alone
# (https://modal.com/docs/guide/modal-1-0-migration)
app = modal.App("lofi-study-stemfad", image=image.add_local_python_source("stemsplit", "embedded", "stemdistance", "grid"))
study = modal.Volume.from_name(VOLUME, version=VOLUME_VERSION)
# the references' embeddings under the key of what decided them, as
# `ab_judge.stats_file` keeps a corpus's FAD statistics
EMBEDDED_DIR = "stemfad"


@app.function(timeout=TIMEOUT_S)
def embedded_file(manifest_sha):
    """Where the references of the corpus whose manifest hashes to
    `manifest_sha` keep their embeddings, keyed by the split (`stemsplit.ID`),
    the judge image's environment (`ab_judge.key`), and the bytes of this file,
    `ab_judge.py`, `stemdistance.py` and `embedded.py`, which decide how a stem
    is heard, embedded and stored: `ab_judge`'s mono, loudness and model make
    the takes' embeddings too."""
    sys.path.insert(0, REMOTE_SCRIPTS)
    import ab_judge
    import embedded
    import stemdistance

    sources = (__file__, ab_judge.__file__, stemdistance.__file__, embedded.__file__)
    code = hashlib.sha256(b"".join(Path(f).read_bytes() for f in sources)).hexdigest()
    built = ab_judge.key(ID, code)
    return f"/{EMBEDDED_DIR}/{manifest_sha}-{built}.npz"


@app.function(
    gpu="T4", cpu=CPU, memory=MEMORY_MIB, timeout=TIMEOUT_S, max_containers=SHARDS,
    volumes={MODELS: models.with_mount_options(read_only=True), STUDY: study.with_mount_options(read_only=True)},
)
def embed(keys):
    import os

    import soundfile as sf

    os.environ["HF_HUB_OFFLINE"] = "1"
    sys.path.insert(0, REMOTE_SCRIPTS)
    import ab_judge

    model = ab_judge.clap()
    return {key: heard(model, ab_judge, lambda name: sf.read(Path(STUDY) / STEMS_DIR / key / f"{name}.flac", dtype="float32")) for key in keys}


def keys_of(*prefixes):
    """The keys of the tracks this split holds stems of whose keys start with
    one of `prefixes`."""
    keys = (e.path.rsplit("/", 1)[1] for e in study.listdir(f"/{STEMS_DIR}"))
    return sorted(k for k in keys if any(p and k.startswith(p) for p in prefixes))


def stored(corpus, keys):
    """Where `corpus`'s references keep their embeddings, and those of `keys`
    it holds, by track and stem."""
    import numpy as np

    kept_file = embedded_file.remote(hashlib.sha256(b"".join(refs.read_file(f"/{corpus}/manifest.json"))).hexdigest())
    try:
        with np.load(io.BytesIO(b"".join(study.read_file(kept_file)))) as archive:
            return kept_file, nested({name: archive[name].tolist() for name in archive.files}, keys)
    except FileNotFoundError:
        return kept_file, {}


def npz(frames, prefix):
    """The embeddings of `frames`' tracks whose keys start with `prefix`, as
    one npz file holds them."""
    import numpy as np

    file = io.BytesIO()
    np.savez(file, **{name: np.array(rows, dtype=np.float32) for name, rows in flattened(frames, prefix).items()})
    file.seek(0)
    return file


def powers(key):
    """The powers of track `key`'s stems, as its split recorded them."""
    return json.loads(b"".join(study.read_file(f"/{STEMS_DIR}/{key}/done")))


@app.local_entrypoint()
def run(corpus: str, out: str, prefix: str = ""):
    refs_prefix = f"{corpus}-"
    keys = keys_of(refs_prefix, prefix)
    kept_file, frames = stored(corpus, keys)
    todo = [k for k in keys if k not in frames]
    for part in embed.map(dealt(todo)):
        frames.update(part)
    embedded = [k for k in todo if k.startswith(refs_prefix)]
    print(f"{len(embedded)} references embedded, {len(keys) - len(todo)} kept")
    if embedded:
        with study.batch_upload(force=True) as upload:
            upload.put_file(npz(frames, refs_prefix), kept_file)
    try:
        by_track, report = distances(without_kitless_drums(frames, powers), refs_prefix, prefix)
    except ValueError as e:
        raise SystemExit(f"stemfad.py: {e}") from None
    printed(report)
    for row in by_track.values():
        row["split_id"] = ID
    Path(out, "stemfad.json").write_text(json.dumps(by_track, indent=0) + "\n")


@app.local_entrypoint()
def kept(corpus: str, out: str):
    """Writes `corpus`'s references' embeddings to `out`, with no drums where a
    track holds no kit, as `run` reads them."""
    try:
        keys = references(keys_of(f"{corpus}-"), f"{corpus}-")
    except ValueError as e:
        raise SystemExit(f"stemfad.py: {e}") from None
    _, frames = stored(corpus, keys)
    frames = without_kitless_drums(frames, powers)
    # the file holds a track only by its stems, and `held_out` reads every
    # reference, so one with none here would shift the held-out tracks
    if missing := unembedded(frames, keys):
        raise SystemExit(
            f"stemfad.py: {len(missing)} of {len(keys)} {corpus} references hold no stem to read: "
            "score.sh's full card embeds an unembedded one; one with only a kitless drums stem can't be read here"
        )
    Path(out).write_bytes(npz(frames, f"{corpus}-").read())
