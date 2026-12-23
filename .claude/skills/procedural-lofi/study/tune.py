"""The tune a track's lead sings, read out of its melodic stems' notes: the one
line that keeps to the upper register, moves by the least, and sounds like
itself. A take of our own whose lead the score gives is this reading's
control."""

# a note's sound: the overtones it is weighed by against its fundamental, how
# long after its onset each level is taken, and the band its strike's noise is
HARMONICS = 6
FFT = 2048
HOP = 128
FRAMES_AVERAGED = 4
BEFORE_S, STRUCK_S, FALLEN_S = -0.06, 0.06, 0.30
STRIKE_S = 0.02
NOISE_HZ = (4000, 9000)
PARTIAL_WIDTH = 0.025
LEVEL_FLOOR = 1e-12
# a harmonic already sounding counts as this share of its level at least
RISE_FLOOR = 0.02
# a note under one struck this long before it, or that soon after it, that
# still sounds is no top note
UNDER_S = 0.35
WITH_S = 0.05
# what the line pays a semitone for a move wider than a tone, and what a note's
# sound weighs, each against the most its register does
MOVE_COST = 0.15
FREE_SEMITONES = 2
SOUND_WEIGHT = 0.8
# each class a discriminant is fitted on holds at least this many notes, and
# the fit and the line feed each other until they settle or for this long
MIN_CLASS = 6
ROUNDS = 8


def sounds(notes, audio, rate):
    """Each note's sound, a row: its overtones' rise at its onset against its
    fundamental's, how far that falls, and how noisy its strike is, in dB."""
    import librosa
    import numpy as np

    power = np.abs(librosa.stft(audio, n_fft=FFT, hop_length=HOP)) ** 2

    def frame(t):
        return int(np.clip(round(t * rate / HOP), 0, power.shape[1] - 1))

    def level(t, hz):
        centre = hz / rate * FFT
        reach = max(1.5, centre * PARTIAL_WIDTH)
        lo, hi = int(max(centre - reach, 1)), int(min(centre + reach + 1, power.shape[0]))
        at = frame(t)
        return power[lo:hi, at : at + FRAMES_AVERAGED].max(axis=0).mean() if hi > lo else 0.0

    def noise(t):
        lo, hi = (int(hz / rate * FFT) for hz in NOISE_HZ)
        at = frame(t)
        return power[lo:hi, at : at + FRAMES_AVERAGED].mean()

    rows = []
    for start, _, pitch, _ in notes:
        partials = librosa.midi_to_hz(pitch) * np.arange(1, HARMONICS + 1)
        before = np.array([level(start + BEFORE_S, hz) for hz in partials])
        struck = np.array([level(start + STRUCK_S, hz) for hz in partials])
        rise = librosa.power_to_db(np.maximum(struck - before, RISE_FLOOR * struck), amin=LEVEL_FLOOR, top_db=None)
        fall = librosa.power_to_db(level(start + FALLEN_S, partials[0]), amin=LEVEL_FLOOR) - librosa.power_to_db(struck[0], amin=LEVEL_FLOOR)
        strike = librosa.power_to_db(max(noise(start + STRIKE_S) - noise(start + BEFORE_S), 0.0), amin=LEVEL_FLOOR)
        rows.append([*(rise[1:] - rise[0]), fall, strike - rise[0]])
    return np.array(rows)


def tops(notes):
    """`notes` with none higher sounding when they start."""
    return [
        (start, end, pitch, amp)
        for start, end, pitch, amp in notes
        if not any(p > pitch and start - UNDER_S <= s < start + WITH_S and e > start for s, e, p, _ in notes)
    ]


def register(pitches):
    """How far each of `pitches` sits to the upper of the two registers Otsu's
    threshold parts them into, from -1 at the lower's mean to 1 at the upper's
    (Otsu, IEEE Trans. SMC 9(1), 1979)."""
    import numpy as np

    def parted(cut):
        return pitches[pitches < cut], pitches[pitches >= cut]

    def between(cut):
        low, high = parted(cut)
        return low.size * high.size * (low.mean() - high.mean()) ** 2

    cut = max(np.unique(pitches)[1:], key=between)
    low, high = parted(cut)
    return np.clip((pitches - cut) / (high.mean() - low.mean()), -1, 1)


def line(pitches, worth):
    """The notes of the line worth most, as a mask: the sum of its notes'
    `worth` less what its moves cost, found as Viterbi's best path is."""
    import numpy as np

    best, came_from = worth.copy(), np.full(pitches.size, -1)
    for i in range(1, pitches.size):
        joined = best[:i] - MOVE_COST * np.maximum(np.abs(pitches[:i] - pitches[i]) - FREE_SEMITONES, 0)
        if joined.max() > 0:
            best[i] += joined.max()
            came_from[i] = joined.argmax()
    chosen, at = np.zeros(pitches.size, bool), int(best.argmax())
    while at >= 0:
        chosen[at] = True
        at = came_from[at]
    return chosen


def tune(notes, audio, rate):
    """The lead's notes among `notes`, (start s, end s, MIDI, amplitude) rows by
    start. The first line is the upper register's; each after it is weighed by
    how much more its notes sound like the last one's than like the rest."""
    import numpy as np
    from sklearn.discriminant_analysis import LinearDiscriminantAnalysis

    upper = tops(notes)
    pitches = np.array([pitch for _, _, pitch, _ in upper])
    if np.unique(pitches).size < 2:
        return upper
    high, heard = register(pitches), sounds(upper, audio, rate)
    sung = line(pitches, high)
    for _ in range(ROUNDS):
        if min(sung.sum(), (~sung).sum()) < MIN_CLASS:
            break
        # as likely the lead's as not before it is heard, whatever share the
        # last line took
        fit = LinearDiscriminantAnalysis(solver="lsqr", shrinkage="auto", priors=(0.5, 0.5)).fit(heard, sung)
        again = line(pitches, high + SOUND_WEIGHT * fit.decision_function(heard))
        if (again == sung).all():
            break
        sung = again
    return [note for note, is_sung in zip(upper, sung) if is_sung]
