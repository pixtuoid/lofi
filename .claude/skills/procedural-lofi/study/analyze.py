"""What a Lofi Girl track does, from its stems: the drums' grid and sound, the
bass, the harmony, the lead. A take of our own goes through the same code,
so its known score is this measure's control.

  analyze.py DIR STYLE PREFIX

DIR holds `split.py`'s index; PREFIX picks the stems: STYLE's references,
`STYLE-`, or a card's takes of it, `take-`; both go through the same code, and
STYLE sets the tempo prior their beat grids are read under. It runs in the venv
`venv.sh` makes of `venvs/analyze`.

Each track's statistics, its drum grid and chord counts among them, land in
DIR's study*.json, which stays private: only their quartiles are committed,
in targets.json. Its notes are discarded.
"""

import json
import sys
import tempfile
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from grid import BEATS_PER_BAR, STEPS, has_kit, in_whole_bars, likeness, placement, whole_bars, with_kick, without_grid
from lead import lead_among
from stemsplit import indexed, picked, powers
from workers import pool

SR = 22050
HOP = 256
KICK, SNARE, HAT = 0, 1, 2
NMF_FFT, NMF_ITER = 1024, 120
# where each voice may sit: a kick's click and a snare's rattle overlap the
# hat's floor, but a hat holds nothing under it
VOICE_BANDS = ((20, 200), (150, 6000), (3000, 11025))
HIT_DELTA = 0.12
WAIT_FRAMES = 6
STACK_S = 0.03
NEAR_S = 0.05
OFF_EIGHTH = (0.40, 0.70)
# a drum's sound is read by frames long enough that a 50 Hz kick's level doesn't
# ripple with its wave, and short enough not to smear a hat's: Praat names both
# sides and takes 3.2 periods of the lowest pitch
# (<https://www.fon.hum.uva.nl/praat/manual/Sound__To_Intensity___.html>); one
# is enough in the kick's band, as the PR that set it measures
SOUND_FFT, SOUND_HOP = 512, 32
BED_LENGTH_S = 0.05
# a voice's hits add, at the median, at least this many times the power that
# sounds before them in its band: `drum_hits` picks the moments a steady noise
# rises, so the false kicks it finds in a rumble add nearly as much, and the
# playlists' faintest hats little more
CLEAR_RISE = 4.0
DECAY_DB = 20.0
PITCH = {
    "C": 0, "C#": 1, "Db": 1, "D": 2, "D#": 3, "Eb": 3, "E": 4, "F": 5, "F#": 6, "Gb": 6,
    "G": 7, "G#": 8, "Ab": 8, "A": 9, "A#": 10, "Bb": 10, "B": 11, "Cb": 11,
}
TEMPO_AGREES = 0.08
# the tempo prior a beat grid is checked against: `librosa.feature.tempo`'s
# default, log-normal over log2 of the tempo
# (https://github.com/librosa/librosa/blob/1.1.0/librosa/feature/rhythm.py#L527),
# so its width is in octaves, centred on the literature's sweet spot in
# LOFI-BIBLE.md's BPM row; the width is the one that agreed most with the hand
# hints it replaced, as the commit that set it records
PRIOR_BPM = 77.0
PRIOR_OCTAVES = 0.5
# a style whose tracks that centre reads at a half or two thirds of their tempo,
# centred on their median instead, as the commit that set it records
STYLE_PRIOR_BPM = {"house": 121.0}
# who a beat grid is from where the prior overruled Beat This!
OVERRULED = "form"
# Krumhansl & Kessler's key profiles (1982, <https://doi.org/10.1037/0033-295X.89.4.334>),
# from each key's tonic up, as <https://rnhart.net/articles/key-finding/> tabulates them
MAJOR = (6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88)
MINOR = (6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17)
PENTATONIC = {"major": {0, 2, 4, 7, 9}, "minor": {0, 3, 5, 7, 10}}
ERROR_CHARS = 300
# as many of the longest tracks at once as the owner's Mac's memory holds with
# room for what else runs (the commit that set it records one's peak)
WORKERS = 4
PITCH_CLASSES = 12
NMF_INIT_LO, NMF_INIT_HI = 0.5, 1.0
NMF_FLOOR = 1e-9
LEVEL_PERCENTILE = 99.5
PEAK_MAX_FRAMES = 3
PEAK_AVG_FRAMES = 10
HIT_LEVEL_FRAMES = 4
LEVEL_FLOOR = 1e-6
MIN_CLEAR_HITS = 4
BEAT_TIGHTNESS = 400.0
ON_BEAT_EARLY, ON_BEAT_LATE = 0.12, 0.88
MIN_OFF_EIGHTHS = 8
MIN_ON_BEATS = 8
MIN_LINE_NOTES = 8
NO_KEY_R = -2.0
CYCLE_BARS = (1, 2, 3, 4, 6, 8, 12, 16)
CYCLE_MARGIN = 0.03
REPEAT_LAGS = (4, 8, 16)
REGISTER_PERCENTILES = [10, 50, 90]
BASS_REGISTER_PERCENTILES = [5, 25, 50, 75, 95]
STEP_SEMITONES = 2
# notes struck further apart than this are no move from one to the next,
# however long the first is held
PHRASE_GAP_S = 2.0
BASS_LOW_HZ, BASS_HIGH_HZ = 28.0, 400.0
# whole samples to a `swift_f0.FRAME_PERIOD`
BASS_SR = 4000
# over three periods of `BASS_LOW_HZ`
BASS_FRAME = 512
# what the separation leaves in a bass's rests has a pitch too: under its
# loudest by this, it is no note
BASS_FLOOR_DB = 40.0
OTHER_LOW_HZ, OTHER_HIGH_HZ = 80.0, 2400.0
# the notes a lead is picked from: struck clearly, however short or faint, and
# no higher than a lead's, where a split's hiss reads as notes
LEAD_READ = {
    "onset_threshold": 0.6,
    "frame_threshold": 0.2,
    "minimum_note_length": 70.0,
    "minimum_frequency": OTHER_LOW_HZ,
    "maximum_frequency": 1400.0,
    # off, since it adds notes that no onset starts
    # (https://github.com/spotify/basic-pitch/blob/v0.4.0/basic_pitch/note_creation.py#L436)
    "melodia_trick": False,
}
KICK_LENGTH_S = 0.3
SNARE_LENGTH_S = 0.3
HAT_LENGTH_S = 0.12


def stem(root, name):
    import librosa

    y, _ = librosa.load(root / f"{name}.flac", sr=SR, mono=True)
    return y


def drum_hits(drums):
    """The drum stem's hits by NMF with band-bound templates: each voice's
    template starts as noise over its band and stays zero outside it, as
    multiplicative updates keep a zero, so overlapping hits still split.
    Returns (time, voice, level dB) rows."""
    import librosa
    import numpy as np
    from sklearn.decomposition import NMF

    spec = np.abs(librosa.stft(drums, n_fft=NMF_FFT, hop_length=HOP))
    freqs = librosa.fft_frequencies(sr=SR, n_fft=NMF_FFT)
    rng = np.random.default_rng(0)
    templates = np.stack([((freqs >= lo) & (freqs < hi)) * rng.uniform(NMF_INIT_LO, NMF_INIT_HI, freqs.size) for lo, hi in VOICE_BANDS])
    gains = rng.uniform(NMF_INIT_LO, NMF_INIT_HI, (spec.shape[1], len(VOICE_BANDS))) * spec.mean()
    model = NMF(n_components=len(VOICE_BANDS), init="custom", solver="mu", beta_loss="kullback-leibler", max_iter=NMF_ITER)
    active = model.fit_transform((spec.T + NMF_FLOOR).astype(np.float64), W=gains, H=templates)
    rows = []
    for voice, track in zip((KICK, SNARE, HAT), active.T):
        top = float(np.percentile(track, LEVEL_PERCENTILE)) or 1.0
        flux = np.maximum(0.0, np.diff(track, prepend=track[0]))
        frames = librosa.util.peak_pick(flux, pre_max=PEAK_MAX_FRAMES, post_max=PEAK_MAX_FRAMES, pre_avg=PEAK_AVG_FRAMES, post_avg=PEAK_AVG_FRAMES, delta=HIT_DELTA * top, wait=WAIT_FRAMES)
        rows += [(f * HOP / SR, voice, 20 * np.log10(track[f : f + HIT_LEVEL_FRAMES].max() / top + LEVEL_FLOOR)) for f in frames]
    rows = np.array(sorted(rows)) if rows else np.zeros((0, 3))
    # a kick's click sounds in the snare's band too, and a kick under a snare
    # is rare: a hit with a kick on it is that kick
    kicks = rows[rows[:, 1] == KICK, 0]
    stacked = np.array([v == SNARE and kicks.size and np.abs(kicks - t).min() < STACK_S for t, v, _ in rows], dtype=bool)
    rows = rows[~stacked]
    return rows[:, 0], rows[:, 1].astype(int), rows[:, 2]


def prior_bpm_of(style):
    """The BPM the tempo prior of `style`'s beat grids is centred on."""
    return STYLE_PRIOR_BPM.get(style, PRIOR_BPM)


def beat_grid(mix, drums, times, voices, prior_bpm):
    """Beats, tempo, the first downbeat's index, the share of 4-beat bars and
    who said so. Beat This! (Foscarin et al., ISMIR 2024) unless it disagrees
    with the drums' tempo under the prior centred on `prior_bpm`: on swung beats
    Beat This! reads 2/3 or 3/2 of it. Then librosa's tracker follows the
    prior's tempo, and the downbeat puts the kicks on 1 and the snares on 2 and
    4."""
    import librosa
    import numpy as np
    from beat_this.inference import File2Beats

    beats, downbeats = File2Beats(checkpoint_path="final0", device="cpu", dbn=False)(str(mix))
    beats, downbeats = np.asarray(beats), np.asarray(downbeats)
    ibi = float(np.median(np.diff(beats)))
    onset = librosa.onset.onset_strength(y=drums, sr=SR, hop_length=HOP)
    prior = float(librosa.feature.tempo(onset_envelope=onset, sr=SR, hop_length=HOP, start_bpm=prior_bpm, std_bpm=PRIOR_OCTAVES)[0])
    if abs(60.0 / ibi / prior - 1.0) <= TEMPO_AGREES:
        first = int(np.argmin(np.abs(beats - downbeats[0])))
        lengths = np.round(np.diff(downbeats) / ibi)
        return beats, 60.0 / ibi, first, round(float(np.mean(lengths == BEATS_PER_BAR)), 3) if lengths.size else 0.0, "beat-this"
    _, frames = librosa.beat.beat_track(onset_envelope=onset, sr=SR, hop_length=HOP, bpm=prior, tightness=BEAT_TIGHTNESS, trim=False)
    beats = librosa.frames_to_time(frames, sr=SR, hop_length=HOP)
    kicks, snares = times[voices == KICK], times[voices == SNARE]

    def landed(hits_at, where):
        return sum(float(np.min(np.abs(where - t))) < NEAR_S for t in hits_at) if where.size else 0

    score = [landed(kicks, beats[p::BEATS_PER_BAR]) + landed(snares, beats[(p + 1) % BEATS_PER_BAR :: 2]) for p in range(BEATS_PER_BAR)]
    return beats, 60.0 / float(np.median(np.diff(beats))), int(np.argmax(score)), None, OVERRULED


def drum_grid(times, voices, levels, beats, downbeat):
    """Each voice's hits a bar, on each 16th and in all, and the spread of its
    levels; where an off-eighth sits in its beat; how late the snare sits behind
    the kick."""
    import numpy as np

    bars = beats[downbeat:].tolist()
    out, offs, on_beat = {}, [], {KICK: [], SNARE: []}
    for code, name in ((KICK, "kick"), (SNARE, "snare"), (HAT, "hat")):
        mine = levels[voices == code]
        hits = [(t,) for t in times[voices == code].tolist()]
        for _, (_, phase, span) in in_whole_bars(hits, bars):
            if OFF_EIGHTH[0] <= phase <= OFF_EIGHTH[1]:
                offs.append(float(phase))
            if code in on_beat and (phase < ON_BEAT_EARLY or phase > ON_BEAT_LATE):
                on_beat[code].append(float((phase if phase < 0.5 else phase - 1) * span * 1000))
        made = placement(hits, bars)
        out[name] = {
            "steps": made["steps"],
            "per_bar": made["notes_per_bar"],
            "level_sd_db": round(float(np.std(mine)), 2) if mine.size else None,
            "level_db": round(float(np.median(mine)), 1) if mine.size else None,
        }
    out["off_eighth"] = round(float(np.median(offs)), 3) if len(offs) >= MIN_OFF_EIGHTHS else None
    if len(on_beat[KICK]) >= MIN_ON_BEATS and len(on_beat[SNARE]) >= MIN_ON_BEATS:
        out["snare_behind_kick_ms"] = round(float(np.median(on_beat[SNARE]) - np.median(on_beat[KICK])), 1)
    return out


def drum_sound(drums, times, voices, code, length_s):
    """The power a voice's clear hits each add to what sounds just before them,
    the median over all of them, since a record's pops, found as hats, can be
    the loudest: where it sits, and how long it takes to fall `DECAY_DB` in the
    voice's band, `length_s` where the reading ends before it has, so that a
    style's long hits still count among its quartiles. A separated stem keeps
    some of the other parts, on throughout or under a few hits, which a mean
    over the hits themselves reads as the drum's."""
    import librosa
    import numpy as np

    power = np.abs(librosa.stft(drums, n_fft=SOUND_FFT, hop_length=SOUND_HOP)) ** 2
    # the first frame ends before the hit starts, a time known to the nearest `HOP`
    early = (SOUND_FFT + HOP) // 2
    length, before = (int(n / SOUND_HOP) for n in (early + length_s * SR, BED_LENGTH_S * SR))
    first = np.round((times * SR - early) / SOUND_HOP).astype(int)
    inside = (first >= before) & (first + length <= power.shape[1])
    # a hat hides neither a kick nor a snare, far under both but for house's
    # snares, which read high with it (the PR that let it sound with them holds
    # the measure)
    hides = (voices != HAT) | (code == HAT)
    strikes, others = times[hides], times[hides & (voices != code)]
    following = np.array([(strikes[strikes > t] - t).min(initial=np.inf) for t in times])
    alone = np.array([np.abs(others - t).min(initial=np.inf) > STACK_S for t in times], dtype=bool)
    picks = np.flatnonzero((voices == code) & (following > length_s) & alone & inside)
    if picks.size < MIN_CLEAR_HITS:
        return None
    beds = [power[:, first[i] - before : first[i]].mean(axis=1, keepdims=True) for i in picks]
    added = np.median([power[:, first[i] : first[i] + length] - bed for i, bed in zip(picks, beds)], axis=0)
    freqs = librosa.fft_frequencies(sr=SR, n_fft=SOUND_FFT)
    lo, hi = VOICE_BANDS[code]
    band = (freqs >= lo) & (freqs < hi)
    in_band = added[band].sum(axis=0)
    spectrum = np.maximum(added.sum(axis=1), 0)
    # no spectrum is left where what sounds beside the hits ducks by more than they add
    if in_band.max() < CLEAR_RISE * np.median([bed[band].sum() for bed in beds]) or not spectrum.any():
        return None
    level = librosa.power_to_db(in_band)
    top = int(level.argmax())
    below = np.flatnonzero(level[top:] < level[top] - DECAY_DB)
    decay_s = min([*below[:1] * SOUND_HOP / SR, length_s])
    return {
        "centroid_hz": round(float(np.average(freqs, weights=spectrum)), 1),
        "decay_ms": round(float(decay_s) * 1000, 1),
    }


def bass_notes(path):
    """The bass stem's one line, as `transcribed`'s rows, each of amplitude 1.
    Its pitch is pYIN's (Mauch & Dixon, ICASSP 2014), since swift-f0's own
    starts over a bass's low notes (`swift_f0.FMIN`). It reads two notes of one
    pitch, the second struck with no dip in level before it, as one."""
    import librosa
    import numpy as np
    from swift_f0 import FRAME_PERIOD, PitchResult, segment_notes

    y, _ = librosa.load(path, sr=BASS_SR, mono=True)
    hop = round(BASS_SR * FRAME_PERIOD)
    pitch, voiced, _ = librosa.pyin(y, fmin=BASS_LOW_HZ, fmax=BASS_HIGH_HZ, sr=BASS_SR, frame_length=BASS_FRAME, hop_length=hop)
    # over the length `PitchResult` documents its loudness by
    level = librosa.amplitude_to_db(librosa.feature.rms(y=y, frame_length=2 * hop, hop_length=hop)[0], ref=np.max)
    contour = PitchResult(np.arange(pitch.size) * FRAME_PERIOD, pitch, voiced & (level > -BASS_FLOOR_DB), level)
    return [(n.start, n.end, round(float(librosa.hz_to_midi(n.pitch_hz))), 1.0) for n in segment_notes(contour)]


def transcribed(path, **settings):
    """The notes basic-pitch reads in `path`, under its `settings`: (start s,
    end s, MIDI, amplitude) rows by start."""
    from basic_pitch import FilenameSuffix, build_icassp_2022_model_path
    from basic_pitch.inference import predict

    # named, since the package's default is a file for whichever runtime it
    # finds installed, TensorFlow before Core ML
    # (https://github.com/spotify/basic-pitch/blob/v0.4.0/basic_pitch/__init__.py#L81-L88)
    model = build_icassp_2022_model_path(FilenameSuffix.coreml)
    _, _, notes = predict(str(path), model, **settings)
    return sorted((float(s), float(e), int(p), float(a)) for s, e, p, a, _ in notes)


def other_notes(path):
    """The other stem's notes, as `transcribed`'s rows."""
    return transcribed(path, minimum_frequency=OTHER_LOW_HZ, maximum_frequency=OTHER_HIGH_HZ)


def polyphony(notes, first, last):
    """How many of `notes` sound at once, on average from `first` to `last`."""
    return round(sum(max(min(end, last) - max(start, first), 0) for start, end, _, _ in notes) / max(last - first, 1.0), 2)


def lead_notes(root, melodic):
    """The lead's notes, as `transcribed`'s rows, read in the other and vocals
    stems summed into `melodic`, since a split leaves a lead in either."""
    import librosa

    notes = transcribed(bounce(root, ("other", "vocals"), melodic), **LEAD_READ)
    y, _ = librosa.load(melodic, sr=SR, mono=True)
    return lead_among(notes, y, SR)


def chroma_of(notes, start, end):
    """Each pitch class's seconds times amplitude, summed over `notes` between
    `start` and `end`."""
    import numpy as np

    starts, ends, pitches, amps = np.array(notes, dtype=float).reshape(-1, 4).T
    seconds = np.clip(ends, start, end) - np.clip(starts, start, end)
    return np.bincount(pitches.astype(int) % PITCH_CLASSES, weights=seconds * amps, minlength=PITCH_CLASSES)


def key_of(total):
    import numpy as np

    best = (NO_KEY_R, 0, "major")
    for name, profile in (("major", MAJOR), ("minor", MINOR)):
        for tonic in range(PITCH_CLASSES):
            r = float(np.corrcoef(np.roll(profile, tonic), total)[0, 1])
            if r > best[0]:
                best = (r, tonic, name)
    return best[1], best[2], round(best[0], 3)


def chords_of(path, edges):
    """One (root, quality) a beat, or None where lv-chordia hears no chord
    (Jiang et al., ISMIR 2019)."""
    import numpy as np
    from lv_chordia.chord_recognition import chord_recognition

    spans = chord_recognition(audio_path=str(path), chord_dict_name="submission")
    starts = np.array([s["start_time"] for s in spans])
    out = []
    for at in (np.asarray(edges[:-1]) + np.asarray(edges[1:])) / 2:
        i = max(int(np.searchsorted(starts, at, side="right")) - 1, 0)
        root, _, rest = spans[i]["chord"].partition(":")
        out.append((PITCH[root], rest.split("/")[0] or "maj") if root in PITCH else None)
    return out


def harmony(chords, tonic, per_bar=BEATS_PER_BAR):
    """Chord tokens relative to the tonic: their share, what follows what, how
    long a chord lasts, and the shortest cycle the bars repeat on."""
    sounding = [c for c in chords if c]
    bars = [chords[i] for i in range(0, len(chords), per_bar)]
    tokens = [f"{(c[0] - tonic) % PITCH_CLASSES}:{c[1]}" if c else "N" for c in bars]
    roots = [c[0] if c else None for c in bars]
    changes = sum(a != b for a, b in zip(chords, chords[1:]))
    best_cycle, best_match = None, 0.0
    for cycle in CYCLE_BARS:
        if len(roots) < 2 * cycle:
            continue
        # by root: one voicing's added 7th isn't a new chord in the cycle
        match = sum(a == b for a, b in zip(roots, roots[cycle:])) / (len(roots) - cycle)
        if match > best_match + CYCLE_MARGIN:
            best_cycle, best_match = cycle, match
    return {
        "qualities": Counter(q for _, q in sounding),
        "roots": Counter((root - tonic) % PITCH_CLASSES for root, _ in sounding),
        "bar_tokens": Counter(tokens),
        "bigrams": Counter(f"{a}>{b}" for a, b in zip(tokens, tokens[1:]) if a != b),
        "beats_per_chord": round(len(chords) / (changes + 1), 2),
        "cycle_bars": best_cycle,
        "cycle_match": round(best_match, 3),
    }


def melody(notes, tonic, mode, beats):
    """How a lead's `notes` sing, and where on the grid `beats` lays they
    start."""
    import numpy as np

    if len(notes) < MIN_LINE_NOTES:
        return None
    starts, pitches = (np.array([note[i] for note in notes]) for i in (0, 2))
    line = [(step, pitch) for (_, _, pitch, _), (step, _, _) in in_whole_bars(notes, beats.tolist())]
    alike = {lag: likeness(line, lag) for lag in REPEAT_LAGS}
    moves = np.abs(np.diff(pitches))[np.diff(starts) < PHRASE_GAP_S]
    pent = np.mean([(p - tonic) % PITCH_CLASSES in PENTATONIC[mode] for p in pitches])
    return {
        "register": np.percentile(pitches, REGISTER_PERCENTILES).round(1).tolist(),
        "bars_sung_share": round(len({step // STEPS for step, _ in line}) / whole_bars(beats), 3),
        "pentatonic_share": round(float(pent), 3),
        "step_share": round(float(np.mean(moves <= STEP_SEMITONES)), 3) if moves.size else None,
        # None where no bar sung has another `lag` before it to be like
        "repeat_at_bars": {str(lag): round(float(np.mean(bars)), 3) if bars else None for lag, bars in alike.items()},
        **placement(notes, beats.tolist()),
    }


def bass_line(line, beats, kicks):
    """Where the bass's `line` sits, how long its notes are, and where on the
    grid `beats` lays they start, among `kicks`."""
    import numpy as np

    if len(line) < MIN_LINE_NOTES:
        return None
    pitches = np.array([p for _, _, p, _ in line])
    starts = np.array([s for s, _, _, _ in line])
    lengths = np.array([e - s for s, e, _, _ in line])
    gaps = np.diff(starts)
    near = gaps < PHRASE_GAP_S
    return {
        "register": np.percentile(pitches, BASS_REGISTER_PERCENTILES).round(1).tolist(),
        "legato": round(float(np.median(lengths[:-1][near] / gaps[near])), 3) if near.any() else None,
        "median_note_ms": round(float(np.median(lengths)) * 1000, 1),
        **placement(line, beats.tolist()),
        "with_kick_share": with_kick(line, beats.tolist(), kicks.tolist()),
    }


def bounce(root, names, out):
    """`names`' stems summed into a WAV at `out`."""
    import soundfile as sf

    rate = 0
    total = 0.0
    for name in names:
        audio, rate = sf.read(root / f"{name}.flac", dtype="float32")
        total = total + audio
    sf.write(out, total, rate, subtype="PCM_24")
    return out


def one(key, root, split_id, prior_bpm):
    with tempfile.TemporaryDirectory() as tmp:
        return analysed(key, root, split_id, prior_bpm, Path(tmp))


def analysed(key, root, split_id, prior_bpm, tmp):
    """Track `key`'s row, from its stems in `root`, split under `split_id`,
    its bounces written into `tmp`."""
    import numpy as np

    held = powers(root)
    mix = bounce(root, ("drums", "bass", "other", "vocals"), tmp / "mix.wav")
    pitched = bounce(root, ("bass", "other"), tmp / "pitched.wav")
    drums = stem(root, "drums")
    times, voices, levels = drum_hits(drums)
    if has_kit(held):
        beats, tempo, downbeat, four_four, grid_from = beat_grid(mix, drums, times, voices, prior_bpm)
    else:
        # no kit, no beat to track: a fixed grid at the prior's tempo segments
        # the chords, so no tracker's choice moves them
        beats, tempo, downbeat, four_four, grid_from = np.arange(0.0, drums.size / SR, 60.0 / prior_bpm), prior_bpm, 0, None, "fixed"
    bar_times = beats[downbeat:]
    bass = bass_notes(root / "bass.flac")
    other = other_notes(root / "other.flac")
    beat_edges = bar_times.tolist()
    tonic, mode, confidence = key_of(chroma_of(other + bass, beat_edges[0], beat_edges[-1]))
    chords = chords_of(pitched, beat_edges)
    row = {
        "key": key,
        "split_id": split_id,
        "powers": held,
        "tempo": round(tempo, 1),
        "beats": int(beats.size),
        "downbeat": downbeat,
        "four_four": four_four,
        "grid_from": grid_from,
        "drums": drum_grid(times, voices, levels, beats, downbeat),
        "kick": drum_sound(drums, times, voices, KICK, KICK_LENGTH_S),
        "snare": drum_sound(drums, times, voices, SNARE, SNARE_LENGTH_S),
        "hat": drum_sound(drums, times, voices, HAT, HAT_LENGTH_S),
        "bass": bass_line(bass, bar_times, times[voices == KICK]),
        "mode": mode,
        "tonic": tonic,
        "key_r": confidence,
        "harmony": harmony(chords, tonic),
        "other_register": np.percentile([p for _, _, p, _ in other] or [0], REGISTER_PERCENTILES).round(1).tolist(),
        "polyphony": polyphony(other, beat_edges[0], beat_edges[-1]),
        "melody": melody(lead_notes(root, tmp / "melodic.wav"), tonic, mode, bar_times),
    }
    return row if has_kit(held) else without_grid(row)


def main(directory, style, prefix):
    split_id, stems = indexed(directory)
    keys = picked(stems, prefix)
    with pool(WORKERS) as workers:
        futures = [workers.submit(one, key, stems[key], split_id, prior_bpm_of(style)) for key in keys]
        rows = []
        for f in futures:
            try:
                rows.append(f.result())
            # a track's failure is reported, and fails the run below
            except Exception as e:
                rows.append(e)
    good = [r for r in rows if isinstance(r, dict)]
    # most of a playlist overruled is a prior centred off its style's tempo
    print(f"{len(good)} of {len(keys)} analysed, Beat This! overruled on {sum(r['grid_from'] == OVERRULED for r in good)}")
    for key, row in zip(keys, rows):
        if not isinstance(row, dict):
            print("failed:", key, repr(row)[:ERROR_CHARS])
    path = directory / f"study-{prefix.strip('-')}.json"
    # the file is the prefix's, so this run's rows are all of it: a corpus
    # selected anew keeps none of the old one's
    path.write_text(json.dumps({r["key"]: r for r in good}, indent=0) + "\n")
    print("wrote", path.name, len(good))
    # the good rows are kept, but a card over them would read like one over every take
    if len(good) != len(keys):
        sys.exit(f"analyze.py: {len(keys) - len(good)} of {len(keys)} failed")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), sys.argv[2], sys.argv[3])
