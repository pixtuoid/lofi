//! The hands a written song is struck with: where in time each stroke lands,
//! how hard, and how long it rings. The song says what is struck; nothing here
//! chooses a note.

use super::bass::{STRONG_VELOCITY, WEAK_VELOCITY};
use super::song::{
    Ends, Hold, MOST_LEAN, Way, WrittenHit, WrittenPart, WrittenSong, WrittenStroke,
};
use super::{
    BEATS_PER_BAR, COMP_LAG, Chair, Comp, CompStyle, DrumKind, HAND_ACCENT, HeldChord, Hit,
    LEAD_LAG, Note, SIXTEENTHS_PER_BAR, Score, Spread, Swing,
};
use crate::dsp::{NoiseStream, splitmix_draw, splitmix64};

/// How far over its velocity's hardest a lead's hardest mark is struck.
const PEAK_ACCENT: f32 = 0.06;

/// A velocity of `spread` by a stroke's `lean`: from its middle, evenly down to
/// its softest, and evenly up to `peak` over its hardest.
fn leant(spread: Spread, peak: f32, lean: i8) -> f32 {
    let reach = spread.span / 2.0;
    let reach = if lean > 0 { reach + peak } else { reach };
    spread.base + spread.span / 2.0 + reach * f32::from(lean) / f32::from(MOST_LEAN)
}

/// `notes` struck at once `at`, their holds yet to be set.
fn together(at: f32, notes: &[u8], vel: f32) -> Vec<Note> {
    let note = |&midi| Note {
        at,
        midi,
        vel,
        dur: 0.0,
    };
    notes.iter().map(note).collect()
}

/// The share of a strum's period between one string and the next: "2.2% of
/// the total period" (<https://patents.google.com/patent/US7420114B1/en>),
/// its period a down and an up stroke, here a beat.
const STRING_GAP: f32 = 0.022;

/// An upstroke's velocity under a downstroke's: the strum's downstrokes fall
/// on the beat (opinion).
const UPSTROKE_SOFTER: f32 = 0.8;

/// `strings`, low to high, strummed `way` from `at`, their holds yet to be set.
fn strum(at: f32, strings: &[u8], way: Way, vel: f32, beat_s: f32) -> Vec<Note> {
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

/// A rolled voice's softer velocity.
const ROLLED_SOFTER: f32 = 0.9;

/// `keys`, low to high, struck from `at`, their holds yet to be set: each
/// `roll` after the one under it, and softer than the lowest, as a hand rolls a
/// chord a sequencer stamps.
fn rolled(rng: &mut NoiseStream, at: f32, keys: &[u8], vel: f32, roll: Spread) -> Vec<Note> {
    let mut at = at;
    (keys.iter().enumerate())
        .map(|(k, &midi)| {
            if k > 0 {
                at = roll.after(at, rng);
            }
            Note {
                at,
                midi,
                vel: if k > 0 { vel * ROLLED_SOFTER } else { vel },
                dur: 0.0,
            }
        })
        .collect()
}

/// What strikes a stroke. Each 16th a hand strikes draws from a stream of its
/// own, so strokes written on one land together, and a writer who mends one
/// redraws no other's. These keys never change: a song is judged as they strike
/// it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Hand {
    Lead = 1,
    Comp = 2,
    SecondComp = 3,
    Bass = 4,
    Kick = 5,
    Snare = 6,
    Hat = 7,
    /// The level a bar's drums share.
    Drummer = 8,
    Shaker = 9,
    Clap = 10,
    CrossStick = 11,
}

impl Hand {
    /// The one that plays `drum`.
    pub(super) fn of(drum: DrumKind) -> Self {
        match drum {
            DrumKind::Kick => Self::Kick,
            DrumKind::Snare => Self::Snare,
            DrumKind::Hat | DrumKind::OpenHat => Self::Hat,
            DrumKind::Shaker => Self::Shaker,
            DrumKind::Clap => Self::Clap,
            DrumKind::CrossStick => Self::CrossStick,
        }
    }

    /// The stream it strikes `at` with, a 16th of the song or a bar of it, in
    /// the song seeded `seed`.
    fn stream(self, seed: u64, at: usize) -> NoiseStream {
        let hand = splitmix_draw(splitmix64(seed), self as u64);
        NoiseStream::new(splitmix_draw(hand, at as u64 + 1))
    }
}

impl CompStyle {
    /// How far past its 16th `midi`, a note of a comp's `stroke`, may start in
    /// `swing` where its style's chords `roll`, as [`WrittenSong::comp`] strikes it.
    pub(super) fn late_s(
        self,
        stroke: &WrittenStroke,
        midi: u8,
        swing: Swing,
        roll: Spread,
        beat_s: f32,
    ) -> Spread {
        let gap = match stroke.way {
            Some(_) => Spread::only(STRING_GAP * beat_s),
            None if self.instrument.strums() => Spread::only(0.0),
            None => roll,
        };
        let struck_before = |&&other: &&u8| match stroke.way {
            Some(Way::Up) => other > midi,
            Some(Way::Down) | None => other < midi,
        };
        let gaps = stroke.notes.iter().filter(struck_before).count() as f32;
        Spread {
            base: swing.late_s(stroke.step, beat_s) + COMP_LAG.base + gaps * gap.base,
            span: COMP_LAG.span + gaps * gap.span,
        }
    }
}

impl WrittenSong {
    /// The song struck, as unevenly as `seed` draws.
    pub(crate) fn strike(&self, seed: u64) -> Score {
        let beat_s = self.beat_s();
        let drums = self.drums(seed, beat_s);
        Score {
            style: self.style,
            bpm: self.bpm,
            bars: self.form.bars(),
            chords: self.held(beat_s),
            sparkle: self.lead(seed, beat_s),
            comps: Chair::ALL.map(|chair| Comp {
                instrument: self.comp_styles[chair as usize].instrument,
                notes: self.comp(seed, chair, beat_s),
            }),
            bass: self.bass(seed, &drums, beat_s),
            drums,
            lead_instrument: self.lead_instrument,
            kit: self.kit,
        }
    }

    /// The pad's chords, those it has notes for.
    fn held(&self, beat_s: f32) -> Vec<HeldChord> {
        (self.chords.iter())
            .filter(|chord| !chord.notes.is_empty())
            .map(|chord| HeldChord::over(&chord.steps, chord.notes.clone(), beat_s))
            .collect()
    }

    /// The lead's and the comps' swing.
    pub(super) fn comp_swing(&self) -> Swing {
        self.style.playing.comp_swing.within(self.touch.swing)
    }

    /// `struck`, `part`'s notes in the order struck and the stroke each is of, held
    /// until each ends.
    fn ring(&self, part: WrittenPart, struck: &[(&WrittenStroke, Note)]) -> Vec<Note> {
        let sixteenth = self.sixteenth_s();
        (struck.iter().enumerate())
            .map(|(i, &(stroke, note))| {
                let Ends { hold, cut } = self.ends(part, stroke, note.midi);
                let hold = match hold {
                    Hold::Written(steps) => steps as f32 * sixteenth,
                    Hold::Rings(seconds) => seconds,
                    Hold::Chord(end) => end as f32 * sixteenth - note.at,
                };
                let next = cut.and_then(|(by, midi)| {
                    let mut later = struck[i + 1..].iter();
                    later.find(|(stroke, next)| (stroke.step, next.midi) == (by.step, midi))
                });
                let dur = next.map_or(hold, |(_, next)| hold.min(next.at - note.at));
                Note { dur, ..note }
            })
            .collect()
    }

    fn lead(&self, seed: u64, beat_s: f32) -> Vec<Note> {
        let lead = &self.style.playing.lead;
        let mut struck: Vec<(&WrittenStroke, Note)> = Vec::new();
        for stroke in &self.lead {
            let rng = &mut Hand::Lead.stream(seed, stroke.step);
            let at = LEAD_LAG.after(self.comp_swing().at(stroke.step, beat_s), rng);
            let vel = leant(lead.velocity, PEAK_ACCENT, stroke.lean) * HAND_ACCENT.draw(rng);
            let notes = together(at, &stroke.notes, vel);
            struck.extend(notes.into_iter().map(|note| (stroke, note)));
        }
        self.ring(WrittenPart::Lead, &struck)
    }

    fn comp(&self, seed: u64, chair: Chair, beat_s: f32) -> Vec<Note> {
        let comp_style = self.comp_styles[chair as usize];
        let written = WrittenPart::comp(chair);
        let hand = match chair {
            Chair::First => Hand::Comp,
            Chair::Second => Hand::SecondComp,
        };
        let answer_gain = self.style.playing.comp_answer_gain;
        let mut struck: Vec<(&WrittenStroke, Note)> = Vec::new();
        for stroke in self.strokes(written) {
            let rng = &mut hand.stream(seed, stroke.step);
            let at = COMP_LAG.after(self.comp_swing().at(stroke.step, beat_s), rng);
            let mut chords = self.chords.iter();
            let first = chords.any(|chord| chord.steps.start == stroke.step);
            let softer = if first { 1.0 } else { answer_gain };
            let vel = leant(comp_style.velocity, 0.0, stroke.lean) * softer;
            // an uneven hand strikes no harder than its voice was fitted at
            let vel = (vel * HAND_ACCENT.draw(rng)).min(comp_style.velocity.hi());
            let notes = match stroke.way {
                Some(way) => strum(at, &stroke.notes, way, vel, beat_s),
                None if comp_style.instrument.strums() => together(at, &stroke.notes, vel),
                None => rolled(rng, at, &stroke.notes, vel, self.style.playing.roll),
            };
            struck.extend(notes.into_iter().map(|note| (stroke, note)));
        }
        self.ring(written, &struck)
    }

    /// The bass under `drums`, a hit for each of the song's.
    fn bass(&self, seed: u64, drums: &[Hit], beat_s: f32) -> Vec<Note> {
        let bass = &self.style.playing.bass;
        let kicks = (self.hits.iter().zip(drums))
            .filter(|(written, _)| written.drum == DrumKind::Kick)
            .map(|(written, hit)| (written.step, hit.at))
            .collect();
        let mut struck: Vec<(&WrittenStroke, Note)> = Vec::new();
        for stroke in &self.bass {
            let rng = &mut Hand::Bass.stream(seed, stroke.step);
            let at = bass.onset(rng, stroke.step, &kicks, self.touch.swing, beat_s);
            let velocity = bass.velocity(stroke.step);
            let vel = leant(velocity, 0.0, stroke.lean) * HAND_ACCENT.draw(rng);
            // an uneven hand strikes no harder or softer than the bass does
            let vel = vel.clamp(WEAK_VELOCITY.base, STRONG_VELOCITY.hi());
            let notes = together(at, &stroke.notes, vel);
            struck.extend(notes.into_iter().map(|note| (stroke, note)));
        }
        self.ring(WrittenPart::Bass, &struck)
    }

    fn drums(&self, seed: u64, beat_s: f32) -> Vec<Hit> {
        let drum_style = &self.style.playing.drums;
        (self.hits.iter())
            .map(|&WrittenHit { step, drum, lean }| {
                let (bar, slot) = (step / SIXTEENTHS_PER_BAR, step % SIXTEENTHS_PER_BAR);
                let bar_at = bar as f32 * BEATS_PER_BAR * beat_s;
                let wobble =
                    (drum_style.looseness.wobble).draw(&mut Hand::Drummer.stream(seed, bar));
                let rng = &mut Hand::of(drum).stream(seed, step);
                let hit = drum_style.strike(rng, &self.touch, drum, slot, (bar_at, wobble), beat_s);
                Hit {
                    gain: hit.gain * drum_style.lean_gain(lean),
                    ..hit
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::super::song::tests::{SONG, read, with_bars};
    use super::super::{DrumStyle, Looseness, Playing, SIXTEENTH_BEATS, assert_golden};
    use super::*;
    use crate::compose::Instrument;
    use crate::compose::tests::words;
    use crate::style::{ALL_SWING, SLOW_ROLL, Style};

    const SEEDS: std::ops::Range<u64> = 0..16;
    const SLACK_S: f32 = 1e-4;

    /// The test song and its score, and a sixteenth of it in seconds.
    fn played(seed: u64) -> (WrittenSong, Score, f32) {
        let song = read(SONG);
        let score = song.strike(seed);
        let sixteenth = score.beat_s() * SIXTEENTH_BEATS;
        (song, score, sixteenth)
    }

    /// Whether each of a chord's `notes`, in the order struck, sounds until its
    /// pitch is struck again or the chord ends at `end`.
    fn held_until_restruck(notes: &[Note], end: f32) -> bool {
        (notes.iter().enumerate()).all(|(i, n)| {
            let next = notes[i + 1..].iter().find(|m| m.midi == n.midi);
            let until = next.map_or(end, |m| m.at);
            n.dur > 0.0 && (n.at + n.dur - until).abs() < SLACK_S
        })
    }

    /// Whether `at` is `lag` after `from`.
    fn lags(at: f32, from: f32, lag: Spread) -> bool {
        (lag.base - SLACK_S..=lag.hi() + SLACK_S).contains(&(at - from))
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
                let on = song.comp_swing().at(stroke.step, score.beat_s());
                assert!(lags(note.at, on, LEAD_LAG), "{stroke:?}: {note:?}");
                assert_eq!([note.midi], stroke.notes[..]);
                let held = stroke.held.map(|held| held as f32 * sixteenth);
                assert_eq!(note.dur, held.unwrap_or(song.style.playing.lead.dur));
            }
        }
    }

    #[test]
    fn a_strum_crosses_the_strings_and_a_pluck_takes_them_at_once() {
        let song =
            with_bars("lead 3: 0 C5\ncomp 1: 0> E3 A3 | 4< E3 A3 | 8 E3 A3\ncomp2 2: 0 E3\n");
        for seed in SEEDS {
            let score = song.strike(seed);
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
        let mut song = with_bars("lead 3: 0 C5\ncomp 1: 0 E3\ncomp2 2: 0 E3 G#3 B3\n");
        song.style = &SLOW_ROLL;
        for seed in SEEDS {
            let score = song.strike(seed);
            let notes = &score.comps[1].notes;
            let on = SIXTEENTHS_PER_BAR as f32 * score.beat_s() * SIXTEENTH_BEATS;
            assert!(lags(notes[0].at, on, COMP_LAG));
            assert_eq!(
                notes.iter().map(|n| n.midi).collect::<Vec<_>>(),
                [52, 56, 59]
            );
            for pair in notes.windows(2) {
                assert!(lags(pair[1].at, pair[0].at, SLOW_ROLL.playing.roll));
                assert!(pair[1].vel <= notes[0].vel * ROLLED_SOFTER);
            }
        }
    }

    /// A comp has no floor: its answers may fall under its velocity's softest.
    #[test]
    fn a_comp_is_struck_no_harder_than_its_velocity_and_a_bass_no_softer_either() {
        let song =
            with_bars("lead 3: 0 C5\ncomp 1: 0++ E3\ncomp2 2: 0 E3\nbass 3: 0++ F#1 | 7-- F#1\n");
        let hardest = [
            song.comp_styles[0].velocity.hi(),
            STRONG_VELOCITY.hi(),
            -WEAK_VELOCITY.base,
        ];
        let mut reached = [f32::MIN; 3];
        for seed in SEEDS {
            let score = song.strike(seed);
            let comp = score.comps[0].notes[0].vel;
            let struck = [comp, score.bass[0].vel, -score.bass[1].vel];
            for (reached, vel) in reached.iter_mut().zip(struck) {
                *reached = reached.max(vel);
            }
        }
        assert_eq!(reached, hardest);
    }

    #[test]
    fn a_comps_note_rings_as_written_or_to_its_chords_end() {
        let song = with_bars(
            "lead 3: 0 C5\ncomp 1: 0 F#3 A3 | 4 F#3 | 6:1 B3 | 10 D3\ncomp2 2: 0 E3 G#3 | 8 E3\n",
        );
        let score = song.strike(0);
        let sixteenth = score.beat_s() * SIXTEENTH_BEATS;
        let [first, second] = &score.comps;
        let half = 8.0 * sixteenth;
        let notes = [first.notes[0], first.notes[1], first.notes[2]];
        assert!(held_until_restruck(&notes, half), "{notes:?}");
        assert_eq!(first.notes[3].dur, sixteenth);
        assert!(held_until_restruck(&first.notes[4..], 2.0 * half));
        assert!(held_until_restruck(&second.notes, 4.0 * half));
    }

    #[test]
    fn an_eps_note_is_held_for_its_dur() {
        let text = SONG.replace("comp2 piano", "comp2 ep");
        let (song, score) = (read(&text), read(&text).strike(0));
        let dur = song.comp_styles[1].dur.expect("an ep holds its notes");
        let open = score.comps[1].notes.iter().filter(|n| n.dur == dur);
        assert!(open.count() > 0);
    }

    #[test]
    fn a_blown_note_is_cut_by_the_next() {
        let mut song = with_bars("lead 3: 0 C5 | 2:3 D5 | 4 C5\nlead 4: 4 D5\n");
        song.lead_instrument = Instrument::Saxophone;
        for seed in SEEDS {
            let score = song.strike(seed);
            let [first, second, third, last] = score.sparkle[..] else {
                panic!("{:?}", score.sparkle);
            };
            let rings = song.style.playing.lead.dur;
            assert!(last.at - third.at > rings);
            for (note, dur) in [
                (first, second.at - first.at),
                (second, third.at - second.at),
                (third, rings),
                (last, rings),
            ] {
                assert!((note.dur - dur).abs() < SLACK_S, "{note:?}, for {dur} s");
            }
        }
    }

    /// When `score`, struck from `song`, sounds the kick written on the 16th `step`.
    fn kick_at(song: &WrittenSong, score: &Score, step: usize) -> f32 {
        let mut hits = song.hits.iter().zip(&score.drums);
        let kick = hits.find(|(hit, _)| (hit.step, hit.drum) == (step, DrumKind::Kick));
        kick.expect("a kick is written there").1.at
    }

    /// Each on a 16th its song swings, and the bass on one its kick strikes too.
    #[test]
    fn the_lead_the_comps_and_the_bass_swing_with_a_song_where_its_style_says() {
        let mut song =
            with_bars("lead 3: 2 C5\ncomp 1: 2 E3\ncomp2 2: 2 E3\nbass 3: 2 F#1 | 10 D2\n");
        song.style = &ALL_SWING;
        song.touch.swing = Swing::Eighths(0.64);
        for seed in SEEDS {
            let score = song.strike(seed);
            let on = |bar: usize, step| {
                let bar_at = (bar - 1) as f32 * BEATS_PER_BAR * score.beat_s();
                bar_at + song.touch.swing.at(step, score.beat_s())
            };
            let bass_lag = ALL_SWING.playing.bass.lag;
            let [first, second] = &score.comps;
            for (note, on, lag) in [
                (score.sparkle[0], on(3, 2), LEAD_LAG),
                (first.notes[0], on(1, 2), COMP_LAG),
                (second.notes[0], on(2, 2), COMP_LAG),
                (score.bass[0], on(3, 2), bass_lag),
                (score.bass[1], kick_at(&song, &score, 42), bass_lag),
            ] {
                assert!(lags(note.at, on, lag), "seed {seed}: {note:?}, not by {on}");
            }
        }
    }

    #[test]
    fn a_written_kit_strays_as_far_as_its_styles_record_says() {
        static MACHINE: Style = Style {
            name: "machine",
            draft: None,
            playing: Playing {
                drums: DrumStyle {
                    looseness: Looseness {
                        kick_s: Spread::only(0.0),
                        snare_s: Spread::only(0.0),
                        hat_s: Spread::only(0.0),
                        wobble: Spread::only(1.0),
                        accent: Spread::only(1.0),
                    },
                    ..ALL_SWING.playing.drums
                },
                ..ALL_SWING.playing
            },
            ..ALL_SWING
        };
        let mut song = read(SONG);
        song.style = &MACHINE;
        for seed in SEEDS {
            let score = song.strike(seed);
            let mut gains = BTreeMap::new();
            for (&WrittenHit { step, lean, .. }, hit) in song.hits.iter().zip(&score.drums) {
                let (bar, step) = (step / SIXTEENTHS_PER_BAR, step % SIXTEENTHS_PER_BAR);
                let lag = match hit.kind {
                    DrumKind::Kick => song.touch.kick_lag,
                    _ => 0.0,
                };
                let swung = song.touch.swing.at(step, score.beat_s());
                let slot = bar as f32 * score.bar_s() + swung + lag;
                assert!((hit.at - slot).abs() < SLACK_S, "{hit:?}, not at {slot}");
                // as loud as its like in every bar that marks it alike
                let first = *gains
                    .entry((hit.kind as usize, step, lean))
                    .or_insert(hit.gain);
                assert_eq!(hit.gain, first, "bar {bar}, 16th {step}");
            }
        }
    }

    /// The bass lands with the kick it is written on, however that swings and
    /// lags, and else where its own swing puts it; it stops for its next note,
    /// its chord's end or where it is written to.
    #[test]
    fn a_bass_note_follows_its_kick_and_stops_for_the_next() {
        let song = with_bars(
            "lead 3: 0 C5\ncomp 1: 0 E3\ncomp2 2: 0 E3\nbass 3: 0 F#1 | 3 F#1 | 8:2 D2\nbass 4: 3:9 E1 | 7 E1\n",
        );
        for seed in SEEDS {
            let score = song.strike(seed);
            let sixteenth = score.beat_s() * SIXTEENTH_BEATS;
            let kick = |step| kick_at(&song, &score, step);
            let grid = |step: f32| step * sixteenth;
            let ons = [kick(32), grid(35.0), grid(40.0), grid(51.0), kick(55)];
            for (note, on) in score.bass.iter().zip(ons) {
                assert!(lags(note.at, on, song.style.playing.bass.lag), "{note:?}");
            }
            let ends: Vec<f32> = score.bass.iter().map(|n| n.at + n.dur).collect();
            let [first, second, third, _, last] = score.bass[..] else {
                panic!("five notes: {:?}", score.bass);
            };
            assert!((ends[0] - second.at).abs() < SLACK_S);
            assert!((ends[1] - grid(40.0)).abs() < SLACK_S);
            assert!((third.dur - 2.0 * sixteenth).abs() < SLACK_S);
            // written past the next, and cut by it
            assert!((ends[3] - last.at).abs() < SLACK_S);
            assert!((ends[4] - grid(64.0)).abs() < SLACK_S);
            assert!(first.vel > second.vel && first.vel > last.vel);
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

    /// Marked alike, a comp's stroke on its chord's first 16th is the harder, by
    /// what its style says.
    #[test]
    fn a_comps_answer_is_as_soft_as_its_style_says() {
        static HALF_AS_HARD: Style = Style {
            playing: Playing {
                comp_answer_gain: 0.5,
                ..ALL_SWING.playing
            },
            draft: None,
            ..ALL_SWING
        };
        // a chord that starts inside its bar, so the bar's first 16th can't pass for the chord's
        let mut song = with_bars("lead 3: 0 C5\ncomp 1: 8 E3 | 12 E3\ncomp2 3: 0 E3\n");
        for style in [&ALL_SWING, &HALF_AS_HARD] {
            song.style = style;
            let sums = SEEDS.fold([0.0; 2], |sums, seed| {
                let notes = song.strike(seed).comps[0].notes.clone();
                [sums[0] + notes[0].vel, sums[1] + notes[1].vel]
            });
            let ratio = sums[1] / sums[0];
            let answer_gain = style.playing.comp_answer_gain;
            assert!(
                (ratio - answer_gain).abs() < 0.05,
                "{ratio}, for {answer_gain}"
            );
        }
    }

    #[test]
    fn the_drums_strike_what_is_written_and_nothing_else() {
        for seed in SEEDS {
            let (song, score, sixteenth) = played(seed);
            let kinds = |kind| {
                score
                    .drums
                    .iter()
                    .filter(move |hit| hit.kind == kind)
                    .count()
            };
            // bars 3 to 10: eighths and all but one sixteenth in turn
            assert_eq!(kinds(DrumKind::Hat), 4 * (8 + 15));
            assert_eq!(kinds(DrumKind::OpenHat), 1);
            assert_eq!(kinds(DrumKind::Snare), 8 * 2);
            assert_eq!(kinds(DrumKind::Kick), 4 * (2 + 3));
            assert_eq!(kinds(DrumKind::Shaker), 4);
            assert_eq!(kinds(DrumKind::Clap), 2);
            assert_eq!(kinds(DrumKind::CrossStick), 1);
            assert_eq!(score.drums.len(), song.hits.len());
            for (written, hit) in song.hits.iter().zip(&score.drums) {
                assert_eq!(hit.kind, written.drum);
                let off = hit.at - written.step as f32 * sixteenth;
                assert!(
                    off.abs() < sixteenth,
                    "{:?} on {}: {off} s off",
                    written.drum,
                    written.step
                );
            }
        }
    }

    /// All of a bar's drums share its wobble.
    #[test]
    fn a_bars_drums_share_the_drummers_level() {
        const ROUNDING: f32 = 1e-4;
        let song = SONG.replace(
            "shaker 5: 2 6 10 14\nclap 6: 4 12\nstick 6: 7\n",
            "shaker 3: 2 6 10 14\nshaker 4-10 = 3\nclap 3: 4 12\nclap 4-10 = 3\n\
             stick 3: 4 12\nstick 4-10 = 3\n",
        );
        let song = read(&song);
        let mut wobbling = 0;
        for seed in SEEDS {
            let score = song.strike(seed);
            // how far accents alone set two hits apart, and two read over two others
            let accent = song.style.playing.drums.looseness.accent;
            let accent = accent.hi() / accent.base + ROUNDING;
            let accents = accent * accent;
            let struck = |bar: usize| {
                (song.hits.iter().zip(&score.drums))
                    .filter(move |(written, _)| written.step / SIXTEENTHS_PER_BAR == bar)
                    .map(|(written, hit)| {
                        let place = (written.drum, written.step % SIXTEENTHS_PER_BAR);
                        (place, hit.gain)
                    })
            };
            // bars 3 to 10 have drums, and play in turn what two of them do
            for bar in 2..8 {
                let mut hands = BTreeSet::new();
                let (lo, hi) = (struck(bar))
                    .filter_map(|(place, gain)| {
                        let (_, again) = struck(bar + 2).find(|&(other, _)| other == place)?;
                        hands.insert(Hand::of(place.0));
                        Some(again / gain)
                    })
                    .fold((f32::MAX, 0.0f32), |(lo, hi), over| {
                        (lo.min(over), hi.max(over))
                    });
                assert_eq!(hands.len(), 6, "bars {} and {}", bar + 1, bar + 3);
                assert!(
                    hi <= lo * accents,
                    "seed {seed}: bar {} plays from {lo} to {hi} over bar {}",
                    bar + 3,
                    bar + 1
                );
                wobbling += usize::from(lo > 1.0 || hi < 1.0);
            }
        }
        assert!(wobbling > 0, "no bar is louder than another");
    }

    /// A drum's mark is worth what its style says, `-` and `+` half as far, and
    /// moves nothing but that stroke's gain.
    #[test]
    fn a_marked_drum_is_struck_as_hard_as_its_style_says() {
        let marked = SONG.replace("snare 3: 4 12", "snare 3: 4- 5 6-- 7+ 12++");
        let plain = SONG.replace("snare 3: 4 12", "snare 3: 4 5 6 7 12");
        assert_ne!(marked, SONG);
        for seed in SEEDS {
            let (marked, plain) = (read(&marked).strike(seed), read(&plain).strike(seed));
            let [softest, hardest] = marked.style.playing.drums.mark_gains;
            let halfway = [softest, hardest].map(|end| end.midpoint(1.0));
            let bar = [halfway[0], 1.0, softest, halfway[1], hardest];
            let snares = |score: &Score| -> Vec<Hit> {
                let hits = score.drums.iter().copied();
                hits.filter(|hit| hit.kind == DrumKind::Snare).collect()
            };
            // bars 4 to 10 play bar 3's snares
            let worth = bar.into_iter().cycle();
            for ((ours, plain), worth) in snares(&marked).iter().zip(snares(&plain)).zip(worth) {
                assert_eq!(ours.at, plain.at);
                let over = ours.gain / plain.gain;
                assert!((over - worth).abs() < 1e-6, "{over} not {worth}");
            }
            let rest = |score: &Score| -> Vec<Hit> {
                let hits = score.drums.iter().copied();
                hits.filter(|hit| hit.kind != DrumKind::Snare).collect()
            };
            assert_eq!(rest(&marked), rest(&plain));
        }
    }

    /// Each piece of the drums is struck by a hand of its own: two on one hand
    /// would draw one time and one accent.
    #[test]
    fn drums_written_on_one_sixteenth_land_apart() {
        let text = SONG
            .replace("shaker 5: 2 6 10 14", "shaker 5: 4")
            .replace("clap 6: 4 12", "clap 5: 4")
            .replace("stick 6: 7", "stick 5: 4");
        let score = read(&text).strike(0);
        let sixteenth = score.beat_s() * SIXTEENTH_BEATS;
        let on = (4 * SIXTEENTHS_PER_BAR + 4) as f32 * sixteenth;
        let mut landed: Vec<(f32, DrumKind)> = (score.drums.iter())
            .filter(|hit| (hit.at - on).abs() < sixteenth / 2.0)
            .map(|hit| (hit.at, hit.kind))
            .collect();
        landed.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(landed.len(), 5, "{landed:?}");
        assert!(landed.windows(2).all(|w| w[0].0 < w[1].0), "{landed:?}");
    }

    #[test]
    fn mending_a_stroke_redraws_no_other() {
        let mended = [
            ("13 Cb5", "13 D5"),
            ("lead 4: 2--:4 A4", "lead 4: 2--:4 A4 | 9 B4"),
            ("snare 3: 4 12", "snare 3: 4 11 12"),
        ];
        let text = (mended.iter()).fold(SONG.to_string(), |text, (from, to)| {
            assert_eq!(text.matches(from).count(), 1, "{from:?}");
            text.replace(from, to)
        });
        let (before, after) = (read(SONG).strike(3), read(&text).strike(3));
        // bars 3 and 7 sing the mended note, and bars 4 and 8 one more
        let kept = (before.sparkle.iter()).filter(|note| after.sparkle.contains(note));
        assert_eq!(kept.count(), before.sparkle.len() - 2);
        assert_eq!(after.sparkle.len(), before.sparkle.len() + 2);
        assert!(before.drums.iter().all(|hit| after.drums.contains(hit)));
        assert_eq!((before.comps, before.bass), (after.comps, after.bass));
    }

    #[test]
    fn a_song_is_struck_by_its_seed() {
        let song = read(SONG);
        assert_eq!(song.strike(1), song.strike(1));
        assert_ne!(song.strike(1).sparkle, song.strike(2).sparkle);
    }

    /// The one score of a written song pinned: a change to the hands moves it.
    #[test]
    fn the_test_song_is_struck_as_it_was() {
        assert_golden(words(&read(SONG).strike(0)), STRUCK_GOLDEN);
    }

    const STRUCK_GOLDEN: u64 = 0xfdc8_6d5e_ceff_e52e;
}
