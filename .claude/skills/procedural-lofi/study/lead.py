"""The melody a track's lead sings, picked out of its melodic stems' notes: the
one line that keeps to the upper register, moves by the least, and sounds like
itself. A take of our own whose lead the score gives is this reading's control,
and the settings here are the ones that found it best, as the commit that set
them records."""

# a note's sound: its harmonics from the fundamental up, over the frames from
# just before its onset and from where it has spoken, and its strike's noise,
# over the frames from its onset, in a band above most of what sustains
HARMONICS = 6
FFT = 2048
HOP = 128
FRAMES_AVERAGED = 4
BEFORE_S, STRUCK_S, SPOKEN_S = -0.06, 0.02, 0.06
NOISE_HZ = (4000, 9000)
# a note is no top note under a higher one that still sounds, struck this long
# before it at most or this soon after it: past that, a held note no longer
# hides what is struck under it, since a lead may sing on under a long chord
UNDER_S = 0.35
WITH_S = 0.05
# what the line pays a semitone for a move wider than a tone, and what a note's
# sound weighs, each against `height`
MOVE_COST = 0.15
FREE_SEMITONES = 2
SOUND_WEIGHT = 0.8
# each class the discriminant is fitted on holds at least this many notes
MIN_CLASS = 6


def sounds(notes, audio, rate):
    """Each note's sound, a row: how much its overtones and its strike's noise
    rise at its onset, in dB against its fundamental's rise."""
    import librosa
    import numpy as np

    starts, _, pitches, _ = np.array(notes).T
    power = np.abs(librosa.stft(audio, n_fft=FFT, hop_length=HOP)) ** 2
    hz = librosa.fft_frequencies(sr=rate, n_fft=FFT)
    band = (hz >= NOISE_HZ[0]) & (hz < NOISE_HZ[1])

    def spectra(after):
        first = np.round((starts + after) * rate / HOP).astype(int)
        frames = first + np.arange(FRAMES_AVERAGED)[:, None]
        return power[:, np.clip(frames, 0, power.shape[1] - 1)].mean(axis=1)

    def harmonics(at):
        return librosa.f0_harmonics(at, f0=librosa.midi_to_hz(pitches), freqs=hz, harmonics=np.arange(1, HARMONICS + 1))

    def rise(level, after):
        return librosa.power_to_db(np.maximum(level(spectra(after)) - level(spectra(BEFORE_S)), 0))

    fundamental, *overtones = rise(harmonics, SPOKEN_S)
    strike = rise(lambda at: at[band].mean(axis=0), STRUCK_S)
    return np.array([*overtones, strike]).T - fundamental[:, None]


def tops(notes):
    """`notes` with none higher that still sounds struck from `UNDER_S` before
    them to `WITH_S` after."""
    return [
        (start, end, pitch, amp)
        for start, end, pitch, amp in notes
        if not any(p > pitch and start - UNDER_S <= s < start + WITH_S and e > start for s, e, p, _ in notes)
    ]


def height(pitches):
    """How high each of `pitches` sits: from the lowest of the upper of the two
    registers Otsu's threshold parts them into (IEEE Trans. SMC 9(1), 1979), in
    units of the distance between the two's means, at most one either way."""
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


def lead_among(notes, audio, rate):
    """The lead's among `notes`, (start s, end s, MIDI, amplitude) rows by
    start: the line of the upper register, read again with each note weighed by
    how much more it sounds like that line's notes than like the rest."""
    import numpy as np
    from sklearn.discriminant_analysis import LinearDiscriminantAnalysis

    upper = tops(notes)
    pitches = np.array([pitch for _, _, pitch, _ in upper])
    if np.unique(pitches).size < 2:
        return upper
    high, heard = height(pitches), sounds(upper, audio, rate)
    sung = line(pitches, high)
    if min(sung.sum(), (~sung).sum()) >= MIN_CLASS:
        # as likely the lead's as not before it is heard, whatever share the
        # first line took
        fit = LinearDiscriminantAnalysis(solver="lsqr", shrinkage="auto", priors=(0.5, 0.5)).fit(heard, sung)
        sung = line(pitches, high + SOUND_WEIGHT * fit.decision_function(heard))
    return [note for note, is_sung in zip(upper, sung) if is_sung]
