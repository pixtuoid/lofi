"""The processes a script of the study reads its tracks in, in the standard
library alone so its tests need no venv."""

import contextlib
import os
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor


def own_numba_cache(caches):
    """Gives this worker a numba cache of its own, a directory in `caches`."""
    # a cached function keeps the directory it is decorated under, and numba reads
    # the variable only as it loads and before it compiles, so one set between
    # the two misses what is decorated first
    # (https://github.com/numba/numba/blob/0.68.1/numba/core/caching.py#L717-L718,
    # https://github.com/numba/numba/blob/0.68.1/numba/core/compiler.py#L393-L394)
    if "numba" in sys.modules:
        raise RuntimeError("numba loaded before its cache was set: load it in the function a worker runs")
    os.environ["NUMBA_CACHE_DIR"] = tempfile.mkdtemp(dir=caches)


@contextlib.contextmanager
def pool(count):
    """`count` worker processes, whose numba caches go with them. librosa has
    numba cache what it compiles
    (https://github.com/librosa/librosa/blob/1.1.0/librosa/sequence.py#L346),
    which lands beside librosa's own files, so in the venv
    (https://github.com/numba/numba/blob/0.68.1/numba/core/caching.py#L232-L241),
    and workers that filled one cache at once left it crashing every later run
    (https://github.com/numba/numba/issues/10128). A numba release that holds
    the fix of both races replaces this:
    https://github.com/numba/numba/pull/10814, merged after 0.68.1, and
    https://github.com/numba/numba/issues/10862, open."""
    with (
        tempfile.TemporaryDirectory() as caches,
        ProcessPoolExecutor(count, initializer=own_numba_cache, initargs=(caches,)) as workers,
    ):
        yield workers
