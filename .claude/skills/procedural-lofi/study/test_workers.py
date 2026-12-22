#!/usr/bin/env python3
"""The workers' tests: `python3 -I test_workers.py`, with no venv."""

import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from workers import own_numba_cache, pool

CACHE = "NUMBA_CACHE_DIR"


class Workers(unittest.TestCase):
    def test_two_workers_never_share_a_numba_cache(self):
        with tempfile.TemporaryDirectory() as caches, mock.patch.dict(os.environ):
            own_numba_cache(caches)
            first = os.environ[CACHE]
            own_numba_cache(caches)
            self.assertNotEqual(first, os.environ[CACHE])
            self.assertEqual({Path(first).parent, Path(os.environ[CACHE]).parent}, {Path(caches)})

    def test_a_worker_that_loaded_numba_first_is_refused(self):
        with tempfile.TemporaryDirectory() as caches, mock.patch.dict(sys.modules, numba=object()):
            self.assertRaises(RuntimeError, own_numba_cache, caches)

    def test_a_pools_caches_go_with_it(self):
        with pool(1) as started:
            cache = Path(started.submit(os.getenv, CACHE).result())
            self.assertTrue(cache.is_dir())
        self.assertFalse(cache.parent.exists())


if __name__ == "__main__":
    unittest.main()
