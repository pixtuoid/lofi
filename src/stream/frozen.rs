//! The frozen takes' fingerprints, whose pins prove the stream still renders
//! the ratified sound, but for what has replaced a ratified voice: the drums'
//! kit, whose rows are its own, and the electric piano every lead and comp plays,
//! which still meets the ratified one's.

use super::lanes::ROLLOFF_HZ;
use super::schedule::lane_alone;
use crate::compose::{
    BEATS_PER_BAR, Comp, DrumKind, HeldChord, Hit, Instrument, Kit, Lane, Note, Score,
};
use crate::dsp::{SAMPLE_RATE, band_energy_share, centroid_hz};
use crate::score::{self, DAY2, DAY3, DayTake};
use crate::style::{HIPHOP, SLEEP, Style};
use crate::synth::samples_at;

/// A take as the score of a `style` song: `chords` a bar each, its lead and
/// its comp both on the electric piano, its drums on the voices' own kit.
fn take(
    style: &'static Style,
    bpm: f32,
    chords: impl Fn(usize) -> [u8; 4],
    lead: &[Note],
    comp: &[Note],
    drums: &[Hit],
) -> Score {
    let bar_s = 60.0 / bpm * BEATS_PER_BAR;
    let comp = Comp {
        instrument: Instrument::EpVel,
        notes: comp.to_vec(),
    };
    Score {
        bpm,
        loop_bars: score::LOOP_BARS,
        chords: (0..score::LOOP_BARS)
            .map(|bar| HeldChord {
                at: bar as f32 * bar_s,
                dur: bar_s,
                notes: chords(bar).to_vec(),
            })
            .collect(),
        sparkle: lead.to_vec(),
        lead_instrument: Instrument::EpVel,
        comps: [comp.clone(), comp],
        bass: Vec::new(),
        drums: drums.to_vec(),
        kit: Kit::UNIT,
        style,
        // only a scorecard's batch reads it
        tonic_pc: 0,
    }
}

/// How long the day-1 anchor's lead notes ring: its own, not the shipped day
/// lead's.
const ANCHOR_LEAD_DUR_S: f32 = 1.6;

/// The day-1 anchor's `(beats, midi, vel)` rows as the notes its lanes play,
/// each held `dur`.
fn anchor_events(rows: &[(f32, u8, f32)], dur: f32) -> Vec<Note> {
    (rows.iter())
        .map(|&(beats, midi, vel)| Note {
            at: beats * score::beat_s(),
            midi,
            vel,
            dur,
        })
        .collect()
}

/// The day-1 anchor's kick/snare/swung-hat groove, its hat velocities the
/// frozen score's.
fn anchor_hits() -> Vec<Hit> {
    let beat_s = score::beat_s();
    let swing = 0.10 * beat_s;
    let hit = |at, kind, gain| Hit { at, kind, gain };
    let mut hits = Vec::new();
    for bar in 0..score::LOOP_BARS {
        let b0 = bar as f32 * beat_s * BEATS_PER_BAR;
        hits.push(hit(b0, DrumKind::Kick, 1.0));
        hits.push(hit(b0 + 2.5 * beat_s, DrumKind::Kick, 0.8));
        hits.push(hit(b0 + 2.0 * beat_s, DrumKind::Snare, 1.0));
        for eighth in 0..8 {
            let at =
                b0 + eighth as f32 * (beat_s / 2.0) + if eighth % 2 == 1 { swing } else { 0.0 };
            let kind = if eighth == 7 && bar % 2 == 1 {
                DrumKind::OpenHat
            } else {
                DrumKind::Hat
            };
            hits.push(hit(at, kind, score::DRUM_HAT_VELS[bar * 8 + eighth]));
        }
    }
    hits
}

fn anchor() -> Score {
    take(
        &HIPHOP,
        score::BPM,
        score::chord_at_bar,
        &anchor_events(&score::SPARKLE_SCORE, ANCHOR_LEAD_DUR_S),
        &anchor_events(&score::COMP_SCORE, score::DAY_COMP_DUR),
        &anchor_hits(),
    )
}

fn night() -> Score {
    take(
        &SLEEP,
        score::NIGHT_BPM,
        score::night_chord_at_bar,
        &score::NIGHT_SPARKLE,
        &score::NIGHT_COMP,
        &score::NIGHT_DRUMS,
    )
}

fn day(take: &'static DayTake) -> Score {
    self::take(
        &HIPHOP,
        take.bpm,
        |bar| take.chord_at_bar(bar),
        take.sparkle,
        take.comp,
        take.drums,
    )
}

/// `score`'s `lane` over its loop.
fn stem(score: &Score, lane: Lane) -> Vec<f32> {
    lane_alone(score, lane, samples_at(score.loop_secs(), SAMPLE_RATE))
}

/// A stem's pin: its centroid, and each band's `(low, high, share)` of its
/// energy.
type Row = (Lane, f32, [(f32, f32, f32); 2]);

/// How far a stem's band share may stray from its pin: over a platform's
/// last-bit `sin` and `exp`, which move the rendered stems (opinion).
const BAND_TOLERANCE: f32 = 0.10;
/// How far a stem's centroid may stray from its pin, as a share of it,
/// for the same reason (opinion).
const CENTROID_TOLERANCE: f32 = 0.20;

#[test]
fn every_frozen_take_matches_its_ratified_fingerprint() {
    // reference = the owner-LISTEN-passed takes, each measured on its FLOAT
    // chain, never a played wav, whose interleaved stereo and soft clip once
    // poisoned these numbers; but for the drums, which play the kit that
    // replaced the ratified one, the day takes' read through the stream's tilt,
    // which lifts their top
    let day1: &[Row] = &[
        (
            Lane::Pad,
            291.1,
            [(125.0, 250.0, 0.438), (250.0, 500.0, 0.516)],
        ),
        (
            Lane::Sparkle,
            607.9,
            [(250.0, 500.0, 0.313), (500.0, 1000.0, 0.641)],
        ),
        (
            Lane::Comp,
            350.1,
            [(125.0, 250.0, 0.312), (250.0, 500.0, 0.542)],
        ),
        (
            Lane::Drums,
            226.9,
            [(62.5, 125.0, 0.493), (125.0, 250.0, 0.136)],
        ),
    ];
    let day2: &[Row] = &[
        (
            Lane::Pad,
            277.7,
            [(125.0, 250.0, 0.497), (250.0, 500.0, 0.462)],
        ),
        (
            Lane::Sparkle,
            580.4,
            [(250.0, 500.0, 0.312), (500.0, 1000.0, 0.659)],
        ),
        (
            Lane::Comp,
            355.6,
            [(125.0, 250.0, 0.323), (250.0, 500.0, 0.556)],
        ),
        (
            Lane::Drums,
            284.5,
            [(62.5, 125.0, 0.474), (125.0, 250.0, 0.130)],
        ),
    ];
    let day3: &[Row] = &[
        (
            Lane::Pad,
            217.5,
            [(125.0, 250.0, 0.746), (250.0, 500.0, 0.235)],
        ),
        (
            Lane::Sparkle,
            611.3,
            [(250.0, 500.0, 0.218), (500.0, 1000.0, 0.751)],
        ),
        (
            Lane::Comp,
            303.7,
            [(125.0, 250.0, 0.404), (250.0, 500.0, 0.558)],
        ),
        (
            Lane::Drums,
            204.0,
            [(62.5, 125.0, 0.504), (125.0, 250.0, 0.138)],
        ),
    ];
    // no pad: the ratified one held a sub under its chords, which no lane plays
    let nights: &[Row] = &[
        (
            Lane::Sparkle,
            541.3,
            [(250.0, 500.0, 0.527), (500.0, 1000.0, 0.449)],
        ),
        (
            Lane::Comp,
            209.2,
            [(125.0, 250.0, 0.729), (250.0, 500.0, 0.253)],
        ),
        (
            Lane::Drums,
            87.6,
            [(62.0, 125.0, 0.623), (125.0, 250.0, 0.127)],
        ),
    ];
    let mut off = Vec::new();
    for (name, score, rows) in [
        ("day 1", anchor(), day1),
        ("day 2", day(&DAY2), day2),
        ("day 3", day(&DAY3), day3),
        ("night", night(), nights),
    ] {
        for &(lane, centroid, bands) in rows {
            let stem = stem(&score, lane);
            let got = centroid_hz(&stem);
            let shares = bands.map(|(lo, hi, _)| band_energy_share(&stem, lo, hi));
            // so written that a broken stem's NaN fails
            let holds = (got - centroid).abs() <= centroid * CENTROID_TOLERANCE
                && (shares.iter().zip(bands))
                    .all(|(share, (.., want))| (share - want).abs() <= BAND_TOLERANCE);
            if !holds {
                off.push(format!(
                    "{name}'s {lane:?}: {got:.1} Hz, {shares:.3?}, for {centroid} Hz, {bands:?}"
                ));
            }
        }
    }
    assert!(off.is_empty(), "stems off their fingerprints: {off:#?}");
}

#[test]
fn the_day_1_drums_stay_kick_dominant() {
    let drums = stem(&anchor(), Lane::Drums);
    let [low, mid, high] = [(62.5, 125.0), (125.0, 250.0), (250.0, 500.0)]
        .map(|(lo, hi)| band_energy_share(&drums, lo, hi));
    assert!(low > mid && mid > high, "{low:.3} > {mid:.3} > {high:.3}");
}

/// Each frozen take's hats sound in its drums, which hold more of their
/// power where the hats sit than with the hats struck at no gain, every
/// other hit the same to its noise.
#[test]
fn every_frozen_takes_hats_sound_in_its_drums() {
    // from where the hats stand well clear of the rest of the kit, less so
    // below, to where the tape rolls off, and how much more they must hold
    // there (the PR that added this holds the measure)
    const HATS_HZ: (f32, f32) = (4500.0, ROLLOFF_HZ);
    const LEAST_RISE: f32 = 1.5;
    for (name, score) in [
        ("day 1", anchor()),
        ("day 2", day(&DAY2)),
        ("day 3", day(&DAY3)),
        ("night", night()),
    ] {
        let mut rest = score.clone();
        for h in &mut rest.drums {
            if matches!(h.kind, DrumKind::Hat | DrumKind::OpenHat) {
                h.gain = 0.0;
            }
        }
        let share = |score| band_energy_share(&stem(score, Lane::Drums), HATS_HZ.0, HATS_HZ.1);
        let rise = share(&score) / share(&rest);
        assert!(
            rise > LEAST_RISE,
            "{name}'s hats raise their band {rise:.2} times"
        );
    }
}
