#!/usr/bin/env python3
"""Judges an A/B batch of a sound change by measurement. Pairs the takes a
baseline batch and a candidate batch share by name (rendered as SKILL.md's
GENERATOR loop step 5 says, which also sets up the venv this runs in),
scores both sides by their distance from real lofi, describes each pair,
and writes the verdict.

Usage: $J/bin/python ab_judge.py DIR --refs REFS [--corpus-cache CACHE] [--verdicts KEPT] [--score-identical]
  DIR holds base/ and cand/, each with the COMMIT it rendered at; writes
  `judge_local.RECORD` into DIR, and beside it `judge_local.SUMMARY`, what a
  PR body carries of it, and prints its table.
  REFS holds each style's reference corpus at REFS/STYLE: audio/ and its
  manifest.json of sha256s. A take is read against the corpus of the style
  its name carries.
  CACHE holds each corpus's FAD statistics, built on a miss.
  KEPT holds each verdict under the key of what decided it
  (`judge_local.verdict_key`), so bytes judged before, at another commit
  too, read their verdict instead of scoring again.
  --score-identical scores byte-identical pairs too: the proof that they tie.

The verdict is the controller's proposal (opinion), `verdict.judged`'s, and
this exits non-zero on REGRESSION or INSUFFICIENT. The owner's blind listen,
when given, overrides it. Every third-octave band whose difference passes
TO_EXPLAIN_DB is listed TO-EXPLAIN: a PR names its cause, but it fails
nothing.

A score is a guard against regression from a base batch to a candidate,
never an objective to maximize: lofi's character (hiss, crackle, roll-off) is
held by the descriptors and LOFI-BIBLE.md. No learned judge of preference
sits beside the distance: the two that did, Audiobox Aesthetics' CE and
TuneJury, rated a held-out reference with another style's mixed under it no
worse than the reference itself on more than 15 % of either style's. ITU-R
BS.1534-3 §4.1.2's post-screening
(https://www.itu.int/rec/R-REC-BS.1534-3-201510-I) excludes an assessor who
rates the mid-range anchor over 90 on more than 15 % of the items; that a judge is
such an assessor, the mixture such an anchor and "no worse" such a rating
is opinion (the commit that removed them holds the run).

Per-song FAD over fadtk (https://github.com/microsoft/fadtk, MIT), the
method of https://arxiv.org/abs/2311.01616 (ICASSP 2024):
- A distance no listener trained, so it guards the genre (`verdict.judged`)
  and judges no taste, which is the scorecard's and the owner's blind
  listen's.
- Each style's corpus is drawn from a Lofi Girl playlist of its own
  (its manifest), so this distance guards a take against drifting away from
  its style's real lofi. A change steers by its style's measures on
  `study/scorecard.py`'s rows, never by the distance.
- FAD is biased by its sample size (§3.3 of
  https://arxiv.org/abs/2311.01616), so both takes of a pair are scored on
  equally many frames.

The weights' licence: LAION-CLAP CC0 1.0 (its Hugging Face card at the
revision pinned below).
"""

import argparse
import contextlib
import fcntl
import functools
import hashlib
import json
import os
import sys
from importlib.metadata import version
from pathlib import Path

import fadtk.model_loader
import numpy as np
import pyloudnorm
import soundfile as sf
import torch
import torchaudio
from fadtk.fad import calc_embd_statistics, calc_frechet_distance
from huggingface_hub import hf_hub_download
from scipy import signal

# no __pycache__ beside it, since the next batch renders from a clean tree
sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
JUDGE = HERE.parent / "judge"
sys.path[:0] = [str(HERE), str(JUDGE)]
from judge_local import RECORD, SUMMARY, batch_key, environment, summary, verdict_key
from validate_batch import NAME, Invalid, scored, take_of, validate
from verdict import exit_message, judged

# the checkpoint at the revision this judge was ratified on
LAION_CLAP = (
    "lukewys/laion_clap",
    "b3708341862f581175dba5c356a4ebf74a9b6651",
    "music_audioset_epoch_15_esc_90.14.pt",
)

# fadtk's LAION-CLAP music embedding ("L-CLAP mus"): "CLAP and L-CLAP
# outperform other embeddings for AQ and MQ MOS prediction" (§4.4 of
# https://arxiv.org/abs/2311.01616)
EMBEDDING = "music"
# reference tracks left out of the statistics, so their own per-song FAD
# shows what real lofi scores (the controller's proposal)
HOLDOUT = 12
# fadtk's own resampler to a model's rate, `load_audio` in its fad.py
RESAMPLE = {
    "lowpass_filter_width": 64,
    "rolloff": 0.9475937167399596,
    "resampling_method": "sinc_interp_kaiser",
    "beta": 14.769656459379492,
}

# the floor every take gets before anything scores it: white noise over both
# engines' numerical floors, which the embedding hears (6fee79e's gain proof)
# and a listener can't (inaudible is opinion). It was calibrated at this RMS in dBFS
# under takes at this integrated loudness, lofi_audition's `TARGET_LUFS` then,
# and keeps that distance under each take's own loudness: the engines'
# numerical floors scale with the music, and a pure gain change must move a
# take and its floor together, or FAD's loudness normalization hears the
# floor move
FLOOR_CALIBRATED_DBFS = -70.0
FLOOR_CALIBRATED_LUFS = -18.0
FLOOR_RE_TAKE_DB = FLOOR_CALIBRATED_DBFS - FLOOR_CALIBRATED_LUFS

# the smoke's take, at lofi's own rate (`SAMPLE_RATE` in src/dsp.rs), the one
# a batch's takes arrive at
WARMUP_RATE = 44100
# a few of the embedding's 10 s windows (fadtk's
# `CLAPLaionModel._get_embedding`) (opinion)
WARMUP_S = 30
# the noise's RMS (opinion)
WARMUP_LEVEL = 0.25
# the gain the smoke's take is set against, so the distance isn't to itself
WARMUP_QUIETER = 0.5

# the TO-EXPLAIN threshold (opinion)
TO_EXPLAIN_DB = 3.0

# third octaves on base-2 centres, 1000·2^(k/3) Hz: 20 Hz to 16 kHz
BANDS_HZ = [1000 * 2 ** (k / 3) for k in range(-17, 13)]
# so the 20 Hz band, under 5 Hz wide, holds several bins
WELCH_NPERSEG = 1 << 15
POWER_EPS = 1e-30

# the hat band's flux, frame to frame (the controller's analysis, opinion)
HAT_HZ = (6000, 12000)
FLUX_NFFT = 4096
FLUX_HOP = 1024
# the flux's peak, as this percentile of its frames over their median
HAT_FLUX_PERCENTILE = 95
HAT_FLUX_KEY = f"hat_flux_p{HAT_FLUX_PERCENTILE}_over_median"

# a click: the CLICK_HZ high band standing CLICK_MADS median absolute
# deviations out of its own floor, events closer than CLICK_GAP_S one click
# (the controller's analysis, opinion)
CLICK_HZ = 4000
CLICK_ORDER = 4
CLICK_MADS = 12
CLICK_GAP_S = 0.005


def channels(x):
    """`(left, right)` of a frames × channels take; a mono take is both."""
    return (x, x) if x.ndim == 1 else (x[:, 0], x[:, 1])


def mono(x):
    left, right = channels(x)
    return (left + right) / 2


def floored(x, name, lufs):
    """`x`, whose integrated loudness is `lufs`, over white noise
    `FLOOR_RE_TAKE_DB` under it, the same in each channel and seeded by the
    take's name: both sides of a pair share the draw, so two identical takes
    still tie and the floor adds no variance to the pair's difference."""
    seed = int.from_bytes(hashlib.sha256(name.encode()).digest()[:8], "little")
    noise = np.random.default_rng(seed).standard_normal(len(x)).astype(np.float32)
    noise *= np.float32(10 ** ((lufs + FLOOR_RE_TAKE_DB) / 20))
    return x + (noise if x.ndim == 1 else noise[:, None])


def mono_lufs(x, sr):
    """The integrated loudness of the mono the embedding hears."""
    return pyloudnorm.Meter(sr).integrated_loudness(mono(x).astype(np.float64))


def describe(x, sr):
    left, right = channels(x)
    mid = (left + right) / 2
    f, psd = signal.welch(mid, sr, nperseg=WELCH_NPERSEG)
    df = f[1] - f[0]
    bands = [
        10 * np.log10(psd[(f >= c * 2 ** (-1 / 6)) & (f < c * 2 ** (1 / 6))].sum() * df + POWER_EPS)
        for c in BANDS_HZ
    ]
    rms = np.sqrt(np.mean(mid**2))
    freqs, _, z = signal.stft(mid, sr, nperseg=FLUX_NFFT, noverlap=FLUX_NFFT - FLUX_HOP, boundary=None)
    hat = np.abs(z[(freqs >= HAT_HZ[0]) & (freqs < HAT_HZ[1])])
    flux = np.diff(hat, axis=1).clip(min=0).sum(axis=0)
    return {
        "bands_db": bands,
        "centroid_hz": float((f * psd).sum() / psd.sum()),
        "crest_db": float(20 * np.log10(np.abs(mid).max() / rms)),
        "lr_corr": float(np.corrcoef(left, right)[0, 1]),
        "clicks_per_min": clicks_per_min(mid, sr),
        HAT_FLUX_KEY: float(np.percentile(flux, HAT_FLUX_PERCENTILE) / np.median(flux)),
    }


def clicks_per_min(mid, sr):
    sos = signal.butter(CLICK_ORDER, CLICK_HZ, "highpass", fs=sr, output="sos")
    high = signal.sosfilt(sos, mid)
    mad = np.median(np.abs(high - np.median(high)))
    over = np.flatnonzero(np.abs(high) > CLICK_MADS * mad)
    starts = over[np.insert(np.diff(over) > CLICK_GAP_S * sr, 0, True)] if over.size else over
    return starts.size / (mid.size / sr / 60)


def key(*built):
    return hashlib.sha256(json.dumps([*built, environment()]).encode()).hexdigest()[:16]


def quietest_file(caches, manifest_sha):
    # the corpus and the loudness meter set it, and measuring it decodes every
    # track
    return caches / f"{manifest_sha}-quietest-{key()}.json"


def stats_file(caches, manifest_sha, lufs):
    # keyed by everything the statistics are built from; the level is one any
    # batch louder than the quietest reference shares
    return caches / f"{manifest_sha}-{key(LAION_CLAP, EMBEDDING, HOLDOUT, RESAMPLE)}-{lufs:.2f}.npz"


def lock_file(caches, manifest_sha):
    return caches / f"{manifest_sha}.lock"


@contextlib.contextmanager
def locked(path):
    """An exclusive lock on `path`, which a process holds until it closes the
    file or exits (https://man7.org/linux/man-pages/man2/flock.2.html), so a
    judge killed mid-build leaves none behind."""
    with path.open("a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        yield


def written(path, write):
    """Calls `write` on a file beside `path`, then renames it over `path`, so
    no judge reads a half-written file, of a judge still writing it or killed
    while it wrote (https://docs.python.org/3/library/os.html#os.replace)."""
    partial = path.with_name(f".{path.name}.{os.getpid()}")
    write(partial)
    os.replace(partial, path)


@functools.cache
def clap():
    """fadtk's LAION-CLAP music model, at the pinned checkpoint, loaded once:
    every corpus's `Fad` hears through it."""
    # fadtk loads whatever sits at its checkpoint path and downloads a missing
    # one from the repo's head
    # (https://github.com/microsoft/fadtk/blob/6f815282007288a7165d037a95dacd6d783b6f32/fadtk/model_loader.py#L303-L310),
    # so only a link to the pinned one may sit there
    repo, rev, file = LAION_CLAP
    seeded(Path(hf_hub_download(repo, file, revision=rev)), Path(fadtk.model_loader.__file__).parent / ".model-checkpoints" / file)
    model = fadtk.model_loader.CLAPLaionModel(EMBEDDING)
    model.load_model()
    return model


def seeded(pinned, at):
    """Links `at` to `pinned` unless it is already, renaming the link over
    whatever sits there, so judges seeding one venv at once each leave it
    whole (https://docs.python.org/3/library/os.html#os.replace)."""
    if at.is_symlink() and at.resolve() == pinned.resolve():
        return
    at.parent.mkdir(parents=True, exist_ok=True)
    link = at.with_name(f".{at.name}.{os.getpid()}")
    link.unlink(missing_ok=True)
    link.symlink_to(pinned)
    os.replace(link, at)


class Fad:
    """Per-song FAD from a take to one style's reference corpus, over fadtk's
    LAION-CLAP embedding: the Fréchet distance between the corpus's frame
    statistics and the take's, as fadtk's `score_individual` takes it."""

    def __init__(self, refs, takes_lufs, caches):
        manifest = (refs / "manifest.json").read_bytes()
        manifest_sha = hashlib.sha256(manifest).hexdigest()
        tracks = json.loads(manifest)["tracks"]
        # by index: the corpus's names are private, and a log is pasted
        for i, t in enumerate(tracks):
            path = refs / "audio" / t["file"]
            if not path.is_file():
                sys.exit(f"reference {i} of {refs.name}'s manifest is missing; refusing the corpus")
            if hashlib.sha256(path.read_bytes()).hexdigest() != t["sha256"]:
                sys.exit(f"reference {i} of {refs.name}'s manifest doesn't match its sha256; refusing the corpus")
        self.model = clap()
        self.refs, self.manifest_sha = refs, manifest_sha
        caches.mkdir(parents=True, exist_ok=True)
        # judges that need one corpus's statistics at once build them once:
        # the rest wait, then read what the first kept
        with locked(lock_file(caches, manifest_sha)):
            self.statistics(tracks, takes_lufs, caches)

    def statistics(self, tracks, takes_lufs, caches):
        """The corpus's level, frame statistics and held-out references' FADs
        for takes at `takes_lufs`, as `caches` keeps them, else built and
        kept there."""
        refs, manifest_sha = self.refs, self.manifest_sha
        cached = quietest_file(caches, manifest_sha)
        quietest = json.loads(cached.read_text())["lufs"] if cached.exists() else None
        if quietest is None:
            quietest = min(mono_lufs(*self.read(refs, t)) for t in tracks)
            written(cached, lambda f: f.write_text(json.dumps({"lufs": quietest}) + "\n"))
        # one level for every input, the takes' unless a reference is
        # quieter, so no reference is ever raised and clipped
        self.lufs = min(takes_lufs, quietest)
        cache = stats_file(caches, manifest_sha, self.lufs)
        if cache.exists():
            with np.load(cache) as stats:
                self.mu, self.cov = stats["mu"], stats["cov"]
                self.calibration = dict(zip(stats["held"].tolist(), stats["held_fad"].tolist()))
            return
        # the lowest sha256s, a choice no file order moves
        held = {t["file"] for t in sorted(tracks, key=lambda t: t["sha256"])[:HOLDOUT]}
        frames = np.concatenate([self.embed(*self.read(refs, t)) for t in tracks if t["file"] not in held])
        self.mu, self.cov = calc_embd_statistics(frames)
        self.calibration = {f: self.score(*self.read(refs, {"file": f})) for f in sorted(held)}
        def save(partial):
            with partial.open("wb") as f:
                np.savez(
                    f,
                    lufs=self.lufs,
                    mu=self.mu,
                    cov=self.cov,
                    held=np.array(list(self.calibration)),
                    held_fad=np.array(list(self.calibration.values())),
                )

        written(cache, save)

    @staticmethod
    def read(refs, track):
        return sf.read(refs / "audio" / track["file"], dtype="float32")

    def embed(self, x, sr):
        """`x`'s frames of the embedding, at the one level every input shares."""
        heard = mono(x).astype(np.float64)
        heard *= 10 ** ((self.lufs - mono_lufs(x, sr)) / 20)
        wav = torch.from_numpy(heard.astype(np.float32))[None]
        wav = torchaudio.transforms.Resample(sr, self.model.sr, **RESAMPLE)(wav)[0]
        return self.model.get_embedding(wav.numpy())

    def distance(self, frames):
        mu, cov = calc_embd_statistics(frames)
        return float(calc_frechet_distance(self.mu, self.cov, mu, cov))

    def score(self, x, sr):
        return self.distance(self.embed(x, sr))

    def score_pair(self, base, cand):
        """Both takes' FAD on equally many embedding frames, the longer's
        thinned evenly across its length."""
        frames = [self.embed(*take) for take in (base, cand)]
        n = min(len(f) for f in frames)
        return [self.distance(f[np.linspace(0, len(f) - 1, n).round().astype(int)]) for f in frames]


def judge_device():
    """The device fadtk runs the embedding on, deterministic on CUDA."""
    device = clap().device
    if device.type == "cuda":
        # cuDNN "can be a source of nondeterminism", and the algorithm it
        # picks "may be nondeterministic, unless ... cudnn.deterministic =
        # True" (https://docs.pytorch.org/docs/2.14/notes/randomness.html),
        # which would let two identical takes' scores differ
        torch.backends.cudnn.benchmark = False
        torch.backends.cudnn.deterministic = True
    return device


def smoke():
    """fadtk's distance from a seeded noise take to itself `WARMUP_QUIETER`
    as loud, with no corpus to hand: what a new environment must still do.
    Its score, or a ValueError if it isn't finite."""
    model = clap()
    take = WARMUP_LEVEL * np.random.default_rng(0).standard_normal(WARMUP_S * WARMUP_RATE).astype(np.float32)

    def frames(x):
        wav = torchaudio.transforms.Resample(WARMUP_RATE, model.sr, **RESAMPLE)(torch.from_numpy(x)[None])[0]
        return model.get_embedding(wav.numpy())

    near = float(calc_frechet_distance(*calc_embd_statistics(frames(take)), *calc_embd_statistics(frames(take * WARMUP_QUIETER))))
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
    """The commit `side` rendered at, as SKILL.md's step 5 records it."""
    commit = side / "COMMIT"
    if not commit.exists():
        sys.exit(f"{commit} is missing, and a verdict names the commits it compared")
    return commit.read_text().strip()


def scored_rows(args, names, sides):
    """The seat a run's judge takes and `names`' rows, each take read
    against its style's corpus at its style's takes' level."""
    device = judge_device()
    by_style = {}
    for name in names:
        by_style.setdefault(NAME.fullmatch(name)["style"], []).append(name)
    corpora = {}
    for style, taken in sorted(by_style.items()):
        takes_lufs = float(np.median([mono_lufs(*sf.read(d / n, dtype="float32")) for n in taken for _, d in sides]))
        corpora[style] = Fad(args.refs / style, takes_lufs, args.corpus_cache)
    seat = {
        "judge": {
            "package": version("fadtk"),
            "embedding": clap().name,
            "checkpoint": LAION_CLAP,
            "torch": version("torch"),
            "device": str(device),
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
            x, sr = sf.read(d / name, dtype="float32")
            # the descriptors measure the take as rendered, the embedding hears it floored
            row[side] = describe(x, sr)
            takes[side] = floored(x, name, mono_lufs(x, sr)), sr
        for (side, _), score in zip(sides, fad.score_pair(takes["base"], takes["cand"]), strict=True):
            row[side]["fad"] = score
        row["bands_delta_db"] = [c - b for b, c in zip(row["base"]["bands_db"], row["cand"]["bands_db"])]
        row["delta"] = row["cand"]["fad"] - row["base"]["fad"]
        # nearer the corpus is better, so a gain is a fall in FAD
        row["gain"] = -row["delta"]
        print(f"scored {name}", flush=True)
    return seat, rows


def record_of(args, takes, changed, sides):
    """The record of a run that scores the pairs `changed` of `takes`: its
    seat, pairs, verdicts and table, with nothing of the commits."""
    seat, rows = scored_rows(args, changed, sides) if changed else ({}, {})
    pairs = [
        {"take": take_of(n), **NAME.fullmatch(n).groupdict(), "identical": n not in changed, **rows.get(n, {})}
        for n in takes.paired
    ]
    record = {"floor_re_take_db": FLOOR_RE_TAKE_DB, **seat}
    corpora = seat.get("corpora", {})
    held = {style: list(corpus["fad_calibration"].values()) for style, corpus in corpora.items()}

    result = judged(pairs, held)
    verdict = {}
    for group, g in result["groups"].items():
        members = g["changed"]
        v = {"pairs": len(members), "identical": g["identical"], "gates": group != "all", "verdict": g["verdict"]}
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
          f" {'centroid b/c':>13} {'crest b/c':>11} {'LR b/c':>11} {'clk/min b/c':>11} {'hat b/c':>11}")
    for p in pairs:
        if p["identical"]:
            table.append(f"{p['take'].removeprefix('gen_'):<{width}} identical")
            continue
        b, c = p["base"], p["cand"]
        worst = int(np.argmax(np.abs(p["bands_delta_db"])))
        table.append(
            f"{p['take'].removeprefix('gen_'):<{width}}"
            + f" {p['delta']:+6.3f} {p['bands_delta_db'][worst]:+8.1f} {round(BANDS_HZ[worst]):>6}"
            f" {b['centroid_hz']:6.0f}/{c['centroid_hz']:<6.0f}"
            f" {b['crest_db']:5.1f}/{c['crest_db']:<5.1f}"
            f" {b['lr_corr']:5.2f}/{c['lr_corr']:<5.2f}"
            f" {b['clicks_per_min']:5.0f}/{c['clicks_per_min']:<5.0f}"
            f" {b[HAT_FLUX_KEY]:5.2f}/{c[HAT_FLUX_KEY]:<5.2f}"
        )
    table.append(f"\n{'group':<8} {'pairs':>5} {'same':>4}  {'FAD w/l':>7} {'mean dFAD':>9}  {'guard w/l':>9} {'p':>7}  verdict")
    for group, v in verdict.items():
        label = v["verdict"] if v["gates"] else f"({v['verdict']}, not gating)"
        if not v["pairs"]:
            table.append(f"{group:<8} {0:>5} {v['identical']:>4}  {label}")
            continue
        fad_test, guard = v["fad_test"], v["guard"]
        table.append(
            f"{group:<8} {v['pairs']:>5} {v['identical']:>4}  {fad_test['wins']:>3}/{fad_test['losses']:<3} {fad_test['mean_delta']:+9.4f}"
            f"  {guard['wins']:>5}/{guard['losses']:<3} {guard['p']:7.4f}  {label}"
        )
    for group in result["dissent"]:
        table.append(f"DISSENT {group}: FAD significantly for base on its own test, under the guard's margin")
    if changed:
        table.append(f"alpha {result['alpha']:.4g} a test, so one needs {result['min_untied']} untied pairs to ever reject\n")
    for style, fads in held.items():
        mine = [p for p in pairs if p["style"] == style and not p["identical"]]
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
        "--corpus-cache",
        type=Path,
        default=Path(sys.prefix) / "corpus-cache",
        help="each corpus's FAD statistics, built here on a miss (default: the venv's)",
    )
    ap.add_argument(
        "--verdicts",
        type=Path,
        default=Path(sys.prefix) / "verdicts",
        help="each verdict, under the key of what decided it (default: the venv's)",
    )
    ap.add_argument("--score-identical", action="store_true", help="score byte-identical pairs too")
    args = ap.parse_args()
    sides = (("base", args.dir / "base"), ("cand", args.dir / "cand"))
    try:
        takes = validate(args.dir)
    except Invalid as e:
        sys.exit(f"invalid batch: {e}")
    if takes.new or takes.gone:
        print(f"unpaired, left out: {', '.join(takes.new + takes.gone)}")
    changed = scored(takes, args.score_identical)
    commits = {side: read_commit(d) for side, d in sides}
    manifests = {s: (args.refs / s / "manifest.json").read_bytes() for s in {NAME.fullmatch(n)["style"] for n in changed}}
    kept = args.verdicts / f"{verdict_key(batch_key(args.dir, takes.paired, changed, (HERE, JUDGE)), manifests, environment())}.json"
    if kept.is_file():
        record = json.loads(kept.read_text())
        print(f"kept: these bytes were judged under this judge, these corpora and this environment ({kept.name}); nothing scored")
    else:
        record = record_of(args, takes, changed, sides)
        args.verdicts.mkdir(parents=True, exist_ok=True)
        written(kept, lambda f: f.write_text(json.dumps(record) + "\n"))
    record.update(dir=str(args.dir.resolve()), commits=commits, new=takes.new, gone=takes.gone)
    (args.dir / RECORD).write_text(json.dumps(record, indent=1) + "\n")
    (args.dir / SUMMARY).write_text(summary(record))
    print(record["table"])
    print(f"\nverdict: {record['overall']}  ({args.dir / SUMMARY})")
    if failure := exit_message(record):
        sys.exit(failure)


if __name__ == "__main__":
    main()
