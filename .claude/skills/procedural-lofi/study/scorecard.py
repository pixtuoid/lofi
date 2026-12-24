#!/usr/bin/env python3
"""A style's Lofi Girl playlist against a set of our takes, row by row, in the
order the signal chain makes them, then how a song is laid out and how far
apart two songs are.

  scorecard.py targets STYLE DIR
  scorecard.py score DIR PREFIX STYLE
  scorecard.py mix DIR STYLE
  scorecard.py fad DIR PREFIX STYLE

`targets` turns STYLE's references' per-track measures, as `targets.sh` leaves
them in DIR, into STYLE's entry in `targets.json`: the ID of the split their
stems came from, the `stemsplit.provenance` its run recorded (the pin of the
corpus it split, and the sha256 of every lock the skill holds), and each
row's quartiles, nothing else, so no track
is in this public repo, and null for a row none of its tracks measures. `score` reads the takes whose keys start with PREFIX, as
`score.sh` leaves them in DIR, against STYLE's, and refuses targets whose
stems were split another way than the takes'. Every card refuses targets
measured under other than this checkout's `pinned`. A row is off when our median leaves the tracks' interquartile range,
and its gap counts those ranges from their median. `mix` prints only the rows
the takes' mixes measure, from DIR's timbre.json alone, which no stem and so no
split decides. `fad` prints only the stems' FAD rows, from DIR's
stemfad.json alone.

The lead's rows read the notes `lead.py` picks. It misses some and picks some of
the comp's, most where the two share a sound and a register, so a small gap on
these rows is no evidence; and it picks a line whether or not a track has a
lead. A drum's fall reads no longer than the window `analyze.py` reads it in, so
where a quartile is that window, a take that reads it too is no evidence
either, and a gap there gives its side and not its size.

A row of two songs apart (`Apart`) reads every pair of a style's tracks, and
every pair of our takes: a style whose songs vary as its playlist's do sits
where the tracks' pairs do. The chords they are compared by are read with the
bass in them, so a bass off a chord's root reads as another chord.

A row that reads a chord's kind, `chords apart %` among them, parts the tracks
from our takes even where the two play the same: the reader takes many of the
tracks' 7ths for triads and few of our takes' (LOFI-BIBLE R1).

The judge's FAD reads a mono fold, so the side rows are the card's alone. That
it reads harmony poorly is opinion, from #65's factor runs.
"""

import json
import math
import sys
from collections import Counter
from collections.abc import Callable
from itertools import combinations
from pathlib import Path
from statistics import median, quantiles
from typing import Any, NamedTuple

# `-I` keeps the script's own directory off the path
# (https://docs.python.org/3/using/cmdline.html#cmdoption-I), so the study's
# analyze.py, grid.py and stemsplit.py, and the judge's corpus.py, are put on it
sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parent.parent / "judge")]
from analyze import PITCH_CLASSES, REGISTER_PERCENTILES, REPEAT_LAGS
from corpus import MANIFESTS
from grid import STEPS, STEPS_PER_BEAT, has_kit
from stemsplit import indexed_provenance, provenance

HERE = Path(__file__).resolve().parent
TARGETS = HERE / "targets.json"
STUDY, TIMBRE, BASS, STEMFAD, FORM = "study", "timbre", "bass", "stemfad", "form"
TRIADS = ("maj", "min")
MAJOR_SCALE = (0, 2, 4, 5, 7, 9, 11)
MINOR_SCALE = (0, 2, 3, 5, 7, 8, 10)
# a minor key's tonic over its relative major's, down an octave
RELATIVE_MINOR = -3


def path(*keys):
    def read(row):
        for key in keys:
            if not isinstance(row, dict) or key not in row:
                return None
            row = row[key]
        return row if isinstance(row, (int, float)) else None

    return read


def item(index, *keys):
    def read(row):
        for key in keys:
            row = row.get(key) if isinstance(row, dict) else None
        return row[index] if isinstance(row, list) and len(row) > index else None

    return read


def spread(*keys):
    low, high = item(0, *keys), item(-1, *keys)

    def read(row):
        return None if low(row) is None else high(row) - low(row)

    return read


def percent_of(counts, picked):
    total = sum(counts.values())
    return 100 * sum(n for k, n in counts.items() if picked(k)) / total if total else None


def quality_share(*names):
    def read(row):
        return percent_of((row.get("harmony") or {}).get("qualities") or {}, lambda k: k in names)

    return read


def outside_key(row):
    scale = MAJOR_SCALE if row.get("mode") == "major" else MINOR_SCALE
    return percent_of((row.get("harmony") or {}).get("roots") or {}, lambda k: int(k) not in scale)


def stem_share(name):
    def read(row):
        return percent_of(row.get("powers") or {}, lambda k: k == name)

    return read


class Apart(NamedTuple):
    """A row's reading of two tracks: what `each` takes of one, None where it
    holds none, and how far apart two of those are."""

    each: Callable[[dict], Any]
    distance: Callable[[Any, Any], float]


def shares(counts):
    total = sum(counts.values())
    return {key: n / total for key, n in counts.items()} if total else None


def chords(row):
    """The share of a track's chorded bars each chord holds, its root over the
    key's major tonic, so a major key and its relative minor name a chord
    alike."""
    shift = RELATIVE_MINOR if row.get("mode") == "minor" else 0
    held = Counter()
    for token, bars in ((row.get("harmony") or {}).get("bar_tokens") or {}).items():
        root, _, quality = token.partition(":")
        # `analyze.py`'s `N`, a bar without a chord, has none
        if quality:
            held[(int(root) + shift) % PITCH_CLASSES, quality] += bars
    return shares(held)


def kicks_and_snares(row):
    """The kick's and the snare's hits on each step of a bar. The hat's are
    left out: too many of our own takes' are missed for two songs' to compare,
    as the commit that left them out records."""
    drums = row.get("drums")
    hits = drums and {(voice, step): n for voice in ("kick", "snare") for step, n in enumerate(drums[voice]["steps"])}
    return hits if hits and any(hits.values()) else None


def ratio_apart(a, b):
    return 100 * abs(a - b) / min(a, b)


def counts_apart(a, b):
    """The share of two sets of counts that only one of them holds."""
    return 100 * sum(abs(a.get(key, 0) - b.get(key, 0)) for key in a.keys() | b.keys()) / sum([*a.values(), *b.values()])


def figures_apart(a, b):
    """How far apart two of `kicks_and_snares` are, `b` read from the beat that
    brings them closest: `analyze.py` takes another beat for a bar's first on
    some tracks."""
    return min(
        counts_apart(a, {(voice, (step + turn) % STEPS): hits for (voice, step), hits in b.items()})
        for turn in range(0, STEPS, STEPS_PER_BEAT)
    )


# (layer, [(label, source, read)]): the signal chain's upstream first, then a
# whole song's, then two songs', whose `read` is an `Apart`
LAYERS = [
    ("1 harmony", [
        ("triads %", STUDY, quality_share(*TRIADS)),
        ("maj7 %", STUDY, quality_share("maj7", "maj9")),
        ("min7 %", STUDY, quality_share("min7", "min9")),
        ("dom7 %", STUDY, quality_share("7", "9")),
        ("roots off the key %", STUDY, outside_key),
        ("beats a chord", STUDY, path("harmony", "beats_per_chord")),
        ("loop bars", STUDY, path("harmony", "cycle_bars")),
    ]),
    ("2 rhythm", [
        ("tempo bpm", STUDY, path("tempo")),
        ("onsets /s", TIMBRE, path("onsets_per_s")),
        ("kicks /bar", STUDY, path("drums", "kick", "per_bar")),
        ("snares /bar", STUDY, path("drums", "snare", "per_bar")),
        ("hats /bar", STUDY, path("drums", "hat", "per_bar")),
        ("off-eighth", STUDY, path("drums", "off_eighth")),
        ("snare behind kick ms", STUDY, path("drums", "snare_behind_kick_ms")),
        ("kick level sd dB", STUDY, path("drums", "kick", "level_sd_db")),
        ("hat level sd dB", STUDY, path("drums", "hat", "level_sd_db")),
        ("bass notes /bar", STUDY, path("bass", "notes_per_bar")),
        ("bass legato", STUDY, path("bass", "legato")),
        ("bass on a beat", STUDY, path("bass", "on_beat_share")),
        ("bass on an off-eighth", STUDY, path("bass", "off_eighth_share")),
        ("bass with a kick", STUDY, path("bass", "with_kick_share")),
    ]),
    ("3 melody", [
        ("lead pentatonic share", STUDY, path("melody", "pentatonic_share")),
        ("lead step share", STUDY, path("melody", "step_share")),
        ("lead notes /bar", STUDY, path("melody", "notes_per_bar")),
        ("lead bars sung share", STUDY, path("melody", "bars_sung_share")),
        ("lead on a downbeat /bar", STUDY, item(0, "melody", "steps")),
        ("lead on a beat", STUDY, path("melody", "on_beat_share")),
        ("lead on an off-eighth", STUDY, path("melody", "off_eighth_share")),
        ("lead median MIDI", STUDY, item(REGISTER_PERCENTILES.index(50), "melody", "register")),
        (f"lead P{REGISTER_PERCENTILES[0]}-P{REGISTER_PERCENTILES[-1]} st", STUDY, spread("melody", "register")),
        *((f"lead repeat at {lag} bars", STUDY, path("melody", "repeat_at_bars", str(lag))) for lag in REPEAT_LAGS),
        ("polyphony", STUDY, path("polyphony")),
        ("other median MIDI", STUDY, item(REGISTER_PERCENTILES.index(50), "other_register")),
    ]),
    ("4 source", [
        ("drums FAD", STEMFAD, path("drums")),
        ("bass FAD", STEMFAD, path("bass")),
        ("other FAD", STEMFAD, path("other")),
        ("kick decay ms", STUDY, path("kick", "decay_ms")),
        ("snare centroid Hz", STUDY, path("snare", "centroid_hz")),
        ("snare decay ms", STUDY, path("snare", "decay_ms")),
        ("hat centroid Hz", STUDY, path("hat", "centroid_hz")),
        ("hat decay ms", STUDY, path("hat", "decay_ms")),
        ("bass centroid Hz", BASS, path("centroid_hz")),
        ("bass overtones dB", BASS, path("overtone_db")),
        ("bass under 45 Hz %", BASS, path("shares", "20-45")),
        ("bass 62-90 Hz %", BASS, path("shares", "62-90")),
        ("bass occupancy", BASS, path("occupancy")),
    ]),
    ("5 balance", [
        ("drums %", STUDY, stem_share("drums")),
        ("bass %", STUDY, stem_share("bass")),
        ("other %", STUDY, stem_share("other")),
    ]),
    ("6 dynamics", [
        ("crest dB", TIMBRE, path("peak_rms_db")),
        ("body swing dB", TIMBRE, path("body_swing_db")),
        ("low punch dB", TIMBRE, path("low_punch_db")),
        ("perc share %", TIMBRE, path("perc_share_pct")),
    ]),
    ("7 space", [
        ("side <125 dB", TIMBRE, path("side_mid_db <125")),
        ("side 125-500 dB", TIMBRE, path("side_mid_db 125-500")),
        ("side 500-2k dB", TIMBRE, path("side_mid_db 500-2k")),
        ("side 2-8k dB", TIMBRE, path("side_mid_db 2k-8k")),
        ("LR correlation", TIMBRE, path("lr_correlation")),
    ]),
    ("8 form", [
        ("length s", FORM, path("length_s")),
        ("kit plays %", FORM, path("kit_pct")),
        ("kit enters s", FORM, path("kit_enters_s")),
        ("bass plays %", FORM, path("bass_pct")),
    ]),
    ("9 two songs apart", [
        ("tempo apart %", STUDY, Apart(path("tempo"), ratio_apart)),
        ("chords apart %", STUDY, Apart(chords, counts_apart)),
        ("kicks, snares apart %", STUDY, Apart(kicks_and_snares, figures_apart)),
    ]),
]


def measures(read, rows):
    """What `read` takes of each of `rows`, by its key. A row that holds none is
    left out, and so is one whose number isn't finite, as a silent channel's
    correlation is."""
    reader = read.each if isinstance(read, Apart) else read
    taken = {key: reader(row) for key, row in rows.items()}
    return {key: v for key, v in taken.items() if v is not None and not (isinstance(v, float) and not math.isfinite(v))}


def population(read, rows):
    """What a row's quartiles are over: each of `rows`' measure, or each pair's
    distance."""
    taken = list(measures(read, rows).values())
    return [read.distance(a, b) for a, b in combinations(taken, 2)] if isinstance(read, Apart) else taken


def quartiles(values):
    """One value is its own quartiles, as `quantiles` returns it from Python
    3.13 (https://docs.python.org/3/library/statistics.html#statistics.quantiles);
    3.12 and earlier, such as a bare `python3` outside mise, raise."""
    return quantiles(values, n=4, method="inclusive") if len(values) > 1 else values * 3


def targets(sources):
    """Each row's quartiles over a style's tracks, `sources` keyed by track.
    Where most of them have no kit, a row only its kit tracks measure is null
    too: it would describe the few, not the style (opinion)."""
    study = sources[STUDY]
    kitless = {key for key, row in study.items() if not has_kit(row["powers"])}
    few_kits = len(kitless) > len(study) / 2
    out = {}
    for layer, rows in LAYERS:
        out[layer] = {}
        for label, source, read in rows:
            tracks = set(measures(read, sources[source]))
            # `timbre.json` keys its rows by path, so they can't say which track has a kit
            kits_only = few_kits and tracks <= set(study) and not tracks & kitless
            values = population(read, sources[source])
            out[layer][label] = [round(q, 3) for q in quartiles(values)] if values and not kits_only else None
    return out


def row(quartile, values):
    """Our median, whether it holds, and its gap: None where the tracks' range
    is flat, which has no width to count in, or where they hold no such
    measure, which our takes then leave."""
    ours = median(values)
    if quartile is None:
        return ours, False, None
    low, mid, high = quartile
    return ours, low <= ours <= high, abs(ours - mid) / (high - low) if high > low else None


def card(target, sources):
    """`(layer, label, quartiles, ours, counted)` a row of each source in
    `sources`, `quartiles` None where the style's tracks hold no such measure,
    `ours` None where the takes don't, and `counted` how many takes the row was
    read on, of how many."""
    for layer, rows in LAYERS:
        for label, source, read in rows:
            if label in target.get(layer, {}) and source in sources:
                takes = sources[source]
                values = population(read, takes)
                quartile = target[layer][label]
                yield layer, label, quartile, row(quartile, values) if values else None, (len(measures(read, takes)), len(takes))


def show(lines):
    held = total = lacked = 0
    shown = None
    for layer, label, quartile, ours, (counted, takes) in lines:
        if layer != shown:
            print(f"\n{layer}\n{'':24}{'P25':>9}{'P50':>9}{'P75':>9}{'ours':>9}")
            shown = layer
        # a median over a few of the takes reads like one over them all
        short = f"  read on {counted} of {takes} takes" if counted < takes else ""
        if quartile is None:
            lacked += ours is not None
            print(f"{label:24}{'':27}{'' if ours is None else f'{ours[0]:9.2f}'}  not in the style's tracks{short}")
            continue
        low, mid, high = quartile
        if ours is None:
            print(f"{label:24}{low:9.2f}{mid:9.2f}{high:9.2f}  not measured")
            continue
        value, holds, gap = ours
        total += 1
        held += holds
        width = "flat" if gap is None else f"{gap:4.1f}"
        print(f"{label:24}{low:9.2f}{mid:9.2f}{high:9.2f}{value:9.2f}  {'ok ' if holds else 'OFF'} {width}{short}")
    print(f"\n{held} of {total} rows inside the tracks' interquartile range; {lacked} measured that the style's tracks lack")


def load(file):
    return json.loads(Path(file).read_text())


def mine(rows, prefix):
    return {k: v for k, v in rows.items() if k.startswith(prefix)}


def measured(folder, prefix):
    """The measures in `folder` of the tracks whose keys start with `prefix`,
    by source and track. `timbre.json` keys its rows by path, so its folder
    holds only theirs."""
    return {
        STUDY: mine(load(folder / f"study-{prefix.strip('-')}.json"), prefix),
        TIMBRE: load(folder / "timbre.json"),
        BASS: mine(load(folder / "basstone.json"), prefix),
        STEMFAD: mine(load(folder / "stemfad.json"), prefix),
        FORM: mine(load(folder / "form.json"), prefix),
    }


def split_id(found):
    """The `stemsplit.ID` of the split every measure in `found` but the mix's
    came from, or None when they didn't all come from one. A source that reads
    stems and records no ID is refused, rather than read unchecked."""
    ids = {row.get("split_id") for source, rows in found.items() if source != TIMBRE for row in rows.values()}
    return ids.pop() if len(ids) == 1 else None


def pinned(style):
    """The `provenance` this checkout's cards hold `style`'s targets to: the
    corpus it pins, and its locks, whose venvs measure the takes."""
    return provenance(MANIFESTS[style])


def target(style):
    """`style`'s entry in `targets.json`, refused when its tracks were measured
    under other than this checkout's `pinned`."""
    entry = load(TARGETS)[style]
    if any(entry.get(key) != value for key, value in pinned(style).items()):
        sys.exit(f"{style}'s tracks were measured under other locks or from another corpus than this checkout's: targets.sh measures them anew")
    return entry


def main(args):
    if args[:1] == ["targets"] and len(args) == 3:
        style, folder = args[1], Path(args[2])
        found = measured(folder, f"{style}-")
        if split_id(found) is None:
            sys.exit(f"{style}'s tracks weren't all measured from one split's stems: targets.sh measures them anew")
        made = load(TARGETS) if TARGETS.exists() else {}
        made[style] = {"split_id": split_id(found), **indexed_provenance(folder), "layers": targets(found)}
        TARGETS.write_text(json.dumps(dict(sorted(made.items())), indent=1) + "\n")
    elif args[:1] == ["score"] and len(args) == 4:
        folder, prefix, style = Path(args[1]), args[2], args[3]
        entry, found = target(style), measured(folder, prefix)
        if split_id(found) != entry["split_id"]:
            sys.exit(f"{prefix}'s stems were split another way than {style}'s tracks': score.sh measures takes, and targets.sh tracks, under this checkout's split")
        show(card(entry["layers"], found))
    elif args[:1] == ["mix"] and len(args) == 3:
        folder, style = Path(args[1]), args[2]
        show(card(target(style)["layers"], {TIMBRE: load(folder / "timbre.json")}))
    elif args[:1] == ["fad"] and len(args) == 4:
        folder, prefix, style = Path(args[1]), args[2], args[3]
        entry, found = target(style), {STEMFAD: mine(load(folder / "stemfad.json"), prefix)}
        if split_id(found) != entry["split_id"]:
            sys.exit(f"these distances read references split another way than {style}'s tracks': targets.sh measures tracks under this checkout's split")
        show(card(entry["layers"], found))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
