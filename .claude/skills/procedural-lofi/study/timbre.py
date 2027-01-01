"""What a track's whole mix shows, with no stem split off it: its spectrum,
stereo, transients, drum weight, swing and loudness range, the same way for a
reference and for a take.

usage: timbre.py OUT.json FILE...   in the judge's venv
"""

import json
import sys
from itertools import pairwise
from pathlib import Path

import librosa
import numpy as np
import pyloudnorm
from scipy import signal

sys.path[:0] = [str(Path(__file__).resolve().parent)]
from workers import pool

SR = 44100
HOP = 441  # 10 ms
# what the spectrum's slope is fitted over: `lofi_measure`'s `LTAS_SPAN_HZ` and
# `LTAS_BANDS_PER_OCTAVE`, so a figure here and one there mean one thing
SLOPE_HZ = (250.0, 4000.0)
SLOPE_BANDS_PER_OCTAVE = 3
WIDTH_BANDS = {"<125": (20, 125), "125-500": (125, 500), "500-2k": (500, 2000), "2k-8k": (2000, 8000)}
SILENT_DB = -50.0
WORKERS = 8
BAND_ORDER = 4
POWER_FLOOR = 1e-20
LOG_FLOOR = 1e-12
EDGE_S = 10
EDGES_MIN = 3
LOW_LO_HZ, LOW_HI_HZ = 40, 125
LOW_WIN_S = 0.03
PUNCH_HI_PCT, PUNCH_MID_PCT = 95, 50
BODY_LO_HZ, BODY_HI_HZ = 250, 2000
BODY_WIN_S = 0.05
SWING_HI_PCT, SWING_LO_PCT = 90, 10
N_FFT = 2048
FFT_HOP = 512


def band(x, lo, hi):
    sos = signal.butter(BAND_ORDER, [lo, hi], "bandpass", fs=SR, output="sos")
    return signal.sosfiltfilt(sos, x)


def power(x):
    return float(np.mean(x**2)) + POWER_FLOOR


def slope(f, by_bin):
    """The slope of the power density, in dB an octave: a least-squares fit over
    the bands of `SLOPE_HZ`, each `1 / SLOPE_BANDS_PER_OCTAVE` octave wide."""
    low, high = SLOPE_HZ
    octaves = np.arange(round(SLOPE_BANDS_PER_OCTAVE * np.log2(high / low)) + 1) / SLOPE_BANDS_PER_OCTAVE
    density = [by_bin[(f >= lo) & (f < hi)].mean() for lo, hi in pairwise(low * 2**octaves)]
    return np.polyfit(octaves[:-1], 10 * np.log10(density), 1)[0]


def env_db(x, win_s):
    win = int(win_s * SR)
    smooth = signal.fftconvolve(x**2, np.ones(win) / win, mode="same")
    return 10 * np.log10(np.maximum(smooth[::HOP], LOG_FLOOR))


def features(path):
    y, _ = librosa.load(path, sr=SR, mono=False)
    if y.ndim == 1:
        y = np.stack([y, y])
    # before the cut below: it would take off a song's soft opening and ending,
    # and `lofi_measure` reads a take's spectrum whole
    out = {"loudness_range_lu": pyloudnorm.Meter(SR).loudness_range(y.T)}
    f, by_bin = signal.periodogram(y.mean(axis=0, dtype=np.float64), SR)
    out["centroid_hz"], out["slope_db_per_octave"] = np.average(f, weights=by_bin), slope(f, by_bin)
    # the fades aren't the track's sound
    edge = int(EDGE_S * SR)
    if y.shape[1] > EDGES_MIN * edge:
        y = y[:, edge:-edge]
    left, right = y[0].astype(np.float64), y[1].astype(np.float64)
    mid, side = (left + right) / 2, (left - right) / 2
    rms = np.sqrt(power(mid))
    out["peak_rms_db"] = 20 * np.log10(np.abs(mid).max() / rms)
    for name, (lo, hi) in WIDTH_BANDS.items():
        out[f"side_mid_db {name}"] = 10 * np.log10(power(band(side, lo, hi)) / power(band(mid, lo, hi)))
    out["lr_correlation"] = float(np.corrcoef(left, right)[0, 1])

    low = env_db(band(mid, LOW_LO_HZ, LOW_HI_HZ), LOW_WIN_S)
    low = low[low > low.max() + SILENT_DB]
    out["low_punch_db"] = float(np.percentile(low, PUNCH_HI_PCT) - np.percentile(low, PUNCH_MID_PCT))
    body = env_db(band(mid, BODY_LO_HZ, BODY_HI_HZ), BODY_WIN_S)
    body = body[body > body.max() + SILENT_DB]
    out["body_swing_db"] = float(np.percentile(body, SWING_HI_PCT) - np.percentile(body, SWING_LO_PCT))

    stft = librosa.stft(mid.astype(np.float32), n_fft=N_FFT, hop_length=FFT_HOP)
    _, perc = librosa.decompose.hpss(stft)
    p_all, p_perc = np.abs(stft) ** 2, np.abs(perc) ** 2
    out["perc_share_pct"] = 100 * float(p_perc.sum() / p_all.sum())

    out["onsets_per_s"] = float(
        librosa.onset.onset_detect(y=mid.astype(np.float32), sr=SR, hop_length=FFT_HOP, units="time").size / (mid.size / SR)
    )
    return {k: float(v) for k, v in out.items()}


def one(path):
    try:
        return str(path), features(path)
    except Exception as err:  # its row holds the error, and main fails the run
        return str(path), {"error": repr(err)}


def main():
    out, files = Path(sys.argv[1]), sys.argv[2:]
    with pool(WORKERS) as workers:
        rows = dict(workers.map(one, files))
    out.write_text(json.dumps(rows, indent=0) + "\n")
    failed = sum("error" in r for r in rows.values())
    print(len(rows), "read,", failed, "failed")
    if failed:
        sys.exit(f"timbre.py: {out} holds each failure under its file")


if __name__ == "__main__":
    main()
