#!/usr/bin/env python3
"""Judges an A/B batch of a sound change by measurement. Pairs the takes a
baseline batch and a candidate batch share by name (rendered as SKILL.md's
"Judging a change" says, which also sets up the venv this runs in),
scores both sides by their distance from real lofi, describes each pair,
and writes the verdict. A pair that parts by no more than rounding does
(`moved`) is described and not scored.

Usage: $J -I ab_judge.py DIR --refs REFS [--cache CACHE] [--verdicts KEPT]
  DIR holds base/ and cand/, each with the COMMIT it rendered at; writes
  `record.RECORD` into DIR, and beside it `record.SUMMARY`, what a
  PR body carries of it, and prints its table.
  REFS holds each style's reference corpus at REFS/STYLE: audio/ and its
  manifest.json of sha256s. A take is read against the corpus of the style
  its name carries.
  CACHE holds each corpus's frames, heard on a miss, as each take's are, which
  the take store holds (`takestore.py`).
  KEPT holds each verdict under the key of what decided it
  (`record.verdict_key`), so bytes judged before, at another commit
  too, read their verdict instead of scoring again.

The verdict is the controller's proposal (opinion), `verdict.judged`'s, and
this exits non-zero on those `verdict.exit_message` names. The owner's blind
listen, when given, overrides it. Every third-octave band whose difference
passes TO_EXPLAIN_DB is listed TO-EXPLAIN: a PR names its cause, but it fails
nothing.

A score is a guard against regression from a base batch to a candidate,
never an objective to maximize: lofi's character is held by LOFI-BIBLE.md,
its roll-off by the descriptors too. No learned judge of preference
sits beside the distance: the two that did, Audiobox Aesthetics' CE and
TuneJury, rated a reference with another style's mixed under it no worse than
the reference itself on 3 to 12 of the 12 tried in each style, which unseats
them (opinion; #168 holds the run).

Per-song FAD, the method of https://arxiv.org/abs/2311.01616 (ICASSP 2024) and
of its toolkit, fadtk:
- A distance no listener trained, so it guards the genre (`verdict.judged`)
  and judges no taste, which is the owner's ear's.
- Each style's corpus is drawn from a Lofi Girl playlist of its own
  (its manifest), so this distance guards a take against drifting away from
  its style's real lofi. A change is located on its style's measures,
  `study/scorecard.py`'s rows, never by the distance.
- FAD is biased by its sample size (§3.3 of
  https://arxiv.org/abs/2311.01616), so both takes of a pair are scored on
  equally many frames.
"""

import argparse
import hashlib
import json
import sys
from importlib.metadata import version
from pathlib import Path

import numpy as np
from scipy import signal

# no __pycache__ beside it, since the next batch renders from a clean tree
sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
JUDGE = HERE.parent / "judge"
sys.path[:0] = [str(HERE), str(JUDGE)]
import takestore
from corpus import MANIFEST, digest, verified
from hearing import (
    DIGEST,
    WEIGHTS,
    against,
    channels,
    clap,
    embedded,
    heard,
    mono,
    mono_lufs,
    quietest,
    read,
)
from record import (
    DISSENT,
    RECORD,
    SUMMARY,
    batch_key,
    environment,
    locked,
    summary,
    verdict_key,
    written,
)
from validate_batch import NAME, Invalid, replaced, take_of, validate
from verdict import exit_message, judged

# the floor every take gets before anything scores it: white noise over the
# engine's numerical floor, which the embedding hears (6fee79e's gain proof)
# and a listener can't (inaudible is opinion). It was calibrated at this RMS in dBFS
# under takes at this integrated loudness, lofi_audition's `TARGET_LUFS` then,
# and keeps that distance under each take's own loudness: the engine's
# numerical floor scales with the music, and a pure gain change must move a
# take and its floor together, or FAD's loudness normalization hears the
# floor move
FLOOR_CALIBRATED_DBFS = -70.0
FLOOR_CALIBRATED_LUFS = -18.0
FLOOR_RE_TAKE_DB = FLOOR_CALIBRATED_DBFS - FLOOR_CALIBRATED_LUFS

# a full scale of `lofi_audition`'s 16-bit takes, as `read` reads them
FULL_SCALE_STEPS = 1 << 15
# the cut to 16 bits takes under a step off a side's mono, so at the true gain
# two cuts of one sound part by under two; `moved` fits its gain to the cuts,
# which adds a little at the peaks (the commit that set this measures it)
ROUNDING_STEPS = 2

# the smoke's take, at lofi's own rate (`SAMPLE_RATE` in src/dsp.rs), the one
# a batch's takes arrive at
SMOKE_RATE = 44100
# a few of the embedding's windows (`hearing.windows`) long (opinion)
SMOKE_S = 30
# the noise's RMS (opinion)
SMOKE_LEVEL = 0.25
# the gain the smoke's take is set against, so the distance isn't to itself
SMOKE_QUIETER = 0.5

# the TO-EXPLAIN threshold (opinion)
TO_EXPLAIN_DB = 3.0

# third octaves on base-2 centres, 1000·2^(k/3) Hz: 20 Hz to 16 kHz
BANDS_HZ = [1000 * 2 ** (k / 3) for k in range(-17, 13)]
# so the 20 Hz band, under 5 Hz wide, holds several bins
WELCH_NPERSEG = 1 << 15
POWER_EPS = 1e-30


def floored(x, name, lufs):
    """`x`, whose integrated loudness is `lufs`, over white noise
    `FLOOR_RE_TAKE_DB` under it, the same in each channel and seeded by the
    take's name: both sides of a pair share the draw, so two identical takes
    still tie and the floor adds no variance to the pair's difference."""
    seed = int.from_bytes(hashlib.sha256(name.encode()).digest()[:8], "little")
    noise = np.random.default_rng(seed).standard_normal(len(x)).astype(np.float32)
    noise *= np.float32(10 ** ((lufs + FLOOR_RE_TAKE_DB) / 20))
    return x + (noise if x.ndim == 1 else noise[:, None])


def moved(base, cand):
    """The most any sample of a pair's monos parts by, in 16-bit steps at the
    quieter one's level, with `cand` at the gain that lays it nearest `base`: the
    two loudnesses won't do, since rounding can tip a block over their gate. Up to
    `ROUNDING_STEPS` the change may have moved nothing but rounding, which the
    guard would count as a win: scored, such pairs outvote those the change did
    move. None for takes of two lengths, whose samples don't line up."""
    if len(base) != len(cand):
        return None
    base, cand = (mono(x).astype(np.float64) for x in (base, cand))
    gain = (base @ cand) / (cand @ cand)
    return float(np.abs(base - gain * cand).max() / max(1, gain) * FULL_SCALE_STEPS)


def describe(x, sr):
    """What the record says of `x`. Only its loudness moves with its level,
    which `lofi_audition` sets, lower where the take's peak would pass full
    scale."""
    left, right = channels(x)
    mid = mono(x)
    lufs = mono_lufs(x, sr)
    f, psd = signal.welch(mid, sr, nperseg=WELCH_NPERSEG)
    df = f[1] - f[0]
    bands = [
        10 * np.log10(psd[(f >= c * 2 ** (-1 / 6)) & (f < c * 2 ** (1 / 6))].sum() * df + POWER_EPS) - lufs
        for c in BANDS_HZ
    ]
    rms = np.sqrt(np.mean(mid**2))
    return {
        "lufs": lufs,
        "bands_db": bands,
        "centroid_hz": float((f * psd).sum() / psd.sum()),
        "crest_db": float(20 * np.log10(np.abs(mid).max() / rms)),
        "lr_corr": float(np.corrcoef(left, right)[0, 1]),
    }


def key(*built):
    return hashlib.sha256(json.dumps([*built, environment()]).encode()).hexdigest()[:16]


def quietest_file(caches, manifest_sha):
    # the corpus and the hearing's loudness meter set it, and measuring it
    # decodes every track
    return caches / f"{manifest_sha}-quietest-{key(DIGEST)}.json"


def corpus_file(caches, manifest_sha, lufs):
    # the corpus, the hearing and the level, which any batch louder than the
    # quietest reference shares
    return caches / f"{manifest_sha}-{key(DIGEST)}-{lufs:.2f}.npz"


def frames_file(x, sr, lufs):
    # all that a take's frames are heard from: the samples the embedding gets,
    # their rate, the level and the hearing
    return takestore.ROOT / "frames" / f"{hashlib.sha256(x.tobytes()).hexdigest()}-{key(DIGEST, sr, lufs)}-frames.npy"


def lock_file(caches, manifest_sha):
    return caches / f"{manifest_sha}.lock"


class Fad:
    """Per-song FAD of a take from one style's reference corpus: its frames'
    distance from the corpus's (`hearing.against`)."""

    def __init__(self, refs, takes_lufs, caches):
        tracks = verified(refs)
        self.refs = refs
        self.manifest_sha = digest(refs / MANIFEST)
        self.model = clap()
        caches.mkdir(parents=True, exist_ok=True)
        # judges that need one corpus at once hear it once: the rest wait, then
        # read what the first kept
        with locked(lock_file(caches, self.manifest_sha)):
            self.lufs = self.level(tracks, takes_lufs, caches)
            frames = self.corpus(tracks, caches)
        self.distance = against(np.concatenate(list(frames.values())))
        # what a real track of the style scores, for `verdict.margin`: each read
        # against all the others, as near as a corpus without it comes to the one
        # a take is read against
        # (https://scikit-learn.org/stable/modules/cross_validation.html, "Leave One Out")
        self.calibration = {
            track: against(np.concatenate([f for other, f in frames.items() if other != track]))(own)
            for track, own in frames.items()
        }

    def level(self, tracks, takes_lufs, caches):
        """The one level every input is heard at: the takes', unless a
        reference is quieter, so no reference is ever raised and clipped. The
        quietest's loudness is kept in `caches`."""
        kept = quietest_file(caches, self.manifest_sha)
        if not kept.exists():
            lufs = quietest(path for path, _ in tracks)
            written(kept, lambda f: f.write_text(json.dumps({"lufs": lufs}) + "\n"))
        return min(takes_lufs, json.loads(kept.read_text())["lufs"])

    def corpus(self, tracks, caches):
        """Each of the corpus's tracks' frames, by file name, heard at the one
        level and kept in `caches` by the track's sha256."""
        kept = corpus_file(caches, self.manifest_sha, self.lufs)
        if not kept.exists():
            frames = {sha: heard(self.model, *read(path), self.lufs) for path, sha in tracks}

            def save(partial):
                with partial.open("wb") as f:
                    np.savez(f, **frames)

            written(kept, save)
        with np.load(kept) as frames:
            return {path.name: frames[sha] for path, sha in tracks}

    def embed(self, x, sr):
        """`x`'s frames of the embedding, at the one level every input shares,
        kept, since a base's takes come back with every candidate judged
        against it."""
        kept = frames_file(x, sr, self.lufs)
        if not takestore.use(kept):
            frames = heard(self.model, x, sr, self.lufs)

            def save(partial):
                with partial.open("wb") as f:
                    np.save(f, frames)

            kept.parent.mkdir(exist_ok=True)
            written(kept, save)
        return np.load(kept)

    def score_pair(self, base, cand):
        """Both takes' FAD on equally many embedding frames, the longer's
        thinned evenly across its length."""
        frames = [self.embed(*take) for take in (base, cand)]
        n = min(len(f) for f in frames)
        return [self.distance(f[np.linspace(0, len(f) - 1, n).round().astype(int)]) for f in frames]


def smoke(device):
    """The distance of a seeded noise take from itself `SMOKE_QUIETER` as loud,
    heard on `device`, with no corpus to hand: what a new environment must
    still do. Its score, or a ValueError if it isn't finite."""
    model = clap(device)
    take = SMOKE_LEVEL * np.random.default_rng(0).standard_normal(SMOKE_S * SMOKE_RATE).astype(np.float32)
    near = against(embedded(model, take, SMOKE_RATE))(embedded(model, take * SMOKE_QUIETER, SMOKE_RATE))
    if not np.isfinite(near):
        raise ValueError(f"the judge scored the smoke take {near}")
    return near


def to_explain(pairs):
    """Every band some pair moves past TO_EXPLAIN_DB, with how many of `pairs`
    do and the band's median and range over all of them."""
    deltas = np.array([p["bands_delta_db"] for p in pairs]).reshape(-1, len(BANDS_HZ))
    rows = []
    for i, hz in enumerate(BANDS_HZ):
        over = int((np.abs(deltas[:, i]) > TO_EXPLAIN_DB).sum())
        if over:
            col = deltas[:, i]
            rows.append(
                {
                    "band_hz": round(hz),
                    "pairs_over": over,
                    "pairs": len(pairs),
                    "median_db": float(np.median(col)),
                    "min_db": float(col.min()),
                    "max_db": float(col.max()),
                }
            )
    return rows


def read_commit(side):
    """The commit `side` rendered at, which `study/render.sh` writes."""
    commit = side / "COMMIT"
    if not commit.exists():
        sys.exit(f"{commit} is missing, and a verdict names the commits it compared")
    return commit.read_text().strip()


def pair_row(name, sides):
    """The row of the pair `name`: each side as rendered, and what moved."""
    takes = {side: read(d / name) for side, d in sides}
    row = {side: describe(*take) for side, take in takes.items()}
    for side in takes:
        # half a style's takes silent would leave it no level to be heard at,
        # where every take scores alike and the guard passes
        if not np.isfinite(row[side]["lufs"]):
            sys.exit(f"{side}/{name} is silent in mono, all the embedding hears, so no verdict can read it")
    row["moved_steps"] = moved(*(x for x, _ in takes.values()))
    row["bands_delta_db"] = [c - b for b, c in zip(row["base"]["bands_db"], row["cand"]["bands_db"])]
    return row


def heard_to_move(row):
    return row["moved_steps"] is None or row["moved_steps"] > ROUNDING_STEPS


def score(args, rows, sides):
    """Scores `rows`, each pair's by its name, each take read against its
    style's corpus at its style's takes' level, and returns the seat the run's
    judge takes."""
    by_style = {}
    for name in rows:
        by_style.setdefault(NAME.fullmatch(name)["style"], []).append(name)
    corpora = {}
    for style, taken in sorted(by_style.items()):
        takes_lufs = float(np.median([rows[n][side]["lufs"] for n in taken for side, _ in sides]))
        corpora[style] = Fad(args.refs / style, takes_lufs, args.cache)
    for name, row in rows.items():
        # the embedding hears each take floored, where `describe` measured it as rendered
        takes = []
        for side, d in sides:
            x, sr = read(d / name)
            takes.append((floored(x, name, row[side]["lufs"]), sr))
        for (side, _), fad in zip(sides, corpora[NAME.fullmatch(name)["style"]].score_pair(*takes), strict=True):
            row[side]["fad"] = fad
        row["delta"] = row["cand"]["fad"] - row["base"]["fad"]
        # nearer the corpus is better, so a gain is a fall in FAD
        row["gain"] = -row["delta"]
        print(f"scored {name}", flush=True)
    return {
        "judge": {
            "checkpoint": WEIGHTS,
            "transformers": version("transformers"),
            "torch": version("torch"),
            "device": clap().device,
        },
        "corpora": {
            style: {
                "refs": str(fad.refs.resolve()),
                "lufs": fad.lufs,
                "fad_calibration": fad.calibration,
            }
            for style, fad in corpora.items()
        },
    }


def record_of(args, takes, sides):
    """The record of a run over `takes`, which scores each pair the judge hears
    move: its seat, pairs, verdicts and table, with nothing of the commits."""
    rows = {n: pair_row(n, sides) for n in takes.differ}
    scored = {n: row for n, row in rows.items() if heard_to_move(row)}
    seat = score(args, scored, sides) if scored else {}
    pairs = [
        {"take": take_of(n), **NAME.fullmatch(n).groupdict(), "identical": n not in rows, **rows.get(n, {})}
        for n in takes.paired
    ]
    record = {"floor_re_take_db": FLOOR_RE_TAKE_DB, **seat}
    corpora = seat.get("corpora", {})
    calibration = {style: list(corpus["fad_calibration"].values()) for style, corpus in corpora.items()}

    result = judged(pairs, calibration, replaced(takes))
    verdict = {}
    for group, g in result["groups"].items():
        v = {
            "scored": len(g["scored"]),
            "unheard": g["unheard"],
            "identical": g["identical"],
            "gates": group != "all",
            "verdict": g["verdict"],
        }
        if g["scored"]:
            v["fad_test"] = {**g["fad_test"], "mean_delta": float(np.mean([p["delta"] for p in g["scored"]]))}
            v["guard"] = g["guard"]
        # a band's move counts however far under the take the band is
        v["to_explain"] = to_explain([p for p in pairs if not p["identical"] and group in (p["group"], "all")])
        verdict[group] = v
    record.update(
        alpha=result["alpha"],
        min_untied=result["min_untied"],
        margin=result["margin"],
        bands_hz=BANDS_HZ,
        pairs=pairs,
        verdict=verdict,
        dissent=result["dissent"],
        overall=result["overall"],
    )
    # built once, so the record's table is the one printed
    table = []
    width = max([len("take"), *(len(p["take"].removeprefix("gen_")) for p in pairs)])
    table.append(f"\n{'take':<{width}} {'dFAD':>7} {'moved':>7} {'max|dB|':>8} {'@Hz':>6}"
          f" {'centroid b/c':>13} {'crest b/c':>11} {'LR b/c':>11}")
    for p in pairs:
        if p["identical"]:
            table.append(f"{p['take'].removeprefix('gen_'):<{width}} identical")
            continue
        b, c = p["base"], p["cand"]
        worst = int(np.argmax(np.abs(p["bands_delta_db"])))
        delta = f"{p['delta']:+.3f}" if "delta" in p else "unheard"
        steps = "none" if p["moved_steps"] is None else f"{p['moved_steps']:.1f}"
        table.append(
            f"{p['take'].removeprefix('gen_'):<{width}}"
            + f" {delta:>7} {steps:>7} {p['bands_delta_db'][worst]:+8.1f} {round(BANDS_HZ[worst]):>6}"
            f" {b['centroid_hz']:6.0f}/{c['centroid_hz']:<6.0f}"
            f" {b['crest_db']:5.1f}/{c['crest_db']:<5.1f}"
            f" {b['lr_corr']:5.2f}/{c['lr_corr']:<5.2f}"
        )
    if rows:
        table.append(
            "\nmoved: the most a sample of the pair's monos parts by, cand at the gain that lays it nearest base, in 16-bit steps."
            f"\nUp to {ROUNDING_STEPS}, as much as rounding makes, the pair is unheard and not scored. A pair whose takes differ in length reads none and is scored."
        )
    table.append(
        f"\n{'group':<8} {'scored':>6} {'unheard':>7} {'identical':>9}"
        f"  {'FAD w/l':>7} {'mean dFAD':>9}  {'guard w/l':>9} {'p':>7}  verdict"
    )
    for group, v in verdict.items():
        label = v["verdict"] if v["gates"] else f"({v['verdict']}, not gating)"
        counts = f"{group:<8} {v['scored']:>6} {v['unheard']:>7} {v['identical']:>9}"
        if not v["scored"]:
            table.append(f"{counts}  {label}")
            continue
        fad_test, guard = v["fad_test"], v["guard"]
        table.append(
            f"{counts}  {fad_test['wins']:>3}/{fad_test['losses']:<3} {fad_test['mean_delta']:+9.4f}"
            f"  {guard['wins']:>5}/{guard['losses']:<3} {guard['p']:7.4f}  {label}"
        )
    for group in result["dissent"]:
        table.append(f"DISSENT {group}: {DISSENT}")
    if scored:
        table.append(f"alpha {result['alpha']:.4g} a test, so one needs {result['min_untied']} untied pairs to ever reject\n")
    for style, fads in calibration.items():
        mine = [p for p in pairs if p["style"] == style and "gain" in p]
        table.append(
            f"FAD calibration, {style}: {len(fads)} references, each from the others, median {np.median(fads):.4f}"
            f" ({min(fads):.4f}..{max(fads):.4f}), so its guard's margin is {result['margin'][style]:.4f};"
            f" takes: base median {np.median([p['base']['fad'] for p in mine]):.4f},"
            f" cand median {np.median([p['cand']['fad'] for p in mine]):.4f}"
        )
    for group, v in verdict.items():
        for t in v["to_explain"]:
            table.append(
                f"TO-EXPLAIN {group}: {t['band_hz']} Hz, {t['pairs_over']} of {t['pairs']} pairs past"
                f" ±{TO_EXPLAIN_DB:g} dB, median {t['median_db']:+.1f} ({t['min_db']:+.1f}..{t['max_db']:+.1f})"
            )
    record["table"] = "\n".join(table)
    return record


def main():
    ap = argparse.ArgumentParser(description="Judge an A/B batch by measurement.")
    ap.add_argument("dir", type=Path, help="the batch: base/ and cand/ of same-named takes")
    ap.add_argument("--refs", type=Path, required=True, help="each style's reference corpus at REFS/STYLE")
    ap.add_argument(
        "--cache",
        type=Path,
        default=Path(sys.prefix) / "cache",
        help="each corpus's frames, heard on a miss (default: the venv's)",
    )
    ap.add_argument(
        "--verdicts",
        type=Path,
        default=Path(sys.prefix) / "verdicts",
        help="each verdict, under the key of what decided it (default: the venv's)",
    )
    args = ap.parse_args()
    sides = (("base", args.dir / "base"), ("cand", args.dir / "cand"))
    try:
        takes = validate(args.dir)
    except Invalid as e:
        sys.exit(f"invalid batch: {e}")
    if takes.new or takes.gone:
        print(f"unpaired, unscored: {', '.join(takes.new + takes.gone)}")
    commits = {side: read_commit(d) for side, d in sides}
    kept = args.verdicts / f"{verdict_key(batch_key(args.dir, takes, (HERE, JUDGE)), environment())}.json"
    if kept.is_file():
        record = json.loads(kept.read_text())
        print(f"kept: these bytes were judged under this judge, these corpora and this environment ({kept.name}); nothing scored")
    else:
        record = record_of(args, takes, sides)
        args.verdicts.mkdir(parents=True, exist_ok=True)
        written(kept, lambda f: f.write_text(json.dumps(record) + "\n"))
    record.update(dir=str(args.dir.resolve()), commits=commits, new=takes.new, gone=takes.gone)
    (args.dir / RECORD).write_text(json.dumps(record, indent=1) + "\n")
    (args.dir / SUMMARY).write_text(summary(record))
    print(record["table"])
    print(f"\nverdict: {record['overall']}  ({args.dir / SUMMARY})")
    if failure := exit_message(record):
        # beside the verdict: `sys.exit` would write it to stderr, which a file
        # that takes both gets before the block-buffered stdout
        # (https://docs.python.org/3/library/sys.html#sys.stdout)
        print(failure)
        sys.exit(1)


if __name__ == "__main__":
    with takestore.run():
        main()
