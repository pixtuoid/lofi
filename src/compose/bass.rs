//! A bass's part: a line that follows the drums' kicks. Every bar has its
//! chord's root on its downbeat; then notes with its other kicks and on the
//! eighths no kick is near, by its style's chances, the root again or another
//! of the chord's tones; and before a new chord a pickup may end the bar. Each
//! note is held to the next. Its chances, tones, pickups and lag are the
//! playlists' bass stems' (LOFI-BIBLE §3).

use super::drums::kicks_by_step;
use super::{
    BEATS_PER_BAR, Chord, GEN_LOOP_BARS, Hit, Note, OCTAVE, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR,
    STEPS_PER_BEAT, Spread, VOICING_FLOOR, in_octave_from, kind,
};
use crate::dsp::NoiseStream;

/// A bass's part, played as its style's tracks play theirs.
pub(crate) struct BassPart {
    /// The chance a kick off the downbeat has a note struck with it, drawn
    /// once a song: the tracks' run from almost none of their kicks to most.
    pub(crate) on_kick_p: Spread,
    /// The chance an eighth no kick is near has a note, drawn once a song.
    pub(crate) off_kick_p: Spread,
    /// The chance a note after the downbeat's, a pickup aside, is one of
    /// [`BASS_TONES`], not the root again.
    pub(crate) tone_p: f32,
    /// The chance a bar before a new chord ends in one of the [`PICKUPS`].
    pub(crate) pickup_p: f32,
    /// How far behind its kick, or its place on the grid, each note lands, in
    /// seconds: about its tracks' median, its spread opinion.
    pub(crate) lag: Spread,
}

/// The bass's lowest note, E1, a four-string's (its strings "tuned
/// E1–A1–D2–G2", <https://en.wikipedia.org/wiki/Bass_guitar>): a pitch class
/// folds into the octave from here. The panel heard a bass under it worst
/// (LOFI-BIBLE R7).
pub const BASS_LOW: u8 = 28;

/// A chord that reached into the bass window would muddy both.
const _: () = assert!(BASS_LOW + OCTAVE <= VOICING_FLOOR);

/// Fold a pitch class into the bass's window.
fn bass_pitch(pc: u8) -> u8 {
    in_octave_from(BASS_LOW, pc)
}

/// A downbeat's note's velocity (opinion).
const DOWNBEAT_VELOCITY: Spread = Spread::between(0.55, 0.75);

/// How far under a downbeat's a later note's velocity is (opinion).
const LATER_SOFTER: f32 = 0.2;

const STEPS_PER_EIGHTH: usize = STEPS_PER_BEAT / 2;

/// The chord's tones a note after the downbeat's plays in the root's place, by
/// their index in the chord: one table for both styles, each tone weighed
/// between the two playlists' shares (LOFI-BIBLE §3).
const BASS_TONES: [(usize, u32); 3] = [(1, 2), (2, 3), (3, 2)];

/// Where in its bar a pickup into the next chord falls: the last eighth.
const PICKUP_STEP: usize = SIXTEENTHS_PER_BAR - STEPS_PER_EIGHTH;

/// How far over the next chord's root a pickup into it plays, in semitones:
/// that root early, the semitone under it or the whole tone over it, each
/// weighed as often as the hiphop tracks' lines play it.
const PICKUPS: [(i8, u32); 3] = [(0, 10), (-1, 12), (2, 21)];

/// How many figures a song draws, as many as [`BASS_FIGURES`] names.
const FIGURE_COUNT: usize = 4;

/// The figure each bar of the loop plays: the statement and the answer share
/// two in turn, and each ends on one heard only there, as the tracks' lines
/// repeat a bar more the further back it lies, up to the statement.
const BASS_FIGURES: [usize; GEN_LOOP_BARS] = [0, 1, 0, 2, 0, 1, 0, 3];

/// The draws a figure makes: for each 16th of a bar, whether a note starts
/// there and which it is, and whether it picks up into the next chord, each
/// against the style's chances. Draws, not notes, so two bars of one figure
/// part only where their kicks or their chords do.
struct BassFigure {
    starts: [f32; SIXTEENTHS_PER_BAR],
    tones: [f32; SIXTEENTHS_PER_BAR],
    pickup: f32,
}

impl BassFigure {
    fn draw(rng: &mut NoiseStream) -> Self {
        Self {
            starts: std::array::from_fn(|_| rng.unit()),
            tones: std::array::from_fn(|_| rng.unit()),
            pickup: rng.unit(),
        }
    }
}

impl BassPart {
    /// The part over the loop, its kicks those of `drums`.
    pub(super) fn write(
        &self,
        rng: &mut NoiseStream,
        bars: &[Chord; GEN_LOOP_BARS],
        drums: &[Hit],
        beat_s: f32,
    ) -> Vec<Note> {
        let step_s = SIXTEENTH_BEATS * beat_s;
        let kicks = kicks_by_step(drums, beat_s);
        let (on_kick_p, off_kick_p) = (self.on_kick_p.draw(rng), self.off_kick_p.draw(rng));
        let starts_p = |onset: usize| {
            if kicks.contains_key(&onset) {
                on_kick_p
            } else if onset.is_multiple_of(STEPS_PER_EIGHTH)
                && !kicks.contains_key(&(onset - 1))
                && !kicks.contains_key(&(onset + 1))
            {
                off_kick_p
            } else {
                0.0
            }
        };
        let figures: [BassFigure; FIGURE_COUNT] = std::array::from_fn(|_| BassFigure::draw(rng));
        // each note's 16th from the loop's start, and its pitch
        let mut line: Vec<(usize, u8)> = Vec::new();
        for (bar, chord) in bars.iter().enumerate() {
            let next = &bars[(bar + 1) % GEN_LOOP_BARS];
            let figure = &figures[BASS_FIGURES[bar]];
            let first = bar * SIXTEENTHS_PER_BAR;
            // on more downbeats than the tracks' basses play, so that a chord
            // never starts without its root in the bass (opinion)
            line.push((first, bass_pitch(chord.root_pc)));
            for step in 1..SIXTEENTHS_PER_BAR {
                if step == PICKUP_STEP
                    && next.root_pc != chord.root_pc
                    && figure.pickup < self.pickup_p
                {
                    let from_root = kind(figure.pickup / self.pickup_p, &PICKUPS);
                    let pickup = bass_pitch(next.root_pc).saturating_add_signed(from_root);
                    // under the window's lowest root there is no semitone to play
                    let pickup = pickup.max(BASS_LOW);
                    line.push((first + step, pickup));
                    break;
                }
                if figure.starts[step] < starts_p(first + step) {
                    let tone = figure.tones[step];
                    let pc = if tone < self.tone_p {
                        chord.notes[kind(tone / self.tone_p, &BASS_TONES)] % OCTAVE
                    } else {
                        chord.root_pc
                    };
                    line.push((first + step, bass_pitch(pc)));
                }
            }
        }
        let later_velocity = Spread {
            base: DOWNBEAT_VELOCITY.base - LATER_SOFTER,
            ..DOWNBEAT_VELOCITY
        };
        let mut notes: Vec<Note> = Vec::with_capacity(line.len());
        for (onset, midi) in line {
            // without a kick it stays straight, however the kicks swing
            // (LOFI-BIBLE §3)
            let on = (kicks.get(&onset).copied()).unwrap_or(onset as f32 * step_s);
            let at = self.lag.after(on, rng);
            if let Some(last) = notes.last_mut() {
                last.dur = at - last.at;
            }
            let velocity = if onset.is_multiple_of(SIXTEENTHS_PER_BAR) {
                DOWNBEAT_VELOCITY
            } else {
                later_velocity
            };
            notes.push(Note {
                at,
                midi,
                vel: velocity.draw(rng),
                // to the loop's end, unless a note follows
                dur: beat_s * BEATS_PER_BAR * GEN_LOOP_BARS as f32 - at,
            });
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::super::tests::{BAND_SIGMAS, SHARE_SEEDS, SWEEP, pcs, songs};
    use super::super::{DrumKind, Harmony, Score, compose, composed};
    use super::*;
    use crate::style::{HIPHOP, SLEEP, STYLES};

    /// Well over what rounding puts between two readings of one time in a loop.
    const ROUNDING_S: f32 = 1e-4;

    /// Each of a line's `notes`' 16th from the loop's start, which it lags by
    /// less than a 16th.
    fn steps(notes: &[Note], beat_s: f32) -> Vec<usize> {
        let step_s = beat_s * SIXTEENTH_BEATS;
        notes.iter().map(|n| (n.at / step_s) as usize).collect()
    }

    fn bass_steps(s: &Score) -> Vec<usize> {
        steps(&s.bass, s.beat_s())
    }

    /// The 16th and the pitch of each note `part` writes over `s`, whose chords
    /// are `h`'s.
    fn written(part: &BassPart, seed: u64, s: &Score, h: &Harmony) -> Vec<(usize, u8)> {
        let line = part.write(&mut NoiseStream::new(seed), &h.bars, &s.drums, s.beat_s());
        let pitches = line.iter().map(|note| note.midi);
        steps(&line, s.beat_s()).into_iter().zip(pitches).collect()
    }

    /// No less than the variance of how many of `n` slots play at chance `p`:
    /// the bars that share a figure share its draws, and each is counted as if
    /// its figure had as many bars as the commonest one.
    fn figures_var(n: f64, p: f64) -> f64 {
        let bars_of = |figure| BASS_FIGURES.iter().filter(|&&f| f == figure).count();
        let shared = (0..FIGURE_COUNT).map(bars_of).max().unwrap();
        shared as f64 * n * p * (1.0 - p)
    }

    /// A chance every song draws alike.
    fn always(p: f32) -> Spread {
        Spread { base: p, span: 0.0 }
    }

    /// Whether `values`, from a spread as wide as `range`, span more than
    /// `LEAST_SHARE` of it, as a song's own draws all but always do and one draw
    /// for them all, rounded or not, never does.
    fn drawn_apart(values: &[f32], range: Spread) -> bool {
        const LEAST_SHARE: f32 = 0.02;
        let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        hi - lo > range.span * LEAST_SHARE
    }

    /// Whether a new chord follows `bar`'s.
    fn moves_on(h: &Harmony, bar: usize) -> bool {
        h.bars[(bar + 1) % GEN_LOOP_BARS].root_pc != h.bars[bar].root_pc
    }

    /// The 16ths `s`'s kicks strike.
    fn kick_steps(s: &Score) -> BTreeSet<usize> {
        kicks_by_step(&s.drums, s.beat_s()).into_keys().collect()
    }

    /// The eighths of the loop none of `kicks` is near.
    fn free_eighths(kicks: &BTreeSet<usize>) -> BTreeSet<usize> {
        (0..GEN_LOOP_BARS * SIXTEENTHS_PER_BAR)
            .step_by(STEPS_PER_EIGHTH)
            .filter(|eighth| {
                let near = eighth.saturating_sub(1)..=eighth + 1;
                kicks.range(near).next().is_none()
            })
            .collect()
    }

    /// A place no bass could reach would be silent in every song, and a note on
    /// any 16th but a downbeat, a kick or an eighth no kick is near would be a
    /// rhythm of the bass's own.
    #[test]
    fn every_kick_and_free_eighth_may_have_a_bass_note() {
        let part = BassPart {
            on_kick_p: always(1.0),
            off_kick_p: always(1.0),
            pickup_p: 0.0,
            ..HIPHOP.writing.bass
        };
        for (style, seed) in songs() {
            let (s, h) = composed(style, seed);
            let kicks = kick_steps(&s);
            let places: BTreeSet<usize> = (0..GEN_LOOP_BARS)
                .map(|bar| bar * SIXTEENTHS_PER_BAR)
                .chain(free_eighths(&kicks))
                .chain(kicks)
                .collect();
            let struck: Vec<usize> = (written(&part, seed, &s, &h).into_iter())
                .map(|(onset, _)| onset)
                .collect();
            let places: Vec<usize> = places.into_iter().collect();
            assert_eq!(struck, places, "{} seed {seed}", style.name);
        }
    }

    /// A bass that read one chance for the other would sound on more of the
    /// eighths no kick is near than of its kicks, where the tracks' basses sound
    /// on more of their kicks.
    #[test]
    fn a_bass_starts_its_notes_by_its_kicks() {
        for style in STYLES {
            let bass = &style.writing.bass;
            // a kick off the downbeat and an eighth no kick is near: how many
            // there are, how many have a note, and the first count's square
            // summed over the songs
            let mut counts = [(bass.on_kick_p, 0, 0, 0), (bass.off_kick_p, 0, 0, 0)];
            for seed in 0..SHARE_SEEDS {
                let (s, h) = composed(style, seed);
                let struck: BTreeSet<usize> = bass_steps(&s).into_iter().collect();
                // the downbeat always has its root, and a pickup may take the
                // last eighth
                let by_chance = |onset: &usize| {
                    let (bar, step) = (onset / SIXTEENTHS_PER_BAR, onset % SIXTEENTHS_PER_BAR);
                    step > 0 && !(moves_on(&h, bar) && step >= PICKUP_STEP)
                };
                let kicks = kick_steps(&s);
                let free = free_eighths(&kicks);
                for ((_, slots, notes, squares), mut places) in counts.iter_mut().zip([kicks, free])
                {
                    places.retain(by_chance);
                    *slots += places.len();
                    *notes += places.intersection(&struck).count();
                    *squares += places.len().pow(2);
                }
            }
            for (p, slots, notes, squares) in counts {
                let (n, span) = (slots as f64, f64::from(p.span));
                let p = f64::from(p.base) + span / 2.0;
                // each song draws its own chance, uniform over the span, which
                // adds this to the variance
                let drawn = span.powi(2) / 12.0 * squares as f64;
                let sd = (figures_var(n, p) + drawn).sqrt();
                assert!(
                    (notes as f64 - n * p).abs() <= BAND_SIGMAS * sd,
                    "{}: {notes} notes on {slots} slots vs p={p:.2}",
                    style.name
                );
            }
        }
    }

    /// A chance every song shared would play every song's bass as busy as the
    /// next.
    #[test]
    fn a_song_draws_chances_of_its_own() {
        // a part whose only later notes start with its kicks, and one whose
        // only later notes start off them
        let parts: [fn(Spread) -> BassPart; 2] = [
            |on_kick_p| BassPart {
                on_kick_p,
                off_kick_p: always(0.0),
                pickup_p: 0.0,
                ..HIPHOP.writing.bass
            },
            |off_kick_p| BassPart {
                on_kick_p: always(0.0),
                off_kick_p,
                pickup_p: 0.0,
                ..HIPHOP.writing.bass
            },
        ];
        let songs: Vec<_> = (0..SHARE_SEEDS)
            .map(|seed| (seed, composed(&HIPHOP, seed)))
            .collect();
        for (part, starts) in parts.into_iter().zip(["with a kick", "off the kicks"]) {
            // how far apart the songs' shares of their places struck lie
            let variance = |p: Spread| {
                let shares: Vec<f64> = (songs.iter())
                    .filter_map(|(seed, (s, h))| {
                        let later = |p| written(&part(p), *seed, s, h).len() - GEN_LOOP_BARS;
                        let places = later(always(1.0));
                        (places > 0).then(|| later(p) as f64 / places as f64)
                    })
                    .collect();
                let n = shares.len() as f64;
                let mean = shares.iter().sum::<f64>() / n;
                shares.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n
            };
            let own = variance(Spread::between(0.0, 1.0));
            let shared = variance(always(0.5));
            // a variance read off n normal draws has a relative one of 2 / n,
            // and the ratio of two such readings of one variance twice that
            let ratio_sd = (2.0 * 2.0 / SHARE_SEEDS as f64).sqrt();
            assert!(
                own > (1.0 + BAND_SIGMAS * ratio_sd) * shared,
                "notes {starts}: the songs' shares vary by {own:.3}, by {shared:.3} at one chance"
            );
        }
    }

    /// A bass that never read its chances to leave the root would play nothing
    /// else, and one that left it for one tone alone, or picked up one way
    /// alone, would play a line the tracks don't.
    #[test]
    fn a_bass_plays_its_tones_and_pickups_by_their_weights() {
        // under 1, so that a draw not scaled up by its chance, which would
        // reach only its table's first weights, shows
        const LEAVES_P: f32 = 0.5;
        let bass = &HIPHOP.writing.bass;
        let tones = BassPart {
            on_kick_p: always(1.0),
            off_kick_p: always(1.0),
            tone_p: LEAVES_P,
            pickup_p: 0.0,
            ..*bass
        };
        let pickups = BassPart {
            on_kick_p: always(0.0),
            off_kick_p: always(0.0),
            pickup_p: LEAVES_P,
            ..*bass
        };
        let (mut later, mut played) = (0u32, [0u32; BASS_TONES.len()]);
        let (mut new_chords, mut picked) = (0u32, [0u32; PICKUPS.len()]);
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(&HIPHOP, seed);
            for (onset, midi) in written(&tones, seed, &s, &h) {
                let chord = &h.bars[onset / SIXTEENTHS_PER_BAR];
                later += u32::from(!onset.is_multiple_of(SIXTEENTHS_PER_BAR));
                for (count, (tone, _)) in played.iter_mut().zip(BASS_TONES) {
                    *count += u32::from(midi == bass_pitch(chord.notes[tone] % OCTAVE));
                }
            }
            let line = written(&pickups, seed, &s, &h);
            for bar in 0..GEN_LOOP_BARS {
                let root = bass_pitch(h.bars[(bar + 1) % GEN_LOOP_BARS].root_pc);
                // into the window's lowest root, a semitone under plays the root
                if !moves_on(&h, bar) || root == BASS_LOW {
                    continue;
                }
                new_chords += 1;
                let last = bar * SIXTEENTHS_PER_BAR + PICKUP_STEP;
                for (count, (from_root, _)) in picked.iter_mut().zip(PICKUPS) {
                    let pickup = (last, root.saturating_add_signed(from_root));
                    *count += u32::from(line.contains(&pickup));
                }
            }
        }
        let shares = |weights: &[u32]| -> Vec<f64> {
            let total: u32 = weights.iter().sum();
            (weights.iter())
                .map(|&weight| f64::from(LEAVES_P) * f64::from(weight) / f64::from(total))
                .collect()
        };
        let tones_p = shares(&BASS_TONES.map(|(_, weight)| weight));
        let pickups_p = shares(&PICKUPS.map(|(_, weight)| weight));
        for (what, slots, counts, ps) in [
            ("tones", later, played, tones_p),
            ("pickups", new_chords, picked, pickups_p),
        ] {
            for (&count, &p) in counts.iter().zip(&ps) {
                let n = f64::from(slots);
                assert!(
                    (f64::from(count) - n * p).abs() <= BAND_SIGMAS * figures_var(n, p).sqrt(),
                    "{what} {counts:?} in {slots} vs {ps:.2?}"
                );
            }
        }
    }

    /// Two of a bar's 16ths that shared a draw would keep every chance and
    /// weight, yet strike together or not at all, or both play the root or both
    /// leave it.
    #[test]
    fn each_16th_draws_its_own_start_and_its_own_tone() {
        let part = BassPart {
            on_kick_p: always(0.5),
            tone_p: 0.5,
            pickup_p: 0.0,
            ..HIPHOP.writing.bass
        };
        // the pairs of a bar's 16ths some bar strikes the first of alone, and
        // those some bar plays the first of on the root and the second off it
        let (mut alone, mut parted) = (BTreeSet::new(), BTreeSet::new());
        for seed in 0..SHARE_SEEDS {
            let (s, h) = kicked_on_every_16th(seed);
            let line: BTreeMap<usize, u8> = written(&part, seed, &s, &h).into_iter().collect();
            for (bar, chord) in h.bars.iter().enumerate() {
                let root = bass_pitch(chord.root_pc);
                let on_root = |step: usize| {
                    (line.get(&(bar * SIXTEENTHS_PER_BAR + step))).map(|&midi| midi == root)
                };
                for (a, b) in later_pairs() {
                    match (on_root(a), on_root(b)) {
                        (Some(_), None) => _ = alone.insert((a, b)),
                        (Some(true), Some(false)) => _ = parted.insert((a, b)),
                        _ => {}
                    }
                }
            }
        }
        for (a, b) in later_pairs() {
            assert!(
                alone.contains(&(a, b)),
                "16th {a} never strikes without {b}"
            );
            assert!(
                parted.contains(&(a, b)),
                "16th {a} never plays the root while {b} leaves it"
            );
        }
    }

    /// A pickup that shared a 16th's draw would keep its chance, yet every bar it
    /// left alone would leave that 16th silent, or on the root.
    #[test]
    fn a_figures_pickup_draws_apart_from_its_16ths() {
        let part = BassPart {
            on_kick_p: always(0.5),
            tone_p: 0.5,
            pickup_p: 0.5,
            ..HIPHOP.writing.bass
        };
        // on the same draws, one whose only later notes are the first's pickups
        let pickups = BassPart {
            on_kick_p: always(0.0),
            ..part
        };
        // the 16ths struck, and those struck off the root, in the bars before a
        // new chord with no pickup into it
        let (mut struck, mut off_root) = (BTreeSet::new(), BTreeSet::new());
        for seed in 0..SHARE_SEEDS {
            let (s, h) = kicked_on_every_16th(seed);
            let picked: BTreeSet<usize> = (written(&pickups, seed, &s, &h).into_iter())
                .filter(|(onset, _)| !onset.is_multiple_of(SIXTEENTHS_PER_BAR))
                .map(|(onset, _)| onset / SIXTEENTHS_PER_BAR)
                .collect();
            for (onset, midi) in written(&part, seed, &s, &h) {
                let (bar, step) = (onset / SIXTEENTHS_PER_BAR, onset % SIXTEENTHS_PER_BAR);
                if moves_on(&h, bar) && !picked.contains(&bar) {
                    struck.insert(step);
                    if midi != bass_pitch(h.bars[bar].root_pc) {
                        off_root.insert(step);
                    }
                }
            }
        }
        for step in 1..SIXTEENTHS_PER_BAR {
            assert!(
                struck.contains(&step),
                "16th {step} is silent without a pickup"
            );
            assert!(
                off_root.contains(&step),
                "16th {step} is a root without a pickup"
            );
        }
    }

    /// The hiphop song of `seed`, its drums a kick on every 16th.
    fn kicked_on_every_16th(seed: u64) -> (Score, Harmony) {
        let (mut s, h) = composed(&HIPHOP, seed);
        let step_s = s.beat_s() * SIXTEENTH_BEATS;
        s.drums = (0..GEN_LOOP_BARS * SIXTEENTHS_PER_BAR)
            .map(|step| Hit {
                at: step as f32 * step_s,
                kind: DrumKind::Kick,
                gain: 1.0,
            })
            .collect();
        (s, h)
    }

    /// Every two of a bar's 16ths after its downbeat, in either order.
    fn later_pairs() -> impl Iterator<Item = (usize, usize)> {
        let later = 1..SIXTEENTHS_PER_BAR;
        (later.clone())
            .flat_map(move |a| later.clone().map(move |b| (a, b)))
            .filter(|(a, b)| a != b)
    }

    /// A pickup in a bar whose chord stays would leave that chord to lead into
    /// it again.
    #[test]
    fn a_bass_may_pick_up_into_any_new_chord_and_no_other() {
        let part = BassPart {
            on_kick_p: always(0.0),
            off_kick_p: always(0.0),
            pickup_p: 1.0,
            ..HIPHOP.writing.bass
        };
        let mut staying = 0;
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(&HIPHOP, seed);
            let line = written(&part, seed, &s, &h);
            for bar in 0..GEN_LOOP_BARS {
                let last = bar * SIXTEENTHS_PER_BAR + PICKUP_STEP;
                let picks_up = line.iter().any(|&(onset, _)| onset == last);
                assert_eq!(picks_up, moves_on(&h, bar), "seed {seed}: bar {bar}");
                staying += u32::from(!picks_up);
            }
        }
        assert!(staying > 0, "no chord stays for a second bar");
    }

    /// A note of the old chord struck after a pickup would take back the chord
    /// it had just moved to.
    #[test]
    fn a_pickup_ends_its_bar() {
        let part = BassPart {
            on_kick_p: always(1.0),
            pickup_p: 1.0,
            ..HIPHOP.writing.bass
        };
        let mut kicks_after = 0;
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(&HIPHOP, seed);
            let (line, kicks) = (written(&part, seed, &s, &h), kick_steps(&s));
            for bar in (0..GEN_LOOP_BARS).filter(|&bar| moves_on(&h, bar)) {
                let first = bar * SIXTEENTHS_PER_BAR;
                let after = first + PICKUP_STEP + 1..first + SIXTEENTHS_PER_BAR;
                kicks_after += kicks.range(after.clone()).count();
                assert!(
                    !line.iter().any(|(onset, _)| after.contains(onset)),
                    "seed {seed}: bar {bar} plays on after its pickup"
                );
            }
        }
        assert!(kicks_after > 0, "no kick falls after a pickup");
    }

    /// The semitone under the window's lowest root is a note a four-string bass
    /// doesn't have, and the styles' own chances reach it too seldom to show.
    #[test]
    fn a_pickup_never_sounds_under_the_bass_window() {
        let part = BassPart {
            pickup_p: 1.0,
            ..HIPHOP.writing.bass
        };
        let mut into_the_lowest_root = 0;
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(&HIPHOP, seed);
            into_the_lowest_root += (0..GEN_LOOP_BARS)
                .filter(|&bar| {
                    let next = &h.bars[(bar + 1) % GEN_LOOP_BARS];
                    moves_on(&h, bar) && bass_pitch(next.root_pc) == BASS_LOW
                })
                .count();
            for (onset, midi) in written(&part, seed, &s, &h) {
                assert!(midi >= BASS_LOW, "seed {seed}: {midi} on 16th {onset}");
            }
        }
        assert!(
            into_the_lowest_root > 0,
            "no pickup leads to the lowest root"
        );
    }

    /// A bass that kept its own time would lead a swung kick, and one whose
    /// notes off the kicks swung with them would follow a swing the tracks'
    /// basses show no link to.
    #[test]
    fn a_bass_note_lands_behind_its_kick() {
        let mut told_apart = false;
        for style in STYLES {
            let lag = style.writing.bass.lag;
            for seed in 0..SWEEP {
                let s = compose(style, seed);
                let kicks = kicks_by_step(&s.drums, s.beat_s());
                let mut lags = Vec::new();
                for (note, onset) in s.bass.iter().zip(bass_steps(&s)) {
                    let straight = onset as f32 * s.beat_s() * SIXTEENTH_BEATS;
                    let on = kicks.get(&onset).copied().unwrap_or(straight);
                    told_apart |= on - straight > lag.span;
                    assert!(
                        (lag.base - ROUNDING_S..=lag.hi() + ROUNDING_S).contains(&(note.at - on)),
                        "{} seed {seed}: a note {}s behind 16th {onset}'s {on}s",
                        style.name,
                        note.at - on
                    );
                    lags.push(note.at - on);
                }
                assert!(
                    drawn_apart(&lags, lag),
                    "{} seed {seed}: the lags barely part: {lags:?}",
                    style.name
                );
            }
        }
        assert!(
            told_apart,
            "no kick lands further off the grid than its bass's lag spans"
        );
    }

    /// Which of a bar's 16ths `kicks` strike in `bar`, up to where a pickup may
    /// sound.
    fn kicks_in(kicks: &BTreeSet<usize>, bar: usize) -> Vec<usize> {
        let first = bar * SIXTEENTHS_PER_BAR;
        (kicks.range(first..first + PICKUP_STEP))
            .map(|onset| onset - first)
            .collect()
    }

    /// `bar` of `line` as its figure draws it: each note's 16th, and which of
    /// its chord's tones it is. Up to where a pickup may sound: only a new
    /// chord has one, so from there two bars of one figure may part.
    fn figure_in(line: &[(usize, u8)], h: &Harmony, bar: usize) -> Vec<(usize, Option<usize>)> {
        let first = bar * SIXTEENTHS_PER_BAR;
        let tones = pcs(&h.bars[bar].notes).map(bass_pitch);
        (line.iter())
            .filter(|(onset, _)| (first..first + PICKUP_STEP).contains(onset))
            .map(|&(onset, midi)| (onset - first, tones.iter().position(|&tone| tone == midi)))
            .collect()
    }

    /// A bass whose bars never came round would never settle into a line: the
    /// tracks' basses repeat a bar's rhythm most from the statement before.
    #[test]
    fn a_bass_repeats_its_figures() {
        // chances that leave each draw as likely one way as the other
        let part = BassPart {
            on_kick_p: always(0.5),
            off_kick_p: always(0.5),
            tone_p: 0.5,
            pickup_p: 0.5,
            ..HIPHOP.writing.bass
        };
        let mut over_the_same_chords = 0;
        for (style, seed) in songs() {
            let (s, h) = composed(style, seed);
            let (line, kicks) = (written(&part, seed, &s, &h), kick_steps(&s));
            for (one, two) in [(0, 2), (0, 4), (0, 6), (1, 5)] {
                let song = format!("{} seed {seed}: bars {one}, {two}", style.name);
                assert_eq!(kicks_in(&kicks, one), kicks_in(&kicks, two), "{song}");
                assert_eq!(
                    figure_in(&line, &h, one),
                    figure_in(&line, &h, two),
                    "{song}"
                );
                // from one chord into the same next one, a pickup comes round too
                let bars = [one, two];
                let [chords_one, chords_two] =
                    bars.map(|bar| [h.bars[bar], h.bars[(bar + 1) % GEN_LOOP_BARS]]);
                if chords_one != chords_two {
                    continue;
                }
                over_the_same_chords += 1;
                let [first, again] = bars.map(|bar| -> Vec<(usize, u8)> {
                    (line.iter())
                        .filter(|(onset, _)| onset / SIXTEENTHS_PER_BAR == bar)
                        .map(|&(onset, midi)| (onset % SIXTEENTHS_PER_BAR, midi))
                        .collect()
                });
                assert_eq!(first, again, "{song}, over the same chords");
            }
        }
        assert!(over_the_same_chords > 0, "no figure returns to its chords");
    }

    /// A bass with fewer than four figures would repeat a bar the tracks vary:
    /// one of the two the statement and the answer share, or either's last. One
    /// figure plays alike over the same kicks, and picks up into every new chord
    /// or into none, so one song that parts two bars shows two figures.
    #[test]
    fn a_bass_tells_its_figures_apart() {
        // a part whose bars differ in where their notes start alone, one whose
        // bars over the same kicks differ in their tones alone, and one whose
        // only later notes are pickups
        let starts = BassPart {
            on_kick_p: always(0.5),
            off_kick_p: always(0.5),
            tone_p: 0.0,
            ..HIPHOP.writing.bass
        };
        let tones = BassPart {
            on_kick_p: always(1.0),
            off_kick_p: always(1.0),
            tone_p: 0.5,
            ..HIPHOP.writing.bass
        };
        let pickups = BassPart {
            on_kick_p: always(0.0),
            off_kick_p: always(0.0),
            pickup_p: 0.5,
            ..HIPHOP.writing.bass
        };
        for (one, two) in [(0, 1), (0, 3), (0, 7), (1, 3), (1, 7), (3, 7)] {
            for (part, what) in [(&starts, "starts"), (&tones, "tones")] {
                let apart = songs().any(|(style, seed)| {
                    let (s, h) = composed(style, seed);
                    let (line, kicks) = (written(part, seed, &s, &h), kick_steps(&s));
                    kicks_in(&kicks, one) == kicks_in(&kicks, two)
                        && figure_in(&line, &h, one) != figure_in(&line, &h, two)
                });
                assert!(apart, "bars {one} and {two} share their notes' {what}");
            }
            let pickups_apart = songs().any(|(style, seed)| {
                let (s, h) = composed(style, seed);
                let line = written(&pickups, seed, &s, &h);
                let picks_up = |bar| {
                    (line.iter()).any(|(onset, _)| *onset == bar * SIXTEENTHS_PER_BAR + PICKUP_STEP)
                };
                moves_on(&h, one) && moves_on(&h, two) && picks_up(one) != picks_up(two)
            });
            assert!(pickups_apart, "bars {one} and {two} share their pickup");
        }
    }

    /// The line is legato, as the tracks' are: a note stops where the next
    /// starts, but for the last, which stops at the loop's end.
    #[test]
    fn each_bass_note_is_held_to_the_next() {
        for (style, seed) in songs() {
            let s = compose(style, seed);
            let ends = (s.bass.iter().skip(1).map(|n| n.at)).chain([s.loop_secs()]);
            for (note, end) in s.bass.iter().zip(ends) {
                let held = note.at + note.dur;
                assert!(
                    note.dur > 0.0 && (held - end).abs() < ROUNDING_S,
                    "{} seed {seed}: a note held to {held}s, not {end}s",
                    style.name
                );
            }
        }
    }

    /// Most seeds' day and night songs, which share the seed's draws, still play
    /// basses of their own: each follows its song's kicks by its style's chances.
    #[test]
    fn most_seeds_day_and_night_songs_play_their_own_bass_rhythms() {
        let same = (0..SWEEP)
            .filter(|&seed| {
                bass_steps(&compose(&HIPHOP, seed)) == bass_steps(&compose(&SLEEP, seed))
            })
            .count();
        assert!(
            same * 2 < SWEEP as usize,
            "{same} of {SWEEP} seeds play one bass rhythm day and night"
        );
    }

    /// Each bar has its chord's root on the downbeat, every other note is one of
    /// the chord's tones or a pickup into the next, and all lie in the bass's
    /// register.
    #[test]
    fn every_bass_plays_its_chords() {
        for (style, seed) in songs() {
            let (s, h) = composed(style, seed);
            let steps = bass_steps(&s);
            for (bar, chord) in h.bars.iter().enumerate() {
                let downbeat = steps
                    .iter()
                    .position(|&step| step == bar * SIXTEENTHS_PER_BAR);
                assert_eq!(
                    downbeat.map(|i| s.bass[i].midi),
                    Some(bass_pitch(chord.root_pc)),
                    "{style:?} seed {seed}: bar {bar}'s downbeat"
                );
            }
            for (note, step) in s.bass.iter().zip(steps) {
                let bar = step / SIXTEENTHS_PER_BAR;
                let chord = &h.bars[bar];
                let next = &h.bars[(bar + 1) % GEN_LOOP_BARS];
                let picks_up = step % SIXTEENTHS_PER_BAR == PICKUP_STEP && moves_on(&h, bar);
                let pickups = PICKUPS.map(|(semitones, _)| {
                    (bass_pitch(next.root_pc).saturating_add_signed(semitones)).max(BASS_LOW)
                });
                assert!(
                    pcs(&chord.notes).map(bass_pitch).contains(&note.midi)
                        || picks_up && pickups.contains(&note.midi),
                    "{style:?} seed {seed}: bass note {} on 16th {step} is no tone of {chord:?} or pickup",
                    note.midi
                );
                assert!(
                    (BASS_LOW..VOICING_FLOOR).contains(&note.midi),
                    "{style:?} seed {seed}: bass note {} outside the bass's register",
                    note.midi
                );
            }
        }
    }

    /// A bass as loud all bar would lose its accent on the downbeat.
    #[test]
    fn a_later_bass_note_is_softer_than_a_downbeats() {
        // some songs have too few later notes to tell
        let mut later_apart = false;
        for (style, seed) in songs() {
            let s = compose(style, seed);
            let (mut downbeats, mut later) = (Vec::new(), Vec::new());
            for (note, step) in s.bass.iter().zip(bass_steps(&s)) {
                let softer = if step.is_multiple_of(SIXTEENTHS_PER_BAR) {
                    downbeats.push(note.vel);
                    0.0
                } else {
                    later.push(note.vel);
                    LATER_SOFTER
                };
                let velocities = DOWNBEAT_VELOCITY.base - softer..=DOWNBEAT_VELOCITY.hi() - softer;
                assert!(
                    velocities.contains(&note.vel),
                    "{} seed {seed}: 16th {step} at velocity {}",
                    style.name,
                    note.vel
                );
            }
            assert!(
                drawn_apart(&downbeats, DOWNBEAT_VELOCITY),
                "{} seed {seed}: the downbeats' velocities barely part: {downbeats:?}",
                style.name
            );
            later_apart |= drawn_apart(&later, DOWNBEAT_VELOCITY);
        }
        assert!(later_apart, "no song's later velocities lie apart");
    }

    #[test]
    fn a_bass_note_folds_into_its_window() {
        for pc in 0..2 * OCTAVE {
            let note = bass_pitch(pc);
            assert_eq!(note % OCTAVE, pc % OCTAVE, "pc {pc}");
            assert!((BASS_LOW..BASS_LOW + OCTAVE).contains(&note), "pc {pc}");
        }
    }
}
