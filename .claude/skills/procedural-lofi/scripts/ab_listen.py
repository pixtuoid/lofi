#!/usr/bin/env python3
"""Blind A/B of a sound change, a sitting at a time. `listen` draws `--pairs`
of the pairs a batch's base/ and cand/ share by name and differ in (rendered
as SKILL.md's GENERATOR loop step 5 says), each group the batch holds in
turn, cuts both of a pair's takes at one offset into a `CLIP_S` clip each,
plays the two in a random order with the candidate in a random slot, and
records every verdict with its unblinding. A pair whose clips are
byte-identical is never drawn: no ear tells its sides apart. Nor is one a
sitting beside OUT drew from the same batch: `agreement` refuses a pair two
sittings of a batch hold.

The clips land in OUT as a batch of their own, base/ and cand/ beside any
COMMIT the source's sides hold, so the judges score what was heard rather
than whole takes no one sat through; `agreement` then reads, over any
sittings, how often each judge sides with the listener (SKILL.md's GENERATOR
loop step 5 runs both). Verdicts save after each pair, and a rerun with the
same OUT resumes.

Usage: python3 ab_listen.py listen DIR --out OUT [--pairs N]
       python3 ab_listen.py agreement OUT [OUT ...]
"""

import argparse
import array
import json
import math
import os
import random
import shutil
import subprocess
import sys
import tempfile
import wave
from collections import Counter
from itertools import islice
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "judge"))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from judge_local import JUDGED, judged_pairs
from validate_batch import NAME, Invalid, scored, take_of, validate
from verdict import JUDGES, tail_p

VERDICTS = ("cand", "base", "same")
SIDES = ("base", "cand")
# a clip's length, in whole seconds: a few bars at lofi's tempos, and short
# enough that `PAIRS` pairs of them fit a sitting (opinion)
CLIP_S = 20
# a sitting's pairs: about a quarter hour, each pair's two clips heard once
# (opinion)
PAIRS = 20
# what a sitting writes beside its clips
LISTENED = "listen.json"
# examples/common/batch.rs's, which a take's edges fade over: a clip cut from
# inside a take starts and ends mid-waveform as well
EDGE_FADE_S = 0.01


def drawn(names, rng, place):
    """`names` in the order a sitting hears them, each with what `place`
    returns for it: a take of each group in turn, so every group the batch
    holds is heard alike until it runs out of takes `place` places (it
    returns None for one it can't), each group's own order shuffled by
    `rng`. Lazy, so a sitting decodes and searches only the takes it tries."""
    groups = {}
    for name in sorted(names):
        groups.setdefault(NAME.fullmatch(name)["group"], []).append(name)
    for members in groups.values():
        rng.shuffle(members)
    while any(groups.values()):
        for members in (groups[g] for g in sorted(groups)):
            while members:
                name = members.pop()
                at = place(name)
                if at is not None:
                    yield name, at
                    break


def frames(path):
    """A take's parameters and its frames' bytes."""
    with wave.open(str(path), "rb") as w:
        return w.getparams(), w.readframes(w.getnframes())


def edge_frames(params):
    """How many frames `cut` fades at either end of a clip."""
    return int(EDGE_FADE_S * params.framerate)


def offset(base, cand, rng):
    """A whole second, drawn by `rng`, from which `base` and `cand` (each
    `frames`'s pair) differ within the `CLIP_S` span's frames `cut` leaves
    unfaded, so their clips differ; None if no span that fits both does."""
    (params, a), (_, b) = base, cand
    frame = params.nchannels * params.sampwidth
    second = params.framerate * frame
    starts = list(range(min(len(a), len(b)) // second - CLIP_S + 1))
    rng.shuffle(starts)
    # the fade can round a difference at either edge away
    lo, hi = edge_frames(params) * frame, CLIP_S * second - edge_frames(params) * frame
    return next((s for s in starts if a[s * second + lo : s * second + hi] != b[s * second + lo : s * second + hi]), None)


def cut(params, data, at, path):
    """Writes `CLIP_S` of `data` from second `at` to `path`, faded in from
    silence and out to it under a raised cosine over `EDGE_FADE_S`, as
    batch.rs's `fade_edges` fades a take."""
    second = params.framerate * params.nchannels * params.sampwidth
    clip = array.array("h", data[at * second : (at + CLIP_S) * second])
    n, last = edge_frames(params), len(clip) // params.nchannels - 1
    for i in range(n):
        w = 0.5 * (1 - math.cos(math.pi * i / n))
        for frame in (i, last - i):
            for k in range(frame * params.nchannels, (frame + 1) * params.nchannels):
                clip[k] = round(clip[k] * w)
    with wave.open(str(path), "wb") as w:
        w.setparams(params)
        w.writeframes(clip.tobytes())


def planned(batch, out, count, rng, drew=frozenset()):
    """Up to `count` of `batch`'s pairs that differ, but for those `drew`
    names, `drawn` and each cut where its sides differ into `out`'s base/ and
    cand/ beside any COMMIT `batch`'s sides hold: a sitting's pairs, none
    heard yet."""
    takes = validate(batch)
    if takes.new or takes.gone:
        print(f"unpaired, left out: {', '.join(takes.new + takes.gone)}")
    for side in SIDES:
        (out / side).mkdir()
        if (batch / side / "COMMIT").exists():
            shutil.copyfile(batch / side / "COMMIT", out / side / "COMMIT")

    def placed(name):
        heard = [frames(batch / side / name) for side in SIDES]
        at = offset(*heard, rng)
        return None if at is None else (at, heard)

    pairs = []
    fresh = [n for n in scored(batch, takes) if n not in drew]
    for name, (at, heard) in islice(drawn(fresh, rng, placed), count):
        for side, (params, data) in zip(SIDES, heard):
            cut(params, data, at, out / side / name)
        pairs.append({"name": name, "cand_slot": rng.choice("ab"), "verdict": None, "note": ""})
    return pairs


def beside(out, batch):
    """The pairs the sittings beside `out` drew from `batch`."""
    drew = set()
    for f in out.parent.glob(f"*/{LISTENED}"):
        record = json.loads(f.read_text())
        if record["dir"] == batch:
            drew |= {p["name"] for p in record["pairs"]}
    return drew


def agreement(sittings):
    """Each judge's agreement with the listener over `sittings`, each the
    batch it drew from, its pairs as listened and the judge's record of the
    same clips' pairs: of the pairs the listener picked a side of and the
    judge scored apart, how many its gain sides with, and the exact one-sided
    sign test's p of that many by chance. A pair two sittings of its batch
    hold is refused: the sign test reads each pair as a trial of its own."""
    held = Counter((batch, take_of(p["name"])) for batch, listened, _ in sittings for p in listened)
    twice = sorted(f"{batch}: {t}" for (batch, t), n in held.items() if n > 1)
    if twice:
        raise SystemExit(f"pairs more than one sitting holds: {', '.join(twice)}")
    counts = {j: Counter() for j in JUDGES}
    for _, listened, judged in sittings:
        gains = {p["take"]: p["gains"] for p in judged if not p["identical"]}
        for p in listened:
            if p["verdict"] not in SIDES:
                continue
            for j, g in gains[take_of(p["name"])].items():
                if g:
                    counts[j]["pairs"] += 1
                    counts[j]["agree"] += (g > 0) == (p["verdict"] == "cand")
    return {j: {"agree": c["agree"], "pairs": c["pairs"], "p": tail_p(c["agree"], c["pairs"])} for j, c in counts.items()}


def ask(prompt, choices):
    while True:
        answer = input(prompt).strip().lower()
        if answer in choices:
            return answer


def play(afplay, path):
    if afplay:
        subprocess.run([afplay, str(path)], check=True)
    else:
        print(f"  {path}")


def save(out, record):
    tmp = out / (LISTENED + ".tmp")
    tmp.write_text(json.dumps(record, indent=2) + "\n")
    os.replace(tmp, out / LISTENED)


def tally(pairs):
    counts = Counter()
    for p in pairs:
        if p["verdict"]:
            m = NAME.fullmatch(p["name"])
            counts[(m["group"], m["mix"]), p["verdict"]] += 1
    print(f"\n{'group':<8} {'mix':<13}" + "".join(f" {v:>5}" for v in VERDICTS))
    for group in sorted({g for g, _ in counts}):
        print(f"{group[0]:<8} {group[1]:<13}" + "".join(f" {counts[group, v]:>5}" for v in VERDICTS))


def listen(args):
    batch = str(args.dir.resolve())
    if (args.out / LISTENED).exists():
        record = json.loads((args.out / LISTENED).read_text())
        if record["dir"] != batch:
            sys.exit(f"{args.out} holds a sitting of another batch; pick a new --out")
    elif args.out.exists():
        sys.exit(f"{args.out} holds no sitting; pick a new --out")
    else:
        # planned beside OUT and moved into it whole, so an OUT always holds
        # a sitting a rerun resumes
        args.out.parent.mkdir(parents=True, exist_ok=True)
        stage = Path(tempfile.mkdtemp(prefix=f".{args.out.name}.", dir=args.out.parent))
        try:
            try:
                pairs = planned(args.dir, stage, args.pairs, random.SystemRandom(), beside(args.out, batch))
            except Invalid as e:
                sys.exit(f"invalid batch: {e}")
            if not pairs:
                sys.exit(f"no pair differs within a {CLIP_S} s clip but those the sittings beside {args.out} drew")
            record = {"dir": batch, "pairs": pairs}
            save(stage, record)
            os.replace(stage, args.out)
        except BaseException:
            shutil.rmtree(stage)
            raise
    pending = [p for p in record["pairs"] if p["verdict"] is None]
    afplay = shutil.which("afplay")
    if not afplay:
        print("no afplay here: play each listed file yourself, then answer")
    # each pair plays from copies named A and B, since a path names base or cand
    blind = Path(tempfile.mkdtemp(prefix="ab_listen_"))
    try:
        for i, p in enumerate(pending, len(record["pairs"]) - len(pending) + 1):
            for slot in "ab":
                src = args.out / ("cand" if slot == p["cand_slot"] else "base") / p["name"]
                shutil.copyfile(src, blind / f"{slot.upper()}.wav")
            print(f"\npair {i}/{len(record['pairs'])}")
            while True:
                for slot in "AB":
                    print(f"  {slot}")
                    play(afplay, blind / f"{slot}.wav")
                pick = ask("a / b / s(ame) / r(eplay)? ", ("a", "b", "s", "r"))
                if pick != "r":
                    break
            p["note"] = input("note (enter for none): ").strip()
            p["verdict"] = "same" if pick == "s" else "cand" if pick == p["cand_slot"] else "base"
            save(args.out, record)
    except (KeyboardInterrupt, EOFError):
        print(f"\nstopped; verdicts kept in {args.out / LISTENED}, rerun to resume")
    finally:
        shutil.rmtree(blind)
    tally(record["pairs"])


def agree(args):
    sittings = []
    for out in args.outs:
        record = json.loads((out / LISTENED).read_text())
        sittings.append((record["dir"], record["pairs"], judged_pairs(out)))
    print(f"{'judge':<12} {'agree':>11} {'p':>8}")
    for j, r in agreement(sittings).items():
        print(f"{j:<12} {r['agree']:>5}/{r['pairs']:<5} {r['p']:>8.3g}")


def main():
    ap = argparse.ArgumentParser(description="Blind A/B of a sound change, a sitting at a time.")
    # a dest names the missing command: without one, argparse raises a
    # TypeError instead (https://github.com/python/cpython/issues/73484),
    # which macOS's python3 3.9.6 still does (observed)
    sub = ap.add_subparsers(dest="command", required=True)
    listen_parser = sub.add_parser("listen", help="a sitting of a batch's pairs, as clips")
    listen_parser.add_argument("dir", type=Path, help="the batch: base/ and cand/ of same-named takes")
    listen_parser.add_argument("--out", type=Path, required=True, help="the sitting: its clips and verdicts")
    listen_parser.add_argument("--pairs", type=int, default=PAIRS, help="how many pairs the sitting hears")
    listen_parser.set_defaults(run=listen)
    agreement_parser = sub.add_parser("agreement", help="each judge's agreement with the listener")
    agreement_parser.add_argument("outs", type=Path, nargs="+", metavar="OUT", help=f"sittings, each with the judge's {JUDGED}")
    agreement_parser.set_defaults(run=agree)
    args = ap.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
