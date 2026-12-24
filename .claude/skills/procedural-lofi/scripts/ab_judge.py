#!/usr/bin/env python3
"""Judges an A/B batch of a sound change by measurement. Pairs the takes a
baseline batch and a candidate batch share by name (rendered as SKILL.md's
"Judging a change" says, which also sets up the venv this runs in),
scores both sides by their distance from real lofi, describes each pair,
and writes the verdict. A pair whose mono moved by less than the floor both
sides are scored over (`unmoved`) counts as the same, unscored.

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
TuneJury, rated a held-out reference with another style's mixed under it no
worse than the reference itself on 3 to 12 of each style's 12 (#168 holds the
run).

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
    corpus_frames,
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


def unmoved(base, cand, lufs):
    """Whether `cand` differs from `base`, a take whose integrated loudness is
    `lufs`, by less than the noise `floored` puts under both, in the mono the
    embedding hears: such a pair's scores part by chance alone, and its vote
    would drown those of the takes a change did move."""
    if len(base) != len(cand):
        return False
    moved = mono(cand).astype(np.float64) - mono(base)
    return 10 * np.log10(np.mean(moved**2) + POWER_EPS) < lufs + FLOOR_RE_TAKE_DB


def describe(x, sr, lufs):
    """What the table says of `x`, whose integrated loudness is `lufs`. No
    entry moves with its level, which `lofi_audition` sets, lower where the
    take's peak would pass full scale."""
    left, right = channels(x)
    mid = (left + right) / 2
    f, psd = signal.welch(mid, sr, nperseg=WELCH_NPERSEG)
    df = f[1] - f[0]
    bands = [
        10 * np.log10(psd[(f >= c * 2 ** (-1 / 6)) & (f < c * 2 ** (1 / 6))].sum() * df + POWER_EPS) - lufs
        for c in BANDS_HZ
    ]
    rms = np.sqrt(np.mean(mid**2))
    return {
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
    # the corpus, the hearing (`hearing.corpus_frames`) and the level; the level
    # is one any batch louder than the quietest reference shares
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
            frames = self.corpus(tracks, takes_lufs, caches)
        self.distance = against(frames)

    def corpus(self, tracks, takes_lufs, caches):
        """The corpus's frames, its level and held-out references' FADs set,
        for takes at `takes_lufs`, as `caches` keeps them, else heard and kept
        there."""
        cached = quietest_file(caches, self.manifest_sha)
        if cached.exists():
            lowest = json.loads(cached.read_text())["lufs"]
        else:
            lowest = quietest(path for path, _ in tracks)
            written(cached, lambda f: f.write_text(json.dumps({"lufs": lowest}) + "\n"))
        # one level for every input, the takes' unless a reference is
        # quieter, so no reference is ever raised and clipped
        self.lufs = min(takes_lufs, lowest)
        cache = corpus_file(caches, self.manifest_sha, self.lufs)
        if cache.exists():
            with np.load(cache) as kept:
                self.calibration = dict(zip(kept["held"].tolist(), kept["held_fad"].tolist()))
                return kept["frames"]
        frames, self.calibration = corpus_frames(self.model, tracks, self.lufs)

        def save(partial):
            with partial.open("wb") as f:
                np.savez(
                    f,
                    frames=frames,
                    held=np.array(list(self.calibration)),
                    held_fad=np.array(list(self.calibration.values())),
                )

        written(cache, save)
        return frames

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
    """Every band some pair moves past TO_EXPLAIN_DB, with how many pairs do
    and the band's median and range over all of them."""
    deltas = np.array([p["bands_delta_db"] for p in pairs])
    rows = []
    for i, hz in enumerate(BANDS_HZ):
        over = int((np.abs(deltas[:, i]) > TO_EXPLAIN_DB).sum())
        if over:
            col = deltas[:, i]
            rows.append(
                {
                    "band_hz": round(hz),
                    "pairs_over": over,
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


def scored_rows(args, names, sides, lufs):
    """The seat a run's judge takes and `names`' rows, each take, whose
    loudness `lufs` holds by its path, read against its style's corpus at its
    style's takes' level."""
    by_style = {}
    for name in names:
        by_style.setdefault(NAME.fullmatch(name)["style"], []).append(name)
    corpora = {}
    for style, taken in sorted(by_style.items()):
        takes_lufs = float(np.median([lufs[d / n] for n in taken for _, d in sides]))
        corpora[style] = Fad(args.refs / style, takes_lufs, args.cache)
    seat = {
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
    rows = {}
    for name in names:
        style = NAME.fullmatch(name)["style"]
        fad = corpora[style]
        row = rows[name] = {}
        takes = {}
        for side, d in sides:
            x, sr = read(d / name)
            # the descriptors measure the take as rendered, the embedding hears it floored
            row[side] = describe(x, sr, lufs[d / name])
            takes[side] = floored(x, name, lufs[d / name]), sr
        for (side, _), score in zip(sides, fad.score_pair(takes["base"], takes["cand"]), strict=True):
            row[side]["fad"] = score
        row["bands_delta_db"] = [c - b for b, c in zip(row["base"]["bands_db"], row["cand"]["bands_db"])]
        row["delta"] = row["cand"]["fad"] - row["base"]["fad"]
        # nearer the corpus is better, so a gain is a fall in FAD
        row["gain"] = -row["delta"]
        print(f"scored {name}", flush=True)
    return seat, rows


def record_of(args, takes, sides):
    """The record of a run that scores the pairs of `takes` the judge hears
    move: its seat, pairs, verdicts and table, with nothing of the commits."""
    lufs = {d / n: mono_lufs(*read(d / n)) for n in takes.differ for _, d in sides}
    base, cand = (d for _, d in sides)
    changed = [n for n in takes.differ if not unmoved(read(base / n)[0], read(cand / n)[0], lufs[base / n])]
    seat, rows = scored_rows(args, changed, sides, lufs) if changed else ({}, {})
    pairs = [
        {"take": take_of(n), **NAME.fullmatch(n).groupdict(), "same": n not in changed, **rows.get(n, {})}
        for n in takes.paired
    ]
    record = {"floor_re_take_db": FLOOR_RE_TAKE_DB, **seat}
    corpora = seat.get("corpora", {})
    held = {style: list(corpus["fad_calibration"].values()) for style, corpus in corpora.items()}

    result = judged(pairs, held, replaced(takes))
    verdict = {}
    for group, g in result["groups"].items():
        members = g["changed"]
        v = {"pairs": len(members), "same": g["same"], "gates": group != "all", "verdict": g["verdict"]}
        if members:
            v["fad_test"] = {**g["fad_test"], "mean_delta": float(np.mean([p["delta"] for p in members]))}
            v["guard"] = g["guard"]
            v["to_explain"] = to_explain(members)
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
    table.append(f"\n{'take':<{width}} {'dFAD':>6} {'max|dB|':>8} {'@Hz':>6}"
          f" {'centroid b/c':>13} {'crest b/c':>11} {'LR b/c':>11}")
    for p in pairs:
        if p["same"]:
            table.append(f"{p['take'].removeprefix('gen_'):<{width}} same")
            continue
        b, c = p["base"], p["cand"]
        worst = int(np.argmax(np.abs(p["bands_delta_db"])))
        table.append(
            f"{p['take'].removeprefix('gen_'):<{width}}"
            + f" {p['delta']:+6.3f} {p['bands_delta_db'][worst]:+8.1f} {round(BANDS_HZ[worst]):>6}"
            f" {b['centroid_hz']:6.0f}/{c['centroid_hz']:<6.0f}"
            f" {b['crest_db']:5.1f}/{c['crest_db']:<5.1f}"
            f" {b['lr_corr']:5.2f}/{c['lr_corr']:<5.2f}"
        )
    table.append(f"\n{'group':<8} {'pairs':>5} {'same':>4}  {'FAD w/l':>7} {'mean dFAD':>9}  {'guard w/l':>9} {'p':>7}  verdict")
    for group, v in verdict.items():
        label = v["verdict"] if v["gates"] else f"({v['verdict']}, not gating)"
        if not v["pairs"]:
            table.append(f"{group:<8} {0:>5} {v['same']:>4}  {label}")
            continue
        fad_test, guard = v["fad_test"], v["guard"]
        table.append(
            f"{group:<8} {v['pairs']:>5} {v['same']:>4}  {fad_test['wins']:>3}/{fad_test['losses']:<3} {fad_test['mean_delta']:+9.4f}"
            f"  {guard['wins']:>5}/{guard['losses']:<3} {guard['p']:7.4f}  {label}"
        )
    if quiet := len(takes.differ) - len(changed):
        table.append(f"{quiet} of the same moved, by less than the judge's floor, {-FLOOR_RE_TAKE_DB:g} dB under the take")
    for group in result["dissent"]:
        table.append(f"DISSENT {group}: {DISSENT}")
    if changed:
        table.append(f"alpha {result['alpha']:.4g} a test, so one needs {result['min_untied']} untied pairs to ever reject\n")
    for style, fads in held.items():
        mine = [p for p in pairs if p["style"] == style and not p["same"]]
        table.append(
            f"FAD calibration, {style}: {len(fads)} held-out references, median {np.median(fads):.4f}"
            f" ({min(fads):.4f}..{max(fads):.4f}), so its guard's margin is {result['margin'][style]:.4f};"
            f" takes: base median {np.median([p['base']['fad'] for p in mine]):.4f},"
            f" cand median {np.median([p['cand']['fad'] for p in mine]):.4f}"
        )
    for group, v in verdict.items():
        for t in v.get("to_explain", []):
            table.append(
                f"TO-EXPLAIN {group}: {t['band_hz']} Hz, {t['pairs_over']} of {v['pairs']} pairs past"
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
