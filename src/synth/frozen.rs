//! The frozen takes and the fixtures that render them: fingerprint anchors,
//! whose pins prove the voices and cores `render_lane` shares still render the
//! ratified sound, but for the voices that replaced a ratified one: the drums'
//! rows are the kit's, and the night sparkle's the electric piano's. That piano
//! plays the other takes too, and still meets the ratified one's pins there.

use super::recipe::Part;
use super::voices::{chord, ep_note, ep_note_h2};
use super::whole::{drums_core, events_stem_voiced, pad_core, render_part};
use super::{SR, env_ar, midi_freq, n_samples, place};
use crate::compose::{BEATS_PER_BAR, DrumKind, HeldChord, Hit, Kit, Note};
use crate::dsp::{NoiseStream, SAMPLE_RATE};
use crate::score;
use crate::style::{HIPHOP, SLEEP};

fn beat_s() -> f32 {
    score::beat_s()
}

fn bar_s() -> f32 {
    score::beat_s() * BEATS_PER_BAR
}

/// The day-1 anchor's EP: the voice that ships at Phase 0's fixed 2nd harmonic,
/// where songs key it to the velocity.
fn anchor_ep_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    ep_note_h2(midi, dur_s, vel, 0.35, sr)
}

/// How long the day-1 anchor's lead notes ring: its own, not the shipped day
/// lead's.
const ANCHOR_LEAD_DUR_S: f32 = 1.6;

/// The day-1 anchor's `(beats, midi, vel)` rows as the notes its cores
/// place, each held `dur`.
fn anchor_events(rows: &[(f32, u8, f32)], dur: f32) -> Vec<Note> {
    (rows.iter())
        .map(|&(beats, midi, vel)| Note {
            at: beats * beat_s(),
            midi,
            vel,
            dur,
        })
        .collect()
}

/// A frozen take's `chords`, each held a bar `bar_s` long.
pub(super) fn a_bar_each(chords: impl IntoIterator<Item = [u8; 4]>, bar_s: f32) -> Vec<HeldChord> {
    (chords.into_iter().enumerate())
        .map(|(bar, notes)| HeldChord {
            at: bar as f32 * bar_s,
            dur: bar_s,
            notes: notes.to_vec(),
        })
        .collect()
}

pub(crate) fn stem_pad() -> Vec<f32> {
    let chords = a_bar_each((0..score::LOOP_BARS).map(score::chord_at_bar), bar_s());
    let pad = Part::Chords {
        chords: &chords,
        sound: &HIPHOP.sound,
    };
    render_part(&pad, score::loop_secs(), &mut NoiseStream::new(0))
}

pub(crate) fn stem_sparkle() -> Vec<f32> {
    let events = anchor_events(&score::SPARKLE_SCORE, ANCHOR_LEAD_DUR_S);
    let loop_s = score::loop_secs();
    events_stem_voiced(loop_s, &events, HIPHOP.sound.sparkle, anchor_ep_note)
}

pub(crate) fn stem_comp() -> Vec<f32> {
    let events = anchor_events(&score::COMP_SCORE, score::DAY_COMP_DUR);
    events_stem_voiced(
        score::loop_secs(),
        &events,
        HIPHOP.sound.comp,
        anchor_ep_note,
    )
}

/// The day-1 anchor's kick/snare/swung-hat groove, its hat velocities the
/// frozen score's.
fn anchor_hits() -> Vec<Hit> {
    let swing = 0.10 * beat_s();
    let hit = |at, kind, gain| Hit { at, kind, gain };
    let mut hits = Vec::new();
    for bar in 0..score::LOOP_BARS {
        let b0 = bar as f32 * bar_s();
        hits.push(hit(b0, DrumKind::Kick, 1.0));
        hits.push(hit(b0 + 2.5 * beat_s(), DrumKind::Kick, 0.8));
        hits.push(hit(b0 + 2.0 * beat_s(), DrumKind::Snare, 1.0));
        for eighth in 0..8 {
            let at =
                b0 + eighth as f32 * (beat_s() / 2.0) + if eighth % 2 == 1 { swing } else { 0.0 };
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

/// The anchor's groove through the shipped drums' core; every hit's NOISE is
/// fresh.
pub(crate) fn stem_drums(rng: &mut NoiseStream) -> Vec<f32> {
    drums_core(
        score::loop_secs(),
        &anchor_hits(),
        &Kit::UNIT,
        HIPHOP.sound.drums,
        rng,
    )
}

fn night_bar_s() -> f32 {
    score::night_beat_s() * BEATS_PER_BAR
}

/// The FROZEN night pad's baked sub level. The ratified v4 take renders the
/// chords and the sub-bass floor in ONE buffer.
const NIGHT_PAD_SUB_GAIN: f32 = 4.0;

/// Night pad: chords + the SUB-BASS floor in ONE buffer, so the harmonic floor
/// moves as one — the FROZEN anchor predates the bass stem and keeps its pins.
pub(crate) fn night_pad() -> Vec<f32> {
    let bar_s = night_bar_s();
    let chords = (score::NIGHT_CHORDS.into_iter().cycle()).take(score::NIGHT_LOOP_BARS);
    let chords = a_bar_each(chords, bar_s);
    let sound = &SLEEP.sound;
    pad_core(sound.pad, &chords, |bar| {
        let mut sig = chord(sound.chord, &chords[bar].notes, bar_s, SAMPLE_RATE);
        let roots = &score::NIGHT_BASS_ROOTS;
        bake_night_sub(&mut sig, roots[bar % roots.len()], bar_s);
        sig
    })
}

/// The FROZEN v4 anchor's sub floor under one bar's chord in `sig`: the bar's
/// root twice, the second half softer.
fn bake_night_sub(sig: &mut [f32], root: u8, bar_s: f32) {
    let tau = std::f32::consts::TAU;
    let fb = midi_freq(f32::from(root));
    for half in 0..2 {
        let hdur = bar_s / 2.0 + 0.4;
        let hn = n_samples(hdur);
        let env = env_ar(hn, 0.06, 0.9, SAMPLE_RATE);
        let g = if half == 0 { 1.0 } else { 0.7 };
        let bass: Vec<f32> = (0..hn)
            .map(|i| {
                let t = i as f32 / SR;
                ((tau * fb * t).sin() + 0.15 * (tau * 2.0 * fb * t).sin())
                    * env(i)
                    * g
                    * NIGHT_PAD_SUB_GAIN
            })
            .collect();
        place(sig, &bass, half as f32 * bar_s / 2.0, 1.0);
    }
}

/// The frozen night take's `part` through the shipped whole-lane core.
fn night_part(part: &Part<'_>, rng: &mut NoiseStream) -> Vec<f32> {
    render_part(part, score::night_loop_secs(), rng)
}

pub(crate) fn night_comp() -> Vec<f32> {
    let comp = Part::Notes {
        events: &score::NIGHT_COMP,
        voice: ep_note,
        recipe: |sound| sound.comp,
        sound: &SLEEP.sound,
    };
    night_part(&comp, &mut NoiseStream::new(0))
}

pub(crate) fn night_sparkle() -> Vec<f32> {
    let sparkle = Part::Notes {
        events: &score::NIGHT_SPARKLE,
        voice: ep_note,
        recipe: |sound| sound.sparkle,
        sound: &SLEEP.sound,
    };
    night_part(&sparkle, &mut NoiseStream::new(0))
}

pub(crate) fn night_drums(rng: &mut NoiseStream) -> Vec<f32> {
    let drums = Part::Hits {
        hits: &score::NIGHT_DRUMS,
        kit: Kit::UNIT,
        recipe: |sound| sound.drums,
        sound: &SLEEP.sound,
    };
    night_part(&drums, rng)
}

/// A frozen day take's `part` through the shipped whole-lane core.
fn day_take_part(take: &score::DayTake, part: &Part<'_>, rng: &mut NoiseStream) -> Vec<f32> {
    render_part(part, take.loop_secs(), rng)
}

pub(super) fn day_take_pad(take: &score::DayTake) -> Vec<f32> {
    let chords = (0..score::DAY_TAKE_LOOP_BARS).map(|bar| take.chord_at_bar(bar));
    let chords = a_bar_each(chords, take.bar_s());
    let pad = Part::Chords {
        chords: &chords,
        sound: &HIPHOP.sound,
    };
    day_take_part(take, &pad, &mut NoiseStream::new(0))
}

pub(super) fn day_take_sparkle(take: &score::DayTake) -> Vec<f32> {
    let sparkle = Part::Notes {
        events: take.sparkle,
        voice: ep_note,
        recipe: |sound| sound.sparkle,
        sound: &HIPHOP.sound,
    };
    day_take_part(take, &sparkle, &mut NoiseStream::new(0))
}

pub(super) fn day_take_comp(take: &score::DayTake) -> Vec<f32> {
    let comp = Part::Notes {
        events: take.comp,
        voice: ep_note,
        recipe: |sound| sound.comp,
        sound: &HIPHOP.sound,
    };
    day_take_part(take, &comp, &mut NoiseStream::new(0))
}

pub(super) fn day_take_drums(take: &score::DayTake, rng: &mut NoiseStream) -> Vec<f32> {
    let drums = Part::Hits {
        hits: take.drums,
        kit: Kit::UNIT,
        recipe: |sound| sound.drums,
        sound: &HIPHOP.sound,
    };
    day_take_part(take, &drums, rng)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{band_energy_share, centroid_hz};
    use crate::synth::whole::ROLLOFF_HZ;

    /// How far a stem's band share may stray from its pin: over a platform's
    /// last-bit `sin` and `exp`, which move the rendered stems (opinion).
    const BAND_TOLERANCE: f32 = 0.10;
    /// How far a stem's centroid may stray from its pin, as a share of it,
    /// for the same reason (opinion).
    const CENTROID_TOLERANCE: f32 = 0.20;

    #[test]
    fn musical_stems_match_the_ratified_p3_fingerprints() {
        // reference = each stem measured on its FLOAT chain, never a played
        // wav, whose interleaved stereo and soft clip once poisoned these
        // numbers.
        type Case = (&'static str, Vec<f32>, f32, &'static [(f32, f32, f32)]);
        let cases: [Case; 4] = [
            (
                "pad",
                stem_pad(),
                291.1,
                &[(125.0, 250.0, 0.438), (250.0, 500.0, 0.516)],
            ),
            (
                "sparkle",
                stem_sparkle(),
                607.9,
                &[(250.0, 500.0, 0.313), (500.0, 1000.0, 0.641)],
            ),
            (
                "comp",
                stem_comp(),
                350.1,
                &[(125.0, 250.0, 0.312), (250.0, 500.0, 0.542)],
            ),
            // the kit that replaced the ratified one
            (
                "drums",
                stem_drums(&mut NoiseStream::new(4)),
                154.5,
                &[(62.5, 125.0, 0.578), (125.0, 250.0, 0.117)],
            ),
        ];
        for (name, buf, ref_centroid, bands) in cases {
            let c = centroid_hz(&buf);
            assert!(
                (c - ref_centroid).abs() <= ref_centroid * CENTROID_TOLERANCE,
                "{name}: centroid {c:.1} vs ratified {ref_centroid}"
            );
            for &(lo, hi, ref_share) in bands {
                let s = band_energy_share(&buf, lo, hi);
                assert!(
                    (s - ref_share).abs() <= BAND_TOLERANCE,
                    "{name} band {lo}-{hi}: {s:.3} vs ratified {ref_share}"
                );
            }
        }
        let drums = stem_drums(&mut NoiseStream::new(4));
        let low = band_energy_share(&drums, 62.5, 125.0);
        let mid = band_energy_share(&drums, 125.0, 250.0);
        let high = band_energy_share(&drums, 250.0, 500.0);
        assert!(
            low > mid && mid > high,
            "drums must stay kick-dominant: {low:.3} > {mid:.3} > {high:.3}"
        );
    }

    #[test]
    fn musical_stems_share_one_loop_length() {
        let n = stem_pad().len();
        assert_eq!(n, n_samples(score::loop_secs()));
        assert_eq!(stem_sparkle().len(), n);
        assert_eq!(stem_comp().len(), n);
        assert_eq!(stem_drums(&mut NoiseStream::new(4)).len(), n);
    }

    #[test]
    fn night_stems_match_the_ratified_v4_fingerprints() {
        // reference = the owner-LISTEN-passed v4 float chain
        type Case = (&'static str, Vec<f32>, f32, &'static [(f32, f32, f32)]);
        let cases: [Case; 4] = [
            (
                "night_pad",
                night_pad(),
                103.6,
                &[
                    (31.0, 62.0, 0.538),
                    // moved by lofi_post's bump widening to 60-120 (LOFI-BIBLE
                    // §4); re-LISTEN-gated, not curve-fitted
                    (62.0, 125.0, 0.299),
                    (125.0, 250.0, 0.172),
                ],
            ),
            // the electric piano that replaced the ratified one, its low notes
            // ringing on past its high ones
            (
                "night_sparkle",
                night_sparkle(),
                487.7,
                &[(250.0, 500.0, 0.640), (500.0, 1000.0, 0.346)],
            ),
            (
                "night_comp",
                night_comp(),
                209.2,
                &[(125.0, 250.0, 0.729), (250.0, 500.0, 0.253)],
            ),
            // the kit that replaced the ratified one
            (
                "night_drums",
                night_drums(&mut NoiseStream::new(4)),
                87.6,
                &[(62.0, 125.0, 0.623), (125.0, 250.0, 0.127)],
            ),
        ];
        for (name, buf, ref_centroid, bands) in cases {
            let c = centroid_hz(&buf);
            assert!(
                (c - ref_centroid).abs() <= ref_centroid * CENTROID_TOLERANCE,
                "{name}: centroid {c:.1} vs ratified {ref_centroid}"
            );
            for &(lo, hi, ref_share) in bands {
                let s = band_energy_share(&buf, lo, hi);
                assert!(
                    (s - ref_share).abs() <= BAND_TOLERANCE,
                    "{name} band {lo}-{hi}: {s:.3} vs ratified {ref_share}"
                );
            }
        }
    }

    #[test]
    fn day_take_stems_match_the_ratified_fingerprints() {
        // reference = the owner-LISTEN-passed candidates, measured on the python
        // float chain with the RUST formulas
        type Case = (&'static str, Vec<f32>, f32, &'static [(f32, f32, f32)]);
        let cases: [Case; 8] = [
            (
                "day2_pad",
                day_take_pad(&score::DAY2),
                277.7,
                &[(125.0, 250.0, 0.497), (250.0, 500.0, 0.462)],
            ),
            (
                "day2_sparkle",
                day_take_sparkle(&score::DAY2),
                580.4,
                &[(250.0, 500.0, 0.312), (500.0, 1000.0, 0.659)],
            ),
            (
                "day2_comp",
                day_take_comp(&score::DAY2),
                355.6,
                &[(125.0, 250.0, 0.323), (250.0, 500.0, 0.556)],
            ),
            // the kit that replaced the ratified one
            (
                "day2_drums",
                day_take_drums(&score::DAY2, &mut NoiseStream::new(4)),
                180.5,
                &[(62.5, 125.0, 0.563), (125.0, 250.0, 0.115)],
            ),
            (
                "day3_pad",
                day_take_pad(&score::DAY3),
                217.5,
                &[(125.0, 250.0, 0.746), (250.0, 500.0, 0.235)],
            ),
            (
                "day3_sparkle",
                day_take_sparkle(&score::DAY3),
                611.3,
                &[(250.0, 500.0, 0.218), (500.0, 1000.0, 0.751)],
            ),
            (
                "day3_comp",
                day_take_comp(&score::DAY3),
                303.7,
                &[(125.0, 250.0, 0.404), (250.0, 500.0, 0.558)],
            ),
            // the kit that replaced the ratified one
            (
                "day3_drums",
                day_take_drums(&score::DAY3, &mut NoiseStream::new(4)),
                145.2,
                &[(62.5, 125.0, 0.575), (125.0, 250.0, 0.118)],
            ),
        ];
        for (name, buf, ref_centroid, bands) in cases {
            assert!(
                buf.iter().all(|v| v.is_finite()),
                "{name} has samples that aren't finite"
            );
            let c = centroid_hz(&buf);
            assert!(
                (c - ref_centroid).abs() <= ref_centroid * CENTROID_TOLERANCE,
                "{name}: centroid {c:.1} vs ratified {ref_centroid}"
            );
            for &(lo, hi, ref_share) in bands {
                let s = band_energy_share(&buf, lo, hi);
                assert!(
                    (s - ref_share).abs() <= BAND_TOLERANCE,
                    "{name} band {lo}-{hi}: {s:.3} vs ratified {ref_share}"
                );
            }
        }
    }

    /// Each frozen take's hats sound in its drums, which hold more of their
    /// power where the hats sit than with the hats struck at no gain, every
    /// other hit the same to its noise.
    #[test]
    fn every_frozen_takes_hats_sound_in_its_drums() {
        // from where the hats stand well clear of the rest of the kit, less so
        // below, to where the chain stops, and how much more they must hold
        // there (the PR that added this holds the measure)
        const HATS_HZ: (f32, f32) = (4500.0, ROLLOFF_HZ);
        const LEAST_RISE: f32 = 1.5;
        let [day2, day3] = [&score::DAY2, &score::DAY3];
        let [day, night] = [&HIPHOP, &SLEEP].map(|style| style.sound.drums);
        for (name, hits, loop_secs, recipe) in [
            ("anchor", anchor_hits(), score::loop_secs(), day),
            ("day2", day2.drums.to_vec(), day2.loop_secs(), day),
            ("day3", day3.drums.to_vec(), day3.loop_secs(), day),
            (
                "night",
                score::NIGHT_DRUMS.to_vec(),
                score::night_loop_secs(),
                night,
            ),
        ] {
            let share = |hits: &[Hit]| {
                let rng = &mut NoiseStream::new(4);
                let drums = drums_core(loop_secs, hits, &Kit::UNIT, recipe, rng);
                band_energy_share(&drums, HATS_HZ.0, HATS_HZ.1)
            };
            let mut rest = hits.clone();
            for h in &mut rest {
                if matches!(h.kind, DrumKind::Hat | DrumKind::OpenHat) {
                    h.gain = 0.0;
                }
            }
            let rise = share(&hits) / share(&rest);
            assert!(
                rise > LEAST_RISE,
                "{name}'s hats raise their band {rise:.2} times"
            );
        }
    }

    #[test]
    fn day_take_stems_share_one_loop_length_per_take() {
        for take in [&score::DAY2, &score::DAY3] {
            let n = day_take_pad(take).len();
            assert_eq!(n, n_samples(take.loop_secs()));
            assert_eq!(day_take_sparkle(take).len(), n);
            assert_eq!(day_take_comp(take).len(), n);
            assert_eq!(day_take_drums(take, &mut NoiseStream::new(4)).len(), n);
            assert_ne!(n, n_samples(score::loop_secs()));
            assert_ne!(n, n_samples(score::night_loop_secs()));
        }
        assert_ne!(
            n_samples(score::DAY2.loop_secs()),
            n_samples(score::DAY3.loop_secs())
        );
    }

    #[test]
    fn night_stems_share_one_loop_length() {
        let n = night_pad().len();
        assert_eq!(n, n_samples(score::night_loop_secs()));
        assert_eq!(night_sparkle().len(), n);
        assert_eq!(night_comp().len(), n);
        assert_eq!(night_drums(&mut NoiseStream::new(4)).len(), n);
        assert_ne!(n, n_samples(score::loop_secs()));
    }
}
