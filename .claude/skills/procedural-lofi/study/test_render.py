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
        said = tempfile.TemporaryFile("w+", dir=self.root)
        self.addCleanup(said.close)
        run = subprocess.Popen(args, env=self.env, stdout=subprocess.PIPE, stderr=said, text=True, start_new_session=True)
        self.addCleanup(self.killed, run)
        return run, said

    def killed(self, run):
        try:
            os.killpg(run.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        run.communicate()

    def until(self, true, missing):
        end = time.monotonic() + SOON_S
        while not true():
            self.assertLess(time.monotonic(), end, missing)
            time.sleep(0.05)

    def until_rendering(self, count):
        self.until(lambda: self.renders.exists() and len(self.renders.read_text().split()) == count, f"{count} renders never started")

    def test_a_second_run_reads_the_firsts_render(self):
        first, _ = self.started()
        self.until_rendering(1)
        second, said = self.started()
        self.until(lambda: said.seek(0) == 0 and "waiting on" in said.read(), "the second run never waited")
        self.let.touch()
        takes = first.communicate(timeout=SOON_S)[0]
        self.assertEqual(takes, second.communicate(timeout=SOON_S)[0])
        self.assertTrue((Path(takes.strip()) / "COMMIT").is_file())
        self.assertEqual(self.renders.read_text().split(), ["render"])

    def test_a_killed_run_holds_no_lock(self):
        first, _ = self.started()
        self.until_rendering(1)
        # the script alone, as an out-of-memory kill takes it: its render lives on
        os.kill(first.pid, signal.SIGKILL)
        second, _ = self.started()
        self.until_rendering(2)
        self.let.touch()
        second.communicate(timeout=SOON_S)
        self.assertEqual(second.returncode, 0)


if __name__ == "__main__":
    unittest.main()
