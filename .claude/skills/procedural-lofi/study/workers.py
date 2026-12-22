"""The processes a script of the study reads its tracks in, in the standard
library alone so its tests need no venv."""

import contextlib
import os
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor


def own_numba_cache(caches):
    """Gives this worker a numba cache of its own, a directory in `caches`."""
    # numba reads the variable once, as it loads
    if "numba" in sys.modules:
        raise RuntimeError("numba loaded before its cache was set: load it in the function a worker runs")
    os.environ["NUMBA_CACHE_DIR"] = tempfile.mkdtemp(dir=caches)


@contextlib.contextmanager
def pool(count):
    """`count` worker processes, whose numba caches go with them. librosa
    caches what numba compiles beside its own files, so in the venv, and
    workers that filled one cache at once left it crashing every later run. A
    numba release that holds the fix of both races replaces this:
    https://github.com/numba/numba/pull/10814, merged after 0.68.1, and
    https://github.com/numba/numba/issues/10862, open."""
    with (
        tempfile.TemporaryDirectory() as caches,
        ProcessPoolExecutor(count, initializer=own_numba_cache, initargs=(caches,)) as workers,
    ):
        yield workers
