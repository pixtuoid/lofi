"""What the judge decides beside its scores: the record it writes, the key a
verdict is kept under, and what a PR body carries of it; and what the study's
Modal scripts share. In the standard library alone, so `test_judge_local.py`
runs it with no venv."""

import hashlib
import json
import platform
import sys
from importlib.metadata import distributions
from pathlib import Path

sys.dont_write_bytecode = True

# the T4s a batch takes at once, under the Starter plan's 10 GPUs
# (https://modal.com/pricing), so a rehearsal or a second PR still gets one
# (opinion)
SHARDS = 8

# the Volumes the study mounts, at the version Modal recommends "for all new
# Volumes" (https://modal.com/docs/guide/volumes): `from_name` creates v1 when
# none is named, and a version named "must match an existing Volume"
# (https://modal.com/docs/sdk/py/latest/Volume)
MODELS_VOLUME = "lofi-judge-models"
REFS_VOLUME = "lofi-judge-refs"
JUDGE_VOLUME_VERSION = 2


# what `ab_judge.py` writes into the batch it judged: its record, and what a
# PR body carries of it
RECORD = "judge.json"
SUMMARY = "summary.md"

# what a DISSENT means, beside the groups it names
DISSENT = "FAD significantly favours base on its own test in each group named, under the guard's margin, so none fails."

# what a judge batch can't hear, so its verdict is silent on it
UNSCORED = "Unscored: no take renders a song seam or a mid-song daylight or intensity change."


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def batch_key(root, paired, sent, code):
    """The key a verdict on `root`'s pairs `paired` is kept under, before its
    corpora join it (`verdict_key`): the pairs, the ones `sent` and both
    sides' bytes of each, and every file of the judge under `code`, its
    directories, bytecode aside, so an edit to the judge scores anew. No
    COMMIT is in it: a head that renders the same bytes at a new commit reads
    the verdict they already have."""
    takes = {}
    for side in ("base", "cand"):
        for name in sorted(sent):
            with open(root / side / name, "rb") as f:
                takes[f"{side}/{name}"] = hashlib.file_digest(f, "sha256").hexdigest()
    judge = {}
    for d in code:
        for f in sorted(d.rglob("*")):
            if f.is_file() and "__pycache__" not in f.relative_to(d).parts:
                judge[str(f.relative_to(d.parent))] = sha256(f.read_bytes())
    return sha256(json.dumps({"paired": sorted(paired), "takes": takes, "judge": judge}, sort_keys=True).encode())


def environment():
    """The Python and every package the judge runs on, which compute its
    numbers as much as its model does: a lock bump, or a venv built on
    another Python, keys new caches and new verdicts."""
    return [platform.python_version(), *sorted(f"{d.metadata['Name'].lower()}=={d.version}" for d in distributions())]


def verdict_key(key, manifests, installed):
    """`batch_key`'s `key` joined by each style's corpus `manifests` holds
    as bytes and the `environment` `installed`, so another selection of a
    corpus, or another environment, scores anew."""
    digests = {style: sha256(manifest) for style, manifest in manifests.items()}
    return sha256(json.dumps({"batch": key, "manifests": digests, "environment": installed}, sort_keys=True).encode())


def summary(record):
    """What a PR body carries of `record`, `RECORD`: the outcome at the
    commits it compared, where it was judged, and its table, which names no
    reference; never the corpora's names or paths, which stay on this
    machine."""
    commits = record["commits"]
    lines = [f"**lofi judge: {record['overall']}**", "", f"cand `{commits['cand']}` · base `{commits['base']}`"]
    if judge := record.get("judge"):
        lines.append(f"judged on {judge['device']}: fadtk {judge['package']}, torch {judge['torch']}")
    if record["dissent"]:
        dissent = ", ".join(record["dissent"])
        lines += ["", f"**DISSENT: {dissent}.** {DISSENT}"]
    lines += ["", "<details><summary>scores</summary>", "", "```", record["table"], "```", "</details>"]
    for side in ("new", "gone"):
        if record[side]:
            lines += ["", f"{side.capitalize()} at cand, unscored: {' '.join(f'`{n}`' for n in record[side])}"]
    lines += ["", UNSCORED]
    return "\n".join(lines) + "\n"


def judged_pairs(batch):
    """The pairs of the record `ab_judge.py` wrote into `batch`."""
    record = Path(batch) / RECORD
    if not record.is_file():
        raise SystemExit(f"{record} is missing: judge {batch} first")
    return json.loads(record.read_text())["pairs"]


def dealt(pairs):
    """`pairs` dealt to `SHARDS` containers, or one each if fewer."""
    return [pairs[i::SHARDS] for i in range(min(SHARDS, len(pairs)))]


def replaced(corpus, held, local):
    """Why `upload_refs` refuses `corpus`'s manifest `local` over the one the
    refs Volume `held`, or None: its stems, keyed by manifest index, would
    read the old one."""
    if held in (None, local):
        return None
    return (
        f"the refs Volume holds another {corpus} corpus: a new selection replaces it, so remove /{corpus}"
        f" there and /stems/*/{corpus}-* on the study Volume first"
    )
