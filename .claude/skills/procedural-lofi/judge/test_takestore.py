#!/usr/bin/env python3
"""The take store: `python3 -I test_takestore.py`, with no venv."""

import contextlib
import fcntl
import io
import os
import signal
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import takestore
from record import locked

LIMIT = 100_000


class Store(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for name, value in (("ROOT", self.root), ("LIMIT_BYTES", LIMIT)):
            patch = mock.patch.object(takestore, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        # of no run the tests themselves are started in
        env = mock.patch.dict(os.environ)
        env.start()
        self.addCleanup(env.stop)
        os.environ.pop(takestore.TAKE_RUN_FILE, None)

    def entry(self, name, used, share=0.4):
        """An entry of `share` of the limit, last used at `used`, long ago."""
        entry = self.root / name
        (entry / "takes").mkdir(parents=True)
        (entry / "takes" / "a.wav").write_bytes(bytes(int(share * LIMIT)))
        os.utime(entry, (used, used))
        return entry

    def left(self):
        return sorted(f"{e.parent.name}/{e.name}" for e in self.root.glob("*/*"))

    def ran(self):
        """A run of another process, from its start to its end."""
        with mock.patch.dict(os.environ):
            os.environ.pop(takestore.TAKE_RUN_FILE, None)
            with takestore.run():
                pass

    def test_past_its_limit_a_run_drops_what_was_used_longest_ago_whatever_its_kind(self):
        self.entry("renders/a", 3)
        self.entry("stems/b", 1)
        self.entry("renders/c", 2)
        with takestore.run():
            self.assertEqual(len(self.left()), 3)
        self.assertEqual(self.left(), ["renders/a", "renders/c"])

    def test_within_its_limit_nothing_is_dropped(self):
        self.entry("renders/a", 1)
        self.entry("renders/b", 2)
        self.ran()
        self.assertEqual(self.left(), ["renders/a", "renders/b"])

    def test_an_entry_that_is_one_file_counts_and_goes(self):
        frames = self.root / "frames" / "a.npy"
        frames.parent.mkdir()
        frames.write_bytes(bytes(LIMIT + 1))
        os.utime(frames, (1, 1))
        self.ran()
        self.assertEqual(self.left(), [])

    def test_a_use_puts_an_entry_last_to_go(self):
        first = self.entry("renders/a", 1)
        self.entry("renders/b", 2)
        self.entry("renders/c", 3)
        with takestore.run():
            self.assertTrue(takestore.use(first))
        self.assertEqual(self.left(), ["renders/a", "renders/c"])

    def test_no_entry_is_no_use_and_makes_none(self):
        with takestore.run():
            self.assertFalse(takestore.use(self.root / "renders" / "a"))
        self.assertEqual(self.left(), [])

    def test_an_entry_is_used_only_in_a_run_which_keeps_it(self):
        entry = self.entry("renders/a", 1)
        with self.assertRaisesRegex(RuntimeError, "no run"):
            takestore.use(entry)

    def test_a_command_a_run_starts_is_in_it(self):
        command = [sys.executable, "-I", takestore.__file__, "run", "sh", "-c", f'[ -n "${takestore.TAKE_RUN_FILE}" ] && exit 7']
        env = {**os.environ, "HOME": str(self.root)}
        self.assertEqual(subprocess.run(command, env=env).returncode, 7)

    def test_a_command_killed_by_a_signal_exits_as_a_shell_says_it(self):
        command = [sys.executable, "-I", takestore.__file__, "run", "sh", "-c", "kill -TERM $$"]
        self.assertEqual(subprocess.run(command, env={**os.environ, "HOME": str(self.root)}).returncode, takestore.SHELL_SIGNAL_EXIT + signal.SIGTERM)

    def test_a_runs_file_is_made_written_and_removed_under_the_lock_a_drop_reads_it_under(self):
        def runs():
            """Whether each run's file is locked, and what it lists."""
            for path in self.root.glob("*.run"):
                with path.open() as file:
                    try:
                        fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        yield "ended", file.read()
                    except BlockingIOError:
                        yield "live", file.read()

        seen = []

        @contextlib.contextmanager
        def locking(path):
            with locked(path):
                before = list(runs())
                yield
                seen.append((before, list(runs())))

        with mock.patch("takestore.locked", locking), takestore.run():
            takestore.use(self.root / "renders" / "a")
        self.assertEqual(
            seen,
            [
                ([], [("live", "")]),
                ([("live", "")], [("live", "a\n")]),
                ([("ended", "a\n")], []),
            ],
        )

    def test_the_scripts_that_start_themselves_in_a_run_tell_one_by_its_own_name(self):
        study = Path(takestore.__file__).parent.parent / "study"
        for script in ("ab.sh", "score.sh"):
            self.assertIn(f'[ -n "${{{takestore.TAKE_RUN_FILE}-}}" ] || exec', (study / script).read_text())

    def test_a_run_that_ends_drops_only_what_none_still_running_has_used(self):
        used = self.entry("renders/a", 1, share=2)
        with takestore.run():
            takestore.use(used)
            # used since the run still going began, by one that has ended
            os.utime(self.entry("renders/b", 2, share=2))
            self.ran()
            self.assertEqual(self.left(), ["renders/a"])
            # a script of the run's own is no run that ends
            with takestore.run():
                pass
            self.ran()
            self.assertEqual(self.left(), ["renders/a"])
        self.assertEqual(self.left(), [])

    def test_what_a_live_run_uses_is_no_part_of_the_limit(self):
        used = self.entry("renders/a", 1, share=2)
        self.entry("renders/b", 2, share=0.8)
        with takestore.run():
            takestore.use(used)
            self.ran()
            self.assertEqual(self.left(), ["renders/a", "renders/b"])

    def test_a_killed_runs_entries_go_as_any(self):
        killed = "import sys, os; sys.path.insert(0, sys.argv[1]); import takestore; from pathlib import Path\n"
        killed += "takestore.ROOT = Path(sys.argv[2])\n"
        killed += "with takestore.run(): takestore.use(takestore.ROOT / 'renders' / 'a') and os._exit(9)"
        self.entry("renders/a", 1, share=2)
        judge = str(Path(takestore.__file__).parent)
        self.assertEqual(subprocess.run([sys.executable, "-I", "-c", killed, judge, str(self.root)]).returncode, 9)
        self.assertEqual(len(list(self.root.glob("*.run"))), 1)
        self.ran()
        self.assertEqual(self.left(), [])
        self.assertEqual(list(self.root.glob("*.run")), [])

    def test_a_run_that_fails_drops_too_and_still_fails(self):
        self.entry("renders/a", 1, share=2)
        with self.assertRaisesRegex(ValueError, "its own"), takestore.run():
            raise ValueError("its own")
        self.assertEqual(self.left(), [])

    def test_a_drop_that_fails_says_so_and_leaves_the_runs_own_end(self):
        self.entry("renders/a", 1, share=2)
        said = io.StringIO()
        with mock.patch("takestore._size", side_effect=FileNotFoundError("gone")), contextlib.redirect_stderr(said):
            self.ran()
        self.assertIn("gone", said.getvalue())

    def test_a_run_killed_as_it_drops_leaves_no_half_an_entry_and_the_next_clears_it(self):
        self.entry("renders/a", 1, share=0.8)
        self.entry("renders/b", 2, share=0.8)
        with (
            mock.patch("takestore.shutil.rmtree", side_effect=[None, KeyboardInterrupt]),
            contextlib.suppress(KeyboardInterrupt),
        ):
            self.ran()
        self.assertFalse((self.root / "renders" / "a").exists())
        self.assertEqual(len(self.left()), 2)
        self.ran()
        self.assertEqual(self.left(), ["renders/b"])


if __name__ == "__main__":
    unittest.main()
