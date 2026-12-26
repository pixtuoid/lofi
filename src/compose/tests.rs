//! What any seed draws of a song for its writer, and what every score shares:
//! its instruments' names, its swing and its words.

use std::collections::{BTreeMap, BTreeSet};

use super::song::WrittenSong;
use super::song::tests::SONG;
use super::*;
use crate::style::{Style, drawn_styles};

pub(super) const SWEEP: u64 = 64;

/// What each of the sweep's seeds draws of a song, in each style one draws in.
pub(super) fn drawn() -> impl Iterator<Item = (&'static Style, u64, Drawn)> {
    drawn_styles().flat_map(|(style, chances)| {
        (0..SWEEP).map(move |seed| (style, seed, Drawn::of(chances, &style.playing, seed)))
    })
}

#[test]
fn a_seed_draws_its_tempo_inside_its_styles_spread() {
    for (style, seed, Drawn { bpm, .. }) in drawn() {
        let spread = style.playing.bpm;
        assert!(
            (spread.base..=spread.hi()).contains(&bpm),
            "{style:?} seed {seed}: bpm {bpm}"
        );
    }
}

/// Each seed draws a kit of its own, inside its style's spread: the playlist's
/// tracks each sound a kit of their own.
#[test]
fn a_seed_draws_its_kit_inside_its_styles_spread() {
    for (style, chances) in drawn_styles() {
        let kits: Vec<Kit> = (0..SWEEP)
            .map(|seed| Drawn::of(chances, &style.playing, seed).kit)
            .collect();
        let spread = style.playing.kit;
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
            "{style:?}: every seed a kit of its own"
        );
    }
}

/// The seeds a drawn share is counted over, and the band its count keeps to
/// about its mean, in standard deviations: a biased or misplaced draw fails, an
/// unlucky sample does not.
pub(super) const SHARE_SEEDS: u64 = 400;
pub(super) const BAND_SIGMAS: f64 = 3.5;

/// Lofi's tools count the instruments a batch plays by name, and a file names
/// the ones its song plays on.
#[test]
fn each_instrument_shows_under_a_name_of_its_own() {
    let mut instruments = BTreeMap::new();
    for playing in Style::ALL.iter().map(|style| &style.playing) {
        let leads = playing.lead.instruments.iter().copied();
        let comps = playing.comp.iter().map(|comp| comp.instrument);
        for instrument in leads.chain(comps) {
            let named = *instruments.entry(instrument.name()).or_insert(instrument);
            assert_eq!(
                named,
                instrument,
                "two instruments show as {:?}",
                named.name()
            );
        }
    }
}

#[test]
fn a_score_names_its_second_comp_where_another_instrument_plays_it() {
    let named = |text: &str| {
        let song = WrittenSong::read(text).expect("a song");
        song.strike(0).second_comp_instrument_name()
    };
    assert_eq!(named(SONG), Some("piano"));
    let alone: Vec<&str> = (SONG.lines())
        .filter(|line| !line.starts_with("comp2"))
        .collect();
    assert_eq!(named(&alone.join("\n")), None);
}

/// Asserts that `n` of [`SHARE_SEEDS`] songs is what a chance of `p` gives.
fn assert_drawn_at(what: &str, n: usize, p: f64) {
    let mean = p * SHARE_SEEDS as f64;
    let sd = (mean * (1.0 - p)).sqrt();
    assert!(
        (n as f64 - mean).abs() <= BAND_SIGMAS * sd,
        "{what}: {n}/{SHARE_SEEDS} vs p={p:.2}"
    );
}

/// An instrument the band lacks would play unheard by the tests of voices, lanes
/// and recipes, which sweep the band's.
#[test]
fn a_seed_draws_no_instrument_its_style_doesnt_play() {
    for (style, chances) in drawn_styles() {
        let playing = &style.playing;
        for (lead, _) in chances.lead_instruments {
            assert!(
                playing.lead.instruments.contains(lead),
                "{style:?}'s lead on {lead:?}"
            );
        }
        for (comp, _) in chances.comp_instruments {
            let mut band = playing.comp.iter().map(|comp| comp.instrument);
            assert!(band.any(|on| on == *comp), "{style:?}'s comp on {comp:?}");
        }
    }
}

/// Each instrument in the pool of a style's lead or comp is drawn for its
/// weight's share of the songs seeds draw, and such a song's second comp
/// instrument is another of its pool's, each drawn its weight's share of the
/// rest, or, where the pool holds one, that one again.
#[test]
fn every_instrument_draws_its_pools_weight() {
    for (style, chances) in drawn_styles() {
        let songs: Vec<Drawn> = (0..SHARE_SEEDS)
            .map(|seed| Drawn::of(chances, &style.playing, seed))
            .collect();
        let (leads, comps) = (chances.lead_instruments, chances.comp_instruments);
        let share = |weight: u32, of: u32| f64::from(weight) / f64::from(of);
        let total = |pool: &[(Instrument, u32)]| pool.iter().map(|&(_, weight)| weight).sum();
        for &(instrument, weight) in leads {
            let n = (songs.iter()).filter(|song| song.lead_instrument == instrument);
            let what = format!("{}'s lead on {instrument:?}", style.name);
            assert_drawn_at(&what, n.count(), share(weight, total(leads)));
        }
        let of = total(comps);
        for &(instrument, weight) in comps {
            let on = |chair: Chair| {
                (songs.iter())
                    .filter(|song| song.comp_styles[chair as usize].instrument == instrument)
                    .count()
            };
            let what = format!("{}'s comp on {instrument:?}", style.name);
            assert_drawn_at(&what, on(Chair::First), share(weight, of));
            // the chance the first is another, then that this is drawn of the
            // rest
            let second: f64 = (comps.iter())
                .filter(|&&(other, _)| other != instrument)
                .map(|&(_, first)| share(first, of) * share(weight, of - first))
                .sum();
            let alone = comps.len() == 1;
            let what = format!("{}'s second comp on {instrument:?}", style.name);
            assert_drawn_at(&what, on(Chair::Second), if alone { 1.0 } else { second });
        }
        for song in &songs {
            let [first, second] = song.comp_styles.map(|comp| comp.instrument);
            assert_eq!(first == second, comps.len() == 1, "{}", style.name);
        }
    }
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

#[test]
fn a_score_plays_the_lanes_it_has_notes_for() {
    let score = WrittenSong::read(SONG).expect("a song").strike(0);
    for emptied in Lane::ALL {
        let mut left = score.clone();
        match emptied {
            Lane::Pad => left.chords.clear(),
            Lane::Sparkle => left.sparkle.clear(),
            Lane::Comp => left.comps.iter_mut().for_each(|comp| comp.notes.clear()),
            Lane::Drums => left.drums.clear(),
            Lane::Bass => left.bass.clear(),
            Lane::Texture => {}
        }
        for lane in Lane::ALL {
            let plays = lane != emptied || lane == Lane::Texture;
            assert_eq!(left.plays(lane), plays, "{lane:?} without {emptied:?}");
        }
    }
    for chair in Chair::ALL {
        let mut left = score.clone();
        left.comps[chair as usize].notes.clear();
        assert!(left.plays(Lane::Comp), "the comp without its {chair:?}");
    }
}
