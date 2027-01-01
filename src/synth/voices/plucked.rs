//! A finger-plucked string on a wooden body, which the archtop, the double bass
//! and the nylon-string guitar are each a record of.

use super::curve::{Curve, read};
use super::{Aftersound, Phasor, Strike, pick_comb, ring, strike};
use crate::dsp::gain_of_db;
use crate::synth::{env_ar, midi_freq, samples_at};

/// A plucked instrument.
#[derive(Clone, Copy)]
pub(super) struct Plucked {
    /// Where the finger plucks, as a share of the string from its bridge, or
    /// `None` where the notes the body is fitted to were plucked all along it.
    pub(super) pluck_at: Option<f32>,
    /// The body's response, in dB over a pluck's `1/k` and its comb.
    pub(super) body: Curve,
    /// What a partial loses a second, in dB.
    pub(super) fall_db_s: Curve,
    pub(super) aftersound: Aftersound,
    /// How many of its periods a note takes to rise by all but `1/e`, as the
    /// finger leaves the string.
    pub(super) rise_periods: f32,
    /// How far a note's front stands over the ring it settles to, as a share
    /// of that ring, and how fast it settles a second.
    pub(super) front: (f32, f32),
    /// How long before its note's end the hand starts to stop the string,
    /// which it has stopped by then.
    pub(super) mute_s: f32,
    /// How many dB an octave over the fundamental a pluck at no velocity
    /// loses against one at full velocity: a softer finger is a rounder one
    /// (opinion).
    pub(super) soft_db_oct: f32,
    /// The body's own ring under every pluck, whatever its note, or `None` where
    /// it sounds none: its pitch, its level re the note's and what it loses a
    /// second, both in dB.
    pub(super) knock: Option<(f32, f32, f32)>,
    /// The finger's noise on the string, its level re the note's.
    pub(super) finger: Strike,
    pub(super) level: f32,
}

/// The velocity [`Plucked::body`] is fitted at.
const FIT_VEL: f32 = 0.7;
/// The least a pluck's comb leaves of a partial with a node where the finger
/// is, as an amplitude: a finger is no point (opinion).
const NODE: f32 = 0.2;
/// The quietest partial a note sounds, re its loudest: under the piano's
/// ([`PIANO_FLOOR`](super::PIANO_FLOOR)), which would take a low
/// note's partials over some 4 kHz on a nylon-string guitar (opinion).
const FLOOR_DB: f32 = -60.0;

impl Plucked {
    /// A note: the string's partials as modes
    /// (<https://ccrma.stanford.edu/~jos/pasp/Modal_Representation.html>),
    /// through the body, and the finger that plucked them. Every note starts at
    /// one power, whatever share of it the body gives the fundamental. A partial
    /// starts at zero, where an ideal pluck's force starts at its peak: the rise
    /// hides it (opinion).
    pub(super) fn note(&self, midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
        let n = samples_at(dur_s, sr);
        let f0 = midi_freq(f32::from(midi));
        let gain = |db: f32| gain_of_db(f64::from(db)) as f32;
        let partials = self.partials(f0, vel);
        let power: f32 = partials.iter().map(|&(_, db)| gain(db).powi(2)).sum();
        let string = partials.iter().flat_map(|&(hz, db)| {
            let (db_s, level) = (read(self.fall_db_s, hz), gain(db) / power.sqrt());
            Phasor { hz, db_s, level }.in_two_stages(self.aftersound)
        });
        let knock = (self.knock.iter()).map(|&(hz, db, db_s)| {
            let level = gain(db);
            Phasor { hz, db_s, level }
        });
        let sounding: Vec<Phasor> = string.chain(knock).collect();
        let mute = env_ar(n, 0.0, self.mute_s, sr);
        let rise_rate = f0 / self.rise_periods;
        let mut note: Vec<f32> = (ring(&sounding, n, sr).into_iter().enumerate())
            .map(|(i, v)| {
                let t = i as f32 / sr as f32;
                let rise = 1.0 - (-t * rise_rate).exp();
                let front = 1.0 + self.front.0 * (-t * self.front.1).exp();
                v as f32 * rise * front * mute(i) * vel * self.level
            })
            .collect();
        let finger = Strike {
            level: self.finger.level * self.level,
            ..self.finger
        };
        strike(&mut note, finger, midi, vel, sr);
        note
    }

    /// The partials a note at `f0` sounds, as `(hz, dB)`, up to the body's
    /// last point. The `k`th leaves the string at `1/k` of the first: an ideal
    /// pluck is one impulse of acceleration
    /// (<https://ccrma.stanford.edu/~jos/pasp/Ideal_Plucked_String.html>), the
    /// same at every harmonic, and the force on the bridge goes as the velocity
    /// (<https://ccrma.stanford.edu/~jos/pasp/Ideal_Struck_String.html>), its sum
    /// over time.
    fn partials(&self, f0: f32, vel: f32) -> Vec<(f32, f32)> {
        let top = self.body[self.body.len() - 1].0;
        let all: Vec<(f32, f32)> = (1u16..)
            .map(f32::from)
            .take_while(|k| k * f0 <= top)
            .map(|k| {
                let soft = self.soft_db_oct * (vel - FIT_VEL) * k.log2();
                let node = self.pluck_at.map_or(1.0, |at| pick_comb(k, at).max(NODE));
                let hz = k * f0;
                (hz, read(self.body, hz) + 20.0 * (node / k).log10() + soft)
            })
            .collect();
        let loudest = all.iter().fold(f32::MIN, |a, &(_, db)| a.max(db));
        (all.into_iter())
            .filter(|&(_, db)| db - loudest > FLOOR_DB)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::archtop::ARCHTOP;
    use super::super::double_bass::DOUBLE_BASS;
    use super::super::nylon::NYLON;
    use super::super::tests::{
        E2, FALL_HEARD, NYLON_HIGHEST, fall_db_s, mean_square_db, partial_db, peak_cents,
        want_partial_db,
    };
    use super::*;
    use crate::compose::BASS_LOW;
    use crate::dsp::SAMPLE_RATE;
    use crate::synth::AUDIBLE_STEP_DB;

    /// Each record, and three notes: its lowest string's, one whose partials sit
    /// clear of each other, and the highest it is fitted to.
    const PLAYED: [(&str, Plucked, [u8; 3]); 3] = [
        ("archtop", ARCHTOP, [E2, 57, 81]),
        ("double bass", DOUBLE_BASS, [BASS_LOW, 50, 53]),
        ("nylon", NYLON, [E2, 57, NYLON_HIGHEST]),
    ];
    const DUR_S: f32 = 1.5;
    /// A share of a level too small to hear.
    const SILENT_DB: f32 = -200.0;

    /// A rise too short to hear.
    const AT_ONCE_PERIODS: f32 = 1e-3;

    /// `record`'s prompt sound alone: its partials as the body and the falls
    /// leave them.
    fn bare(record: Plucked) -> Plucked {
        Plucked {
            aftersound: Aftersound {
                db: SILENT_DB,
                ..record.aftersound
            },
            rise_periods: AT_ONCE_PERIODS,
            front: (0.0, 0.0),
            knock: None,
            finger: Strike {
                level: 0.0,
                ..record.finger
            },
            ..record
        }
    }

    fn play(record: &Plucked, midi: u8) -> Vec<f32> {
        record.note(midi, DUR_S, FIT_VEL, SAMPLE_RATE)
    }

    /// What falls `db_s` a second as the rate [`want_partial_db`] takes.
    fn rate_of(db_s: f32) -> f32 {
        -gain_of_db(f64::from(db_s)).ln() as f32
    }

    /// What `with` sounds and `without` doesn't.
    fn less(with: &[f32], without: &[f32]) -> Vec<f32> {
        with.iter().zip(without).map(|(a, b)| a - b).collect()
    }

    /// Each partial stands over the fundamental as the body, the finger's place
    /// and its touch set it, and falls as fast as it is set to.
    #[test]
    fn a_strings_partials_ring_as_they_are_set() {
        const FROM_S: [f32; 2] = [0.02, 0.2];
        const VELS: [f32; 2] = [FIT_VEL, 0.4];
        let played = PLAYED.map(|(name, record, [_, midi, _])| (name, record, midi));
        for ((name, record, midi), vel) in played.into_iter().flat_map(|p| VELS.map(|v| (p, v))) {
            let f0 = midi_freq(f32::from(midi));
            let record = bare(record);
            let note = record.note(midi, DUR_S, vel, SAMPLE_RATE);
            let want = |k: f32, from| {
                let hz = k * f0;
                let comb = (record.pluck_at).map_or(1.0, |at| pick_comb(k, at).max(NODE));
                let soft = record.soft_db_oct * (vel - FIT_VEL) * k.log2();
                let level = gain_of_db(f64::from(read(record.body, hz) + soft)) as f32 * comb / k;
                let rate = rate_of(read(record.fall_db_s, hz));
                want_partial_db(level, rate, from)
            };
            for from in FROM_S {
                for k in 2u8..=6 {
                    let got = partial_db(&note, f64::from(k) * f64::from(f0), from)
                        - partial_db(&note, f64::from(f0), from);
                    let want = want(f32::from(k), from) - want(1.0, from);
                    assert!(
                        (got - want).abs() < AUDIBLE_STEP_DB,
                        "{name}'s {k}th at {vel}, {from} s in: {got:.1} dB, set to {want:.1}"
                    );
                }
            }
        }
    }

    /// Every note starts at one power, at any touch: left to the body's peaks
    /// and dips, a note's loudness would move too little from one semitone to
    /// the next for a test of neighbours to hear it, and by far more over the
    /// notes.
    #[test]
    fn a_string_starts_at_one_power_wherever_it_is_played() {
        const VELS: [f32; 2] = [FIT_VEL, 0.4];
        // a string that never falls keeps the power it starts at
        const HELD: Curve = &[(100.0, 0.0), (1000.0, 0.0)];
        for (name, record, notes) in PLAYED {
            let held = Plucked {
                fall_db_s: HELD,
                ..bare(record)
            };
            let open = samples_at(DUR_S - record.mute_s, SAMPLE_RATE);
            for (midi, vel) in notes.into_iter().flat_map(|m| VELS.map(|v| (m, v))) {
                let note = held.note(midi, DUR_S, vel, SAMPLE_RATE);
                let got = mean_square_db(&note[..open]);
                let want = 10.0 * (f64::from(vel * record.level).powi(2) / 2.0).log10();
                assert!(
                    (got - want).abs() < AUDIBLE_STEP_DB,
                    "{name}, MIDI {midi} at {vel}: {got:.1} dB, set to {want:.1}"
                );
            }
        }
    }

    /// A note rings its partials down to the floor, up to its body's last point,
    /// and no other: one under it costs the render as much as one that is heard,
    /// and a floor set higher takes a low note's top.
    #[test]
    fn a_string_rings_its_partials_down_to_the_floor() {
        for (name, record, notes) in PLAYED {
            let top = record.body[record.body.len() - 1].0;
            let quietest = notes.map(|midi| {
                let partials = record.partials(midi_freq(f32::from(midi)), FIT_VEL);
                assert!(partials.iter().all(|&(hz, _)| hz <= top), "{name}: {midi}");
                let levels = partials.iter().map(|&(_, db)| db);
                levels.clone().fold(f32::MAX, f32::min) - levels.fold(f32::MIN, f32::max)
            });
            assert!(
                quietest.iter().all(|&db| db > FLOOR_DB),
                "{name}: {quietest:.1?} dB re each note's loudest"
            );
            // the lowest note's partials alone are close enough to reach it
            assert!(
                f64::from(quietest[0] - FLOOR_DB) < AUDIBLE_STEP_DB,
                "{name}: {quietest:.1?} dB re each note's loudest"
            );
        }
    }

    /// The aftersound sounds at its set level, fall and mistuning under a
    /// partial.
    #[test]
    fn a_strings_aftersound_rings_as_it_is_set() {
        /// Under the least mistuning a record sets.
        const CENTS_NEAR: f64 = 0.5;
        const SPAN_S: (f32, f32) = (0.0, 1.0);
        for (name, record, [_, midi, _]) in PLAYED {
            let set = record.aftersound;
            let f0 = f64::from(midi_freq(f32::from(midi)));
            let bare = bare(record);
            let prompt = play(&bare, midi);
            let after = less(
                &play(
                    &Plucked {
                        aftersound: set,
                        ..bare
                    },
                    midi,
                ),
                &prompt,
            );
            let cents = peak_cents(&after, f0, (-10.0, 10.0));
            assert!(
                (cents - f64::from(set.cents)).abs() < CENTS_NEAR,
                "{name}: {cents:.2} cents off, set to {}",
                set.cents
            );
            let level = partial_db(&after, f0, 0.0) - partial_db(&prompt, f0, 0.0);
            assert!(
                (level - f64::from(set.db)).abs() < AUDIBLE_STEP_DB,
                "{name}: {level:.1} dB, set to {}",
                set.db
            );
            let share = fall_db_s(&after, f0, SPAN_S) / fall_db_s(&prompt, f0, SPAN_S);
            assert!(
                (share / f64::from(set.fall_share) - 1.0).abs() < FALL_HEARD,
                "{name}: falls {share:.2} as fast, set to {}",
                set.fall_share
            );
        }
    }

    /// A pluck rises, stands at its front over the ring it settles to, knocks the
    /// body and sounds its finger, each as set: a note that lost one would still
    /// sound its pitch as loud as its neighbour.
    #[test]
    fn a_plucks_start_sounds_as_it_is_set() {
        const FROM_S: [f32; 2] = [0.0, 0.05];
        const RISEN_NEAR: f32 = 0.05;
        // what an f32 sum rounds off (opinion)
        const FINGER_NEAR_DB: f64 = -40.0;
        for (name, record, [_, midi, _]) in PLAYED {
            let bare = bare(record);
            let alone = play(&bare, midi);
            let f0 = midi_freq(f32::from(midi));

            let Plucked {
                front,
                rise_periods,
                knock,
                finger,
                ..
            } = record;
            let fronted = less(&play(&Plucked { front, ..bare }, midi), &alone);
            for from in FROM_S {
                let rate = rate_of(read(record.fall_db_s, f0));
                let got =
                    partial_db(&fronted, f0.into(), from) - partial_db(&alone, f0.into(), from);
                let want = want_partial_db(front.0, rate + front.1, from)
                    - want_partial_db(1.0, rate, from);
                assert!(
                    (got - want).abs() < AUDIBLE_STEP_DB,
                    "{name}'s front, {from} s in: {got:.1} dB, set to {want:.1}"
                );
            }

            let risen = play(
                &Plucked {
                    rise_periods,
                    ..bare
                },
                midi,
            );
            let at = samples_at(rise_periods / f0, SAMPLE_RATE);
            let share = risen[at] / alone[at];
            assert!(
                (share - (1.0 - (-1.0f32).exp())).abs() < RISEN_NEAR,
                "{name}: risen by {share:.2} of it"
            );

            let plucked = less(&play(&Plucked { finger, ..bare }, midi), &alone);
            let mut want = vec![0.0; plucked.len()];
            let level = finger.level * record.level;
            strike(
                &mut want,
                Strike { level, ..finger },
                midi,
                FIT_VEL,
                SAMPLE_RATE,
            );
            let off = less(&plucked, &want);
            assert!(
                mean_square_db(&off) - mean_square_db(&want) < FINGER_NEAR_DB,
                "{name}'s finger: {:.1} dB off its strike",
                mean_square_db(&off) - mean_square_db(&want)
            );

            if let Some((hz, db, db_s)) = knock {
                let knocked = less(&play(&Plucked { knock, ..bare }, midi), &alone);
                let struck = gain_of_db(f64::from(db)) as f32 * FIT_VEL * record.level;
                for from in FROM_S {
                    let got = partial_db(&knocked, hz.into(), from);
                    let want = want_partial_db(struck, rate_of(db_s), from);
                    assert!(
                        (got - want).abs() < AUDIBLE_STEP_DB,
                        "{name}'s knock, {from} s in: {got:.1} dB, set to {want:.1}"
                    );
                }
            }
        }
    }
}
