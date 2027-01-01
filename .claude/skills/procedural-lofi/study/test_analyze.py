#!/usr/bin/env python3
"""The tests of `analyze.py` that need the analysis's venv: `test_analyze.py`, in
the one `venv.sh` makes of `venvs/analyze`."""

import json
import os
import sys
import tempfile
import unittest
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "judge")]
import analyze
from corpus import MANIFESTS
from stemsplit import POWERS
from workers import pool

RATE = 44100
# mir_eval's default onset tolerance, held to the ends too
# (https://github.com/mir-evaluation/mir_eval/blob/main/mir_eval/transcription.py)
WITHIN_S = 0.05
# (start s, length s, MIDI): a root low in a bass's range, damped and struck
# again; a step of a semitone and one of an octave, each held into the next; a
# rest; a pickup as short as a 16th at a slow tempo; and a root struck again
# after a dip too short to lose the pitch or fall under the floor, so its level
# alone splits it
LINE = [
    (0.50, 0.90, 28),
    (1.50, 0.80, 28),
    (2.30, 0.70, 29),
    (3.00, 0.90, 41),
    (4.60, 0.25, 40),
    (4.85, 0.97, 33),
    (5.85, 0.60, 33),
]
# half a second past the last note, for its end to be heard in
LINE_S = max(start + length for start, length, _ in LINE) + 0.5
# a pitch in the line's rest, as a separation leaves one, under `BASS_FLOOR_DB`
RESIDUE = (4.00, 0.50, 45)
LINE_GAIN = 0.2
RESIDUE_GAIN = LINE_GAIN * 10 ** (-50 / 20)
# the bass's gain at each of its harmonics
BASS = {h: 1 / h for h in (1, 2, 3, 4)}


def played(notes, harmonics, seconds, rate=RATE):
    """`notes`, (note, gain) pairs, over `seconds`, each a decaying tone of
    `harmonics`."""
    import numpy as np

    out = np.zeros(int(seconds * rate))
    for (start, length, midi), gain in notes:
        t = np.arange(int(length * rate)) / rate
        hz = 440 * 2 ** ((midi - 69) / 12)
        tone = sum(at_h * np.sin(2 * np.pi * h * hz * t) for h, at_h in harmonics.items()) * np.exp(-1.5 * t)
        edges = np.minimum(1, np.minimum(t / 0.01, (length - t) / 0.03))
        at = int(start * rate)
        out[at : at + t.size] += gain * tone * edges
    return out


def in_a_worker(read, *args):
    """`read` of `args` in a worker, as `analyze.main` reads a track: its numba
    cache is its own, never the venv's, which every worktree on the lock
    shares."""
    with pool(1) as workers:
        return workers.submit(read, *args).result()


class BassNotes(unittest.TestCase):
    def read(self, bass_db, tone):
        """The notes read in a track of two stems: a bass of `LINE` and
        `RESIDUE`, turned by `bass_db`, and a tone held at the amplitude
        `tone`."""
        import numpy as np
        import soundfile as sf

        bass = played([(note, LINE_GAIN) for note in LINE] + [(RESIDUE, RESIDUE_GAIN)], BASS, LINE_S)
        stems = {"bass": 10 ** (bass_db / 20) * bass, "other": tone * np.sin(2 * np.pi * 440 * np.arange(bass.size) / RATE)}
        with tempfile.TemporaryDirectory() as tmp:
            for name, audio in stems.items():
                sf.write(Path(tmp) / f"{name}.flac", audio, RATE, subtype="PCM_24")
            (Path(tmp) / POWERS).write_text(json.dumps(dict.fromkeys(stems, 1.0)))
            return in_a_worker(analyze.bass_notes, Path(tmp))

    def test_a_stem_the_mix_hides_holds_no_notes(self):
        # some 46 dB under the tone, deeper than `form.SOUNDS_DB`
        self.assertEqual(self.read(-35, 0.9), [])

    def test_a_line_is_read_note_for_note_where_each_starts_and_ends(self):
        read = self.read(0, 0.0)
        self.assertEqual([midi for _, _, midi, _ in read], [midi for _, _, midi in LINE])
        for (start, end, _, _), (true, length, _) in zip(read, LINE):
            self.assertAlmostEqual(start, true, delta=WITHIN_S)
            self.assertAlmostEqual(end, true + length, delta=WITHIN_S)


class BassLine(unittest.TestCase):
    def test_a_line_is_counted_over_every_beat_of_the_grid(self):
        import numpy as np

        # ten beats of half a second: a pickup, a note on each of the first eight
        # and one halfway through the ninth, a kick under two of the eight and
        # under the last
        starts = [0.2, *np.arange(0.5, 4.5, 0.5), 4.75]
        line = [(start, start + 0.4, 40, 1.0) for start in starts]
        read = analyze.bass_line(line, 0.5 + np.arange(2 * 4 + 3) / 2, np.array([0.5, 2.5, 4.75]))
        self.assertEqual((read["notes_per_bar"], read["on_beat_share"], read["off_eighth_share"], read["with_kick_share"]), (3.6, 0.889, 0.111, 0.333))

    def test_a_note_whose_next_starts_past_the_phrase_gap_counts_toward_no_legato(self):
        import numpy as np

        # half of each second held, then four notes held whole to the next
        starts, lengths = np.cumsum([0, 1, 1, 1, 2.5, 2.5, 2.5, 2.5]), [0.5] * 3 + [2.5] * 5
        line = [(start, start + length, 40, 1.0) for start, length in zip(starts, lengths)]
        self.assertEqual(analyze.bass_line(line, np.arange(16.0), np.array([]))["legato"], 0.5)


class OtherNotes(unittest.TestCase):
    def test_a_note_is_its_start_its_end_its_pitch_and_its_amplitude(self):
        def predict(path, _, **settings):
            self.assertEqual((path, settings), ("other.flac", {"minimum_frequency": analyze.OTHER_LOW_HZ, "maximum_frequency": analyze.OTHER_HIGH_HZ}))
            # each with its bends
            # (https://github.com/spotify/basic-pitch/blob/v0.4.0/basic_pitch/note_creation.py#L390-L391)
            return None, None, [(0.5, 0.9, 72, 0.25, [])]

        with mock.patch("basic_pitch.inference.predict", autospec=True, side_effect=predict):
            self.assertEqual(analyze.other_notes(Path("other.flac")), [(0.5, 0.9, 72, 0.25)])


class MedianMidi(unittest.TestCase):
    def test_a_stem_with_no_note_has_no_median_pitch(self):
        self.assertEqual(analyze.median_midi([(0.0, 1.0, midi, 0.5) for midi in (60, 62, 67)]), 62)
        self.assertIsNone(analyze.median_midi([]))


class BeatsHeard(unittest.TestCase):
    def test_another_checkpoint_under_the_same_name_is_refused(self):
        name, _ = analyze.BEAT_WEIGHTS
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / f"{name}.ckpt").write_bytes(b"other weights")
            with ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=tmp)) as server:
                Thread(target=server.serve_forever).start()
                try:
                    with (
                        mock.patch.object(SimpleHTTPRequestHandler, "log_message"),
                        mock.patch("beat_this.inference.CHECKPOINT_URL", f"http://127.0.0.1:{server.server_port}"),
                        self.assertRaisesRegex(ValueError, "does not match the known hash"),
                    ):
                        analyze.beats_heard("mix.wav")
                finally:
                    server.shutdown()


def grid_of(beats, downbeats, times, voices, style):
    """The grid `style`'s tracks would read on were their drums struck alike
    every half second, `times` the hits found in them and `voices` whose each is,
    where Beat This! hears `beats` and `downbeats`."""
    import numpy as np

    drums = played([((at, 0.2, 36), 0.5) for at in np.arange(0.5, 40, 0.5)], {1: 1.0}, 41, analyze.SR).astype(np.float32)
    with mock.patch.object(analyze, "beats_heard", return_value=(beats, downbeats)):
        return analyze.beat_grid(None, drums, times, voices, analyze.prior_bpm_of(style))


def tempo_of_four_on_the_floor(style):
    """The tempo `style`'s tracks would read at were they a kick every half
    second, where Beat This! hears every other one."""
    import numpy as np

    kicks = np.arange(0.5, 40, 0.5)
    return grid_of(kicks[::2], kicks[::8], kicks, np.full(kicks.size, analyze.KICK), style)[1]


class Harmony(unittest.TestCase):
    def test_a_key_is_read_between_its_bars_alone(self):
        def chords(*spans, amp=1.0):
            return [(start, start + seconds, midi, amp) for start, seconds, notes in spans for midi in notes]

        # C minor held before and after a loop in D major or in B minor, and in
        # it too faint or too short to count
        c_minor = (48, 51, 55, 60, 63, 67)
        around = chords((-20, 20, c_minor), (6, 20, c_minor))
        around += chords((0, 6, c_minor), amp=0.01) + chords(*((at / 2, 0.01, c_minor) for at in range(12)))
        major = chords((0, 2, (62, 66, 69)), (2, 1, (67, 71, 74)), (3, 1, (69, 73, 76)), (4, 2, (62, 66, 69)))
        minor = chords((0, 2, (59, 62, 66)), (2, 1, (64, 67, 71)), (3, 1, (66, 70, 73)), (4, 2, (59, 62, 66)))
        for song, key in ((major, (2, "major")), (minor, (11, "minor"))):
            self.assertEqual(analyze.key_of(analyze.chroma_of(around + song, 0, 6)), key)

    def test_a_chord_is_the_one_sounding_halfway_through_its_beat(self):
        spans = [(0, "Bb:maj7"), (1.4, "N"), (2, "Eb:min7/b3"), (3, "F#")]
        heard = [{"start_time": start, "chord": label} for start, label in spans]
        with mock.patch.dict(os.environ), mock.patch("lv_chordia.chord_recognition.chord_recognition", autospec=True, return_value=heard):
            read = analyze.chords_of("mix.wav", [0, 1, 2, 3, 4])
        self.assertEqual(read, [(10, "maj7"), None, (3, "min7"), (6, "maj")])

    def test_lv_chordia_reads_two_chords_off_a_recording(self):
        import soundfile as sf

        chords = [((at, 1.9, note), LINE_GAIN) for at, chord in ((0, (48, 60, 64, 67)), (2, (45, 57, 60, 64))) for note in chord]
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder, "chords.wav")
            sf.write(path, played(chords, BASS, 4), RATE)
            self.assertEqual(in_a_worker(analyze.chords_of, path, [0, 2, 4]), [(0, "maj"), (9, "min")])


class BeatGrid(unittest.TestCase):
    def test_a_pulse_reads_at_the_tempo_its_style_plays_near(self):
        for style, bpm in (("house", 120), ("hiphop", 60)):
            self.assertAlmostEqual(in_a_worker(tempo_of_four_on_the_floor, style), bpm, delta=1, msg=style)

    def test_a_tempo_between_the_frames_beats_are_found_in_is_read_whatever_beat_is_missed_doubled_or_off(self):
        import numpy as np

        # in the fiftieths of a second Beat This! finds beats in, a gap reads as 120 or 125
        for bpm in (121, 123):
            beats = np.round(np.arange(64) * 60 / bpm * 50)
            late = beats + (np.arange(64) % 8 == 0)
            parted = beats + np.tile((0, -1, 1, 0), 16)
            missed, twice = np.delete(beats, 20), np.insert(beats, 21, beats[20] + 12)
            for how, heard in (("whole", beats), ("missed", missed), ("twice", twice), ("late", late), ("early, then late", parted)):
                self.assertAlmostEqual(60 / analyze.beat_s(heard / 50), bpm, delta=0.2, msg=how)

    def test_a_bar_starts_on_each_downbeat_heard(self):
        import numpy as np

        # a pickup of a beat, a beat missed in the second bar and no downbeat heard
        # past the fourth
        beats = np.delete(np.arange(0.5, 40, 0.5), 7)
        heard, _, bars, _, _ = in_a_worker(grid_of, beats, beats[[1, 5, 8, 12]], np.array([]), np.array([]), "house")
        self.assertEqual((heard[0], bars[:4]), (1.0, [0, 7, 11, 15]))
        self.assertEqual(len(bars), 1 + (len(beats) - 1 - 8) // 4)

    def test_beats_told_by_the_drums_start_their_bars_where_the_kick_leads_the_snare(self):
        import numpy as np

        at = np.arange(0.5, 40, 0.5)
        kicks, snares = at[2::4], np.sort([*at[3::4], *at[1::4]])
        voices = np.repeat([analyze.KICK, analyze.SNARE], [kicks.size, snares.size])
        # at two thirds of the tempo, as it reads swung beats
        beats = np.arange(0.5, 40, 0.75)
        heard, _, bars, _, grid_from = in_a_worker(grid_of, beats, beats[::4], np.concatenate([kicks, snares]), voices, "house")
        self.assertEqual(grid_from, analyze.OVERRULED)
        self.assertAlmostEqual((heard[0] - kicks[0]) % 2.0, 0, delta=WITHIN_S)
        self.assertEqual(bars, list(range(0, len(heard) - 4, 4)))

    def test_a_prior_of_its_own_is_a_pinned_styles(self):
        self.assertLessEqual(analyze.STYLE_PRIOR_BPM.keys(), MANIFESTS.keys())


HAT_FALL_MS, KICK_FALL_MS = 60.0, 115.0
# no whole number of the hum's cycles, so that each hit meets it elsewhere
HITS_AT_S = [0.47 * n for n in range(1, 17)]
STEM_S = 9.0


def drum_read_over(under, voice, length_s, fall_ms):
    """`analyze.drum_sound`'s reading of a hat or a kick whose level falls
    `analyze.DECAY_DB` in `fall_ms`, over `under`. Each hit is timed half a
    `HOP` late, as `analyze.drum_hits` may time it, and one is timed too near
    either end of the stem to be read, where nothing sounds."""
    import numpy as np

    drums = under(np.arange(int(STEM_S * analyze.SR)) / analyze.SR)
    t = np.arange(int(0.4 * analyze.SR)) / analyze.SR
    rng = np.random.default_rng(0)
    for at in (np.array(HITS_AT_S) * analyze.SR).astype(int):
        if voice == analyze.HAT:
            # white noise's difference leans on its highs, as a hat does
            hit = np.diff(rng.normal(0, 0.1, t.size + 1))
        else:
            # from 200 Hz down to 50, as the engine's kick sweeps
            hit = np.sin(2 * np.pi * np.cumsum(50 + 150 * np.exp(-50 * t)) / analyze.SR)
        drums[at : at + t.size] += hit * 10 ** (-analyze.DECAY_DB / 20 * t / (fall_ms / 1000))
    times = np.array([0.02, *HITS_AT_S, STEM_S - 0.02]) + analyze.HOP / 2 / analyze.SR
    return analyze.drum_sound(drums.astype(np.float32), times, np.full(times.size, voice), voice, length_s)


def hum(t):
    """What a separated stem keeps of a bass, on throughout."""
    import numpy as np

    return 0.1 * np.sin(2 * np.pi * 55 * t)


def ducked(t):
    """The same, cut off under each hit."""
    import numpy as np

    return hum(t) * np.all([(t < at) | (t > at + 0.2) for at in HITS_AT_S], axis=0)


def thumps(t):
    """What it keeps of three kicks, each under a hit."""
    import numpy as np

    return sum(np.sin(2 * np.pi * 55 * t) * np.exp(-20 * np.maximum(t - at, 0)) * (t >= at) for at in HITS_AT_S[1::5])


def noise(t):
    """A bed as loud throughout, in every voice's band."""
    import numpy as np

    return np.random.default_rng(0).normal(0, 0.1, t.size)


def pumped(t):
    """`noise`, that jumps for an instant at each hit and after it ducks by more
    than the jump added."""
    import numpy as np

    since = np.min([np.where(t < at, np.inf, t - at) for at in HITS_AT_S], axis=0)
    return noise(t) * np.where(since < 0.004, 4, np.where(since < 0.3, 0, 1))


def hiss(t):
    """A bed that `drum_read_over`'s hat adds just over `analyze.CLEAR_RISE`
    times."""
    return 0.5 * noise(t)


def false_hits_read_over(under, voice, length_s):
    """`analyze.drum_sound`'s reading of hits timed where nothing strikes."""
    import numpy as np

    times = np.array(HITS_AT_S)
    stem = under(np.arange(int(STEM_S * analyze.SR)) / analyze.SR).astype(np.float32)
    return analyze.drum_sound(stem, times, np.full(times.size, voice), voice, length_s)


def hats_read_among_pops():
    """`analyze.drum_sound`'s reading of hats a quarter of whose number again are
    a record's pops, each louder than any hat, found as hats."""
    import numpy as np

    stem = np.zeros(60 * analyze.SR)
    rng = np.random.default_rng(0)
    t = np.arange(int(0.2 * analyze.SR)) / analyze.SR
    hats, pops = np.arange(1, 59, 0.5), np.arange(1.25, 59, 2)
    for at, peak, fall_s in [*((at, 0.1, HAT_FALL_MS / 1000) for at in hats), *((at, 0.4, 0.01) for at in pops)]:
        first = int(at * analyze.SR)
        stem[first : first + t.size] += np.diff(rng.normal(0, peak, t.size + 1)) * 10 ** (-analyze.DECAY_DB / 20 * t / fall_s)
    times = np.sort(np.concatenate([hats, pops]))
    return analyze.drum_sound(stem.astype(np.float32), times, np.full(times.size, analyze.HAT), analyze.HAT, analyze.HAT_LENGTH_S)


def drum_read_with_hats(voice, hz, length_s, hat_db, hats_after):
    """`analyze.drum_sound`'s reading of a drum, a tone at `hz`, a hat at `hat_db`
    against it struck each of `hats_after` it."""
    import numpy as np

    t = np.arange(int(0.2 * analyze.SR)) / analyze.SR
    falls = 10 ** (-analyze.DECAY_DB / 20 * t / (HAT_FALL_MS / 1000))
    drum = np.sin(2 * np.pi * hz * t) * falls
    rng = np.random.default_rng(0)
    stem, rows = np.zeros(int(STEM_S * analyze.SR)), []
    for at in HITS_AT_S:
        # the tone's power is a half, and white noise's difference has twice its power
        hats = [(after, analyze.HAT, np.diff(rng.normal(0, 10 ** (hat_db / 20) / 2, t.size + 1)) * falls) for after in hats_after]
        for after, struck, hit in ((0, voice, drum), *hats):
            first = int((at + after) * analyze.SR)
            stem[first : first + t.size] += hit
            rows.append((at + after, struck))
    times, voices = map(np.array, zip(*sorted(rows)))
    return analyze.drum_sound(stem.astype(np.float32), times, voices, voice, length_s)


def kicks_found_in_a_rumble():
    """What `analyze.drum_sound` reads of the kicks `analyze.drum_hits` finds in
    steady brown noise, and what it reads of them with any rise clear."""
    import numpy as np

    # of 233 seeds, the one whose false kicks add the most
    white = np.random.default_rng(25).normal(0, 1, 60 * analyze.SR)
    rumble = np.fft.irfft(np.fft.rfft(white) / np.maximum(np.fft.rfftfreq(white.size, 1 / analyze.SR), 20), white.size)
    rumble = (0.1 * rumble / rumble.std()).astype(np.float32)
    times, voices, _ = analyze.drum_hits(rumble)
    kicks = (rumble, times, voices, analyze.KICK, analyze.KICK_LENGTH_S)
    with mock.patch.object(analyze, "CLEAR_RISE", 0):
        at_any_rise = analyze.drum_sound(*kicks)
    return analyze.drum_sound(*kicks), at_any_rise


class DrumSound(unittest.TestCase):
    def test_a_hat_reads_as_it_does_alone_over_what_its_stem_keeps_of_other_parts(self):
        import numpy as np

        with pool(1) as workers:
            reads = [(under.__name__, workers.submit(drum_read_over, under, analyze.HAT, analyze.HAT_LENGTH_S, HAT_FALL_MS)) for under in (np.zeros_like, hum, ducked, thumps)]
        for under, read in reads:
            read = read.result()
            # white noise's difference has its power's mean at 0.70 of the way up
            self.assertAlmostEqual(read["centroid_hz"] / (0.70 * analyze.SR / 2), 1, delta=0.05, msg=under)
            self.assertAlmostEqual(read["decay_ms"], HAT_FALL_MS, delta=10, msg=under)

    def test_a_kicks_fall_is_its_levels_and_not_its_waves(self):
        import numpy as np

        read = in_a_worker(drum_read_over, np.zeros_like, analyze.KICK, analyze.KICK_LENGTH_S, KICK_FALL_MS)
        self.assertAlmostEqual(read["decay_ms"], KICK_FALL_MS, delta=5)

    def test_a_fall_the_reading_ends_before_reads_as_long_as_it(self):
        import numpy as np

        read = in_a_worker(drum_read_over, np.zeros_like, analyze.HAT, analyze.HAT_LENGTH_S, 1000)
        self.assertEqual(read["decay_ms"], analyze.HAT_LENGTH_S * 1000)

    def test_a_hat_just_over_the_clear_rise_has_a_sound(self):
        self.assertIsNotNone(in_a_worker(drum_read_over, hiss, analyze.HAT, analyze.HAT_LENGTH_S, HAT_FALL_MS))

    def test_a_records_pops_are_not_read_for_its_hats(self):
        self.assertAlmostEqual(in_a_worker(hats_read_among_pops)["decay_ms"], HAT_FALL_MS, delta=10)

    def test_a_kick_and_a_snare_read_with_hats_as_they_do_alone(self):
        # hiphop's hats sit about so far under each
        kick = (analyze.KICK, 60, analyze.KICK_LENGTH_S, -34)
        snare = (analyze.SNARE, 1000, analyze.SNARE_LENGTH_S, -23)
        for drum in (kick, snare):
            alone, with_hats = (in_a_worker(drum_read_with_hats, *drum, hats_after) for hats_after in ((), (0, 0.2)))
            self.assertIsNotNone(with_hats, msg=drum)
            self.assertAlmostEqual(with_hats["centroid_hz"] / alone["centroid_hz"], 1, delta=0.1, msg=drum)
            self.assertAlmostEqual(with_hats["decay_ms"], alone["decay_ms"], delta=5, msg=drum)

    def test_a_hat_the_next_follows_too_soon_is_not_read(self):
        self.assertIsNone(in_a_worker(drum_read_with_hats, analyze.HAT, 5000, analyze.HAT_LENGTH_S, 0, (0.1, 0.2, 0.3, 0.4)))

    def test_the_kicks_found_in_a_rumble_have_no_sound(self):
        read, at_any_rise = in_a_worker(kicks_found_in_a_rumble)
        self.assertIsNone(read)
        # so it is the rise that leaves them none, not their number
        self.assertIsNotNone(at_any_rise)

    def test_a_time_where_nothing_strikes_has_no_sound(self):
        voices = {analyze.KICK: analyze.KICK_LENGTH_S, analyze.SNARE: analyze.SNARE_LENGTH_S, analyze.HAT: analyze.HAT_LENGTH_S}
        with pool(1) as workers:
            reads = [(under.__name__, voice, workers.submit(false_hits_read_over, under, voice, length_s)) for under in (noise, hum, pumped) for voice, length_s in voices.items()]
        for under, voice, read in reads:
            self.assertIsNone(read.result(), msg=f"{under} {voice}")


class DrumGrid(unittest.TestCase):
    def test_a_voices_steps_are_counted_over_whole_bars_and_the_rest_over_every_beat(self):
        import numpy as np

        # two and a half bars of 2 s, a kick on each downbeat and one before the
        # first, and the fewest hats that give an `off_eighth`, were the last of
        # them, before the first beat, counted
        kicks, hats = [0.2, 0.5, 2.5, 4.5], [0.75 + n / 2 for n in range(analyze.MIN_OFF_EIGHTHS - 1)] + [0.25]
        voices = np.repeat([analyze.KICK, analyze.HAT], [len(kicks), len(hats)])
        read = analyze.drum_grid(np.array(kicks + hats), voices, np.zeros(voices.size), np.arange(1, 1 + 2 * 4 + 3) / 2, [0, 4])
        self.assertEqual((read["kick"]["per_bar"], read["kick"]["steps"][0]), (1.2, 1.0))
        self.assertIsNone(read["off_eighth"])

    def test_an_off_eighth_and_a_snare_are_read_where_they_sit_in_their_beat(self):
        import numpy as np

        # bars of 2 s, the first empty, then in each a kick 10 ms ahead of its
        # downbeat, a snare 20 ms behind its second beat and a hat 60% through
        # each of the four
        beats = np.arange(4 * (1 + max(analyze.MIN_ON_BEATS, analyze.MIN_OFF_EIGHTHS)) + 1) / 2
        kicks, snares, hats = beats[4:-1:4] - 0.01, beats[5::4] + 0.02, beats[4:-1] + 0.3
        voices = np.repeat([analyze.KICK, analyze.SNARE, analyze.HAT], [kicks.size, snares.size, hats.size])
        read = analyze.drum_grid(np.concatenate([kicks, snares, hats]), voices, np.zeros(voices.size), beats, range(0, beats.size - 1, 4))
        self.assertEqual((read["off_eighth"], read["snare_behind_kick_ms"]), (0.6, 30.0))


class Polyphony(unittest.TestCase):
    def test_only_what_sounds_within_the_span_counts(self):
        # before it, into it, throughout it and after it
        notes = [(0.0, 1.0, 60, 1.0), (1.0, 3.0, 64, 1.0), (2.0, 6.0, 67, 1.0), (7.0, 9.0, 60, 1.0)]
        self.assertEqual(analyze.polyphony(notes, 2.0, 6.0), 1.25)


if __name__ == "__main__":
    unittest.main()
