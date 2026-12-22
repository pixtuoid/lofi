#!/usr/bin/env python3
"""render.sh's tests, on a Mac, whose lockf(1) it locks by:
`python3 -I test_render.py`, with no venv."""

import os
import signal
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

RENDER = Path(__file__).resolve().parent / "render.sh"
# a `cargo build` that leaves a server behind, as a compiler cache does, and a
# binary that says it renders, then waits to be let through
CARGO = """#!/bin/sh
sleep 60 >/dev/null 2>&1 &
mkdir -p target/release/examples
cat >target/release/examples/lofi_audition <<'END'
#!/bin/sh
mkdir -p "$4"
echo render >>"$RENDERS"
until [ -e "$LET" ]; do sleep 0.1; done
END
chmod +x target/release/examples/lofi_audition
"""
SOON_S = 20


class Render(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name).resolve()
        tree, bin_ = self.root / "tree", self.root / "bin"
        bin_.mkdir()
        (bin_ / "cargo").write_text(CARGO)
        (bin_ / "cargo").chmod(0o755)
        self.renders, self.let = self.root / "renders", self.root / "let"
        self.env = {
            **os.environ,
            "PATH": f"{bin_}:{os.environ['PATH']}",
            "RENDERS": str(self.renders),
            "LET": str(self.let),
            # the machine's own git settings are no part of the test
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_SYSTEM": os.devnull,
        }
        who = ["-c", "user.name=t", "-c", "user.email=t@example.com"]
        subprocess.run(["git", "init", "-q", tree], check=True, env=self.env)
        commit = ["git", "-C", tree, *who, "commit", "-q", "--allow-empty", "-m", "t"]
        subprocess.run(commit, check=True, env=self.env)

    def started(self):
        args = ["bash", RENDER, self.root / "tree", "HEAD", "judge", self.root / "out"]
        run = subprocess.Popen(args, env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        self.addCleanup(self.killed, run)
        return run

    def killed(self, run):
        try:
            os.killpg(run.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        run.communicate()

    def until_rendering(self, count):
        end = time.monotonic() + SOON_S
        while not self.renders.exists() or len(self.renders.read_text().split()) < count:
            self.assertLess(time.monotonic(), end, "no render started")
            time.sleep(0.05)

    def test_a_second_run_reads_the_firsts_render(self):
        first = self.started()
        self.until_rendering(1)
        second = self.started()
        self.assertIn("waiting on", second.stderr.readline())
        self.let.touch()
        takes = first.communicate(timeout=SOON_S)[0]
        self.assertEqual(takes, second.communicate(timeout=SOON_S)[0])
        self.assertTrue((Path(takes.strip()) / "COMMIT").is_file())
        self.assertEqual(self.renders.read_text().split(), ["render"])

    def test_a_killed_run_holds_no_lock(self):
        first = self.started()
        self.until_rendering(1)
        # the script alone, as an out-of-memory kill takes it: its children live on
        os.kill(first.pid, signal.SIGKILL)
        self.let.touch()
        second = self.started()
        second.communicate(timeout=SOON_S)
        self.assertEqual(second.returncode, 0)


if __name__ == "__main__":
    unittest.main()
