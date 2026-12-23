"""The melody a track's lead sings, picked out of its melodic stems' notes: the
one line that keeps to the high register, moves by the least, and sounds like
itself. Every setting here and in `analyze.LEAD_READ` but the STFT's and the
lowest pitch was chosen on takes of our own, whose leads their scores give."""

# a note's sound is its harmonics from the fundamental up
HARMONICS = 8
FFT = 2048
HOP = 128
# each read over this many frames, once from just before the note's onset, for
# what sounds there without it, and once from where it has spoken
FRAMES_AVERAGED = 4
BEFORE_S, SPOKEN_S = -0.06, 0.06
# a note is hidden by a higher one that still sounds, struck this long before
# it at most or this soon after it: past that, a held note no longer hides what
# is struck under it, since a lead may sing on under a long chord
UNDER_S = 0.35
WITH_S = 0.05
# what the line pays a semitone for a move wider than a pentatonic scale's
# steps, and what a note's sound weighs, each against `height`
MOVE_COST = 0.2
FREE_SEMITONES = 3
SOUND_WEIGHT = 0.8
# fewer notes than this in the line, or left out of it, are no sound to learn,
# and scikit-learn raises on as few as one of each
# (https://github.com/scikit-learn/scikit-learn/blob/1.10.0/sklearn/discriminant_analysis.py#L684-L687)
MIN_CLASS = 6


def sounds(notes, audio, rate):
    """Each note's sound, a row: how much its overtones rise at its onset, in
    dB against its fundamental's rise."""
    import librosa
    import numpy as np

    starts, _, pitches, _ = np.array(notes).T
    power = np.abs(librosa.stft(audio, n_fft=FFT, hop_length=HOP)) ** 2
    hz = librosa.fft_frequencies(sr=rate, n_fft=FFT)

    def harmonics(after):
        first = np.round((starts + after) * rate / HOP).astype(int)
        frames = np.clip(first + np.arange(FRAMES_AVERAGED)[:, None], 0, power.shape[1] - 1)
        level = power[:, frames].mean(axis=1)
        return librosa.f0_harmonics(level, f0=librosa.midi_to_hz(pitches), freqs=hz, harmonics=np.arange(1, HARMONICS + 1))

    fundamental, *overtones = librosa.power_to_db(np.maximum(harmonics(SPOKEN_S) - harmonics(BEFORE_S), 0))
    return np.array(overtones).T - fundamental[:, None]


def tops(notes):
    """The `notes` no higher one hides: one struck from `UNDER_S` before to
    `WITH_S` after, and still sounding."""
    return [
        (start, end, pitch, amp)
        for start, end, pitch, amp in notes
        if not any(p > pitch and start - UNDER_S <= s < start + WITH_S and e > start for s, e, p, _ in notes)
    ]


def height(pitches):
    """How far each of `pitches` sits above the middle between the centers of
    their low and their high register, in units of the distance between the
    two, at most one either way."""
    import numpy as np
    from sklearn.cluster import KMeans

    # from the extremes, so nothing is drawn
    registers = KMeans(2, init=[[pitches.min()], [pitches.max()]]).fit(pitches[:, None])
    low, high = sorted(registers.cluster_centers_.ravel())
    return np.clip((pitches - (low + high) / 2) / (high - low), -1, 1)


def best_line(pitches, worth):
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


def log_odds(heard, sung):
    """The log odds that each note's sound, a row of `heard`, is the `sung`
    notes' and not the rest's, were the two as many."""
    from sklearn.discriminant_analysis import LinearDiscriminantAnalysis

    return LinearDiscriminantAnalysis(solver="lsqr", shrinkage="auto", priors=(0.5, 0.5)).fit(heard, sung).decision_function(heard)


def lead_among(notes, audio, rate):
    """The lead's among `notes`, (start s, end s, MIDI, amplitude) rows by
    start: the line of the high register, read again with each note weighed by
    how much more it sounds like that line's notes than like the rest."""
    import numpy as np

    unhidden = tops(notes)
    pitches = np.array([pitch for _, _, pitch, _ in unhidden])
    if np.unique(pitches).size < 2:
        return unhidden
    high, heard = height(pitches), sounds(unhidden, audio, rate)
    sung = best_line(pitches, high)
    if min(sung.sum(), (~sung).sum()) >= MIN_CLASS:
        sung = best_line(pitches, high + SOUND_WEIGHT * log_odds(heard, sung))
    return [note for note, is_sung in zip(unhidden, sung) if is_sung]
