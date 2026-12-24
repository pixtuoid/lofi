#!/usr/bin/env python3
"""The scorecard's tests: `python3 -I test_scorecard.py`, with no venv."""

import contextlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import analyze
import scorecard
from grid import without_grid
from scorecard import BASS, FORM, LAYERS, STEMFAD, STUDY, TARGETS, TIMBRE, Apart, card, main, outside_key, path, pinned, population, row, targets
from stemsplit import ID, locks, written_index

# stems' powers with a kit and with only a separation's residue
KIT = {"drums": 2, "bass": 3, "other": 5}
NO_KIT = {"drums": 0.0001, "bass": 3, "other": 5}

# one row of each source, every value distinct, so a reader of the wrong field
# reads the wrong number
FIXTURE = {
    STUDY: {
        "mode": "major",
        "tempo": 101.0,
        "powers": {"drums": 2, "bass": 3, "other": 5},
        "harmony": {
            "qualities": {"maj": 2, "min": 1, "maj7": 3, "maj9": 5, "min7": 4, "min9": 8, "7": 10, "9": 17},
            "roots": {"0": 3, "3": 1},
            "bar_tokens": {"0:maj7": 3, "9:min7": 1},
            "beats_per_chord": 102.0,
            "cycle_bars": 103.0,
        },
        "drums": {
            "kick": {"steps": [1.0, 0.0, 1.0, 0.0], "per_bar": 104.0, "level_sd_db": 105.0},
            "snare": {"steps": [0.0, 1.0, 0.0, 1.0], "per_bar": 106.0},
            "hat": {"steps": [1.0, 1.0, 1.0, 1.0], "per_bar": 107.0, "level_sd_db": 108.0},
            "off_eighth": 109.0,
            "snare_behind_kick_ms": 110.0,
        },
        "bass": {
            "notes_per_bar": 111.0,
            "legato": 112.0,
            "on_beat_share": 127.0,
            "off_eighth_share": 128.0,
            "with_kick_share": 129.0,
        },
        "melody": {
            "pentatonic_share": 113.0,
            "step_share": 114.0,
            "notes_per_bar": 115.0,
            "bars_sung_share": 116.0,
            "steps": [131.0, 1.0],
            "on_beat_share": 132.0,
            "off_eighth_share": 133.0,
            "register": [1.0, 117.0, 135.0],
            "repeat_at_bars": {"4": 118.0, "8": 119.0, "16": 130.0},
        },
        "polyphony": 120.0,
        "other_register": [1.0, 121.0, 2.0],
        "kick": {"decay_ms": 122.0},
        "snare": {"centroid_hz": 123.0, "decay_ms": 124.0},
        "hat": {"centroid_hz": 125.0, "decay_ms": 126.0},
    },
    TIMBRE: {
        "onsets_per_s": 201.0,
        "peak_rms_db": 202.0,
        "body_swing_db": 203.0,
        "low_punch_db": 204.0,
        "perc_share_pct": 205.0,
        "side_mid_db <125": 206.0,
        "side_mid_db 125-500": 207.0,
        "side_mid_db 500-2k": 208.0,
        "side_mid_db 2k-8k": 209.0,
        "lr_correlation": 210.0,
    },
    BASS: {
        "centroid_hz": 301.0,
        "overtone_db": 302.0,
        "occupancy": 303.0,
        "shares": {"20-45": 304.0, "62-90": 305.0},
    },
    STEMFAD: {"drums": 401.0, "bass": 402.0, "other": 403.0},
    FORM: {"length_s": 501.0, "kit_pct": 502.0, "kit_enters_s": 503.0, "bass_pct": 504.0},
}
WANT = {
    "triads %": 6.0,
    "maj7 %": 16.0,
    "min7 %": 24.0,
    "dom7 %": 54.0,
    "roots off the key %": 25.0,
    "beats a chord": 102.0,
    "loop bars": 103.0,
    "tempo bpm": 101.0,
    "onsets /s": 201.0,
    "kicks /bar": 104.0,
    "snares /bar": 106.0,
    "hats /bar": 107.0,
    "off-eighth": 109.0,
    "snare behind kick ms": 110.0,
    "kick level sd dB": 105.0,
    "hat level sd dB": 108.0,
    "bass notes /bar": 111.0,
    "bass legato": 112.0,
    "bass on a beat": 127.0,
    "bass on an off-eighth": 128.0,
    "bass with a kick": 129.0,
    "lead pentatonic share": 113.0,
    "lead step share": 114.0,
    "lead notes /bar": 115.0,
    "lead bars sung share": 116.0,
    "lead on a downbeat /bar": 131.0,
    "lead on a beat": 132.0,
    "lead on an off-eighth": 133.0,
    "lead median MIDI": 117.0,
    "lead P10-P90 st": 134.0,
    "lead repeat at 4 bars": 118.0,
    "lead repeat at 8 bars": 119.0,
    "lead repeat at 16 bars": 130.0,
    "polyphony": 120.0,
    "other median MIDI": 121.0,
    "drums FAD": 401.0,
    "bass FAD": 402.0,
    "other FAD": 403.0,
    "kick decay ms": 122.0,
    "snare centroid Hz": 123.0,
    "snare decay ms": 124.0,
    "hat centroid Hz": 125.0,
    "hat decay ms": 126.0,
    "bass centroid Hz": 301.0,
    "bass overtones dB": 302.0,
    "bass under 45 Hz %": 304.0,
    "bass 62-90 Hz %": 305.0,
    "bass occupancy": 303.0,
    "drums %": 20.0,
    "bass %": 30.0,
    "other %": 50.0,
    "crest dB": 202.0,
    "body swing dB": 203.0,
    "low punch dB": 204.0,
    "perc share %": 205.0,
    "side <125 dB": 206.0,
    "side 125-500 dB": 207.0,
    "side 500-2k dB": 208.0,
    "side 2-8k dB": 209.0,
    "LR correlation": 210.0,
    "length s": 501.0,
    "kit plays %": 502.0,
    "kit enters s": 503.0,
    "bass plays %": 504.0,
}


class Scorecard(unittest.TestCase):
    def test_every_row_reads_its_own_field(self):
        got = {label: read(FIXTURE[source]) for _, rows in LAYERS for label, source, read in rows if not isinstance(read, Apart)}
        self.assertEqual(got, WANT)

    def test_every_row_of_two_songs_reads_how_far_apart_they_are(self):
        def song(tempo, tonic, mode, bars, kick):
            steps = {"kick": kick, "snare": [0, 1, 0, 1], "hat": kick}
            return {
                "tempo": tempo, "mode": mode, "harmony": analyze.harmony(bars, tonic, per_bar=1),
                "drums": {voice: {"steps": hits} for voice, hits in steps.items()},
            }

        # the same bars over C major and over A minor, but for one of the four,
        # and the same kicks and snares but for two of the kicks
        c, a_minor = (0, "maj7"), (9, "min7")
        a = song(70.0, 0, "major", [c, c, a_minor, a_minor] + [None] * 5, [1, 1, 1, 1])
        b = song(77.0, 9, "minor", [c, c, c, a_minor], [1, 0, 1, 0])
        got = {label: population(read, {"a": a, "b": b}) for _, rows in LAYERS for label, source, read in rows if isinstance(read, Apart)}
        want = {"tempo apart %": 10, "chords apart %": 25, "kicks, snares apart %": 20}
        self.assertEqual(set(got), set(want))
        for label, value in want.items():
            self.assertEqual(len(got[label]), 1, label)
            self.assertAlmostEqual(got[label][0], value, msg=label)

    def test_a_loop_is_the_shortest_its_roots_come_round_in(self):
        # the second time round with a 7th on one chord, a change of color alone
        first = [(0, "maj"), (9, "min"), (5, "maj"), (7, "7")]
        bars = first + [(0, "maj7")] + first[1:]
        beats = [chord for chord in bars * 2 for _ in range(4)]
        read = analyze.harmony(beats, 0)
        self.assertEqual((read["cycle_bars"], read["beats_per_chord"]), (4, 4.0))
        # two chords a bar
        read = analyze.harmony([chord for chord in first * 4 for _ in range(2)], 0)
        self.assertEqual((read["cycle_bars"], read["beats_per_chord"]), (2, 2.0))

    def test_two_chords_are_one_only_with_both_a_root_and_a_quality_in_common(self):
        def held(chord):
            return {"mode": "major", "harmony": analyze.harmony([chord], 0)}

        read = dict(LAYERS)["9 two songs apart"][1][2]
        for other, apart in (((0, "maj7"), 0), ((0, "min7"), 100), ((5, "maj7"), 100)):
            self.assertEqual(population(read, {"a": held((0, "maj7")), "b": held(other)}), [apart], other)

    def test_two_tempos_are_as_far_apart_from_either(self):
        read = dict(LAYERS)["9 two songs apart"][0][2]
        for tempos in ((70.0, 77.0), (77.0, 70.0)):
            self.assertEqual(population(read, dict(enumerate({"tempo": t} for t in tempos))), [10], tempos)

    def test_a_kit_read_from_another_beat_strikes_the_same_figure(self):
        def turned(steps):
            return {"drums": {voice: {"steps": hits[steps:] + hits[:steps]} for voice, hits in {
                "kick": [1, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0],
                "snare": [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0],
                "hat": [1, 0, 1, 0] * 4,
            }.items()}}

        read = dict(LAYERS)["9 two songs apart"][2][2]
        for beat in range(4):
            self.assertEqual(population(read, {"a": turned(0), "b": turned(4 * beat)}), [0], beat)
        self.assertGreater(population(read, {"a": turned(0), "b": turned(1)})[0], 0)

    def test_a_kit_of_hats_alone_strikes_no_figure_to_compare(self):
        hats = {"drums": {voice: {"steps": [hit] * 16} for voice, hit in (("kick", 0), ("snare", 0), ("hat", 1))}}
        read = dict(LAYERS)["9 two songs apart"][2][2]
        self.assertEqual(population(read, {"a": hats, "b": hats}), [])

    def test_two_songs_apart_are_read_over_every_pair_that_measures_them(self):
        rows = {f"s-{i}": {"powers": KIT, "tempo": t} for i, t in enumerate((50, 100, 200, None))}
        made = targets({STUDY: rows, TIMBRE: {}, BASS: {}, STEMFAD: {}, FORM: {}})
        self.assertEqual(made["9 two songs apart"]["tempo apart %"], [100, 100, 200])
        lines = card({"9 two songs apart": {"tempo apart %": [1, 2, 3]}}, {STUDY: {"a": {"tempo": 50}}})
        self.assertEqual(list(lines), [("9 two songs apart", "tempo apart %", [1, 2, 3], None, (1, 1))])

    def test_a_median_on_either_edge_of_the_range_holds(self):
        self.assertTrue(row([1, 2, 3], [1])[1])
        self.assertTrue(row([1, 2, 3], [3])[1])

    def test_a_median_outside_the_range_is_off_by_ranges_from_the_middle(self):
        self.assertEqual(row([1, 2, 3], [2, 2, 3]), (2, True, 0))
        self.assertEqual(row([1, 2, 3], [5]), (5, False, 1.5))

    def test_a_flat_range_has_no_gap_to_rank(self):
        self.assertEqual(row([2, 2, 2], [3]), (3, False, None))

    def test_a_row_the_takes_never_measured_says_so(self):
        target = {"2 rhythm": {"tempo bpm": [73, 77, 81]}}
        lines = list(card(target, {STUDY: {"a": {}}}))
        self.assertEqual(lines, [("2 rhythm", "tempo bpm", [73, 77, 81], None, (0, 1))])

    def test_a_chord_root_outside_a_tracks_mode_counts_against_that_mode(self):
        harmony = {"roots": {"0": 3, "3": 1}}
        self.assertEqual(outside_key({"mode": "major", "harmony": harmony}), 25)
        self.assertEqual(outside_key({"mode": "minor", "harmony": harmony}), 0)

    def test_a_missing_or_null_measure_reads_none_not_zero(self):
        self.assertIsNone(path("drums", "kick")({"drums": {}}))
        self.assertIsNone(path("decay_ms")({"decay_ms": None}))

    def test_targets_are_true_quartiles_and_a_row_no_track_measures_is_null(self):
        rows = {f"s-{i}": {"powers": KIT, "tempo": t} for i, t in enumerate((70, 75, 80, 85))}
        made = targets({STUDY: rows, TIMBRE: {}, BASS: {}, STEMFAD: {}, FORM: {}})
        self.assertEqual(made["2 rhythm"]["tempo bpm"], [73.75, 77.5, 81.25])
        self.assertIsNone(made["2 rhythm"]["kicks /bar"])

    def test_a_style_mostly_without_a_kit_has_no_target_only_its_kits_measure(self):
        kitless = {f"s-{i}": {"powers": NO_KIT, "tempo": None, "polyphony": 3.0} for i in range(3)}
        kits = {"s-9": {"powers": KIT, "tempo": 75.0, "polyphony": 4.0}}
        made = targets({
            STUDY: kitless | kits,
            TIMBRE: {"a.wav": {"onsets_per_s": 2.0}},
            BASS: {},
            STEMFAD: {"s-0": {"bass": 0.2}, "s-9": {"drums": 0.5, "bass": 0.3}},
            FORM: {},
        })
        self.assertIsNone(made["2 rhythm"]["tempo bpm"])
        self.assertIsNone(made["4 source"]["drums FAD"])
        self.assertEqual(made["3 melody"]["polyphony"], [3.0, 3.0, 3.25])
        self.assertEqual(made["4 source"]["bass FAD"], [0.225, 0.25, 0.275])
        self.assertEqual(made["2 rhythm"]["onsets /s"], [2.0, 2.0, 2.0])

    def test_a_measure_that_isnt_finite_is_no_measure(self):
        rows = {f"s-{i}": {"powers": KIT, "tempo": t} for i, t in enumerate((70.0, 80.0, float("nan")))}
        made = targets({STUDY: rows, TIMBRE: {"a.wav": {"lr_correlation": float("nan")}}, BASS: {}, STEMFAD: {}, FORM: {}})
        self.assertEqual(made["2 rhythm"]["tempo bpm"], [72.5, 75.0, 77.5])
        self.assertEqual(made["9 two songs apart"]["tempo apart %"], [14.286, 14.286, 14.286])
        self.assertIsNone(made["7 space"]["LR correlation"])
        lines = list(card({"2 rhythm": {"tempo bpm": [70, 75, 80]}}, {STUDY: {"a": {"tempo": float("inf")}}}))
        self.assertEqual(lines, [("2 rhythm", "tempo bpm", [70, 75, 80], None, (0, 1))])

    def test_a_style_mostly_with_a_kit_keeps_a_row_few_tracks_measure(self):
        kits = {f"s-{i}": {"powers": KIT, "snare": {"centroid_hz": None}} for i in range(3)}
        kits["s-9"] = {"powers": KIT, "snare": {"centroid_hz": 900.0}}
        made = targets({STUDY: kits, TIMBRE: {}, BASS: {}, STEMFAD: {}, FORM: {}})
        self.assertEqual(made["4 source"]["snare centroid Hz"], [900.0, 900.0, 900.0])

    def test_every_styles_committed_targets_were_measured_from_stems_split_as_a_take_is(self):
        committed = json.loads(TARGETS.read_text())
        self.assertTrue(committed)
        for style, entry in committed.items():
            self.assertEqual(entry["split_id"], ID, style)

    def test_every_styles_committed_targets_were_measured_under_what_this_checkout_pins(self):
        committed = json.loads(TARGETS.read_text())
        self.assertTrue(committed)
        for style, entry in committed.items():
            self.assertEqual({key: entry[key] for key in pinned(style)}, pinned(style), style)

    def test_every_styles_committed_targets_cover_every_row(self):
        committed = json.loads(TARGETS.read_text())
        self.assertTrue(committed)
        for style, layers in ((style, entry["layers"]) for style, entry in committed.items()):
            self.assertEqual(
                {layer: sorted(rows) for layer, rows in layers.items()},
                {layer: sorted(label for label, _, _ in rows) for layer, rows in LAYERS},
                style,
            )
            for rows in layers.values():
                held = [q for q in rows.values() if q is not None]
                self.assertTrue(all(low <= mid <= high for low, mid, high in held), style)

    def test_a_styles_targets_come_from_its_own_tracks_and_leave_the_others(self):
        with tempfile.TemporaryDirectory() as tmp:
            committed = Path(tmp, "targets.json")
            committed.write_text(json.dumps({"other": {"kept": {}}}))
            refs = Path(tmp, "refs")
            refs.mkdir()
            files = {
                "study-sleep.json": {f"sleep-{i:03d}": {"powers": KIT, "tempo": t, "split_id": "s"} for i, t in enumerate((70, 75, 80, 85))}
                | {"jazz-000": {"powers": KIT, "tempo": 500, "split_id": "j"}},
                "timbre.json": {},
                "basstone.json": {},
                "form.json": {},
                "stemfad.json": {},
            }
            for name, rows in files.items():
                Path(refs, name).write_text(json.dumps(rows))
            with mock.patch("stemsplit.locks", return_value={"lock": "its run's"}):
                written_index(refs, "split's", {})
            with mock.patch.object(scorecard, "TARGETS", committed):
                main(["targets", "sleep", str(refs)])
            made = json.loads(committed.read_text())
        self.assertEqual(made["other"], {"kept": {}})
        self.assertEqual(made["sleep"]["split_id"], "s")
        self.assertEqual(made["sleep"]["locks"], {"lock": "its run's"})
        self.assertEqual(made["sleep"]["corpus"], "split's")
        self.assertEqual(made["sleep"]["layers"]["2 rhythm"]["tempo bpm"], [73.75, 77.5, 81.25])

    def test_targets_refuse_tracks_whose_measures_come_from_stems_split_more_than_one_way(self):
        # each measuring script writes its own file into DIR, so one run's
        # file can sit beside another split's
        for case, bass in {"of another split": {"split_id": "t"}, "with no split's ID": {"centroid_hz": 300.0}}.items():
            with self.subTest(case), tempfile.TemporaryDirectory() as tmp:
                committed = Path(tmp, "targets.json")
                files = {
                    "study-sleep.json": {"sleep-000": {"powers": KIT, "split_id": "s"}},
                    "timbre.json": {},
                    "basstone.json": {"sleep-000": bass},
                    "form.json": {},
                    "stemfad.json": {},
                }
                for name, held in files.items():
                    Path(tmp, name).write_text(json.dumps(held))
                with mock.patch.object(scorecard, "TARGETS", committed), self.assertRaisesRegex(SystemExit, "targets.sh"):
                    main(["targets", "sleep", tmp])
                self.assertFalse(committed.exists())

    def test_a_card_refuses_takes_measured_from_stems_split_another_way_than_its_targets(self):
        cases = {
            "all of another split": ({"split_id": "t"}, {"split_id": "t"}),
            "one file of another split": ({"split_id": "s"}, {"split_id": "t"}),
            "one file with no split's ID": ({"split_id": "s"}, {"drums": 0.4}),
        }
        for case, (study, fad) in cases.items():
            with self.subTest(case), tempfile.TemporaryDirectory() as tmp:
                committed = Path(tmp, "targets.json")
                committed.write_text(json.dumps({"sleep": {"split_id": "s", **pinned("sleep"), "layers": {}}}))
                files = {
                    "study-take.json": {"take-0": study},
                    "timbre.json": {},
                    "basstone.json": {},
                    "form.json": {},
                    "stemfad.json": {"take-0": fad},
                }
                for name, held in files.items():
                    Path(tmp, name).write_text(json.dumps(held))
                with mock.patch.object(scorecard, "TARGETS", committed), self.assertRaisesRegex(SystemExit, "score.sh"):
                    main(["score", tmp, "take-", "sleep"])

    def test_every_card_refuses_targets_measured_under_other_locks_or_from_another_corpus(self):
        files = {
            "study-take.json": {"take-0": {"split_id": "s"}},
            "timbre.json": {},
            "basstone.json": {},
            "form.json": {},
            "stemfad.json": {"take-0": {"split_id": "s"}},
        }
        held = {"split_id": "s", **pinned("sleep")}
        others = {f"lock {name}": {"locks": {**locks(), name: "t"}} for name in locks()} | {key: {key: "t"} for key in pinned("sleep")}
        for case, other in others.items():
            for args in (["score", "take-"], ["mix"], ["fad", "take-"]):
                with self.subTest(case, card=args[0]), tempfile.TemporaryDirectory() as tmp:
                    committed = Path(tmp, "targets.json")
                    entry = {**held, **other, "layers": {}}
                    committed.write_text(json.dumps({"sleep": entry}))
                    for file, rows in files.items():
                        Path(tmp, file).write_text(json.dumps(rows))
                    with mock.patch.object(scorecard, "TARGETS", committed), self.assertRaisesRegex(SystemExit, "targets.sh"):
                        main([args[0], tmp, *args[1:], "sleep"])

    def test_a_row_its_styles_tracks_never_measure_says_so(self):
        target = {"2 rhythm": {"kicks /bar": None}}
        lines = list(card(target, {STUDY: {"a": {"drums": {"kick": {"per_bar": 2.0}}}}}))
        self.assertEqual(lines, [("2 rhythm", "kicks /bar", None, (2.0, False, None), (1, 1))])
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            scorecard.show(lines)
        self.assertRegex(printed.getvalue(), r"kicks /bar\s+.*not in the style's tracks")
        # a row with no range is no row in range or out of it, but a gap of its own
        self.assertIn("0 of 0 rows inside the tracks' interquartile range; 1 measured that the style's tracks lack", printed.getvalue())

    def test_a_row_read_on_fewer_than_every_take_says_on_how_many(self):
        target = {"2 rhythm": {"tempo bpm": [73, 77, 81], "kicks /bar": [1, 2, 3], "snares /bar": None}, "9 two songs apart": {"tempo apart %": [1, 2, 3]}}
        full = {"tempo": 75, "drums": {"kick": {"per_bar": 2.0}, "snare": {"per_bar": 2.0}}}
        takes = {"a": full, "b": full, "c": {"tempo": None, "drums": {"kick": {"per_bar": 2.0}}}}
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            scorecard.show(card(target, {STUDY: takes}))
        counts = {line[:24].strip(): line.partition("  read on ")[2] for line in printed.getvalue().splitlines() if "  read on " in line}
        self.assertEqual(counts, dict.fromkeys(("tempo bpm", "snares /bar", "tempo apart %"), "2 of 3 takes"))

    def test_a_card_reads_only_the_prefixs_takes(self):
        def take(tempo, fad):
            return {"tempo": tempo, "split_id": ID}, {"drums": fad, "split_id": ID}

        with tempfile.TemporaryDirectory() as tmp:
            mine, other = take(77.0, 0.4), take(500.0, 9.0)
            files = {
                "study-take-a_.json": {"take-a_0": mine[0]},
                "timbre.json": {"in/a_0.wav": FIXTURE[TIMBRE]},
                "basstone.json": {"take-a_0": {**FIXTURE[BASS], "split_id": ID}, "take-b_0": {"centroid_hz": 9e9}},
                "form.json": {"take-a_0": {**FIXTURE[FORM], "split_id": ID}, "take-b_0": {"length_s": 9e9}},
                "stemfad.json": {"take-a_0": mine[1], "take-b_0": other[1]},
            }
            for name, rows in files.items():
                Path(tmp, name).write_text(json.dumps(rows))
            printed = io.StringIO()
            with contextlib.redirect_stdout(printed):
                main(["score", tmp, "take-a_", "hiphop"])
        card_text = printed.getvalue()
        self.assertRegex(card_text, r"drums FAD\s.*\s0\.40\s")
        self.assertRegex(card_text, r"bass centroid Hz\s.*\s301\.00\s")
        self.assertRegex(card_text, r"length s\s.*\s501\.00\s")
        self.assertRegex(card_text, r"tempo bpm\s.*\s77\.00\s")
        self.assertNotIn("9000000000", card_text)


    def test_the_mix_card_reads_the_mixes_alone_and_prints_only_their_rows(self):
        with tempfile.TemporaryDirectory() as tmp:
            committed = Path(tmp, "targets.json")
            layers = {layer: {label: [1.0, 2.0, 3.0] for label, _, _ in rows} for layer, rows in LAYERS}
            committed.write_text(json.dumps({"hiphop": {"split_id": "s", **pinned("hiphop"), "layers": layers}}))
            Path(tmp, "timbre.json").write_text(json.dumps({"in/a_0.wav": FIXTURE[TIMBRE]}))
            printed = io.StringIO()
            with mock.patch.object(scorecard, "TARGETS", committed), contextlib.redirect_stdout(printed):
                main(["mix", tmp, "hiphop"])
        shown = {line.split("  ")[0] for line in printed.getvalue().splitlines() if line[:1].isalpha()}
        self.assertEqual(shown, {label for _, rows in LAYERS for label, source, _ in rows if source == TIMBRE})
        self.assertRegex(printed.getvalue(), r"LR correlation\s.*\s210\.00\s")

    def test_the_fad_card_reads_the_takes_stem_distances_and_prints_only_their_rows(self):
        with tempfile.TemporaryDirectory() as tmp:
            committed = Path(tmp, "targets.json")
            layers = {layer: {label: [1.0, 2.0, 3.0] for label, _, _ in rows} for layer, rows in LAYERS}
            committed.write_text(json.dumps({"hiphop": {"split_id": "s", **pinned("hiphop"), "layers": layers}}))
            Path(tmp, "stemfad.json").write_text(json.dumps({
                "take-a": {"drums": 0.4, "bass": 2.5, "other": 9.0, "split_id": "s"},
                "hiphop-000": {"drums": 0.4, "bass": 2.5, "other": 1.0, "split_id": "s"},
            }))
            printed = io.StringIO()
            with mock.patch.object(scorecard, "TARGETS", committed), contextlib.redirect_stdout(printed):
                main(["fad", tmp, "take-", "hiphop"])
        shown = {line.split("  ")[0] for line in printed.getvalue().splitlines() if line[:1].isalpha()}
        self.assertEqual(shown, {label for _, rows in LAYERS for label, source, _ in rows if source == STEMFAD})
        self.assertRegex(printed.getvalue(), r"other FAD\s.*\s9\.00\s")

    def test_the_fad_card_refuses_distances_read_against_another_splits_references(self):
        with tempfile.TemporaryDirectory() as tmp:
            committed = Path(tmp, "targets.json")
            committed.write_text(json.dumps({"hiphop": {"split_id": "s", **pinned("hiphop"), "layers": {}}}))
            Path(tmp, "stemfad.json").write_text(json.dumps({"take-a": {"drums": 0.4, "split_id": "t"}}))
            with mock.patch.object(scorecard, "TARGETS", committed), self.assertRaises(SystemExit) as refused:
                main(["fad", tmp, "take-", "hiphop"])
            self.assertIn("targets.sh", str(refused.exception))

    def test_a_track_without_a_kit_loses_exactly_the_rows_read_off_a_grid_or_a_hit(self):
        def unread(row):
            return {label for _, rows in LAYERS for label, source, read in rows if source == STUDY and not population(read, {"a": row, "b": row})}

        self.assertEqual(unread(FIXTURE[STUDY]), set())
        self.assertEqual(unread(without_grid({**FIXTURE[STUDY], "powers": NO_KIT})), {
            "beats a chord", "loop bars", "tempo bpm", "kicks /bar", "snares /bar", "hats /bar", "off-eighth",
            "snare behind kick ms", "kick level sd dB", "hat level sd dB", "bass notes /bar", "bass on a beat",
            "bass on an off-eighth", "bass with a kick", "lead notes /bar", "lead bars sung share", "lead on a downbeat /bar",
            "lead on a beat", "lead on an off-eighth", "lead repeat at 4 bars", "lead repeat at 8 bars", "lead repeat at 16 bars",
            "kick decay ms", "snare centroid Hz", "snare decay ms", "hat centroid Hz", "hat decay ms",
            "tempo apart %", "chords apart %", "kicks, snares apart %",
        })

    def test_the_cli_runs_isolated_as_targets_and_score_run_it(self):
        ran = subprocess.run([sys.executable, "-I", str(HERE / "scorecard.py")], capture_output=True, text=True)
        self.assertNotIn("Error", ran.stderr)
        self.assertIn("scorecard.py targets STYLE DIR", ran.stderr)


if __name__ == "__main__":
    unittest.main()
