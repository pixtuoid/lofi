"""The take store: what a run can make again of our own takes, a commit's
renders (`render.sh`), a take's stems (`split.py`) and its frames
(`ab_judge.py`), kept so the next run needn't, and dropped, least recently used
first, past `LIMIT_BYTES`. A reference's stems and frames cost hours and are
kept elsewhere, out of its reach.

  takestore.py lock | hold FD | drop FD

for a script, through `hold.sh`. In the standard library alone, and macOS's
own Python's, which runs that and `ab_listen.py`."""

import contextlib
import fcntl
import sys
import tempfile
from pathlib import Path

# ROOT/KIND/ENTRY, and its lock. Whoever reads an entry touches it, so its
# mtime is its last use, as ccache's is
# (https://github.com/ccache/ccache/blob/v4.14.4/doc/manual.adoc, "Automatic
# cleanup")
ROOT = Path.home() / ".cache" / "lofi-takes"
# about the least at which no judge run this machine has made renders a commit
# it had rendered before
LIMIT_BYTES = 40 * 10**9


def lock_file():
    """The file a run locks to hold the store, in its root."""
    ROOT.mkdir(parents=True, exist_ok=True)
    return ROOT / "lock"


def size(entry):
    return sum(f.lstat().st_size for f in (entry, *entry.rglob("*")))


def hold(lock):
    """Holds the store through `lock`, its open `lock_file`: no entry is dropped
    until every process that has it open has closed it, or died."""
    fcntl.flock(lock, fcntl.LOCK_SH)


def drop(lock):
    """Gives up `lock`'s hold, and drops the least recently used entries past
    `LIMIT_BYTES`, unless another run holds the store: the last to end drops
    them, as cargo cleans its cache
    (https://github.com/rust-lang/cargo/blob/75508e48b607/src/workspace/gc.rs#L76-L83)."""
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return
    entries = [(e.stat().st_mtime_ns, size(e), e) for e in ROOT.glob("*/*")]
    over = sum(bytes_ for _, bytes_, _ in entries) - LIMIT_BYTES
    # out of its name first, so an entry a killed run had half deleted is never
    # read as whole; what it leaves here is an entry the next run drops
    with tempfile.TemporaryDirectory(dir=ROOT) as dropped:
        for i, (_, bytes_, entry) in enumerate(sorted(entries)):
            if over <= 0:
                break
            entry.rename(Path(dropped, str(i)))
            over -= bytes_


@contextlib.contextmanager
def held():
    """Holds the store, and drops past its limit after."""
    with lock_file().open("a") as lock:
        hold(lock)
        try:
            yield
        finally:
            drop(lock)


if __name__ == "__main__":
    if sys.argv[1:] == ["lock"]:
        print(lock_file())
    elif len(sys.argv) == 3 and sys.argv[1] in ("hold", "drop"):
        {"hold": hold, "drop": drop}[sys.argv[1]](int(sys.argv[2]))
    else:
        sys.exit(__doc__)
