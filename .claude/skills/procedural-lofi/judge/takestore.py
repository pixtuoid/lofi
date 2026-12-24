"""The take store: what a run can make again of our own takes, a commit's
renders (`render.sh`), a take's stems (`split.py`) and its frames
(`ab_judge.py`), kept so the next run needn't. A reference's stems and frames
cost hours and are kept elsewhere, out of its reach.

  takestore.py run COMMAND...

runs COMMAND as a `run`, and exits as it does.

  takestore.py directory KIND/NAME

prints that entry's directory, used now, and made if there is none.

In the standard library alone, and macOS's own Python's, which runs these."""

import contextlib
import fcntl
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

# ROOT/KIND/ENTRY, beside `_locked`'s file and each run's. An entry's mtime is
# its last `use`, as ccache's is
# (https://github.com/ccache/ccache/blob/v4.14.4/doc/manual.adoc, "Automatic
# cleanup")
ROOT = Path.home() / ".cache" / "lofi-takes"
# enough that a base is still here when its next candidate is judged
LIMIT_BYTES = 40 * 10**9
# set in the environment of all a run starts, its scripts' too
IN_RUN = "TAKE_RUN"


@contextlib.contextmanager
def _locked():
    """No other process is in here meanwhile."""
    ROOT.mkdir(parents=True, exist_ok=True)
    with (ROOT / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


@contextlib.contextmanager
def run():
    """A run, or a part of the one it is in: what it has used (`use`) no other
    drops until it ends, and then it drops the least recently used entries past
    `LIMIT_BYTES`, of those no run still going may have used."""
    if IN_RUN in os.environ:
        yield
        return
    # locked for as long as it lives, so a killed run's file is told from a live
    # one's, as Nix's garbage collector tells them
    # (https://github.com/NixOS/nix/blob/81cffc5dd1b55151731b6733de8f933012ed7ace/src/libstore/gc.cc#L209-L216)
    with _locked():
        file = tempfile.NamedTemporaryFile(dir=ROOT, suffix=".run")
        fcntl.flock(file, fcntl.LOCK_EX)
    os.environ[IN_RUN] = "1"
    try:
        yield
    finally:
        del os.environ[IN_RUN]
        file.close()
        # a warning, as cargo's is
        # (https://github.com/rust-lang/cargo/blob/75508e48b607/src/workspace/gc.rs#L63-L73),
        # since the run did what it was for: a build a killed run left behind
        # can take away a file as this reads it
        try:
            with _locked():
                _drop(min(_began(), default=float("inf")))
        except OSError as e:
            print(f"takestore.py: nothing more dropped from {ROOT}: {e}", file=sys.stderr)


def use(entry):
    """Whether there is an `entry`, whose last use is then now, so it stays
    until this run ends."""
    if IN_RUN not in os.environ:
        raise RuntimeError(f"no run to keep {entry} for")
    # locked, or a run dropping meanwhile could have read its last use before
    with _locked():
        try:
            os.utime(entry)
        except FileNotFoundError:
            return False
    return True


def _began():
    """When each run still going began, its file's mtime."""
    for path in ROOT.glob("*.run"):
        with path.open() as file:
            try:
                fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                yield path.stat().st_mtime_ns
            else:
                path.unlink()


def _drop(before):
    """Drops the least recently used of the entries last used before `before`,
    until those left hold `LIMIT_BYTES`."""
    # out of its name first, so an entry a killed run had half deleted is never
    # read as whole
    dropped = ROOT / "dropped"
    shutil.rmtree(dropped, ignore_errors=True)
    used = sorted((entry.stat().st_mtime_ns, entry) for entry in ROOT.glob("*/*"))
    entries = [(entry, _size(entry)) for at, entry in used if at < before]
    over = sum(size for _, size in entries) - LIMIT_BYTES
    dropped.mkdir()
    for i, (entry, size) in enumerate(entries):
        if over <= 0:
            break
        entry.rename(dropped / str(i))
        over -= size
    shutil.rmtree(dropped)


def _size(entry):
    return sum(f.lstat().st_size for f in (entry, *entry.rglob("*")))


if __name__ == "__main__":
    command, *args = sys.argv[1:]
    if command == "run":
        with run():
            status = subprocess.call(args)
        sys.exit(status)
    elif command == "directory":
        directory = ROOT / args[0]
        if not use(directory):
            directory.mkdir(parents=True, exist_ok=True)
        print(directory)
    else:
        sys.exit(__doc__)
