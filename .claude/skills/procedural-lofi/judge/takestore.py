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

sys.path.insert(0, str(Path(__file__).resolve().parent))
from record import locked

# ROOT/KIND/ENTRY, beside each run's file and the one all lock. An entry's mtime
# is its last `use`, as ccache's is
# (https://github.com/ccache/ccache/blob/v4.14.4/doc/manual.adoc, "Automatic
# cleanup")
ROOT = Path.home() / ".cache" / "lofi-takes"
# enough that a base is still here when its next candidate is judged. What live
# runs use comes on top, since a render changes as another run weighs the rest
LIMIT_BYTES = 40 * 10**9
# the environment variable that names the run's file to all a run starts, its
# scripts too
TAKE_RUN_FILE = "TAKE_RUN_FILE"
# what a shell adds to the number of the signal that killed a command
# (https://www.gnu.org/software/bash/manual/html_node/Exit-Status.html)
SHELL_SIGNAL_EXIT = 128


@contextlib.contextmanager
def run():
    """A run, or a part of the one it is in: until it ends no other drops what it
    uses (`use`), and then it drops the least recently used entries past
    `LIMIT_BYTES`, but for what a run still going uses."""
    if os.environ.get(TAKE_RUN_FILE):
        yield
        return
    ROOT.mkdir(parents=True, exist_ok=True)
    # lists what the run uses, and is locked for as long as it lives, so a killed
    # run's is told from a live one's, as Nix's garbage collector has it
    # (https://github.com/NixOS/nix/blob/81cffc5dd1b55151731b6733de8f933012ed7ace/src/libstore/gc.cc#L179-L230)
    with locked(ROOT / "lock"):
        file = tempfile.NamedTemporaryFile(dir=ROOT, suffix=".run", delete=False)
        fcntl.flock(file, fcntl.LOCK_EX)
    os.environ[TAKE_RUN_FILE] = file.name
    try:
        yield
    finally:
        del os.environ[TAKE_RUN_FILE]
        # unlocked now, so the next drop removes it, this run's or another's
        file.close()
        # a warning, as cargo's is
        # (https://github.com/rust-lang/cargo/blob/75508e48b607/src/workspace/gc.rs#L63-L73),
        # since the run did what it was for: a build a killed run left behind, or
        # an entry a live one lands, can take away a file as this reads it
        try:
            with locked(ROOT / "lock"):
                _drop(set(_in_use()))
        except OSError as e:
            print(f"takestore.py: nothing more dropped from {ROOT}: {e}", file=sys.stderr)


def use(entry):
    """Whether there is an `entry`, which this run uses from now on, or makes if
    there is none: it stays until the run ends."""
    if not (run_file := os.environ.get(TAKE_RUN_FILE)):
        raise RuntimeError(f"no run to keep {entry} for")
    # locked, or a drop that has just read this run's file could still take `entry`
    with locked(ROOT / "lock"):
        with open(run_file, "a") as used:
            used.write(f"{entry.name}\n")
        try:
            os.utime(entry)
        except FileNotFoundError:
            return False
    return True


def _in_use():
    """Removes the file of each run that has ended, and gives the names of the
    entries the others use. Under the store's lock, which a run that starts holds
    until its own file is locked."""
    for path in ROOT.glob("*.run"):
        with path.open() as file:
            try:
                fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                yield from file.read().splitlines()
            else:
                path.unlink()


def _drop(in_use):
    """Drops the least recently used entries until those left hold
    `LIMIT_BYTES`, the ones `in_use` names aside."""
    # out of its name first, so an entry a killed run had half deleted is never
    # read as whole
    dropped = ROOT / "dropped"
    shutil.rmtree(dropped, ignore_errors=True)
    unused = [entry for entry in ROOT.glob("*/*") if entry.name not in in_use]
    entries = sorted((entry.stat().st_mtime_ns, _size(entry), entry) for entry in unused)
    over = sum(size for _, size, _ in entries) - LIMIT_BYTES
    dropped.mkdir()
    for i, (_, size, entry) in enumerate(entries):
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
        # negative, it is a signal's number
        # (https://docs.python.org/3/library/subprocess.html#subprocess.Popen.returncode)
        sys.exit(status if status >= 0 else SHELL_SIGNAL_EXIT - status)
    elif command == "directory":
        directory = ROOT / args[0]
        if not use(directory):
            directory.mkdir(parents=True, exist_ok=True)
        print(directory)
    else:
        sys.exit(__doc__)
