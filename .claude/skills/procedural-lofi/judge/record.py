"""What the judge decides beside its scores: the record it writes, the key a
verdict is kept under, what keys a cache (the code that builds it, and the
`environment` it runs in), the rename each file of theirs lands by, the lock
one process at a time works under, and what a PR body carries of it. In the
standard library alone, so `test_record.py` runs it with no venv."""

import contextlib
import fcntl
import hashlib
import json
import os
import platform
import subprocess
import sys
from importlib.metadata import distributions
from pathlib import Path

sys.dont_write_bytecode = True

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


def identity(sources):
    """What keys a cache the files `sources` build: each file's sha256, in
    turn, so no edit moves bytes from one file to the next unseen."""
    return sha256(json.dumps([sha256(p.read_bytes()) for p in sources]).encode())


def written(path, write):
    """Calls `write` on a file beside `path`, then renames it over `path`, so
    no judge reads a half-written file, of a judge still writing it or killed
    while it wrote (https://docs.python.org/3/library/os.html#os.replace)."""
    partial = path.with_name(f".{path.name}.{os.getpid()}")
    write(partial)
    os.replace(partial, path)


@contextlib.contextmanager
def locked(path):
    """An exclusive lock on `path`, which a process holds until it closes the
    file or exits (https://man7.org/linux/man-pages/man2/flock.2.html), so a
    killed one leaves none behind."""
    with path.open("a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        yield


def batch_key(root, takes, code):
    """The key a verdict on `root`'s `takes` (`validate_batch.Takes`) is kept
    under, before its environment joins it (`verdict_key`): which of them pair,
    which pairs differ and which takes have no pair, both sides' bytes of each
    pair that differs, and every file of the judge under `code`, its
    directories, bytecode aside, so an edit to the judge scores anew, a new
    pin in `corpus.MANIFESTS` among them. No
    COMMIT is in it: a head that renders the same bytes at a new commit reads
    the verdict they already have."""
    rendered = {}
    for side in ("base", "cand"):
        for name in sorted(takes.differ):
            with open(root / side / name, "rb") as f:
                rendered[f"{side}/{name}"] = hashlib.file_digest(f, "sha256").hexdigest()
    judge = {}
    for d in code:
        for f in sorted(d.rglob("*")):
            if f.is_file() and "__pycache__" not in f.relative_to(d).parts:
                judge[str(f.relative_to(d.parent))] = sha256(f.read_bytes())
    return sha256(json.dumps({"takes": takes._asdict(), "rendered": rendered, "judge": judge}, sort_keys=True).encode())


def system():
    """macOS's version, build and Rapid Security Response (`sw_vers(1)`): its
    MetalPerformanceShadersGraph embeds a take
    (https://github.com/actions/runner-images/issues/14380), and a beta, its
    release candidate and the release are builds of one version
    (https://developer.apple.com/news/releases/), which is all
    `platform.platform()` gives
    (https://github.com/python/cpython/blob/v3.15.2/Lib/platform.py#L474-L493)."""
    return subprocess.run(["/usr/bin/sw_vers"], check=True, capture_output=True, text=True).stdout


def environment():
    """The system, the Python and every package the judge runs on, which
    compute its numbers as much as its model does: a macOS update, a lock bump,
    or a venv built on another Python, keys new caches and new verdicts."""
    return [system(), platform.python_version(), *sorted(f"{d.metadata['Name'].lower()}=={d.version}" for d in distributions())]


def verdict_key(key, installed):
    """`batch_key`'s `key` joined by the `environment` `installed`, so another
    environment scores anew."""
    return sha256(json.dumps({"batch": key, "environment": installed}, sort_keys=True).encode())


def summary(record):
    """What a PR body carries of `record`, `RECORD`: the outcome at the
    commits it compared, where it was judged, and its table, which names no
    reference; never the corpora's names or paths, which stay on this
    machine."""
    commits = record["commits"]
    lines = [f"**lofi judge: {record['overall']}**", "", f"cand `{commits['cand']}` · base `{commits['base']}`"]
    if judge := record.get("judge"):
        lines.append(f"judged on {judge['device']}: transformers {judge['transformers']}, torch {judge['torch']}")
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
