"""A signal's power by frequency, and the two figures a mix's is read by, as
`lofi_measure` reads a take's (tools/src/spectrum.rs)."""

from itertools import pairwise

import numpy as np
from scipy import signal

# what a slope is fitted over: `lofi_measure`'s `LTAS_SPAN_HZ` and
# `LTAS_BANDS_PER_OCTAVE`, so a figure here and one there mean one thing
SLOPE_HZ = (250.0, 4000.0)
SLOPE_BANDS_PER_OCTAVE = 3


def spectrum(x, sr):
    """Each bin's frequency and its power, of the whole of `x`, a mono at `sr`,
    unwindowed; DC, which is no frequency, is left out."""
    f, power = signal.periodogram(x, sr)
    return f[1:], power[1:]


def centroid(f, power):
    """The mean of the frequencies `f`, each weighed by its `power`."""
    return float((f * power).sum() / power.sum())


def slope(f, power):
    """How the power a hertz changes, in dB an octave: the least-squares fit
    over the bands of `SLOPE_HZ`, each `1 / SLOPE_BANDS_PER_OCTAVE` octave
    wide."""
    low, high = SLOPE_HZ
    octaves = np.arange(round(SLOPE_BANDS_PER_OCTAVE * np.log2(high / low)) + 1) / SLOPE_BANDS_PER_OCTAVE
    density = [power[(f >= lo) & (f < hi)].mean() for lo, hi in pairwise(low * 2**octaves)]
    return float(np.polyfit(octaves[:-1], 10 * np.log10(density), 1)[0])
