#!/usr/bin/env python3
"""render.sh's tests, and ab.sh's over it, on a Mac, whose lockf(1) it locks
by: `python3 -I test_render.py`, with no venv."""

import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "judge"))
from takestore import LIMIT_BYTES, ROOT, TAKE_RUN_FILE

RENDER = HERE / "render.sh"
AB = HERE / "ab.sh"
# a `cargo build` that leaves a server behind, as a compiler cache does, and a
# binary that says it renders, waits to be let through, then writes a take of
# TAKE_BYTES, which a sparse file holds in no disk
CARGO = """#!/bin/sh
sleep 60 >/dev/null 2>&1 &
mkdir -p target/release
cat >target/release/lofi_audition <<'END'
#!/bin/sh
mkdir -p "$4"
echo render >>"$RENDERS"
until [ -e "$LET" ]; do sleep 0.1; done
dd if=/dev/null of="$4/gen_a_b_c_0.wav" bs=1 count=0 seek="$TAKE_BYTES" 2>/dev/null
END
chmod +x target/release/lofi_audition
"""
# `uv sync`, of a venv whose Python is a judge that notes that it judges, waits
# to be let through, reads both sides, then says JUDGE_SAYS
UV = """#!/bin/sh
mkdir -p "$UV_PROJECT_ENVIRONMENT/bin"
cat >"$UV_PROJECT_ENVIRONMENT/bin/python" <<'END'
#!/bin/sh
echo judge >>"$JUDGES"
until [ -e "$JUDGE_LET" ]; do sleep 0.1; done
cat "$3/base/COMMIT" "$3/cand/COMMIT" >/dev/null && printf '%s\n' "$JUDGE_SAYS"
END
chmod +x "$UV_PROJECT_ENVIRONMENT/bin/python"
"""
SOON_S = 20


class Tree(unittest.TestCase):
    """A repository of one commit, and a machine that builds and renders it."""

    TAKE_BYTES = 0

    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.root = Path(held.name).resolve()
        tree, bin_ = self.root / "tree", self.root / "bin"
        bin_.mkdir()
        for name, script in (("cargo", CARGO), ("uv", UV)):
            (bin_ / name).write_text(script)
            (bin_ / name).chmod(0o755)
        self.renders, self.let = self.root / "renders", self.root / "let"
        self.env = {
            **os.environ,
            # of no run the tests themselves are started in
            TAKE_RUN_FILE: "",
            "PATH": f"{bin_}:{os.environ['PATH']}",
            "RENDERS": str(self.renders),
            "LET": str(self.let),
            "TAKE_BYTES": str(self.TAKE_BYTES),
            "HOME": str(self.root / "home"),
            # the machine's own git settings are no part of the test
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_SYSTEM": os.devnull,
        }
        self.tree = tree
        subprocess.run(["git", "init", "-q", tree], check=True, env=self.env)
        self.committed()

    def git(self, *args):
        subprocess.run(["git", "-C", self.tree, "-c", "user.name=t", "-c", "user.email=t@example.com", *args], check=True, env=self.env)

    def committed(self):
        self.git("commit", "-q", "--allow-empty", "-m", "t")

    def killed(self, process):
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        process.communicate()

    def until(self, true, missing):
        end = time.monotonic() + SOON_S
        while not true():
            self.assertLess(time.monotonic(), end, missing)
            time.sleep(0.05)


class Render(Tree):
    def setUp(self):
        super().setUp()
        # in a run that goes on, so what starts is the script itself
        store = self.root / "home" / ROOT.relative_to(Path.home())
        store.mkdir(parents=True)
        self.env |= {TAKE_RUN_FILE: str(store / "a.run")}

    def started(self):
        args = ["bash", RENDER, self.tree, "HEAD", "judge"]
        said = tempfile.TemporaryFile("w+", dir=self.root)
        self.addCleanup(said.close)
        process = subprocess.Popen(args, env=self.env, stdout=subprocess.PIPE, stderr=said, text=True, start_new_session=True)
        self.addCleanup(self.killed, process)
        return process, said

    def until_rendering(self, count):
        self.until(lambda: self.renders.exists() and len(self.renders.read_text().split()) == count, f"{count} renders never started")

    def test_a_second_render_reads_the_firsts(self):
        first, _ = self.started()
        self.until_rendering(1)
        second, said = self.started()
        self.until(lambda: said.seek(0) == 0 and "waiting on" in said.read(), "the second never waited")
        self.let.touch()
        takes = first.communicate(timeout=SOON_S)[0]
        self.assertEqual(takes, second.communicate(timeout=SOON_S)[0])
        self.assertTrue((Path(takes.strip()) / "COMMIT").is_file())
        self.assertEqual(self.renders.read_text().split(), ["render"])

    def test_a_killed_render_holds_no_lock(self):
        first, _ = self.started()
        self.until_rendering(1)
        # the script alone, as an out-of-memory kill takes it: its render lives on
        os.kill(first.pid, signal.SIGKILL)
        second, _ = self.started()
        self.until_rendering(2)
        self.let.touch()
        second.communicate(timeout=SOON_S)
        self.assertEqual(second.returncode, 0)


class Judged(Tree):
    # four fill the store, a base and three candidates
    TAKE_BYTES = LIMIT_BYTES // 4

    def setUp(self):
        super().setUp()
        lock = self.tree / ".claude/skills/procedural-lofi/venvs/judge/uv.lock"
        lock.parent.mkdir(parents=True)
        lock.touch()
        self.git("add", ".")
        self.committed()
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        self.let.touch()
        self.refs = self.root / "refs"
        self.refs.mkdir()
        self.judges = self.root / "judges"
        self.env |= {"JUDGES": str(self.judges), "JUDGE_LET": str(self.let), "JUDGE_SAYS": "verdict: PASS"}

    def judging(self, out, *commits, **env):
        """`ab.sh` over the tree's head, or over `commits`, into the OUT `out`."""
        args = ["bash", AB, self.tree, self.refs, self.root / out, *commits]
        process = subprocess.Popen(args, env={**self.env, **env}, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        self.addCleanup(self.killed, process)
        return process

    def passes(self, process):
        said, complaint = process.communicate(timeout=SOON_S)
        self.assertEqual(process.returncode, 0, complaint)
        self.assertIn("verdict: PASS", said)

    def test_all_the_judge_says_is_printed_whole_but_its_takes_and_the_bands_to_explain(self):
        before = ["unpaired, unscored: a", "kept: b", "a note it gains", "a_b_c_d it gains", "a_module.AnError: it stopped"]
        left_out = ["scored gen_a_b_c_0.wav", "take dFAD", "a_b_c_0 +0.1", "a_b_c_1 identical", "a_b_c_take-2-bows unheard", "", "TO-EXPLAIN a: 125 Hz"]
        after = ["group pairs", "DISSENT a: why", "FAD calibration, c: " + "a margin, " * 20 + "takes: d", "verdict: REGRESSION", "why it fails"]
        self.committed()
        said, _ = self.judging("out", JUDGE_SAYS="\n".join(before + left_out + after)).communicate(timeout=SOON_S)
        self.assertEqual(said.splitlines()[1:], before + after)

    def test_a_refs_that_isnt_there_stops_it_before_it_renders(self):
        self.refs.rmdir()
        process = self.judging("out")
        process.communicate(timeout=SOON_S)
        self.assertNotEqual(process.returncode, 0)
        self.assertFalse(self.renders.exists())

    def test_two_commits_named_are_judged_in_place_of_the_head_and_its_base(self):
        for _ in range(3):
            self.committed()
        self.passes(self.judging("out", "HEAD~2", "HEAD~1"))
        (work,) = (self.root / "out").iterdir()
        for side, commit in (("base", "HEAD~2"), ("cand", "HEAD~1")):
            sha = subprocess.run(["git", "-C", self.tree, "rev-parse", commit], check=True, env=self.env, capture_output=True, text=True).stdout
            self.assertEqual((work / side / "COMMIT").read_text(), sha)

    def held_bytes(self):
        """What the takes under the root hold, each file once however many
        names it has."""
        return sum({(s.st_dev, s.st_ino): s.st_size for s in (p.stat() for p in self.root.rglob("*.wav"))}.values())

    def test_commit_after_commit_the_takes_hold_no_more_disk_and_a_base_renders_once(self):
        # a session's OUT is its own, and a judged pair's log stays there
        for i in range(6):
            self.committed()
            self.passes(self.judging(f"out-{i % 2}"))
        self.assertLessEqual(self.held_bytes(), LIMIT_BYTES)
        self.assertEqual(len(self.renders.read_text().split()), 1 + 6)
        self.assertEqual(len(list(self.root.glob("out-*/ab-*/judge.log"))), 6)

    def test_takes_a_run_still_reads_are_kept_and_go_once_it_ends(self):
        let = self.root / "judge-let"
        self.committed()
        slow = self.judging("slow", JUDGE_LET=str(let))
        self.until(self.judges.exists, "the slow run never judged")
        for _ in range(6):
            self.committed()
            self.passes(self.judging("out"))
        let.touch()
        self.passes(slow)
        self.assertLessEqual(self.held_bytes(), LIMIT_BYTES)


if __name__ == "__main__":
    unittest.main()
