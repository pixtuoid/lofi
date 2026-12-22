//! The seed-sweep property suite: frozen takes pin ONE realization
//! (checksums); these pin the RULES — any seed must be musically well-formed.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::score;
use crate::style::{HIPHOP, SLEEP, STYLES};

const SWEEP: u64 = 64;

/// Every loop a song can draw.
fn loops() -> impl Iterator<Item = &'static [Degree]> {
    MAJOR_LOOPS.iter().chain(&MINOR_LOOPS).copied()
}

/// The style and seed of every song the sweep composes.
fn songs() -> impl Iterator<Item = (&'static Style, u64)> {
    STYLES
        .into_iter()
        .flat_map(|style| (0..SWEEP).map(move |seed| (style, seed)))
}

/// The pitch classes of `chord`'s notes.
fn pcs(chord: &[u8; 4]) -> [u8; 4] {
    chord.map(|n| n % OCTAVE)
}

#[test]
fn a_whole_number_of_every_loop_fills_the_song_loop() {
    for degrees in loops() {
        assert!(degrees.len() > 1, "{degrees:?} never moves");
        assert_eq!(GEN_LOOP_BARS % degrees.len(), 0, "{degrees:?}");
    }
}

/// A song's bars are the loop it drew, cycled, in its key: one seam wrong and
/// a 2-bar loop would change on the wrong bar.
#[test]
fn a_songs_bars_cycle_the_loop_it_drew() {
    for (style, seed) in songs() {
        let harmony = &style.writing.harmony;
        let degrees = drawn_loop(&mut Stage::Harmony.stream(seed), harmony);
        let bars = composed(style, seed).1.bars;
        let above = |root_pc: u8, first: u8| (root_pc + OCTAVE - first) % OCTAVE;
        for (bar, chord) in bars.iter().enumerate() {
            let at = bar % degrees.len();
            assert_eq!(*chord, bars[at], "{style:?} seed {seed}");
            assert_eq!(
                above(chord.root_pc, bars[0].root_pc),
                above(degrees[at].root_pc, degrees[0].root_pc),
                "{style:?} seed {seed} bar {bar}"
            );
        }
    }
}

/// C major pitch classes, the one scale [`MAJOR_LOOPS`] and [`MINOR_LOOPS`]
/// are written in.
const C_MAJOR: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

/// A song's key's pitch classes: [`C_MAJOR`] over the major tonic its pool
/// starts on.
fn key_pcs(harmony: &Harmony) -> [u8; 7] {
    C_MAJOR.map(|pc| (pc + harmony.melody_pcs[0]) % OCTAVE)
}

/// A song keeps to its key as the tracks do (LOFI-BIBLE R3): every note in
/// it, its root, third and 7th sounding (R1).
#[test]
fn every_bar_keeps_to_its_songs_key() {
    for (style, seed) in songs() {
        let harmony = composed(style, seed).1;
        let key = key_pcs(&harmony);
        for chord in &harmony.bars {
            let sounding = pcs(&chord.notes);
            assert!(
                (sounding.iter()).all(|pc| key.contains(pc)),
                "{style:?} seed {seed}: {:?} leaves {key:?}",
                chord.notes
            );
            for offsets in [[MINOR_THIRD, MAJOR_THIRD], [MINOR_SEVENTH, MAJOR_SEVENTH]] {
                let tone = offsets.map(|i| (chord.root_pc + i) % OCTAVE);
                assert!(
                    sounding.contains(&chord.root_pc) && tone.iter().any(|t| sounding.contains(t)),
                    "{style:?} seed {seed}: {:?} over root {}",
                    chord.notes,
                    chord.root_pc
                );
            }
        }
    }
}

/// The lead's pick among a bar's chord tones never finds none: every chord
/// of both grammars, in every key, sounds a tone of LOFI-BIBLE R9's pool in
/// the top octave of each style's lead register, the narrowest window the
/// lead picks from.
#[test]
fn every_chord_offers_the_lead_a_tone_of_its_pool() {
    for (loops, major) in [(&MAJOR_LOOPS[..], true), (&MINOR_LOOPS[..], false)] {
        for key in 0..OCTAVE {
            let pool = melody_pcs(key, major);
            for degree in loops.iter().flat_map(|l| l.iter()) {
                let chord = degree.voiced(key);
                for style in STYLES {
                    let lead = &style.writing.lead;
                    let lo = lead.lo.max(lead.hi.saturating_sub(OCTAVE));
                    let tones = chord_tones_in(&chord.notes, lo, lead.hi);
                    assert!(
                        tones.iter().any(|n| pool.contains(&(n % OCTAVE))),
                        "{style:?} key {key}: {:?} sounds none of {pool:?}",
                        chord.notes
                    );
                }
            }
        }
    }
}

/// A key a style never reaches would narrow what hours of songs can sound
/// like: the tracks sit in all twelve.
#[test]
fn every_style_reaches_every_key() {
    for style in STYLES {
        let keys: BTreeSet<u8> = (0..SWEEP)
            .map(|seed| composed(style, seed).1.melody_pcs[0])
            .collect();
        assert_eq!(keys.len(), usize::from(OCTAVE), "{style:?}");
    }
}

/// The chart's own pairs: an interval at its floor sounds clear, a semitone
/// under muddy, and a unison or an octave at any height clear.
#[test]
fn an_interval_under_its_floor_sounds_muddy() {
    for (lo, hi) in [
        (52, 53),
        (48, 51),
        (46, 50),
        (34, 41),
        (43, 51),
        (41, 50),
        (34, 50),
    ] {
        assert!(!muddy(lo, hi) && muddy(lo - 1, hi - 1), "{lo}-{hi}");
    }
    assert!(!muddy(24, 24) && !muddy(24, 36));
}

/// Every chord a song voices sounds clear, whatever its key.
#[test]
fn every_chord_a_song_voices_sounds_clear() {
    for (style, seed) in songs() {
        for notes in compose(style, seed).bar_chords {
            assert!(
                (notes.iter()).all(|&a| notes.iter().all(|&b| !muddy(a, b))),
                "{style:?} seed {seed}: {notes:?}"
            );
        }
    }
}

/// A key moves no chord's register: its root stays in one octave, lowest.
#[test]
fn every_chord_sits_in_root_position_in_one_octave() {
    for (style, seed) in songs() {
        for chord in composed(style, seed).1.bars {
            let [root, ..] = chord.notes;
            assert_eq!(root % OCTAVE, chord.root_pc, "{style:?} seed {seed}");
            assert!(chord.notes.is_sorted(), "{style:?} seed {seed}");
            assert!(
                (VOICING_FLOOR..VOICING_FLOOR + OCTAVE).contains(&root),
                "{style:?} seed {seed}: {:?}",
                chord.notes
            );
        }
    }
}

/// A style's loops are drawn from both grammars, at its share.
#[test]
fn a_style_draws_its_major_share_of_major_loops() {
    let draws = 4000;
    for style in STYLES {
        let harmony = &style.writing.harmony;
        let mut rng = NoiseStream::new(1);
        let major = (0..draws)
            .filter(|_| MAJOR_LOOPS.contains(&drawn_loop(&mut rng, harmony)))
            .count();
        let share = major as f32 / draws as f32;
        assert!(
            (share - harmony.major_share).abs() < 0.03,
            "{style:?}: {share}"
        );
    }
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

/// A style whose kit spreads gives each song a kit of its own, inside its
/// spread, and one with none plays the voices' own kit: the playlist's tracks
/// each sound a kit of their own.
#[test]
fn a_song_draws_its_kit_inside_its_styles_spread() {
    for style in STYLES {
        let kits: Vec<Kit> = (0..SWEEP).map(|seed| compose(style, seed).kit).collect();
        let Some(spread) = style.writing.kit else {
            assert!(kits.iter().all(|&k| k == Kit::UNIT), "{style:?}");
            continue;
        };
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
/// about its mean, in binomial standard deviations: a biased or misplaced draw
/// fails, an unlucky sample does not.
const SHARE_SEEDS: u64 = 400;
const BAND_SIGMAS: f64 = 3.5;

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
                &harmony.bars,
                score.beat_s(),
            );
            assert_eq!(second.notes, own, "{}'s seed {seed}", style.name);
        }
    }
}

/// Each of `s`'s bass notes' 16th from the loop's start, which it lags by
/// less than a 16th.
fn bass_steps(s: &Score) -> Vec<usize> {
    let step_s = s.beat_s() * SIXTEENTH_BEATS;
    s.bass.iter().map(|n| (n.at / step_s) as usize).collect()
}

/// The 16ths `s`'s kicks land nearest.
fn kick_steps(s: &Score) -> BTreeSet<usize> {
    let step_s = s.beat_s() * SIXTEENTH_BEATS;
    (s.kicks())
        .map(|at| (at / step_s).round() as usize)
        .collect()
}

/// A bass that missed its kicks would play a rhythm of its own over the drums:
/// the tracks' line sounds on more of its kicks than of the eighths without.
#[test]
fn a_bass_starts_its_notes_by_its_kicks() {
    for style in STYLES {
        let bass = &style.writing.bass;
        let always = |p| Spread { base: p, span: 0.0 };
        // a downbeat, another kick, an eighth away from any, and a new
        // chord's pickup, read where a kick a 16th on leaves it the only note
        // its eighth can have: how many there are, and how many have a note
        let mut counts = [
            (always(1.0), 0u32, 0u32),
            (bass.kick_p, 0, 0),
            (bass.off_kick_p, 0, 0),
            (always(bass.pickup_p), 0, 0),
        ];
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(style, seed);
            let kicks = kick_steps(&s);
            let struck: BTreeSet<usize> = bass_steps(&s).into_iter().collect();
            for onset in 0..GEN_LOOP_BARS * SIXTEENTHS_PER_BAR {
                let (bar, step) = (onset / SIXTEENTHS_PER_BAR, onset % SIXTEENTHS_PER_BAR);
                let new_chord = h.bars[(bar + 1) % GEN_LOOP_BARS].root_pc != h.bars[bar].root_pc;
                let beside_kick = kicks.contains(&(onset + 1))
                    || onset
                        .checked_sub(1)
                        .is_some_and(|before| kicks.contains(&before));
                let slot = if step == 0 {
                    0
                } else if new_chord && step >= PICKUP_STEP {
                    if step > PICKUP_STEP || !kicks.contains(&(onset + 1)) {
                        continue;
                    }
                    3
                } else if kicks.contains(&onset) {
                    1
                } else if step % STEPS_PER_EIGHTH == 0 && !beside_kick {
                    2
                } else {
                    assert!(
                        !struck.contains(&onset),
                        "{} seed {seed}: a note on 16th {onset}, off its kicks and the eighths",
                        style.name
                    );
                    continue;
                };
                counts[slot].1 += 1;
                counts[slot].2 += u32::from(struck.contains(&onset));
            }
        }
        for (p, slots, notes) in counts {
            let (n, span) = (f64::from(slots), f64::from(p.span));
            let p = f64::from(p.base) + span / 2.0;
            // up to four bars of a loop play one figure's draws, and a song's
            // notes are as many as the chance it drew, uniform over the span
            let drawn = (n * span).powi(2) / (12.0 * SHARE_SEEDS as f64);
            let sd = (4.0 * n * p * (1.0 - p) + drawn).sqrt();
            assert!(
                (f64::from(notes) - n * p).abs() <= BAND_SIGMAS * sd,
                "{}: {notes} notes on {slots} slots vs p={p:.2}",
                style.name
            );
        }
    }
}

/// A bar that played nothing it had played before would never settle into a
/// line: the tracks' repeat a bar's rhythm most from the statement before.
#[test]
fn a_bass_repeats_its_figures() {
    for (style, seed) in songs() {
        let s = compose(style, seed);
        let (steps, kicks) = (bass_steps(&s), kick_steps(&s));
        let bar_of = |all: &mut dyn Iterator<Item = usize>, bar: usize| -> Vec<usize> {
            // a pickup follows the next bar's chord, not the figure
            all.filter(|step| step / SIXTEENTHS_PER_BAR == bar)
                .map(|step| step % SIXTEENTHS_PER_BAR)
                .filter(|&step| step < PICKUP_STEP)
                .collect()
        };
        for (one, two) in [(0, 2), (0, 4), (0, 6), (1, 5)] {
            let bars = [one, two];
            let [kicks_one, kicks_two] = bars.map(|bar| bar_of(&mut kicks.iter().copied(), bar));
            assert_eq!(kicks_one, kicks_two, "{} seed {seed}", style.name);
            let [first, again] = bars.map(|bar| bar_of(&mut steps.iter().copied(), bar));
            assert_eq!(
                first, again,
                "{} seed {seed}: bars {one}, {two}",
                style.name
            );
        }
    }
}

/// The line is legato, as the tracks' are: a note stops where the next
/// starts, and the last at the loop's end.
#[test]
fn each_bass_note_is_held_to_the_next() {
    for (style, seed) in songs() {
        let s = compose(style, seed);
        let ends = (s.bass.iter().skip(1).map(|n| n.at)).chain([s.loop_secs()]);
        for (note, end) in s.bass.iter().zip(ends) {
            let held = note.at + note.dur;
            assert!(
                (held - end).abs() < 1e-3,
                "{} seed {seed}: a note held to {held}s, not {end}s",
                style.name
            );
        }
    }
}

/// A seed's day and night songs, which share its draws, still play basses of
/// their own: each follows its style's kicks by its style's chances.
#[test]
fn a_seeds_day_and_night_songs_play_their_own_bass_rhythms() {
    let same = (0..SWEEP)
        .filter(|&seed| bass_steps(&compose(&HIPHOP, seed)) == bass_steps(&compose(&SLEEP, seed)))
        .count();
    assert!(same * 10 < SWEEP as usize, "{same} of {SWEEP} seeds");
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
            let kinds = |k: DrumKind| s.drums.iter().any(|&Hit { kind, .. }| kind == k);
            assert!(kinds(DrumKind::Snare), "seed {seed}: no backbeat");
            if *style == SLEEP {
                assert!(
                    !kinds(DrumKind::OpenHat),
                    "seed {seed}: sleep grew an open hat"
                );
            }
        }
    }
}

fn assert_well_formed(s: &Score, h: &Harmony, seed: u64) {
    let loop_s = s.loop_secs();
    let bar_s = s.bar_s();
    let bar_of = |at: f32| ((at / bar_s) as usize).min(GEN_LOOP_BARS - 1);
    let comps = s.comps.iter().flat_map(|comp| &comp.notes);
    for &Note { at, vel, .. } in s.sparkle.iter().chain(comps).chain(s.bass.iter()) {
        assert!(
            at >= 0.0 && at < loop_s,
            "seed {seed}: event at {at} outside loop {loop_s}"
        );
        assert!(vel > 0.0 && vel <= 1.0, "seed {seed}: velocity {vel}");
    }
    assert_bass_well_formed(s, h, seed);
    for &Hit { at, gain, .. } in &s.drums {
        assert!(
            at >= 0.0 && at < loop_s,
            "seed {seed}: drum at {at} outside loop"
        );
        assert!(gain > 0.0 && gain <= 1.5, "seed {seed}: drum gain {gain}");
    }
    let comps = s.comps.iter().zip(comp_parts(s.style, seed));
    let played = comps.flat_map(|(comp, part)| comp.notes.iter().map(move |note| (note, part)));
    for (&Note { at, midi: note, .. }, part) in played {
        // LOFI-BIBLE R7 keeps the bass's register for it alone
        assert!(
            note >= VOICING_FLOOR,
            "seed {seed}: comp note {note} at {at}s in the bass's register"
        );
        let bar = bar_of(at);
        let chord = s.bar_chords[bar];
        let ninth_pc = (h.bars[bar].root_pc + NINTH) % OCTAVE;
        let held = match part {
            CompPart::Keys(_) => {
                (chord.iter()).any(|&c| note == c || note == c + OCTAVE || note == c + 2 * OCTAVE)
                    || note % OCTAVE == ninth_pc
            }
            // a guitar voices the chord's own tones, up to its top string's
            // highest fret
            CompPart::Guitar(_) => {
                let highest = guitar::OPEN[guitar::OPEN.len() - 1] + guitar::TOP_FRET;
                pcs(&chord).contains(&(note % OCTAVE)) && note <= highest
            }
            // a piano's hands strike the chord's own tones
            CompPart::Piano(_) => pcs(&chord).contains(&(note % OCTAVE)),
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

/// The bass's floor and vocabulary: each bar's root on its downbeat, then
/// its chord's tones and pickups into the next chord, none ringing past the
/// loop.
fn assert_bass_well_formed(s: &Score, h: &Harmony, seed: u64) {
    let steps = bass_steps(s);
    for (bar, chord) in h.bars.iter().enumerate() {
        let one = steps.iter().position(|&step| step == bar * SIXTEENTHS_PER_BAR);
        assert_eq!(
            one.map(|i| s.bass[i].midi),
            Some(bass_pitch(chord.root_pc)),
            "seed {seed}: bar {bar}'s downbeat"
        );
    }
    for (i, (note, &step)) in s.bass.iter().zip(&steps).enumerate() {
        let bar = step / SIXTEENTHS_PER_BAR;
        let chord = &h.bars[bar];
        let next = &h.bars[(bar + 1) % GEN_LOOP_BARS];
        let ends_bar = (steps.get(i + 1)).is_none_or(|next| next / SIXTEENTHS_PER_BAR != bar);
        let picks_up =
            ends_bar && step % SIXTEENTHS_PER_BAR == PICKUP_STEP && next.root_pc != chord.root_pc;
        let pickups = PICKUPS.map(|(semitones, _)| {
            (bass_pitch(next.root_pc).saturating_add_signed(semitones)).max(BASS_LOW)
        });
        assert!(
            pcs(&chord.notes).map(bass_pitch).contains(&note.midi)
                || picks_up && pickups.contains(&note.midi),
            "seed {seed}: bass note {} on 16th {step} is no tone of {chord:?} or pickup",
            note.midi
        );
        assert!(
            (BASS_LOW..VOICING_FLOOR).contains(&note.midi),
            "seed {seed}: bass note {} outside the bass's register",
            note.midi
        );
        assert!(
            note.dur > 0.0 && note.at + note.dur <= s.loop_secs(),
            "seed {seed}: a bass note at {}s held {}s rings past the loop",
            note.at,
            note.dur
        );
    }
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

/// Whether bar `bar`'s chord offers the lead a tone of its pool other than
/// its root, which a strong beat then sings (LOFI-BIBLE R9).
fn sings_over_the_root(h: &Harmony, lead: &LeadStyle, bar: usize) -> bool {
    let chord = &h.bars[bar];
    (chord_tones_in(&chord.notes, lead.lo, lead.hi).iter())
        .any(|n| h.melody_pcs.contains(&(n % OCTAVE)) && n % OCTAVE != chord.root_pc)
}

/// Whether note `j` follows a leap past a major third, which it resolves; the
/// lead's first leap starts from a note it never sings, so note 1's is unknown.
fn resolves(line: &[Sung], j: usize) -> Option<bool> {
    (j >= 2).then(|| (i16::from(line[j - 1].note) - i16::from(line[j - 2].note)).abs() > 4)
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
                assert!(
                    pcs(&s.bar_chords[n.bar]).contains(&(n.note % OCTAVE)),
                    "{style:?} seed {seed}: strong note {} in bar {} off its chord",
                    n.note,
                    n.bar
                );
                if sings_over_the_root(&h, lead, n.bar) {
                    over_roots += 1;
                    assert_ne!(
                        n.note % OCTAVE,
                        h.bars[n.bar].root_pc,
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
                assert!(
                    pcs(&s.bar_chords[PEAK_BAR]).contains(&(peak.note % OCTAVE)),
                    "{style:?} seed {seed}: the peak {} is off its chord",
                    peak.note
                );
                assert!(
                    !sings_over_the_root(&h, lead, PEAK_BAR)
                        || peak.note % OCTAVE != h.bars[PEAK_BAR].root_pc,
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
            let chord: Vec<u8> = (pcs(&s.bar_chords[last.bar]).into_iter())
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

/// A harmony's tonic, read off its pool as the score's own isn't: the pool
/// starts on the major tonic, and a minor loop's tonic is its relative minor's.
fn tonic_of(h: &Harmony) -> u8 {
    let major = h.melody_pcs.len() > PENTATONIC.len();
    (h.melody_pcs[0] + if major { 0 } else { A_MIN.root_pc }) % OCTAVE
}

/// The scorecard's batch picks its seeds by the score's tonic.
#[test]
fn a_score_carries_its_harmonys_tonic() {
    for style in STYLES {
        for seed in 0..SWEEP {
            let (s, h) = composed(style, seed);
            assert_eq!(s.tonic_pc(), tonic_of(&h), "{} seed {seed}", style.name);
        }
    }
}

#[test]
fn a_bass_note_folds_into_its_window() {
    for pc in 0..2 * OCTAVE {
        let note = bass_pitch(pc);
        assert_eq!(note % OCTAVE, pc % OCTAVE, "pc {pc}");
        assert!((BASS_LOW..BASS_LOW + OCTAVE).contains(&note), "pc {pc}");
    }
}

/// The bass reaches down to E1, `BASS_LOW`'s four-string floor.
#[test]
fn a_bass_reaches_down_to_e1() {
    const E1: u8 = 28;
    let lowest = (songs().flat_map(|(style, seed)| compose(style, seed).bass))
        .map(|n| n.midi)
        .min();
    assert_eq!(lowest, Some(E1));
}

/// A comp without a chord's 3rd and 7th would stop saying which chord it is:
/// the other tests pass any two of its tones.
#[test]
fn a_shell_is_a_chords_third_and_seventh() {
    for (degree, third, seventh) in [
        (C, MAJOR_THIRD, MAJOR_SEVENTH),
        (A_MIN, MINOR_THIRD, MINOR_SEVENTH),
        (G, MAJOR_THIRD, MINOR_SEVENTH),
    ] {
        let chord = degree.voiced(0);
        let root = chord.notes[0];
        assert_eq!(
            shell_of(&chord),
            (root + third, root + seventh),
            "{degree:?}"
        );
    }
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

/// Every hit a seeded groove lays, bit for bit: the drums the generator
/// writes, which no frozen take pins. A change to a hit's time, gain or the
/// order its noise is drawn in moves this.
#[test]
fn a_seeded_groove_lays_every_hit_where_it_did() {
    let mut words = Vec::new();
    let beat_s = 60.0 / 74.0;
    for g in HIPHOP_GROOVES.iter().chain([&SLEEP_GROOVE]) {
        let hits = groove(&mut NoiseStream::new(7), g, beat_s);
        for &Hit { at, kind, gain } in &hits {
            words.extend([at.to_bits(), kind as u32, gain.to_bits()]);
        }
        // the kicks again, as the hash was recorded while the drums kept a
        // second list of them
        let kicks = hits.iter().filter(|hit| hit.kind == DrumKind::Kick);
        words.extend(kicks.map(|hit| hit.at.to_bits()));
    }
    let h = fnv1a(words.into_iter().map(u64::from));
    assert_eq!(h, GOLDEN, "{h:#018x}");
}

const GOLDEN: u64 = 0xf07e_5f74_f00f_fbfc;

/// Both styles' first eight seeds: every event, the harmonic timeline, the
/// instruments' discriminants and the kit's f32 bits. `compose` runs no
/// transcendental function, so these bits hold on every platform (Rust RFC
/// 3514), unlike the synth's.
#[test]
fn every_seed_composes_the_score_it_did() {
    let mut words: Vec<u64> = Vec::new();
    for style in STYLES {
        for seed in 0..8 {
            let s = compose(style, seed);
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
            words.push(u64::from(s.bpm.to_bits()));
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
            // sleep's kicks again, as the hash was recorded while a sleep score
            // kept a second list of them
            if *style == SLEEP {
                words.extend(s.kicks().map(|t| u64::from(t.to_bits())));
            }
            words.extend(s.bar_chords.iter().flatten().map(|&n| u64::from(n)));
            words.push(s.lead_instrument as u64);
            words.extend(s.comps.iter().map(|comp| comp.instrument as u64));
            words.extend(s.kit.factors().map(|f| u64::from(f.to_bits())));
            words.extend(notes(&second.notes));
        }
    }
    let h = fnv1a(words);
    assert_eq!(h, EVERY_SEED_GOLDEN, "{h:#018x}");
}

const EVERY_SEED_GOLDEN: u64 = 0xaaac_8134_cba5_a69a;
