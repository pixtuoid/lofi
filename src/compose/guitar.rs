//! A guitar's comp part, written for its six strings: each chord in a hand
//! shape, the shapes chosen so the fretting hand moves least, and one
//! figure a song keeps, strummed or picked, over every bar.
//!
//! The shapes' search and costs are Sakai, Segawa and Kitahara's, "Tablature
//! generation from lead sheets for finger-style solo guitar", SMC 2024
//! (<https://smcnetwork.org/smc2024/papers/SMC2024_paper_id55.pdf>, "the
//! paper" below), less its melody: a comp sounds none. [`shapes`] names the
//! rules for a shape that are this crate's own.

use std::ops::Range;

use super::{
    BEATS_PER_BAR, Chord, EIGHTHS_PER_BAR, Instrument, Note, OCTAVE, SIXTEENTH_BEATS,
    SIXTEENTHS_PER_BAR, STEPS_PER_BEAT, STEPS_PER_EIGHTH, Span, Spread, VOICING_FLOOR, chance,
    comp_onset, hold_until_restruck,
};
use crate::dsp::NoiseStream;

/// A guitar's part.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GuitarPart {
    pub(crate) instrument: Instrument,
    /// The share of its songs that strum; the rest pick.
    pub(crate) strum_share: f32,
    /// The chance a strumming song strums each of a bar's eighths after its
    /// downbeat, drawn once a song.
    pub(crate) strums: Spread,
    /// The chance a picking song's fingers pick each of a bar's sixteenths off
    /// the beat, drawn once a song.
    pub(crate) picks: Spread,
    pub(crate) velocity: Spread,
}

/// The strings, low to high.
const STRINGS: usize = 6;

/// Standard tuning's open strings, low to high: "E2 A2 D3 G3 B3 E4"
/// (<https://en.wikipedia.org/wiki/Standard_tuning>).
pub(super) const OPEN: [u8; STRINGS] = [40, 45, 50, 55, 59, 64];

/// A hand shape: the fret each string is stopped at, low to high, 0 open and
/// `None` unplayed: the paper's fingering vector `v` (its §2.1) reversed, as
/// its §2.2.2 examples count from the high string, and its `-1` `None`.
type Shape = [Option<u8>; STRINGS];

/// The highest fret a shape stops, the paper's `v(m) = 1, ..., 14`.
pub(super) const TOP_FRET: u8 = 14;

/// How far apart a shape's stopped frets lie at most: the paper's "within
/// three frets".
const HAND_SPAN: u8 = 3;

/// The fewest strings a shape sounds: the root, the third, and the 7th or, in
/// a triad, one tone more.
const FEWEST_STRINGS: usize = 3;

/// The most strings a shape sounds: the paper's emission cost rules out all
/// six.
const MOST_STRINGS: usize = 5;

/// The frets a shape keeps to for the paper's lower costs (its §2.4, §2.5):
/// positions "closer to the neck" are "more common".
const NUT_FRETS: u8 = 4;

/// The paper's initial cost, for a first shape within [`NUT_FRETS`] and for
/// one past them.
const NEAR_START: f32 = 2.5;
const FAR_START: f32 = 5.0;

/// The paper's `α`: what a move to a shape past [`NUT_FRETS`] adds to its
/// cost.
const FAR_MOVE: f32 = 5.0;

/// The paper's `β`, which it gives no value: what each string a shape sounds
/// takes off its cost, for "a richer harmony". The paper heard its term sound
/// too many strings; this value is opinion, and the PR that wrote the
/// guitar's part holds what it measured.
const STRING_GAIN: f32 = 0.5;

/// The pitch `string` sounds stopped at `fret`.
const fn pitch(string: usize, fret: u8) -> u8 {
    OPEN[string] + fret
}

/// The strings `shape` sounds, low to high, each with its pitch.
fn sounding(shape: &Shape) -> Vec<(usize, u8)> {
    (shape.iter().enumerate())
        .filter_map(|(string, fret)| fret.map(|f| (string, pitch(string, f))))
        .collect()
}

/// The highest fret `shape` stops, 0 if it stops none: the paper's `max(v)`.
fn top(shape: &Shape) -> u8 {
    shape.iter().flatten().copied().max().unwrap_or(0)
}

/// The lowest fret `shape` stops, if it stops any: the paper's `min⁺(v)`.
fn lowest_stop(shape: &Shape) -> Option<u8> {
    shape.iter().flatten().copied().filter(|&f| f > 0).min()
}

/// Whether one finger a fret stops `shape`'s strings: the paper's
/// [`HAND_SPAN`] spans a hand's four fingers, one to a fret (opinion), so the
/// strings a fret stops are one finger's, a barre, which stops every string
/// it lies across, so none between sounds open or from a lower fret.
fn fingered(shape: &Shape) -> bool {
    let stopped = |fret: u8| (0..STRINGS).filter(move |&s| shape[s] == Some(fret));
    (1..=TOP_FRET).all(|fret| {
        let (Some(lo), Some(hi)) = (stopped(fret).min(), stopped(fret).max()) else {
            return true;
        };
        shape[lo..=hi].iter().all(|f| f.is_some_and(|f| f >= fret))
    })
}

/// Every shape that voices `chord`, generated rather than drawn from the
/// paper's hand-made forms. By the paper's rules for a playable shape (its
/// §2.2, §2.3): the chord's root lowest, every other note one of its tones
/// over it, and its stopped frets within [`HAND_SPAN`] of each other. By this
/// crate's own (opinion): no pitch on two strings, which the paper asks of a
/// shape of two notes (its §2.2.1); its third sounding, and its 7th where the
/// chord has one, so the chord's quality is heard; its frets [`fingered`];
/// the strings it sounds adjacent, so a strum crosses none it leaves silent;
/// and its root at or over [`VOICING_FLOOR`], where the keys' chords start,
/// since LOFI-BIBLE R7 keeps the bass line's register for the bass alone. The
/// floor also keeps every two of its notes over R7's low interval limits.
fn shapes(chord: &Chord) -> Vec<Shape> {
    let tones = chord.pcs();
    let quality: Vec<u8> = ([Some(chord.third), chord.seventh].into_iter().flatten())
        .map(|interval| (chord.root_pc + interval) % OCTAVE)
        .collect();
    let mut out = Vec::new();
    for low in 0..STRINGS {
        let at_floor = |&fret: &u8| pitch(low, fret) >= VOICING_FLOOR;
        for root in stops(low, &[chord.root_pc]).filter(at_floor) {
            let mut shape = [None; STRINGS];
            shape[low] = Some(root);
            let mut held = vec![pitch(low, root)];
            grow(&mut shape, &mut held, low + 1, &tones, &quality, &mut out);
        }
    }
    out
}

/// The frets on `string` that sound one of the pitch classes `pcs`.
fn stops(string: usize, pcs: &[u8]) -> impl Iterator<Item = u8> {
    (0..=TOP_FRET).filter(move |&fret| pcs.contains(&(pitch(string, fret) % OCTAVE)))
}

/// Adds to `out` `shape`, which holds the pitches `held` (its root first),
/// if it voices its chord, then each shape that grows it by `string`.
fn grow(
    shape: &mut Shape,
    held: &mut Vec<u8>,
    string: usize,
    tones: &[u8],
    quality: &[u8],
    out: &mut Vec<Shape>,
) {
    if held.len() >= FEWEST_STRINGS
        && quality
            .iter()
            .all(|pc| held.iter().any(|n| n % OCTAVE == *pc))
    {
        out.push(*shape);
    }
    if string == STRINGS || held.len() == MOST_STRINGS {
        return;
    }
    for fret in stops(string, tones) {
        let note = pitch(string, fret);
        shape[string] = Some(fret);
        let span = lowest_stop(shape).map_or(0, |low| top(shape) - low);
        if span <= HAND_SPAN && fingered(shape) && note > held[0] && !held.contains(&note) {
            held.push(note);
            grow(shape, held, string + 1, tones, quality, out);
            held.pop();
        }
    }
    shape[string] = None;
}

/// A shape's emission cost, the paper's `-β pluck(q)`: its other term, for a
/// shape off its hand-made typical forms, is the same for every shape here.
fn emission(shape: &Shape) -> f32 {
    -STRING_GAIN * sounding(shape).len() as f32
}

/// The paper's initial cost `C(q₁)`.
fn start(shape: &Shape) -> f32 {
    if top(shape) <= NUT_FRETS {
        NEAR_START
    } else {
        FAR_START
    }
}

/// The paper's transition cost `C(qₙ₊₁|qₙ)`: nothing to or from a shape that
/// stops no fret, else how far the hand's lowest stop moves, and `α` to reach
/// past [`NUT_FRETS`].
fn move_cost(from: &Shape, to: &Shape) -> f32 {
    match (lowest_stop(from), lowest_stop(to)) {
        (Some(a), Some(b)) => {
            let far = if top(to) > NUT_FRETS { FAR_MOVE } else { 0.0 };
            f32::from(a.abs_diff(b)) + far
        }
        _ => 0.0,
    }
}

/// Each chord's shape, the sequence of least cost: the paper's Viterbi
/// search over its initial, transition and emission costs. A tie keeps the
/// shape [`shapes`] lists first.
fn hand<'a>(chords: impl IntoIterator<Item = &'a Chord>) -> Vec<Shape> {
    let states: Vec<Vec<Shape>> = chords.into_iter().map(shapes).collect();
    let (first, rest) = states.split_first().expect("a loop has bars");
    let mut cost: Vec<f32> = first.iter().map(|s| start(s) + emission(s)).collect();
    let mut back: Vec<Vec<usize>> = Vec::new();
    let mut prev = first;
    for shapes in rest {
        let (next, from): (Vec<f32>, Vec<usize>) = (shapes.iter())
            .map(|s| {
                let (i, c) = (prev.iter().zip(&cost))
                    .map(|(p, c)| c + move_cost(p, s))
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .expect("every chord has a shape");
                (c + emission(s), i)
            })
            .unzip();
        cost = next;
        back.push(from);
        prev = shapes;
    }
    let (mut at, _) = (cost.iter().enumerate())
        .min_by(|a, b| a.1.total_cmp(b.1))
        .expect("every chord has a shape");
    let mut picked = vec![at];
    for from in back.iter().rev() {
        at = from[at];
        picked.push(at);
    }
    picked.reverse();
    (states.iter().zip(picked))
        .map(|(shapes, i)| shapes[i])
        .collect()
}

/// What a stroke of a figure sounds.
#[derive(Clone, Copy)]
enum Stroke {
    /// A strum across the shape.
    Strum(Way),
    /// The thumb on beat `n` of the bar.
    Thumb(usize),
    /// The `n`th finger stroke in its beat.
    Finger(usize),
}

/// The strings [`Stroke::Thumb`] alternates between, from the shape's
/// lowest: fingerstyle's thumb plays "'alternating bass' patterns on the
/// lower three strings" (<https://en.wikipedia.org/wiki/Fingerstyle_guitar>),
/// here a shape's lowest two.
const THUMB_STRINGS: usize = 2;

// a shape leaves the fingers a string over the thumb's
const _: () = assert!(FEWEST_STRINGS > THUMB_STRINGS);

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

/// One bar's figure, which a song keeps for every bar: each stroke and the
/// sixteenth it falls on, and how many sixteenths its swing pairs span, a
/// beat for eighths and an eighth for sixteenths.
struct Figure {
    strokes: Vec<(usize, Stroke)>,
    pair: usize,
}

impl Figure {
    /// Whether the stroke on `step` is a pair's second, which swing delays.
    fn swung(&self, step: usize) -> bool {
        step % self.pair == self.pair / 2
    }

    /// The strokes in a chord's `steps`, each with its sixteenth: the
    /// figure's there, and a downstroke on the first, if the figure rests on
    /// it, so a hand that changes shape inside a bar is heard to.
    fn strokes_in(&self, steps: &Range<usize>) -> Vec<(usize, Stroke)> {
        let first = steps.start - steps.start % SIXTEENTHS_PER_BAR;
        let mut strokes: Vec<_> = (self.strokes.iter())
            .map(|&(slot, stroke)| (first + slot, stroke))
            .filter(|(step, _)| steps.contains(step))
            .collect();
        if strokes.first().is_none_or(|&(step, _)| step != steps.start) {
            strokes.insert(0, (steps.start, Stroke::Strum(Way::Down)));
        }
        strokes
    }
}

/// A strumming figure: the downbeat strummed down, and each later eighth by
/// its drawn chance, down on a beat and up off it, as a strumming hand swings
/// "alternating down and up eighth note strokes"
/// (<https://en.wikipedia.org/wiki/Strum>).
fn strummed(rng: &mut NoiseStream, strums: Spread) -> Figure {
    let p = strums.draw(rng);
    let strokes = (0..EIGHTHS_PER_BAR)
        .filter(|&e| e == 0 || chance(rng, p))
        .map(|e| {
            let way = if e % 2 == 0 { Way::Down } else { Way::Up };
            (2 * e, Stroke::Strum(way))
        })
        .collect();
    Figure {
        strokes,
        pair: STEPS_PER_BEAT,
    }
}

/// A picking figure: the thumb on every beat, and each sixteenth off it
/// picked by the fingers by its drawn chance, rising through the treble
/// strings within each beat, as an arpeggio's notes sound "in a progressive
/// rising or descending order" (<https://en.wikipedia.org/wiki/Arpeggio>).
fn picked(rng: &mut NoiseStream, picks: Spread) -> Figure {
    let p = picks.draw(rng);
    let mut strokes = Vec::new();
    for beat in 0..BEATS_PER_BAR as usize {
        let on = beat * STEPS_PER_BEAT;
        strokes.push((on, Stroke::Thumb(beat)));
        let fingers = (1..STEPS_PER_BEAT).filter(|_| chance(rng, p));
        strokes.extend((fingers.enumerate()).map(|(n, step)| (on + step, Stroke::Finger(n))));
    }
    Figure {
        strokes,
        pair: STEPS_PER_EIGHTH,
    }
}

impl GuitarPart {
    /// The part over each of the loop's chords.
    pub(super) fn write(self, rng: &mut NoiseStream, spans: &[Span], beat_s: f32) -> Vec<Note> {
        let hand = hand(spans.iter().map(|span| &span.chord));
        let figure = if chance(rng, self.strum_share) {
            strummed(rng, self.strums)
        } else {
            picked(rng, self.picks)
        };
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        let eighth = 2.0 * sixteenth;
        let mut out = Vec::new();
        for (Span { steps, .. }, shape) in spans.iter().zip(&hand) {
            let strings: Vec<u8> = sounding(shape).iter().map(|s| s.1).collect();
            let mut notes: Vec<Note> = Vec::new();
            for (step, stroke) in figure.strokes_in(steps) {
                let at = comp_onset(rng, step as f32 * sixteenth, figure.swung(step), eighth);
                let vel = self.velocity.draw(rng);
                let single = |midi| Note {
                    at,
                    midi,
                    vel,
                    dur: 0.0,
                };
                match stroke {
                    Stroke::Strum(way) => notes.extend(strum(at, &strings, way, vel, beat_s)),
                    Stroke::Thumb(beat) => notes.push(single(strings[beat % THUMB_STRINGS])),
                    Stroke::Finger(n) => {
                        let trebles = &strings[THUMB_STRINGS..];
                        notes.push(single(trebles[n % trebles.len()]));
                    }
                }
            }
            // a string rings until it is struck again or the hand leaves the
            // shape for the next chord's; a shape sounds no pitch twice, so a
            // pitch is its string
            hold_until_restruck(&mut notes, steps.end as f32 * sixteenth);
            out.extend(notes);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::harmony::{Degree, chords, loops, muddy};
    use super::super::{COMP_LAG, Harmony, held_until_restruck, struck_in, struck_on};
    use super::*;

    /// A guitar finds a shape for every chord a song plays, each one the
    /// rules of [`shapes`] allow and a strum crosses whole.
    #[test]
    fn every_chord_has_a_shape_and_each_is_playable() {
        for chord in chords() {
            let found = shapes(&chord);
            assert!(!found.is_empty(), "{chord:?} has no shape");
            let tones = chord.pcs();
            for shape in &found {
                let notes: Vec<u8> = sounding(shape).iter().map(|s| s.1).collect();
                let strings: Vec<usize> = sounding(shape).iter().map(|s| s.0).collect();
                let pcs: Vec<u8> = notes.iter().map(|n| n % OCTAVE).collect();
                let low = *notes.iter().min().expect("a shape sounds");
                assert_eq!(low % OCTAVE, chord.root_pc, "{shape:?}: its root lowest");
                assert!(
                    (FEWEST_STRINGS..=MOST_STRINGS).contains(&notes.len()),
                    "{shape:?}"
                );
                assert!(
                    strings.windows(2).all(|w| w[1] == w[0] + 1),
                    "{shape:?}: a strum crosses a silent string"
                );
                assert!(
                    pcs.iter().all(|pc| tones.contains(pc)),
                    "{shape:?} off {chord:?}"
                );
                for tone in [Some(chord.third), chord.seventh].into_iter().flatten() {
                    let pc = (chord.root_pc + tone) % OCTAVE;
                    assert!(pcs.contains(&pc), "{shape:?} lacks {tone} of {chord:?}");
                }
                let stopped: Vec<u8> = shape.iter().flatten().copied().filter(|&f| f > 0).collect();
                if let (Some(hi), Some(lo)) = (stopped.iter().max(), stopped.iter().min()) {
                    assert!(hi - lo <= HAND_SPAN, "{shape:?} stretches the hand");
                }
                assert!(shape.iter().flatten().all(|&f| f <= TOP_FRET), "{shape:?}");
                for fret in 1..=TOP_FRET {
                    let at: Vec<usize> = (0..STRINGS).filter(|&s| shape[s] == Some(fret)).collect();
                    if let (Some(&lo), Some(&hi)) = (at.first(), at.last()) {
                        assert!(
                            shape[lo..=hi].iter().all(|f| f.is_some_and(|f| f >= fret)),
                            "{shape:?}: fret {fret}'s barre stops a string it must not"
                        );
                    }
                }
                for (i, &a) in notes.iter().enumerate() {
                    for &b in &notes[i + 1..] {
                        assert_ne!(a, b, "{shape:?} sounds a pitch twice");
                        assert!(!muddy(a, b), "{shape:?}: {a} and {b} sound muddy");
                    }
                }
            }
        }
    }

    /// The shapes a guitarist reaches for first, the open Cmaj7, Fmaj7, Dm7, C
    /// and Dm, are among their chords'.
    #[test]
    fn a_chords_shapes_hold_its_open_shape() {
        let (c, d_min) = (Degree::C, Degree::Dm);
        for (chord, shape) in [
            (
                c.chord(0, false),
                [None, Some(3), Some(2), Some(0), Some(0), Some(0)],
            ),
            (
                Degree::F.chord(0, false),
                [None, None, Some(3), Some(2), Some(1), Some(0)],
            ),
            (
                d_min.chord(0, false),
                [None, None, Some(0), Some(2), Some(1), Some(1)],
            ),
            (
                c.chord(0, true),
                [None, Some(3), Some(2), Some(0), Some(1), Some(0)],
            ),
            (
                d_min.chord(0, true),
                [None, None, Some(0), Some(2), Some(3), Some(1)],
            ),
        ] {
            assert!(shapes(&chord).contains(&shape), "{chord:?} lacks {shape:?}");
        }
    }

    /// The paper's costs of a hand at the nut and of one past it, an open
    /// string stopping no fret of either.
    #[test]
    fn a_hand_past_the_nut_costs_more() {
        let shape = |low: u8, high: u8| [None, Some(0), Some(low), Some(high), None, None];
        let [near, far] = [NUT_FRETS, NUT_FRETS + 1].map(|high| shape(high - 1, high));
        assert_eq!(start(&near), NEAR_START);
        assert_eq!(start(&far), FAR_START);
        for (from, to, want) in [
            (shape(1, 2), near, 2.0),
            (far, near, 1.0),
            (near, far, 1.0 + FAR_MOVE),
            (far, far, FAR_MOVE),
        ] {
            assert_eq!(move_cost(&from, &to), want, "{from:?} to {to:?}");
        }
    }

    /// The total cost of playing `hand` over its chords.
    fn cost(hand: &[Shape]) -> f32 {
        let moves: f32 = hand.windows(2).map(|w| move_cost(&w[0], &w[1])).sum();
        start(&hand[0]) + hand.iter().map(emission).sum::<f32>() + moves
    }

    /// The hand is the least costly over every loop's first three chords, the
    /// fewest whose path is traced back more than one step: no three shapes
    /// for them cost less.
    #[test]
    fn the_hand_costs_least() {
        for degrees in loops().map(<[_]>::concat) {
            for (key, triad) in [0, 5, 7].map(|key| [(key, true), (key, false)]).concat() {
                let chords = [0, 1, 2].map(|i| degrees[i % degrees.len()].chord(key, triad));
                let got = cost(&hand(&chords));
                let [a, b, c] = chords.each_ref().map(shapes);
                let least = (a.iter())
                    .flat_map(|x| b.iter().map(move |y| (x, y)))
                    .flat_map(|(x, y)| c.iter().map(move |z| cost(&[*x, *y, *z])))
                    .fold(f32::INFINITY, f32::min);
                assert_eq!(got, least, "{degrees:?} in {key}, triads {triad}");
            }
        }
    }

    /// A strumming song's part, and a picking one's, over a loop: its notes,
    /// its chords, the shape each is held in and its beat.
    fn part(strum: bool, seed: u64) -> (Vec<Note>, Vec<Span>, Vec<Shape>, f32) {
        let harmony = Harmony::draw(
            &mut NoiseStream::new(seed),
            &crate::style::HIPHOP.writing.harmony,
        );
        let guitar = GuitarPart {
            instrument: Instrument::Guitar,
            strum_share: if strum { 1.0 } else { 0.0 },
            strums: Spread::between(0.7, 1.0),
            picks: Spread::between(0.4, 1.0),
            velocity: Spread::between(0.4, 0.7),
        };
        let beat_s = 60.0 / 75.0;
        let spans = harmony.spans;
        let notes = guitar.write(&mut NoiseStream::new(seed), &spans, beat_s);
        let hand = hand(spans.iter().map(|span| &span.chord));
        (notes, spans, hand, beat_s)
    }

    /// A strum sounds its chord's whole shape, down low to high or up high to
    /// low, a string every [`STRING_GAP`] of a beat, and each chord opens on a
    /// downstroke on its first sixteenth.
    #[test]
    fn a_strum_crosses_its_shape_a_string_at_a_time() {
        for seed in 0..16 {
            let (notes, spans, hand, beat_s) = part(true, seed);
            let gap = STRING_GAP * beat_s;
            for (Span { steps, .. }, shape) in spans.iter().zip(&hand) {
                let pitches: Vec<u8> = sounding(shape).iter().map(|s| s.1).collect();
                let played = struck_in(&notes, steps, beat_s);
                assert_eq!(played.len() % pitches.len(), 0, "seed {seed} {steps:?}");
                let late = played[0].at - steps.start as f32 * beat_s * SIXTEENTH_BEATS;
                assert!(
                    late <= COMP_LAG.hi() + 1e-4,
                    "seed {seed} {steps:?}: its first stroke {late}s late"
                );
                for (k, strum) in played.chunks(pitches.len()).enumerate() {
                    let got: Vec<u8> = strum.iter().map(|n| n.midi).collect();
                    let down = got == pitches;
                    let up = got.iter().rev().eq(pitches.iter());
                    assert!(
                        down || up,
                        "seed {seed} {steps:?}: {got:?} over {pitches:?}"
                    );
                    assert!(k > 0 || down, "seed {seed} {steps:?} opens on an upstroke");
                    for w in strum.windows(2) {
                        assert!(((w[1].at - w[0].at) - gap).abs() < 1e-4, "seed {seed}");
                    }
                }
            }
        }
    }

    /// A picking song's thumb keeps every beat, on the shape's lowest string
    /// on beats 1 and 3 and its next on 2 and 4, and its fingers pick only
    /// the strings over them.
    #[test]
    fn a_picking_thumb_keeps_the_beat_on_the_bass_strings() {
        for seed in 0..16 {
            let (notes, spans, hand, beat_s) = part(false, seed);
            for (Span { steps, .. }, shape) in spans.iter().zip(&hand) {
                let strings: Vec<u8> = sounding(shape).iter().map(|s| s.1).collect();
                let bass = &strings[..THUMB_STRINGS];
                for n in struck_in(&notes, steps, beat_s) {
                    let step = struck_on(&n, beat_s);
                    let beat = step / STEPS_PER_BEAT;
                    if step.is_multiple_of(STEPS_PER_BEAT) {
                        assert_eq!(n.midi, bass[beat % THUMB_STRINGS], "seed {seed} {step}");
                    } else {
                        assert!(!bass.contains(&n.midi), "seed {seed} {step}: on the bass");
                    }
                }
                let thumbs = (struck_in(&notes, steps, beat_s).iter())
                    .filter(|n| bass.contains(&n.midi))
                    .count();
                assert_eq!(
                    thumbs,
                    steps.len() / STEPS_PER_BEAT,
                    "seed {seed} {steps:?}"
                );
            }
        }
    }

    /// A string rings until it is struck again or its chord ends, where the
    /// hand moves to the next one's shape.
    #[test]
    fn a_string_rings_until_struck_again_or_its_chord_ends() {
        for strum in [true, false] {
            for seed in 0..16 {
                let (notes, spans, _, beat_s) = part(strum, seed);
                for Span { steps, .. } in &spans {
                    let played = struck_in(&notes, steps, beat_s);
                    let end = steps.end as f32 * beat_s * SIXTEENTH_BEATS;
                    assert!(held_until_restruck(&played, end), "seed {seed} {steps:?}");
                }
            }
        }
    }

    /// A song keeps its figure: every bar strikes on the same sixteenths, but
    /// for a chord's first, where it changes inside a bar.
    #[test]
    fn a_song_keeps_its_figure_every_bar() {
        let mut added = 0;
        for strum in [true, false] {
            for seed in 0..64 {
                let (notes, spans, _, beat_s) = part(strum, seed);
                // the first bar's strokes, and where its chords change
                let mut figure: Option<(Vec<usize>, Vec<usize>)> = None;
                for bar in spans.chunk_by(|a, b| {
                    a.steps.start / SIXTEENTHS_PER_BAR == b.steps.start / SIXTEENTHS_PER_BAR
                }) {
                    let first = bar[0].steps.start;
                    let at = first..first + SIXTEENTHS_PER_BAR;
                    let struck: Vec<usize> = at
                        .filter(|&step| !struck_in(&notes, &(step..step + 1), beat_s).is_empty())
                        .map(|step| step - first)
                        .collect();
                    let changes: Vec<usize> = bar.iter().map(|s| s.steps.start - first).collect();
                    let (figure, its_changes) =
                        figure.get_or_insert_with(|| (struck.clone(), changes.clone()));
                    let apart: Vec<usize> = (0..SIXTEENTHS_PER_BAR)
                        .filter(|slot| struck.contains(slot) != figure.contains(slot))
                        .collect();
                    added += apart.len();
                    assert!(
                        (apart.iter()).all(|s| changes.contains(s) || its_changes.contains(s))
                            && changes.iter().all(|change| struck.contains(change)),
                        "seed {seed} bar at {first}: {struck:?}, not {figure:?}"
                    );
                }
            }
        }
        assert!(added > 0, "no figure rested where a chord changed");
    }
}
