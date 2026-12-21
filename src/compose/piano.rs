//! A piano's comp part, written for two hands as the hiphop references'
//! piano stems play theirs: the left hand strikes the chord's shell on every
//! beat, the right hand fills a share of the sixteenths between with the
//! chord's tones over it, one at a time, and the pedal holds each bar's
//! chord (the PR that wrote the piano's part holds the stems' measures).

use super::{
    BEATS_PER_BAR, COMP_LAG, Chord, GEN_LOOP_BARS, Note, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR,
    STEPS_PER_BEAT, SWING_COMP, Spread, chance, chord_tones_in, hold_until_restruck, pick, rolled,
    shell_of, swing_delay,
};
use crate::dsp::NoiseStream;

/// A piano's part.
#[derive(Clone, Copy)]
pub(crate) struct PianoPart {
    /// The share of the sixteenths between the beats the right hand
    /// strikes, drawn once a song.
    pub(crate) fills: Spread,
    pub(crate) velocity: Spread,
}

/// How far over the shell's lower note the right hand reaches, in
/// semitones, fitted so its notes' register and the leaps between them sit
/// within the stems' (the PR that wrote the piano's part holds their
/// measures).
const REACH: u8 = 21;

impl PianoPart {
    /// The part over each bar's chord.
    pub(super) fn write(
        self,
        rng: &mut NoiseStream,
        bars: &[Chord; GEN_LOOP_BARS],
        beat_s: f32,
    ) -> Vec<Note> {
        let fills = self.fills.draw(rng);
        let bar_s = beat_s * BEATS_PER_BAR;
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        let eighth = 2.0 * sixteenth;
        let mut out = Vec::new();
        for (bar, chord) in bars.iter().enumerate() {
            let start = bar as f32 * bar_s;
            let (third, seventh) = shell_of(chord);
            let low = third.min(seventh);
            let tones = chord_tones_in(&chord.notes, low + 1, low + REACH);
            let mut notes = Vec::new();
            for slot in 0..SIXTEENTHS_PER_BAR {
                let on_beat = slot % STEPS_PER_BEAT == 0;
                if !on_beat && !chance(rng, fills) {
                    continue;
                }
                let mut at = start + slot as f32 * sixteenth;
                // LOFI-BIBLE's swing delays "every even 16th", a pair's second
                if slot % 2 == 1 {
                    at += swing_delay(SWING_COMP, eighth);
                }
                at += COMP_LAG.draw(rng);
                let vel = self.velocity.draw(rng);
                if on_beat {
                    notes.extend(rolled(rng, at, (third, seventh), vel, 0.0));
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
            // next bar's chord (opinion: the pedal changes with the harmony)
            let end = start + bar_s;
            hold_until_restruck(&mut notes, end);
            out.extend(notes);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{OCTAVE, muddy};
    use super::*;

    /// A song's piano part over a loop at `fills`, its bars' chords and its
    /// beat.
    fn part(fills: Spread, seed: u64) -> (Vec<Note>, Vec<Chord>, f32) {
        let harmony = super::super::harmony(
            &mut NoiseStream::new(seed),
            &crate::style::HIPHOP.writing.harmony,
        );
        let piano = PianoPart {
            fills,
            velocity: Spread::between(0.4, 0.7),
        };
        let beat_s = 60.0 / 75.0;
        let notes = piano.write(&mut NoiseStream::new(seed), &harmony.bars, beat_s);
        (notes, harmony.bars.to_vec(), beat_s)
    }

    /// The notes of bar `bar`, each with the sixteenth it is struck on.
    fn in_bar(notes: &[Note], bar: usize, beat_s: f32) -> Vec<(usize, Note)> {
        let bar_s = beat_s * BEATS_PER_BAR;
        let start = bar as f32 * bar_s;
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        (notes.iter().copied())
            .filter(|n| (start..start + bar_s).contains(&n.at))
            .map(|n| (((n.at - start) / sixteenth) as usize, n))
            .collect()
    }

    const SOME: Spread = Spread::between(0.4, 0.65);

    /// The left hand strikes each beat's shell, the chord's 3rd and 7th, and
    /// only there.
    #[test]
    fn a_pianos_left_hand_strikes_the_shell_on_every_beat() {
        for seed in 0..16 {
            let (notes, bars, beat_s) = part(SOME, seed);
            for (bar, chord) in bars.iter().enumerate() {
                let (third, seventh) = shell_of(chord);
                let played = in_bar(&notes, bar, beat_s);
                for beat in 0..SIXTEENTHS_PER_BAR / STEPS_PER_BEAT {
                    let mut struck: Vec<u8> = (played.iter())
                        .filter(|(slot, _)| *slot == beat * STEPS_PER_BEAT)
                        .map(|(_, n)| n.midi)
                        .collect();
                    struck.sort_unstable();
                    let mut shell = vec![third, seventh];
                    shell.sort_unstable();
                    assert_eq!(struck, shell, "seed {seed} bar {bar} beat {beat}");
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
            let (notes, bars, beat_s) = part(SOME, seed);
            for (bar, chord) in bars.iter().enumerate() {
                let (third, seventh) = shell_of(chord);
                let low = third.min(seventh);
                let pcs = chord.notes.map(|n| n % OCTAVE);
                let right: Vec<(usize, Note)> = (in_bar(&notes, bar, beat_s).into_iter())
                    .filter(|(slot, _)| slot % STEPS_PER_BEAT != 0)
                    .collect();
                for (slot, n) in &right {
                    assert!(
                        (low + 1..=low + REACH).contains(&n.midi)
                            && pcs.contains(&(n.midi % OCTAVE)),
                        "seed {seed} bar {bar}: {} over {chord:?}",
                        n.midi
                    );
                    assert_eq!(
                        right.iter().filter(|(s, _)| s == slot).count(),
                        1,
                        "seed {seed} bar {bar}: two at once"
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
        const OFF_BEAT: usize = SIXTEENTHS_PER_BAR - SIXTEENTHS_PER_BAR / STEPS_PER_BEAT;
        for (share, want) in [(1.0, OFF_BEAT), (0.0, 0)] {
            for seed in 0..8 {
                let (notes, _, beat_s) = part(Spread::between(share, share), seed);
                for bar in 0..GEN_LOOP_BARS {
                    let off = (in_bar(&notes, bar, beat_s).into_iter())
                        .filter(|(slot, _)| slot % STEPS_PER_BEAT != 0)
                        .count();
                    assert_eq!(off, want, "seed {seed} bar {bar} at {share}");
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

    /// A key rings until it is struck again or its bar ends, where the pedal
    /// lifts for the next chord.
    #[test]
    fn a_piano_key_rings_until_struck_again_or_its_bar_ends() {
        for seed in 0..16 {
            let (notes, _, beat_s) = part(SOME, seed);
            for bar in 0..GEN_LOOP_BARS {
                let played: Vec<Note> = in_bar(&notes, bar, beat_s)
                    .into_iter()
                    .map(|(_, n)| n)
                    .collect();
                let end = (bar + 1) as f32 * beat_s * BEATS_PER_BAR;
                for (i, n) in played.iter().enumerate() {
                    let next = played[i + 1..].iter().find(|m| m.midi == n.midi);
                    let until = next.map_or(end, |m| m.at);
                    assert!(n.dur > 0.0, "seed {seed}: a silent note");
                    assert!((n.at + n.dur - until).abs() < 1e-4, "seed {seed} bar {bar}");
                }
            }
        }
    }
}
