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

/// The styles whose bass plays a line, which the line's tests sweep.
fn line_styles() -> impl Iterator<Item = &'static Style> {
    (STYLES.into_iter()).filter(|style| matches!(style.writing.bass, BassStyle::Line(_)))
}

/// Whether two voices sound muddy together: the lower one under its
/// interval's floor in [`LOW_INTERVAL_LIMITS`].
fn muddy(a: u8, b: u8) -> bool {
    let (lo, hi) = (a.min(b), a.max(b));
    (LOW_INTERVAL_LIMITS.get(usize::from(hi - lo))).is_some_and(|&floor| lo < floor)
}

/// The pitch classes of `chord`'s notes.
fn pcs(chord: &[u8; 4]) -> [u8; 4] {
    chord.map(|n| n % 12)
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

/// A lead sparser than its comp lets the comp take the top line, which then
/// hops between them: each style's lead sounds more notes a bar than each of
/// its comps strikes eighths, hiphop's at LOFI-BIBLE R10's density and sleep's
/// under it.
#[test]
fn a_lead_sings_over_its_comp_and_less_in_sleep() {
    let per_bar = |style, part: &dyn Fn(&Score) -> usize| {
        let notes: usize = (0..SWEEP).map(|seed| part(&compose(style, seed))).sum();
        notes as f32 / (SWEEP as usize * GEN_LOOP_BARS) as f32
    };
    let lead = |s: &Score| s.sparkle.len();
    // a rolled shell's two notes and the comp's lag stay inside their eighth
    let strikes = |chair: Chair| {
        move |s: &Score| {
            let eighth = s.beat_s() * EIGHTH_BEATS;
            let eighths: BTreeSet<usize> = (s.comps[chair as usize].notes.iter())
                .map(|n| (n.at / eighth) as usize)
                .collect();
            eighths.len()
        }
    };
    for style in STYLES {
        let notes = per_bar(style, &lead);
        for chair in Chair::ALL {
            let struck = per_bar(style, &strikes(chair));
            assert!(
                notes > struck,
                "{style:?}'s {chair:?} comp: {notes} against {struck}"
            );
        }
    }
    let (hiphop, sleep) = (per_bar(&HIPHOP, &lead), per_bar(&SLEEP, &lead));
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
    type Pool = fn(&Style) -> &'static [(Instrument, u32)];
    type Drawn = fn(&Score) -> Instrument;
    let parts: [(&str, Pool, Drawn); 2] = [
        (
            "lead",
            |s| s.writing.lead.instruments,
            |s| s.lead_instrument,
        ),
        (
            "comp",
            |s| s.writing.comp.instruments,
            |s| s.comps[Chair::First as usize].instrument,
        ),
    ];
    for style in STYLES {
        let songs: Vec<Score> = (0..SHARE_SEEDS).map(|seed| compose(style, seed)).collect();
        for (part, pool, drawn) in parts {
            let total: u32 = pool(style).iter().map(|&(_, weight)| weight).sum();
            for &(instrument, weight) in pool(style) {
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
        let pool = style.writing.comp.instruments;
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
        for &(instrument, weight) in pool {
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
        if style.writing.comp.instruments.len() == 1 {
            assert_eq!(first, second, "{}'s seed {seed}", style.name);
        } else {
            assert_ne!(first.notes, second.notes, "{}'s seed {seed}", style.name);
            let own = comp(
                &mut Stage::SecondComp.stream(seed),
                &harmony.bars,
                &style.writing.comp,
                score.beat_s(),
            );
            assert_eq!(second.notes, own, "{}'s seed {seed}", style.name);
        }
    }
}

#[test]
fn a_line_starts_its_notes_as_bass_step_p_weighs_each_16th() {
    // a bar's root in its first beat by each 16th's share of that beat's
    // weights, then each later 16th by its own chance, over every bar
    let mut onsets = [0usize; BASS_STEP_P.len()];
    for seed in 0..SHARE_SEEDS {
        let s = compose(&HIPHOP, seed);
        let (bar_s, step_s) = (s.bar_s(), s.beat_s() * SIXTEENTH_BEATS);
        let mut first_beat = [0usize; GEN_LOOP_BARS];
        for &Note { at, .. } in &s.bass {
            let bar = (at / bar_s) as usize;
            // a note lags its 16th by less than a 16th
            let step = ((at - bar as f32 * bar_s) / step_s) as usize;
            onsets[step] += 1;
            first_beat[bar] += usize::from(step < STEPS_PER_BEAT);
        }
        assert_eq!(
            first_beat, [1; GEN_LOOP_BARS],
            "seed {seed}: a bar without one root in its first beat"
        );
    }
    let bars = (SHARE_SEEDS as usize * GEN_LOOP_BARS) as f64;
    let first: f32 = BASS_STEP_P[..STEPS_PER_BEAT].iter().sum();
    for (step, (&n, &p)) in onsets.iter().zip(&BASS_STEP_P).enumerate() {
        let p = f64::from(if step < STEPS_PER_BEAT { p / first } else { p });
        let (mean, sd) = (bars * p, (bars * p * (1.0 - p)).sqrt());
        assert!(
            (n as f64 - mean).abs() <= BAND_SIGMAS * sd,
            "16th {step}: {n} onsets over {bars} bars vs p={p:.3}"
        );
    }
}

#[test]
fn each_line_bar_plays_its_own_rhythm_each_note_held_toward_the_next() {
    for style in line_styles() {
        for seed in 0..SWEEP {
            let (s, h) = composed(style, seed);
            let step_s = s.beat_s() * SIXTEENTH_BEATS;
            let bar_steps = BASS_STEP_P.len();
            // each note's 16th from the loop's start: it lags that 16th by
            // less than a 16th
            let onsets: Vec<usize> = (s.bass.iter())
                .map(|&Note { at, .. }| (at / step_s) as usize)
                .collect();
            let bars: BTreeSet<Vec<usize>> = (0..GEN_LOOP_BARS)
                .map(|bar| {
                    (onsets.iter())
                        .filter(|&&o| o / bar_steps == bar)
                        .map(|&o| o % bar_steps)
                        .collect()
                })
                .collect();
            assert!(
                bars.len() > 1,
                "{style:?} seed {seed}: every bar one rhythm"
            );
            for (i, (&Note { at, midi, dur, .. }, &onset)) in s.bass.iter().zip(&onsets).enumerate()
            {
                // the last note's next is the loop's first, a loop later
                let next =
                    (onsets.get(i + 1).copied()).unwrap_or(onsets[0] + GEN_LOOP_BARS * bar_steps);
                let held = ((next - onset) as f32 * step_s * BASS_GATE).min(s.loop_secs() - at);
                assert!(
                    (dur - held).abs() < 1e-4,
                    "{style:?} seed {seed}: bass note at {at}s held {dur}s, not {held}s"
                );
                let bar = onset / bar_steps;
                let chord = &h.bars[bar];
                let tone = [bass_pitch(chord.root_pc), bass_pitch(chord.root_pc + FIFTH)];
                if !tone.contains(&midi) {
                    let ends_bar = onsets.get(i + 1).is_none_or(|&n| n / bar_steps != bar);
                    assert!(
                        ends_bar && onset % bar_steps >= bar_steps - STEPS_PER_BEAT,
                        "{style:?} seed {seed}: pickup at {at}s not its bar's last-beat last note"
                    );
                }
            }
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
    if matches!(s.style.writing.bass, BassStyle::Line(_)) {
        assert_line_well_formed(s, h, seed);
    }
    for &Hit { at, gain, .. } in &s.drums {
        assert!(
            at >= 0.0 && at < loop_s,
            "seed {seed}: drum at {at} outside loop"
        );
        assert!(gain > 0.0 && gain <= 1.5, "seed {seed}: drum gain {gain}");
    }
    for &Note { at, midi: note, .. } in s.comps.iter().flat_map(|comp| &comp.notes) {
        let bar = bar_of(at);
        let chord = s.bar_chords[bar];
        let ninth_pc = (h.bars[bar].root_pc + 2) % 12;
        assert!(
            chord
                .iter()
                .any(|&c| note == c || note == c + 12 || note == c + 24)
                || note % 12 == ninth_pc,
            "seed {seed}: comp note {note} at {at}s not a tone/ninth of {chord:?}"
        );
    }
    for &Note { at, midi: note, .. } in &s.sparkle {
        assert!(
            h.melody_pcs.contains(&(note % 12)),
            "seed {seed}: lead note {note} at {at}s outside LOFI-BIBLE R9's pool {:?}",
            h.melody_pcs
        );
    }
    assert!(
        s.sparkle.len() >= 2,
        "seed {seed}: the lead lost its identity"
    );
}

/// A line's floor and vocabulary: each bar's root on its ONE, then roots,
/// fifths and pickups in the line's window, none ringing into the seam.
fn assert_line_well_formed(s: &Score, h: &Harmony, seed: u64) {
    let loop_s = s.loop_secs();
    let bar_s = s.bar_s();
    let bar_of = |at: f32| ((at / bar_s) as usize).min(GEN_LOOP_BARS - 1);
    for (bar, chord) in h.bars.iter().enumerate() {
        // the floor: the root, sounding in the bar's first beat
        let one = (bar as f32 * bar_s)..(bar as f32 * bar_s + s.beat_s());
        assert!(
            (s.bass.iter()).any(
                |&Note { at, midi, .. }| one.contains(&at) && midi == bass_pitch(chord.root_pc)
            ),
            "seed {seed}: the bass must sound bar {bar}'s root on its ONE"
        );
    }
    for &Note {
        at,
        midi: note,
        dur,
        ..
    } in &s.bass
    {
        // the window, and a pickup a semitone under its lowest root
        assert!(
            (BASS_LOW - 1..BASS_LOW + OCTAVE).contains(&note),
            "seed {seed}: bass note {note} at {at}s out of the bass window"
        );
        // closed vocabulary: root/5th/pickup — anything else is a wrong join
        let bar = bar_of(at);
        let chord = &h.bars[bar];
        let mut allowed = vec![bass_pitch(chord.root_pc), bass_pitch(chord.root_pc + 7)];
        if let Some(next) = h.bars.get(bar + 1) {
            // a semitone under the next root as its bar folds it, not that
            // pitch class folded in
            allowed.push(bass_pitch(next.root_pc) - 1);
        }
        assert!(
            allowed.contains(&note),
            "seed {seed}: bass note {note} in bar {bar} is not root/5th/pickup {allowed:?}"
        );
        // place() clips at the loop end — no note may ring into the seam
        assert!(
            dur > 0.0 && at + dur <= loop_s,
            "seed {seed}: bass note at {at}s held {dur}s rings into the loop seam"
        );
    }
}

/// One played lead note read back off the grid: its bar, its index in the
/// bar, its beat in the bar and its pitch. The lag is under a 16th, so the
/// nearest 16th is the note's.
struct Sung {
    bar: usize,
    i: usize,
    beat: f32,
    note: u8,
}

fn sung(s: &Score) -> Vec<Sung> {
    let mut out: Vec<Sung> = Vec::new();
    for &Note { at, midi: note, .. } in &s.sparkle {
        let sixteenths = (at / s.beat_s() * 4.0).round();
        let bar = (sixteenths / 16.0) as usize;
        let beat = (sixteenths - bar as f32 * 16.0) / 4.0;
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
                let strong = n.beat.fract() == 0.0 || n.beat.fract() == 0.75;
                let may_resolve = j == 1 || resolves(&line, j) == Some(true);
                if !strong || may_resolve || outranks_the_walk(&line, j) {
                    continue;
                }
                checked += 1;
                assert!(
                    pcs(&s.bar_chords[n.bar]).contains(&(n.note % 12)),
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
                .filter(|n| chord.contains(&(n % 12)))
                .find(|&n| distance(n) < distance(last.note));
            assert!(
                chord.contains(&(last.note % 12)) && nearer.is_none(),
                "{style:?} seed {seed}: the close {} isn't the chord tone nearest the opening {}",
                last.note,
                first.note
            );
        }
    }
    assert!(peaks > 0 && closes > 0);
}

/// Most of the sleep ambient playlist holds its bass on one pitch (LOFI-BIBLE §3), so
/// sleep's bass is a pedal on the key's tonic: a bar without it, or off the
/// tonic, fails.
#[test]
fn sleeps_bass_holds_its_keys_tonic_through_every_bar() {
    for seed in 0..SWEEP {
        let (s, h) = composed(&SLEEP, seed);
        let tonic = tonic_of(&h);
        let bar_s = s.bar_s();
        let held: Vec<(f32, u8, f32)> = (s.bass.iter())
            .map(|&Note { at, midi, dur, .. }| (at, midi, dur))
            .collect();
        let want: Vec<(f32, u8, f32)> = (0..GEN_LOOP_BARS)
            .map(|bar| (bar as f32 * bar_s, pedal_pitch(tonic), bar_s))
            .collect();
        assert_eq!(held, want, "seed {seed}");
    }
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
fn a_pedal_folds_into_its_window() {
    for pc in 0..2 * OCTAVE {
        let note = pedal_pitch(pc);
        assert_eq!(note % OCTAVE, pc % OCTAVE, "pc {pc}");
        assert!((PEDAL_LOW..PEDAL_LOW + OCTAVE).contains(&note), "pc {pc}");
    }
}

#[test]
fn a_line_note_folds_into_its_window() {
    for pc in 0..2 * OCTAVE {
        let note = bass_pitch(pc);
        assert_eq!(note % OCTAVE, pc % OCTAVE, "pc {pc}");
        assert!((BASS_LOW..BASS_LOW + OCTAVE).contains(&note), "pc {pc}");
    }
}

/// A line reaches down to E1, `BASS_LOW`'s four-string floor, and never
/// under it: the panel heard a bass under E1 worst (LOFI-BIBLE R7).
#[test]
fn a_line_reaches_down_to_e1_and_no_further() {
    const E1: u8 = 28;
    let lowest = line_styles()
        .flat_map(|style| (0..SWEEP).flat_map(move |seed| composed(style, seed).0.bass))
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
fn hiphops_comp_plays_rolled_shell_pairs() {
    for seed in 0..SWEEP {
        for comp in compose(&HIPHOP, seed).comps {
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
                    a.midi % 12,
                    b.midi % 12,
                    "seed {seed}: shell voices collapsed"
                );
            }
        }
    }
}

#[test]
fn hiphop_lead_uses_sixteenth_anticipations_somewhere_in_the_sweep() {
    let mut seen_push = false;
    for seed in 0..SWEEP {
        let s = compose(&HIPHOP, seed);
        let beat_s = s.beat_s();
        for &Note { at, .. } in &s.sparkle {
            // strip the played-not-sequenced lag before reading the grid
            let beats = (at - 0.015) / beat_s;
            let frac = beats - beats.floor();
            let on_grid = [0.0f32, 0.25, 0.5, 0.75]
                .iter()
                .any(|g| (frac - g).abs() < 0.07 || (frac - g - 1.0).abs() < 0.07);
            assert!(on_grid, "seed {seed}: lead event off-grid (frac {frac})");
            let bar_beat = beats % 4.0;
            if [0.75f32, 1.75, 2.75]
                .iter()
                .any(|g| (bar_beat - g).abs() < 0.07)
            {
                seen_push = true;
            }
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

const EVERY_SEED_GOLDEN: u64 = 0x943d_bda9_7c80_2d3c;
