//! A piano's comp part, written for two hands: the left hand strikes the
//! chord's shell on every beat (opinion), the right hand fills a share of the
//! sixteenths between with the chord's tones over it, one at a time, and the
//! pedal holds each chord. Its strikes a beat, register and leaps are
//! fitted to the hiphop references' piano stems' (the PR that added the
//! piano holds their measures).

use super::{
    Note, SIXTEENTH_BEATS, STEPS_PER_BEAT, Span, Spread, chance, chord_tones_in, comp_onset,
    hold_until_restruck, pick, rolled,
};
use crate::dsp::NoiseStream;

/// A piano's part.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PianoPart {
    /// The share of the sixteenths between the beats the right hand
    /// strikes, drawn once a song.
    pub(crate) fills: Spread,
    pub(crate) velocity: Spread,
}

/// How far over the shell's lower note the right hand reaches, in
/// semitones, fitted to the register of the stems' notes and the leaps
/// between them (the PR that added the piano holds their measures).
const REACH: u8 = 21;

impl PianoPart {
    /// The part over each of the loop's chords.
    pub(super) fn write(self, rng: &mut NoiseStream, spans: &[Span], beat_s: f32) -> Vec<Note> {
        let fills = self.fills.draw(rng);
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        let eighth = 2.0 * sixteenth;
        let mut out = Vec::new();
        for Span { steps, chord } in spans {
            let shell = <[u8; 2]>::from(chord.shell());
            let low = shell[0];
            let tones = chord_tones_in(chord, low + 1, low + REACH);
            let mut notes = Vec::new();
            for step in steps.clone() {
                let on_beat = step.is_multiple_of(STEPS_PER_BEAT);
                if !on_beat && !chance(rng, fills) {
                    continue;
                }
                // LOFI-BIBLE's swing delays "every even 16th", a pair's second
                let at = comp_onset(rng, step as f32 * sixteenth, step % 2 == 1, eighth);
                let vel = self.velocity.draw(rng);
                if on_beat {
                    notes.extend(rolled(rng, at, &shell, vel, 0.0));
                } else {
                    notes.push(Note {
                        at,
                        midi: tones[pick(rng, tones.len())],
                        vel,
                        dur: 0.0,
                    });
                }
            }
            // a key rings until it is struck again or the pedal lifts for the
            // next chord (opinion: the pedal changes with the harmony)
            hold_until_restruck(&mut notes, steps.end as f32 * sixteenth);
            out.extend(notes);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::harmony::muddy;
    use super::super::{Harmony, OCTAVE, held_until_restruck, struck_in, struck_on};
    use super::*;

    /// A song's piano part over a loop at `fills`, the loop's chords and its
    /// beat.
    fn part(fills: Spread, seed: u64) -> (Vec<Note>, Vec<Span>, f32) {
        let harmony = Harmony::draw(
            &mut NoiseStream::new(seed),
            &crate::style::HIPHOP.writing.harmony,
        );
        let piano = PianoPart {
            fills,
            velocity: Spread::between(0.4, 0.7),
        };
        let beat_s = 60.0 / 75.0;
        let notes = piano.write(&mut NoiseStream::new(seed), &harmony.spans, beat_s);
        (notes, harmony.spans, beat_s)
    }

    const SOME: Spread = Spread::between(0.4, 0.65);

    /// The left hand strikes each beat's shell, its chord's, and only there.
    #[test]
    fn a_pianos_left_hand_strikes_the_shell_on_every_beat() {
        for seed in 0..16 {
            let (notes, spans, beat_s) = part(SOME, seed);
            for Span { steps, chord } in &spans {
                for beat in steps.clone().step_by(STEPS_PER_BEAT) {
                    let struck: Vec<u8> = (notes.iter())
                        .filter(|n| struck_on(n, beat_s) == beat)
                        .map(|n| n.midi)
                        .collect();
                    assert_eq!(struck, <[u8; 2]>::from(chord.shell()), "seed {seed} {beat}");
                }
            }
        }
    }

    /// Between the beats the right hand strikes one of the chord's tones at a
    /// time, over the shell's lower note and within its reach.
    #[test]
    fn a_pianos_right_hand_plays_the_chord_over_the_shell() {
        let mut struck = 0;
        for seed in 0..16 {
            let (notes, spans, beat_s) = part(SOME, seed);
            for Span { steps, chord } in &spans {
                let low = chord.shell().0;
                let right: Vec<(usize, u8)> = (struck_in(&notes, steps, beat_s).into_iter())
                    .map(|n| (struck_on(&n, beat_s), n.midi))
                    .filter(|(step, _)| !step.is_multiple_of(STEPS_PER_BEAT))
                    .collect();
                for (step, midi) in &right {
                    assert!(
                        (low + 1..=low + REACH).contains(midi)
                            && chord.pcs().contains(&(midi % OCTAVE)),
                        "seed {seed} on {step}: {midi} over {chord:?}"
                    );
                    assert_eq!(
                        right.iter().filter(|(s, _)| s == step).count(),
                        1,
                        "seed {seed} on {step}: two at once"
                    );
                }
                struck += right.len();
            }
        }
        assert!(struck > 0, "the right hand never played");
    }

    /// The right hand strikes its share of the sixteenths between the beats:
    /// all at a share of one, none at nought.
    #[test]
    fn a_pianos_right_hand_fills_its_share() {
        for share in [1.0, 0.0] {
            for seed in 0..8 {
                let (notes, spans, beat_s) = part(Spread::between(share, share), seed);
                for Span { steps, .. } in &spans {
                    let off_beat = steps.len() - steps.len() / STEPS_PER_BEAT;
                    let off = (struck_in(&notes, steps, beat_s).iter())
                        .filter(|n| !struck_on(n, beat_s).is_multiple_of(STEPS_PER_BEAT))
                        .count();
                    let want = if share > 0.0 { off_beat } else { 0 };
                    assert_eq!(off, want, "seed {seed} over {steps:?} at {share}");
                }
            }
        }
    }

    /// No two keys a piano holds at once sound muddy, the pedal holding the
    /// left hand's shell under the right hand's tones: the chords' voicing
    /// floor keeps both hands clear, and a hand that reached under it would
    /// not be.
    #[test]
    fn no_two_keys_a_piano_holds_sound_muddy() {
        for seed in 0..64 {
            let (notes, _, _) = part(Spread::between(1.0, 1.0), seed);
            for (i, a) in notes.iter().enumerate() {
                for b in &notes[i + 1..] {
                    let together = a.at < b.at + b.dur && b.at < a.at + a.dur;
                    assert!(
                        !(together && muddy(a.midi, b.midi)),
                        "seed {seed}: {} and {} at {}s",
                        a.midi,
                        b.midi,
                        b.at
                    );
                }
            }
        }
    }

    /// A key rings until it is struck again or its chord ends, where the pedal
    /// lifts for the next.
    #[test]
    fn a_piano_key_rings_until_struck_again_or_its_chord_ends() {
        for seed in 0..16 {
            let (notes, spans, beat_s) = part(SOME, seed);
            for Span { steps, .. } in &spans {
                let end = steps.end as f32 * beat_s * SIXTEENTH_BEATS;
                assert!(
                    held_until_restruck(&struck_in(&notes, steps, beat_s), end),
                    "seed {seed} over {steps:?}"
                );
            }
        }
    }
}
