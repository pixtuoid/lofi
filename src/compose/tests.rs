//! The seed-sweep property suite: frozen takes pin ONE realization
//! (checksums); these pin the RULES — any seed must be musically well-formed.

use std::collections::{BTreeMap, BTreeSet};

use super::harmony::MINOR_THIRD;
use super::*;
use crate::score;
use crate::style::{HIPHOP, SLEEP, STYLES};

pub(super) const SWEEP: u64 = 64;

/// The style and seed of every song the sweep composes.
pub(super) fn songs() -> impl Iterator<Item = (&'static Style, u64)> {
    STYLES
        .into_iter()
        .flat_map(|style| (0..SWEEP).map(move |seed| (style, seed)))
}

/// The lead's register is the span its style's frozen take sings.
#[test]
fn each_styles_lead_register_is_its_frozen_takes() {
    let day = score::SPARKLE_SCORE.map(|(_, midi, _)| midi);
    let night = score::NIGHT_SPARKLE.map(|n| n.midi);
    for (style, take) in [(&HIPHOP, &day[..]), (&SLEEP, &night[..])] {
        let span = (take.iter().min().copied(), take.iter().max().copied());
        let lead = &style.writing.lead;
        assert_eq!(span, (Some(lead.lo), Some(lead.hi)), "{style:?}");
    }
}

/// Hiphop's lead sounds LOFI-BIBLE R10's two to four notes a bar, and sleep's
/// fewer.
#[test]
fn hiphops_lead_sings_r10s_density_and_less_in_sleep() {
    let per_bar = |style| {
        let notes: usize = (0..SWEEP)
            .map(|seed| compose(style, seed).sparkle.len())
            .sum();
        notes as f32 / (SWEEP as usize * GEN_LOOP_BARS) as f32
    };
    let (hiphop, sleep) = (per_bar(&HIPHOP), per_bar(&SLEEP));
    assert!((2.0..=4.0).contains(&hiphop), "{hiphop}");
    assert!(sleep < hiphop, "{sleep} against {hiphop}");
}

/// Two of a bar's lead notes closer than [`MIN_GAP_BEATS`] would smear into one
/// struck twice.
#[test]
fn a_bars_lead_notes_keep_their_gap() {
    for style in STYLES {
        let lead = &style.writing.lead;
        for seed in 0..SWEEP {
            let mut rng = NoiseStream::new(seed);
            let statement = statement(&mut rng, lead);
            for bar in [statement.clone(), answer(&mut rng, &statement)].concat() {
                for pair in bar.windows(2) {
                    assert!(
                        pair[1] - pair[0] >= MIN_GAP_BEATS,
                        "{style:?} seed {seed}: {bar:?}"
                    );
                }
            }
        }
    }
}

/// Each song plays a kit of its own, inside its style's spread: the
/// playlist's tracks each sound a kit of their own.
#[test]
fn a_song_draws_its_kit_inside_its_styles_spread() {
    for style in STYLES {
        let kits: Vec<Kit> = (0..SWEEP).map(|seed| compose(style, seed).kit).collect();
        let spread = style.writing.kit;
        for kit in &kits {
            for (factor, s) in kit.factors().into_iter().zip(spread.factors()) {
                assert!(
                    (s.base..=s.hi()).contains(&factor),
                    "{style:?}: {factor} outside {s:?}"
                );
            }
        }
        let distinct: BTreeSet<_> = kits.iter().map(|k| k.factors().map(f32::to_bits)).collect();
        assert_eq!(
            distinct.len(),
            kits.len(),
            "{style:?}: every song a kit of its own"
        );
    }
}

/// The seeds a drawn share is counted over, and the band its count keeps to
/// about its mean, in standard deviations: a biased or misplaced draw fails, an
/// unlucky sample does not.
pub(super) const SHARE_SEEDS: u64 = 400;
pub(super) const BAND_SIGMAS: f64 = 3.5;

/// A score shows each instrument under a name no other instrument takes,
/// since lofi's tools count the instruments a batch plays by name.
#[test]
fn each_instrument_shows_under_a_name_of_its_own() {
    let mut instruments = BTreeMap::new();
    for style in STYLES {
        for seed in 0..SWEEP {
            let s = compose(style, seed);
            let [first, second] = s.comps.each_ref().map(|comp| comp.instrument);
            assert_eq!(
                s.second_comp_instrument_name().is_some(),
                second != first,
                "{style:?} seed {seed}: a second comp instrument goes unnamed"
            );
            let parts = [
                Some((s.lead_instrument_name(), s.lead_instrument)),
                Some((s.comp_instrument_name(), first)),
                s.second_comp_instrument_name().map(|name| (name, second)),
            ];
            for (name, instrument) in parts.into_iter().flatten() {
                let named = *instruments.entry(name).or_insert(instrument);
                assert_eq!(named, instrument, "two instruments show as {name:?}");
            }
        }
    }
}

/// Each instrument in the pool of a style's lead or comp sounds its weight's
/// share of the style's songs.
#[test]
fn every_instrument_draws_its_pools_weight() {
    type Pool = fn(&Style) -> Vec<(Instrument, u32)>;
    type Drawn = fn(&Score) -> Instrument;
    let parts: [(&str, Pool, Drawn); 2] = [
        (
            "lead",
            |s| s.writing.lead.instruments.to_vec(),
            |s| s.lead_instrument,
        ),
        (
            "comp",
            |s| s.writing.comp_instruments().collect(),
            |s| s.comps[Chair::First as usize].instrument,
        ),
    ];
    for style in STYLES {
        let songs: Vec<Score> = (0..SHARE_SEEDS).map(|seed| compose(style, seed)).collect();
        for (part, pool, drawn) in parts {
            let total: u32 = pool(style).iter().map(|&(_, weight)| weight).sum();
            for (instrument, weight) in pool(style) {
                let p = f64::from(weight) / f64::from(total);
                let n = songs.iter().filter(|s| drawn(s) == instrument).count();
                let mean = p * SHARE_SEEDS as f64;
                let sd = (mean * (1.0 - p)).sqrt();
                assert!(
                    (n as f64 - mean).abs() <= BAND_SIGMAS * sd,
                    "{}'s {part} drew {instrument:?} {n}/{SHARE_SEEDS} vs p={p:.2}",
                    style.name
                );
            }
        }
    }
}

/// A song's second comp instrument is another of its pool's, each drawn its
/// weight's share of the rest of the pool, or, where the pool holds one, that
/// one again.
#[test]
fn a_songs_second_comp_instrument_is_another_of_its_pools() {
    for style in STYLES {
        let pool: Vec<_> = style.writing.comp_instruments().collect();
        let total: u32 = pool.iter().map(|&(_, weight)| weight).sum();
        let songs: Vec<[Instrument; 2]> = (0..SHARE_SEEDS)
            .map(|seed| compose(style, seed).comps.map(|comp| comp.instrument))
            .collect();
        for [first, second] in &songs {
            if pool.len() == 1 {
                assert_eq!(first, second, "{}'s pool of one", style.name);
            } else {
                assert_ne!(first, second, "{}'s comp passes to itself", style.name);
            }
        }
        if pool.len() == 1 {
            continue;
        }
        for &(instrument, weight) in &pool {
            // the chance the first is another, then that this is drawn of the rest
            let p: f64 = (pool.iter())
                .filter(|&&(other, _)| other != instrument)
                .map(|&(_, w)| {
                    f64::from(w) / f64::from(total) * f64::from(weight) / f64::from(total - w)
                })
                .sum();
            let n = songs
                .iter()
                .filter(|[_, second]| *second == instrument)
                .count();
            let mean = p * SHARE_SEEDS as f64;
            let sd = (mean * (1.0 - p)).sqrt();
            assert!(
                (n as f64 - mean).abs() <= BAND_SIGMAS * sd,
                "{}'s second comp drew {instrument:?} {n}/{SHARE_SEEDS} vs p={p:.2}",
                style.name
            );
        }
    }
}

/// A song's second comp, on another instrument, plays a part of its own,
/// written from a stream of its own, so a change to how many draws the first's
/// part takes never rewrites the second's; where the pool holds one
/// instrument it is the first, notes and all, so the song's comp never
/// changes.
#[test]
fn a_songs_second_comp_writes_a_part_of_its_own() {
    for (style, seed) in songs() {
        let (score, harmony) = composed(style, seed);
        let [first, second] = &score.comps;
        if style.writing.comp.len() == 1 {
            assert_eq!(first, second, "{}'s seed {seed}", style.name);
        } else {
            assert_ne!(first.notes, second.notes, "{}'s seed {seed}", style.name);
            let [_, part] = comp_parts(style, seed);
            let own = part.write(
                &mut Stage::SecondComp.stream(seed),
                &harmony.spans,
                score.beat_s(),
            );
            assert_eq!(second.notes, own, "{}'s seed {seed}", style.name);
        }
    }
}

#[test]
fn every_seed_is_well_formed() {
    for style in STYLES {
        let writing = &style.writing;
        for seed in 0..SWEEP {
            let (s, h) = composed(style, seed);
            assert_well_formed(&s, &h, seed);
            assert!(
                (writing.bpm.base..=writing.bpm.hi()).contains(&s.bpm()),
                "{style:?} seed {seed}: bpm {}",
                s.bpm()
            );
            for &Note { midi: note, .. } in &s.sparkle {
                assert!(
                    (writing.lead.lo..=writing.lead.hi).contains(&note),
                    "{style:?} seed {seed}: lead note {note} out of its register"
                );
            }
            if *style == SLEEP {
                assert!(
                    (s.drums.iter()).all(|hit| hit.kind != DrumKind::OpenHat),
                    "seed {seed}: sleep grew an open hat"
                );
            }
        }
    }
}

fn assert_well_formed(s: &Score, h: &Harmony, seed: u64) {
    let loop_s = s.loop_secs();
    let comps = s.comps.iter().flat_map(|comp| &comp.notes);
    for &Note { at, vel, .. } in s.sparkle.iter().chain(comps).chain(s.bass.iter()) {
        assert!(
            at >= 0.0 && at < loop_s,
            "seed {seed}: event at {at} outside loop {loop_s}"
        );
        assert!(vel > 0.0 && vel <= 1.0, "seed {seed}: velocity {vel}");
    }
    for &Hit { at, gain, .. } in &s.drums {
        assert!(
            at >= 0.0 && at < loop_s,
            "seed {seed}: drum at {at} outside loop"
        );
        assert!(gain > 0.0 && gain <= 1.5, "seed {seed}: drum gain {gain}");
    }
    let comps = s.comps.iter().zip(comp_parts(s.style, seed));
    let played = comps.flat_map(|(comp, part)| comp.notes.iter().map(move |note| (note, part)));
    for (struck, part) in played {
        let &Note { at, midi: note, .. } = struck;
        // LOFI-BIBLE R7 keeps the bass's register for it alone
        assert!(
            note >= VOICING_FLOOR,
            "seed {seed}: comp note {note} at {at}s in the bass's register"
        );
        let chord = h.chord_at(struck_on(struck, s.beat_s()));
        let of_the_chord = chord.pcs().contains(&(note % OCTAVE));
        let held = match part {
            // the keys strike a voiced tone or the shell, whose 7th may lift
            CompPart::Keys(_) => {
                let (_, upper) = chord.shell();
                let ninth = in_octave_from(upper, (chord.root_pc + NINTH) % OCTAVE);
                chord.notes().contains(&note)
                    || note == upper
                    || chord.seventh.is_some() && note == ninth
            }
            // a guitar voices the chord's own tones, up to its top string's
            // highest fret
            CompPart::Guitar(_) => {
                let highest = guitar::OPEN[guitar::OPEN.len() - 1] + guitar::TOP_FRET;
                of_the_chord && note <= highest
            }
            // a piano's hands strike the chord's own tones
            CompPart::Piano(_) => of_the_chord,
        };
        assert!(
            held,
            "seed {seed}: comp note {note} at {at}s not one its part plays over {chord:?}"
        );
    }
    for &Note { at, midi: note, .. } in &s.sparkle {
        assert!(
            h.melody_pcs.contains(&(note % OCTAVE)),
            "seed {seed}: lead note {note} at {at}s outside LOFI-BIBLE R9's pool {:?}",
            h.melody_pcs
        );
    }
    assert!(
        s.sparkle.len() >= 2,
        "seed {seed}: the lead lost its identity"
    );
}

/// One played lead note read back off the grid: its bar, its index in the
/// bar, its beat in the bar and its pitch. The lag is under half a 16th, so
/// the nearest 16th is the note's.
struct Sung {
    bar: usize,
    i: usize,
    beat: f32,
    note: u8,
}

impl Sung {
    /// Whether it sings a beat a 16th early.
    fn anticipates(&self) -> bool {
        self.beat.fract() == 1.0 - SIXTEENTH_BEATS
    }

    /// The chord it sings over: the beat's it anticipates, if it does.
    fn chord<'a>(&self, h: &'a Harmony) -> &'a Chord {
        let beat = if self.anticipates() {
            self.beat.ceil()
        } else {
            self.beat
        };
        h.chord_at(self.bar * SIXTEENTHS_PER_BAR + (beat / SIXTEENTH_BEATS) as usize)
    }
}

fn sung(s: &Score) -> Vec<Sung> {
    let mut out: Vec<Sung> = Vec::new();
    for &Note { at, midi: note, .. } in &s.sparkle {
        let sixteenths = (at / (s.beat_s() * SIXTEENTH_BEATS)).round() as usize;
        let bar = sixteenths / SIXTEENTHS_PER_BAR;
        let beat = (sixteenths % SIXTEENTHS_PER_BAR) as f32 * SIXTEENTH_BEATS;
        let i = out.iter().filter(|n| n.bar == bar).count();
        out.push(Sung { bar, i, beat, note });
    }
    out
}

/// The rules that outrank the walk: the answer's quote ([`QUOTE_NOTES`]), the
/// close on the period's last bar, and the peak opening the bar after the
/// quote.
fn outranks_the_walk(line: &[Sung], j: usize) -> bool {
    let n = &line[j];
    let head = line.iter().filter(|m| m.bar == 0).count().min(QUOTE_NOTES);
    let close = j == line.len() - 1 && n.bar == PERIOD_BARS - 1;
    let quote = n.bar == STATEMENT_BARS && n.i < head && !close;
    let peak = n.bar == PEAK_BAR && n.i == 0;
    quote || close || peak
}

/// The tones of its pool `chord` offers the lead other than its root, one of
/// which, if any is near, a strong beat then sings (LOFI-BIBLE R9).
fn tones_over_the_root(h: &Harmony, lead: &LeadStyle, chord: &Chord) -> Vec<u8> {
    (chord_tones_in(chord, lead.lo, lead.hi).into_iter())
        .filter(|n| h.melody_pcs.contains(&(n % OCTAVE)) && n % OCTAVE != chord.root_pc)
        .collect()
}

/// Whether note `j` follows a move past [`LEAP`], which it resolves; the
/// lead's first move starts from a note it never sings, so note 1's is unknown.
fn resolves(line: &[Sung], j: usize) -> Option<bool> {
    (j >= 2).then(|| (i16::from(line[j - 1].note) - i16::from(line[j - 2].note)).abs() > LEAP)
}

#[test]
fn strong_beats_sing_chord_tones_unless_a_rule_outranks_them() {
    let (mut checked, mut over_roots) = (0, 0);
    for style in STYLES {
        let lead = &style.writing.lead;
        for seed in 0..SWEEP {
            let (s, h) = composed(style, seed);
            let line = sung(&s);
            for (j, n) in line.iter().enumerate() {
                let strong = n.beat.fract() == 0.0 || n.anticipates();
                let may_resolve = j == 1 || resolves(&line, j) == Some(true);
                if !strong || may_resolve || outranks_the_walk(&line, j) {
                    continue;
                }
                checked += 1;
                let chord = n.chord(&h);
                assert!(
                    chord.pcs().contains(&(n.note % OCTAVE)),
                    "{style:?} seed {seed}: strong note {} in bar {} off its chord",
                    n.note,
                    n.bar
                );
                let near = |n: u8| j == 0 || n.abs_diff(line[j - 1].note) <= FIFTH;
                if tones_over_the_root(&h, lead, chord).into_iter().any(near) {
                    over_roots += 1;
                    assert_ne!(
                        n.note % OCTAVE,
                        chord.root_pc,
                        "{style:?} seed {seed}: strong note {} in bar {} on its root",
                        n.note,
                        n.bar
                    );
                }
            }
        }
    }
    assert!(checked > 0 && over_roots > 0);
}

#[test]
fn leaps_stay_within_a_fifth_unless_a_rule_outranks_them() {
    for style in STYLES {
        for seed in 0..SWEEP {
            let line = sung(&compose(style, seed));
            for j in 1..line.len() {
                let leap = (i16::from(line[j].note) - i16::from(line[j - 1].note)).abs();
                assert!(
                    leap <= i16::from(FIFTH) || outranks_the_walk(&line, j),
                    "{style:?} seed {seed}: note {j} leaps {leap}"
                );
            }
        }
    }
}

/// A chord tone the walk aims past a fifth from the last note falls back to
/// the one nearest that note: rare enough in songs that the sweep may never
/// reach it, so pinned on a pool of one pitch class.
#[test]
fn a_chord_tone_past_a_fifth_falls_back_to_the_nearest() {
    let (c4, e4, f4, ab4, a4, c5) = (60, 64, 65, 68, 69, 72);
    // C5 a minor sixth over E4: back to C4
    assert_eq!(nearest_unless_past_a_fifth(&[c4, c5], e4, ab4), c4);
    // C4 a minor sixth under A♭4: up to C5
    assert_eq!(nearest_unless_past_a_fifth(&[c4, c5], ab4, e4), c5);
    // a fifth over F4: kept
    assert_eq!(nearest_unless_past_a_fifth(&[c4, c5], f4, a4), c5);
}

#[test]
fn a_leap_resolves_by_a_step_against_it() {
    let mut checked = 0;
    for style in STYLES {
        for seed in 0..SWEEP {
            let line = sung(&compose(style, seed));
            for j in 2..line.len() {
                if resolves(&line, j) != Some(true) || outranks_the_walk(&line, j) {
                    continue;
                }
                checked += 1;
                let leap = i16::from(line[j - 1].note) - i16::from(line[j - 2].note);
                let step = i16::from(line[j].note) - i16::from(line[j - 1].note);
                // a step is one degree of R9's pool, at most its widest gap,
                // and one held at the register's edge stays put
                assert!(
                    step.signum() != leap.signum() && step.abs() <= i16::from(MINOR_THIRD),
                    "{style:?} seed {seed}: a leap of {leap} met by {step}"
                );
            }
        }
    }
    assert!(checked > 0);
}

#[test]
fn the_peak_and_the_close_land_on_chord_tones_and_the_close_comes_home() {
    let (mut peaks, mut closes) = (0, 0);
    for style in STYLES {
        let lead = &style.writing.lead;
        for seed in 0..SWEEP {
            let (s, h) = composed(style, seed);
            let line = sung(&s);
            if let Some(peak) = line.iter().find(|n| n.bar == PEAK_BAR && n.i == 0) {
                peaks += 1;
                let chord = peak.chord(&h);
                assert!(
                    chord.pcs().contains(&(peak.note % OCTAVE)),
                    "{style:?} seed {seed}: the peak {} is off its chord",
                    peak.note
                );
                assert_ne!(
                    peak.note % OCTAVE,
                    chord.root_pc,
                    "{style:?} seed {seed}: the peak {} is on its root",
                    peak.note
                );
            }
            let (first, last) = (&line[0], &line[line.len() - 1]);
            if last.bar != PERIOD_BARS - 1 {
                continue;
            }
            closes += 1;
            // the chord's tones R9's pool sings
            let chord: Vec<u8> = (last.chord(&h).pcs().into_iter())
                .filter(|pc| h.melody_pcs.contains(pc))
                .collect();
            let distance = |n: u8| (i16::from(n) - i16::from(first.note)).abs();
            let nearer = (lead.lo..=lead.hi)
                .filter(|n| chord.contains(&(n % OCTAVE)))
                .find(|&n| distance(n) < distance(last.note));
            assert!(
                chord.contains(&(last.note % OCTAVE)) && nearer.is_none(),
                "{style:?} seed {seed}: the close {} isn't the chord tone nearest the opening {}",
                last.note,
                first.note
            );
        }
    }
    assert!(peaks > 0 && closes > 0);
}

#[test]
fn hiphops_keys_play_rolled_shell_pairs() {
    for seed in 0..SWEEP {
        let comps = (compose(&HIPHOP, seed).comps.into_iter()).zip(comp_parts(&HIPHOP, seed));
        for (comp, _) in comps.filter(|(_, part)| matches!(part, CompPart::Keys(_))) {
            assert_eq!(comp.notes.len() % 2, 0, "seed {seed}: unpaired shell note");
            for pair in comp.notes.chunks(2) {
                let (a, b) = (pair[0], pair[1]);
                let roll = b.at - a.at;
                // a difference of two f32 onsets is off by at most an ulp of the later
                let ulp = b.at * f32::EPSILON;
                assert!(
                    (ROLL.base - ulp..=ROLL.hi() + ulp).contains(&roll),
                    "seed {seed}: shell roll {roll}s outside the hand's range"
                );
                assert!(
                    b.vel < a.vel,
                    "seed {seed}: the rolled upper voice rides softer"
                );
                assert_ne!(
                    a.midi % OCTAVE,
                    b.midi % OCTAVE,
                    "seed {seed}: shell voices collapsed"
                );
            }
        }
    }
}

#[test]
fn hiphop_lead_uses_sixteenth_anticipations_somewhere_in_the_sweep() {
    // an onset's f32 rounding over a loop (opinion)
    const SLACK_S: f32 = 1e-4;
    let lag_s = LEAD_LAG.base - SLACK_S..LEAD_LAG.hi() + SLACK_S;
    let mut seen_push = false;
    for seed in 0..SWEEP {
        let s = compose(&HIPHOP, seed);
        for (n, played) in sung(&s).iter().zip(&s.sparkle) {
            let late_s = played.at - (n.bar as f32 * s.bar_s() + n.beat * s.beat_s());
            assert!(
                lag_s.contains(&late_s),
                "seed {seed}: a lead note {late_s} s off its 16th"
            );
            seen_push |= n.anticipates();
        }
    }
    assert!(seen_push, "no 16th anticipation surfaced across the sweep");
}

#[test]
fn the_answer_quotes_the_statements_opening() {
    for style in STYLES {
        for seed in 0..SWEEP {
            let line = sung(&compose(style, seed));
            let bar = |b: usize| line.iter().filter(move |n| n.bar == b).map(|n| n.note);
            if let (Some(statement), Some(answer)) = (bar(0).next(), bar(4).next()) {
                assert_eq!(
                    answer, statement,
                    "{style:?} seed {seed}: the answer must open on the statement's pitch"
                );
            }
        }
    }
}

/// Both styles' first eight seeds: every event, the harmonic timeline, the
/// instruments' discriminants and the kit's f32 bits. `compose` runs no
/// transcendental function, so these bits hold on every platform (Rust RFC
/// 3514), unlike the synth's.
#[test]
fn every_seed_composes_the_score_it_did() {
    let songs = (STYLES.into_iter()).flat_map(|style| (0..8).map(|seed| compose(style, seed)));
    let words = songs.flat_map(|song| words(&song));
    assert_golden(words, EVERY_SEED_GOLDEN);
}

/// Every number of `s` its voices read.
pub(super) fn words(s: &Score) -> Vec<u64> {
    let notes = |notes: &[Note]| -> Vec<u64> {
        (notes.iter())
            .flat_map(|&Note { at, midi, vel, dur }| {
                [
                    u64::from(at.to_bits()),
                    u64::from(midi),
                    u64::from(vel.to_bits()),
                    u64::from(dur.to_bits()),
                ]
            })
            .collect()
    };
    let [first, second] = &s.comps;
    let mut words = vec![u64::from(s.bpm.to_bits())];
    for lane in [&s.sparkle, &first.notes, &s.bass] {
        words.extend(notes(lane));
    }
    for &Hit { at, kind, gain } in &s.drums {
        words.extend([
            u64::from(at.to_bits()),
            kind as u64,
            u64::from(gain.to_bits()),
        ]);
    }
    for HeldChord { at, dur, notes } in &s.chords {
        words.extend([u64::from(at.to_bits()), u64::from(dur.to_bits())]);
        words.extend(notes.iter().map(|&n| u64::from(n)));
    }
    words.push(s.lead_instrument as u64);
    words.extend(s.comps.iter().map(|comp| comp.instrument as u64));
    words.extend(s.kit.factors().map(|f| u64::from(f.to_bits())));
    words.extend(notes(&second.notes));
    words
}

/// A pair's second falls where the swing says, and the other 16ths on the grid
/// or halfway between their neighbours, in beats.
#[test]
fn a_swing_bends_the_notes_it_names() {
    for (swing, falls) in [
        (Swing::Straight, [0.0, 0.25, 0.5, 0.75]),
        (Swing::Eighths(0.6), [0.0, 0.3, 0.6, 0.8]),
        (Swing::Sixteenths(0.6), [0.0, 0.3, 0.5, 0.8]),
    ] {
        for (step, fall) in falls.into_iter().enumerate() {
            for (beat, beat_s) in [(0, 0.5), (5, 0.75)] {
                let at = swing.at(beat * STEPS_PER_BEAT + step, beat_s) / beat_s;
                let off = at - beat as f32 - fall;
                assert!(off.abs() < 1e-6, "{swing:?}: 16th {step} at {at} beats");
            }
        }
    }
}

const EVERY_SEED_GOLDEN: u64 = 0x9420_fd57_79e1_182b;
