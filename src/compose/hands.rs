//! The hands a written song is struck with: where in time each stroke lands,
//! how hard, and how long it rings. The song says what is struck; nothing here
//! chooses a note.

use super::bass::{DOWNBEAT_VELOCITY, LATER_SOFTER};
use super::drums::{WOBBLE, kicks_by_step};
use super::song::{Song, Stroke};
use super::{
    BEATS_PER_BAR, COMP_LAG, Chair, Comp, CompPart, DrumKind, HAND_ACCENT, HeldChord, Hit,
    LEAD_LAG, Note, PEAK_ACCENT, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR, SWING_COMP, Score, Spread,
    hold_until_restruck, rolled, swung,
};
use crate::dsp::{NoiseStream, splitmix_draw, splitmix64};

/// The share of a strum's period between one string and the next: "2.2% of
/// the total period" (<https://patents.google.com/patent/US7420114B1/en>),
/// its period a down and an up stroke, here a beat.
pub(super) const STRING_GAP: f32 = 0.022;

/// An upstroke's velocity under a downstroke's: the strum's downstrokes fall
/// on the beat (opinion).
const UPSTROKE_SOFTER: f32 = 0.8;

/// Which way a strum crosses the strings: down them, low to high, or up, high
/// to low: "An upstrum generally produces a descending arpeggiated chord"
/// (<https://patents.google.com/patent/US7420114B1/en>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Down,
    Up,
}

/// `strings`, low to high, strummed `way` from `at`, their holds yet to be set.
pub(super) fn strum(at: f32, strings: &[u8], way: Way, vel: f32, beat_s: f32) -> Vec<Note> {
    let string = |(k, &midi): (usize, &u8), vel| Note {
        at: at + k as f32 * STRING_GAP * beat_s,
        midi,
        vel,
        dur: 0.0,
    };
    match way {
        Way::Down => (strings.iter().enumerate())
            .map(|s| string(s, vel))
            .collect(),
        Way::Up => (strings.iter().rev().enumerate())
            .map(|s| string(s, vel * UPSTROKE_SOFTER))
            .collect(),
    }
}

/// A comp's stroke after its chord's first, under that one's velocity: the
/// first says the chord, and an answer to the lead struck as hard stands over
/// the mix where the lead rests (opinion).
const ANSWER_SOFTER: f32 = 0.8;

/// A velocity of `spread` by a stroke's `lean`, -2 to 2: evenly from its softest
/// to its hardest, and `peak` over that.
fn leant(spread: Spread, peak: f32, lean: i8) -> f32 {
    let reach = spread.span / 2.0;
    let reach = if lean > 0 { reach + peak } else { reach };
    spread.base + spread.span / 2.0 + reach * f32::from(lean) / 2.0
}

/// What strikes a stroke. Each stroke draws from a stream of its own, so a
/// writer who mends one hears the others as they were.
#[derive(Clone, Copy)]
enum Hand {
    Lead = 1,
    Comp = 2,
    SecondComp = 3,
    Bass = 4,
    Kick = 5,
    Snare = 6,
    Hat = 7,
    /// The level a bar's drums share.
    Drummer = 8,
}

impl Hand {
    /// The stream it strikes `at` with, a 16th of the song or a bar of it, in
    /// the song seeded `seed`.
    fn stream(self, seed: u64, at: usize) -> NoiseStream {
        let hand = splitmix_draw(splitmix64(seed), self as u64);
        NoiseStream::new(splitmix_draw(hand, at as u64 + 1))
    }
}

impl Song {
    /// The song struck as `seed` draws each stroke's unevenness.
    pub(crate) fn perform(&self, seed: u64) -> Score {
        let beat_s = 60.0 / self.bpm;
        let drums = self.drums(seed, beat_s);
        Score {
            style: self.style,
            bpm: self.bpm,
            loop_bars: self.form.bars(),
            chords: self.held(beat_s),
            sparkle: self.lead(seed, beat_s),
            comps: Chair::ALL.map(|chair| Comp {
                instrument: self.comp_parts[chair as usize].instrument(),
                notes: self.comp(seed, chair, beat_s),
            }),
            bass: self.bass(seed, &drums, beat_s),
            drums,
            lead_instrument: self.lead_instrument,
            kit: self.kit,
            tonic_pc: self.key.tonic_pc,
        }
    }

    /// The pad's chords, those it has notes for.
    fn held(&self, beat_s: f32) -> Vec<HeldChord> {
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        (self.chords.iter())
            .filter(|chord| !chord.notes.is_empty())
            .map(|chord| HeldChord {
                at: chord.steps.start as f32 * sixteenth,
                dur: chord.steps.len() as f32 * sixteenth,
                notes: chord.notes.clone(),
            })
            .collect()
    }

    fn lead(&self, seed: u64, beat_s: f32) -> Vec<Note> {
        let lead = &self.style.writing.lead;
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        let sung = |stroke: &Stroke| {
            let rng = &mut Hand::Lead.stream(seed, stroke.step);
            let at = LEAD_LAG.after(swung(stroke.step, SWING_COMP, beat_s), rng);
            let vel = leant(lead.velocity, PEAK_ACCENT, stroke.lean) * HAND_ACCENT.draw(rng);
            let dur = (stroke.held).map_or(lead.dur, |held| held as f32 * sixteenth);
            let notes = stroke.notes.clone().into_iter();
            notes.map(move |midi| Note { at, midi, vel, dur })
        };
        self.lead.iter().flat_map(sung).collect()
    }

    fn comp(&self, seed: u64, chair: Chair, beat_s: f32) -> Vec<Note> {
        let (part, strokes) = (self.comp_parts[chair as usize], &self.comps[chair as usize]);
        let hand = match chair {
            Chair::First => Hand::Comp,
            Chair::Second => Hand::SecondComp,
        };
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        let mut out = Vec::new();
        for chord in &self.chords {
            let mut notes: Vec<Note> = Vec::new();
            // how long the song or the part holds each of them
            let mut holds: Vec<Option<f32>> = Vec::new();
            for stroke in strokes.iter().filter(|s| chord.steps.contains(&s.step)) {
                let rng = &mut hand.stream(seed, stroke.step);
                let at = COMP_LAG.after(swung(stroke.step, SWING_COMP, beat_s), rng);
                let first = stroke.step == chord.steps.start;
                let softer = if first { 1.0 } else { ANSWER_SOFTER };
                let vel = leant(part.velocity(), 0.0, stroke.lean) * softer;
                // an uneven hand strikes no harder than its voice was fitted at
                let vel = (vel * HAND_ACCENT.draw(rng)).min(part.velocity().hi());
                notes.extend(match (part, stroke.way) {
                    (_, Some(way)) => strum(at, &stroke.notes, way, vel, beat_s),
                    (CompPart::Guitar(_), None) => (stroke.notes.iter())
                        .map(|&midi| Note {
                            at,
                            midi,
                            vel,
                            dur: 0.0,
                        })
                        .collect(),
                    (CompPart::Keys(_) | CompPart::Piano(_), None) => {
                        rolled(rng, at, &stroke.notes, vel, 0.0)
                    }
                });
                let hold = stroke.held.map(|held| held as f32 * sixteenth);
                holds.resize(notes.len(), hold.or(part.dur()));
            }
            hold_until_restruck(&mut notes, chord.steps.end as f32 * sixteenth);
            for (note, hold) in notes.iter_mut().zip(holds) {
                note.dur = hold.unwrap_or(note.dur);
            }
            out.extend(notes);
        }
        out
    }

    /// The bass, each note with the kick on its 16th or else on the grid, until
    /// its next note, its chord's end or where it is written to.
    fn bass(&self, seed: u64, drums: &[Hit], beat_s: f32) -> Vec<Note> {
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        let kicks = kicks_by_step(drums, beat_s);
        let mut out: Vec<Note> = Vec::new();
        for chord in &self.chords {
            let end = chord.steps.end as f32 * sixteenth;
            for stroke in (self.bass.iter()).filter(|s| chord.steps.contains(&s.step)) {
                let rng = &mut Hand::Bass.stream(seed, stroke.step);
                let on =
                    (kicks.get(&stroke.step).copied()).unwrap_or(stroke.step as f32 * sixteenth);
                let at = self.style.writing.bass.lag.after(on, rng);
                let softer = if stroke.step.is_multiple_of(SIXTEENTHS_PER_BAR) {
                    0.0
                } else {
                    LATER_SOFTER
                };
                let vel = leant(DOWNBEAT_VELOCITY, 0.0, stroke.lean) - softer;
                let vel = (vel * HAND_ACCENT.draw(rng)).clamp(
                    DOWNBEAT_VELOCITY.base - LATER_SOFTER,
                    DOWNBEAT_VELOCITY.hi(),
                );
                if let Some(last) = out.last_mut() {
                    last.dur = last.dur.min(at - last.at);
                }
                let dur = (stroke.held).map_or(end - at, |held| held as f32 * sixteenth);
                out.extend(stroke.notes.iter().map(|&midi| Note { at, midi, vel, dur }));
            }
        }
        out
    }

    fn drums(&self, seed: u64, beat_s: f32) -> Vec<Hit> {
        let part = &self.style.writing.drums;
        (self.hits.iter())
            .map(|&(step, kind)| {
                let (bar, slot) = (step / SIXTEENTHS_PER_BAR, step % SIXTEENTHS_PER_BAR);
                let hand = match kind {
                    DrumKind::Kick => Hand::Kick,
                    DrumKind::Snare => Hand::Snare,
                    DrumKind::Hat | DrumKind::OpenHat => Hand::Hat,
                };
                let bar_at = bar as f32 * BEATS_PER_BAR * beat_s;
                let wobble = WOBBLE.draw(&mut Hand::Drummer.stream(seed, bar));
                let rng = &mut hand.stream(seed, step);
                part.strike(rng, &self.touch, kind, slot, (bar_at, wobble), beat_s)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::song::tests::{SONG, read};
    use super::super::{ROLL, ROLLED_SOFTER, assert_golden, held_until_restruck};
    use super::*;
    use crate::compose::tests::words;

    const SEEDS: std::ops::Range<u64> = 0..16;
    const SLACK_S: f32 = 1e-4;

    /// A performance of the test song, and its sixteenth in seconds.
    fn played(seed: u64) -> (Song, Score, f32) {
        let song = read(SONG);
        let score = song.perform(seed);
        let sixteenth = score.beat_s() * SIXTEENTH_BEATS;
        (song, score, sixteenth)
    }

    /// Whether `at` is `lag` after `from`.
    fn lags(at: f32, from: f32, lag: Spread) -> bool {
        (lag.base - SLACK_S..=lag.hi() + SLACK_S).contains(&(at - from))
    }

    /// The song [`SONG`] is with its lead, comp and bass bars those of `bars`
    /// alone.
    fn with_bars(bars: &str) -> Song {
        let kept = (SONG.lines()).filter(|line| {
            let part = line.split([' ']).next().unwrap_or_default();
            !(["lead", "comp", "comp2", "bass"].contains(&part) && line.contains([':', '=']))
        });
        read(&(kept.chain(bars.lines()).collect::<Vec<_>>()).join("\n"))
    }

    #[test]
    fn the_pad_holds_each_chord_it_has_notes_for() {
        let (song, score, sixteenth) = played(0);
        let voiced = song.chords.iter().filter(|chord| !chord.notes.is_empty());
        let held: Vec<HeldChord> = voiced
            .map(|chord| HeldChord {
                at: chord.steps.start as f32 * sixteenth,
                dur: chord.steps.len() as f32 * sixteenth,
                notes: chord.notes.clone(),
            })
            .collect();
        assert_eq!(score.chords, held);
        assert_eq!(held.len(), song.chords.len() - 1);
    }

    #[test]
    fn a_lead_note_lands_behind_the_comps_swing() {
        for seed in SEEDS {
            let (song, score, sixteenth) = played(seed);
            assert_eq!(score.sparkle.len(), song.lead.len());
            for (stroke, note) in song.lead.iter().zip(&score.sparkle) {
                let on = swung(stroke.step, SWING_COMP, score.beat_s());
                assert!(lags(note.at, on, LEAD_LAG), "{stroke:?}: {note:?}");
                assert_eq!([note.midi], stroke.notes[..]);
                let held = stroke.held.map(|held| held as f32 * sixteenth);
                assert_eq!(note.dur, held.unwrap_or(song.style.writing.lead.dur));
            }
        }
    }

    #[test]
    fn a_strum_crosses_the_strings_and_a_pluck_takes_them_at_once() {
        let song =
            with_bars("lead 3: 0 C5\ncomp 1: 0> E3 A3 | 4< E3 A3 | 8 E3 A3\ncomp2 2: 0 E3\n");
        for seed in SEEDS {
            let score = song.perform(seed);
            let gap = STRING_GAP * score.beat_s();
            let [down, up, pluck] =
                [0, 2, 4].map(|i| [score.comps[0].notes[i], score.comps[0].notes[i + 1]]);
            assert_eq!(down.map(|n| n.midi), [52, 57]);
            assert_eq!(up.map(|n| n.midi), [57, 52]);
            for [first, second] in [down, up] {
                assert!((second.at - first.at - gap).abs() < SLACK_S);
                assert_eq!(second.vel, first.vel);
            }
            assert_eq!(pluck[0].at, pluck[1].at);
            assert!(up[0].vel < pluck[0].vel);
        }
    }

    #[test]
    fn keys_roll_a_chord_from_the_bottom() {
        let song = with_bars("lead 3: 0 C5\ncomp 1: 0 E3\ncomp2 2: 0 E3 G#3 B3\n");
        for seed in SEEDS {
            let score = song.perform(seed);
            let notes = &score.comps[1].notes;
            let on = SIXTEENTHS_PER_BAR as f32 * score.beat_s() * SIXTEENTH_BEATS;
            assert!(lags(notes[0].at, on, COMP_LAG));
            assert_eq!(
                notes.iter().map(|n| n.midi).collect::<Vec<_>>(),
                [52, 56, 59]
            );
            for pair in notes.windows(2) {
                assert!(lags(pair[1].at, pair[0].at, ROLL));
                assert!(pair[1].vel <= notes[0].vel * ROLLED_SOFTER);
            }
        }
    }

    #[test]
    fn a_comps_note_rings_as_written_or_to_its_chords_end() {
        let song = with_bars(
            "lead 3: 0 C5\ncomp 1: 0 F#3 A3 | 4 F#3 | 6:1 B3 | 10 D3\ncomp2 2: 0 E3 G#3 | 8 E3\n",
        );
        let score = song.perform(0);
        let sixteenth = score.beat_s() * SIXTEENTH_BEATS;
        let [first, second] = &score.comps;
        let half = 8.0 * sixteenth;
        let notes = [first.notes[0], first.notes[1], first.notes[2]];
        assert!(held_until_restruck(&notes, half), "{notes:?}");
        assert_eq!(first.notes[3].dur, sixteenth);
        assert!(held_until_restruck(&first.notes[4..], 2.0 * half));
        assert!(held_until_restruck(&second.notes, 4.0 * half));
    }

    /// An electric piano's notes are held as long as its part's, whose voice
    /// fades by then.
    #[test]
    fn an_eps_note_is_held_as_its_parts() {
        let text = SONG.replace("comp2 piano", "comp2 ep");
        let (song, score) = (read(&text), read(&text).perform(0));
        let CompPart::Keys(keys) = song.comp_parts[1] else {
            panic!("an ep plays a keys part");
        };
        let open = score.comps[1].notes.iter().filter(|n| n.dur == keys.dur);
        assert!(open.count() > 0);
    }

    /// The bass lands with the kick it is written on, however that swings and
    /// lags, and else on the grid; it stops for its next note, its chord's end
    /// or where it is written to.
    #[test]
    fn a_bass_note_follows_its_kick_and_stops_for_the_next() {
        let song = with_bars(
            "lead 3: 0 C5\ncomp 1: 0 E3\ncomp2 2: 0 E3\nbass 3: 0 F#1 | 3 F#1 | 8:2 D2\nbass 4: 7 E1\n",
        );
        for seed in SEEDS {
            let score = song.perform(seed);
            let sixteenth = score.beat_s() * SIXTEENTH_BEATS;
            let kicks = kicks_by_step(&score.drums, score.beat_s());
            let ons = [kicks[&32], 35.0 * sixteenth, 40.0 * sixteenth, kicks[&55]];
            for (note, on) in score.bass.iter().zip(ons) {
                assert!(lags(note.at, on, song.style.writing.bass.lag), "{note:?}");
            }
            let ends: Vec<f32> = score.bass.iter().map(|n| n.at + n.dur).collect();
            let [first, second, third, fourth] = score.bass[..] else {
                panic!("four notes: {:?}", score.bass);
            };
            assert!((ends[0] - second.at).abs() < SLACK_S);
            assert!((ends[1] - 40.0 * sixteenth).abs() < SLACK_S);
            assert!((third.dur - 2.0 * sixteenth).abs() < SLACK_S);
            assert!((ends[3] - 64.0 * sixteenth).abs() < SLACK_S);
            assert!(first.vel > second.vel && first.vel > fourth.vel);
        }
    }

    #[test]
    fn a_stroke_leans_from_its_parts_softest_to_its_hardest() {
        let spread = Spread::between(0.4, 0.8);
        let leans = [-2, -1, 0, 1, 2].map(|lean| leant(spread, 0.0, lean));
        for (got, want) in leans.into_iter().zip([0.4, 0.5, 0.6, 0.7, 0.8]) {
            assert!((got - want).abs() < 1e-6, "{leans:?}");
        }
        let lifted = [-2, 0, 2].map(|lean| leant(spread, 0.1, lean));
        for (got, want) in lifted.into_iter().zip([0.4, 0.6, 0.9]) {
            assert!((got - want).abs() < 1e-6, "{lifted:?}");
        }
    }

    /// Marked alike, a comp's stroke on its chord's first 16th is the harder.
    #[test]
    fn a_comps_answer_is_softer_than_its_chord() {
        let song = with_bars("lead 3: 0 C5\ncomp 2: 0 E3 | 4 E3\ncomp2 3: 0 E3\n");
        let sums = SEEDS.fold([0.0; 2], |sums, seed| {
            let notes = song.perform(seed).comps[0].notes.clone();
            [sums[0] + notes[0].vel, sums[1] + notes[1].vel]
        });
        let ratio = sums[1] / sums[0];
        assert!((ratio - ANSWER_SOFTER).abs() < 0.05, "{ratio}");
    }

    #[test]
    fn the_drums_strike_what_is_written_and_nothing_else() {
        for seed in SEEDS {
            let (song, score, _) = played(seed);
            let kinds = |kind| {
                score
                    .drums
                    .iter()
                    .filter(move |hit| hit.kind == kind)
                    .count()
            };
            // bars 3 to 10: eighths and sixteenths in turn, one hat opening
            assert_eq!(kinds(DrumKind::Hat), 4 * (8 + 16) - 1);
            assert_eq!(kinds(DrumKind::OpenHat), 1);
            assert_eq!(kinds(DrumKind::Snare), 8 * 2);
            assert_eq!(kinds(DrumKind::Kick), 4 * (2 + 3));
            let steps: Vec<usize> = (song.hits.iter())
                .filter(|(_, kind)| *kind == DrumKind::Kick)
                .map(|&(step, _)| step)
                .collect();
            let struck = kicks_by_step(&score.drums, score.beat_s());
            assert_eq!(struck.into_keys().collect::<Vec<_>>(), steps);
        }
    }

    /// A mended stroke leaves every other as it was, its draws its own.
    #[test]
    fn mending_a_stroke_moves_no_other() {
        let mended = [
            ("13 Cb5", "13 D5"),
            ("lead 4: 2--:4 A4", "lead 4: 2--:4 A4 | 9 B4"),
            ("snare 3: 4 12", "snare 3: 4 11 12"),
        ];
        let text = (mended.iter()).fold(SONG.to_string(), |text, (from, to)| {
            assert_eq!(text.matches(from).count(), 1, "{from:?}");
            text.replace(from, to)
        });
        let (before, after) = (read(SONG).perform(3), read(&text).perform(3));
        // bars 3 and 7 sing the mended note, and bars 4 and 8 one more
        let kept = (before.sparkle.iter()).filter(|note| after.sparkle.contains(note));
        assert_eq!(kept.count(), before.sparkle.len() - 2);
        assert_eq!(after.sparkle.len(), before.sparkle.len() + 2);
        assert!(before.drums.iter().all(|hit| after.drums.contains(hit)));
        assert_eq!((before.comps, before.bass), (after.comps, after.bass));
    }

    #[test]
    fn a_performance_is_its_seeds() {
        let song = read(SONG);
        assert_eq!(song.perform(1), song.perform(1));
        assert_ne!(song.perform(1).sparkle, song.perform(2).sparkle);
    }

    /// The one performance pinned: a change to the hands moves it.
    #[test]
    fn the_test_song_is_struck_as_it_was() {
        assert_golden(words(&read(SONG).perform(0)), PERFORMED_GOLDEN);
    }

    const PERFORMED_GOLDEN: u64 = 0x52dc_a818_1bea_e26b;
}
