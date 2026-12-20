//! A guitar's comp part, written for its six strings: each bar's chord in a
//! hand shape, the shapes chosen so the fretting hand moves least, and one
//! figure a song keeps, strummed or picked, over every bar.
//!
//! The shapes and their costs are Sakai, Segawa and Kitahara's, "Tablature
//! generation from lead sheets for finger-style solo guitar", SMC 2024
//! (<https://smcnetwork.org/smc2024/papers/SMC2024_paper_id55.pdf>, "the
//! paper" below), less its melody: a comp sounds none.

use super::{
    BEATS_PER_BAR, COMP_LAG, Chord, EIGHTHS_PER_BAR, LOW_INTERVAL_LIMITS, Note, OCTAVE,
    SIXTEENTH_BEATS, STEPS_PER_BEAT, SWING_COMP, Spread, chance, pick, shell_of, swing_delay,
};
use crate::dsp::NoiseStream;

/// A guitar's part.
#[derive(Clone, Copy)]
pub(crate) struct GuitarPart {
    /// The share of its songs that strum; the rest pick.
    pub(crate) strum_share: f32,
    /// The share of a bar's eighths after its downbeat a strumming song
    /// strums, drawn once a song.
    pub(crate) strums: Spread,
    /// The share of a bar's sixteenths off the beat a picking song's fingers
    /// pick, drawn once a song.
    pub(crate) picks: Spread,
    pub(crate) velocity: Spread,
}

/// The strings, low to high.
const STRINGS: usize = 6;

/// Standard tuning's open strings, low to high: "E2 A2 D3 G3 B3 E4"
/// (<https://en.wikipedia.org/wiki/Standard_tuning>).
pub(super) const OPEN: [u8; STRINGS] = [40, 45, 50, 55, 59, 64];

/// A hand shape: the fret each string is stopped at, low to high, 0 open and
/// `None` unplayed, the paper's fingering vector `v` (its §2.1).
type Shape = [Option<u8>; STRINGS];

/// The highest fret a shape stops, the paper's `v(m) = 1, ..., 14`.
pub(super) const TOP_FRET: u8 = 14;

/// How far apart a shape's stopped frets lie at most: the paper's "within
/// three frets".
const HAND_SPAN: u8 = 3;

/// The fewest strings a shape sounds: the root, and the chord's third and
/// seventh, which say which chord it is.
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
/// too many strings; at half a fret of the hand's move a string, no song of
/// hiphop's first 256 leaves the first seven frets for an extra string
/// (opinion).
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

/// Whether two notes sound clear together: the lower one at or over its
/// interval's floor in [`LOW_INTERVAL_LIMITS`].
fn clear(a: u8, b: u8) -> bool {
    let (lo, hi) = (a.min(b), a.max(b));
    (LOW_INTERVAL_LIMITS.get(usize::from(hi - lo))).is_none_or(|&floor| lo >= floor)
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

/// Every shape that voices `chord`, the paper's playable set narrowed to it
/// (its §2.2, §2.3): the chord's root lowest, every other note one of its
/// tones over it, its third and seventh sounding, its stopped frets within
/// [`HAND_SPAN`] of each other and [`fingered`], and no pitch on two strings.
/// The strings it sounds are adjacent, so a strum crosses none it leaves
/// silent (opinion), and every two of its notes sound clear together.
fn shapes(chord: &Chord) -> Vec<Shape> {
    let tones = chord.notes.map(|n| n % OCTAVE);
    let (third, seventh) = shell_of(chord);
    let quality = [third % OCTAVE, seventh % OCTAVE];
    let mut out = Vec::new();
    for low in 0..STRINGS {
        for root in stops(low, &[chord.root_pc]) {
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
    tones: &[u8; 4],
    quality: &[u8; 2],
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
        let stopped = shape.iter().flatten().filter(|&&f| f > 0);
        let span = stopped
            .clone()
            .max()
            .zip(stopped.min())
            .map_or(0, |(hi, lo)| hi - lo);
        if span <= HAND_SPAN
            && fingered(shape)
            && note > held[0]
            && !held.contains(&note)
            && held.iter().all(|&n| clear(n, note))
        {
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
fn hand(chords: &[Chord]) -> Vec<Shape> {
    let states: Vec<Vec<Shape>> = chords.iter().map(shapes).collect();
    let Some((first, rest)) = states.split_first() else {
        return Vec::new();
    };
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
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stroke {
    /// A strum down the shape, its strings low to high, or up it, high to
    /// low: "An upstrum generally produces a descending arpeggiated chord"
    /// (<https://patents.google.com/patent/US7420114B1/en>).
    Down,
    Up,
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
/// its period the time between strokes, here an eighth.
const STRUM_SHARE: f32 = 0.022;

/// An upstroke's velocity under a downstroke's: the strum's downstrokes fall
/// on the beat (opinion).
const UPSTROKE_SOFTER: f32 = 0.8;

/// The sixteenths in a bar.
const SIXTEENTHS_PER_BAR: usize = 2 * EIGHTHS_PER_BAR;

/// One bar's figure, which a song keeps for every bar: each stroke and the
/// sixteenth it falls on, and how many sixteenths its swing pairs span, a
/// beat for eighths and an eighth for sixteenths.
struct Figure {
    strokes: Vec<(usize, Stroke)>,
    pair: usize,
}

impl Figure {
    /// Whether the stroke on `slot` is a pair's second, which swing delays.
    fn swung(&self, slot: usize) -> bool {
        slot % self.pair == self.pair / 2
    }
}

/// `n` of `slots`, each as likely as the next, in order.
fn chosen(rng: &mut NoiseStream, mut slots: Vec<usize>, n: usize) -> Vec<usize> {
    for i in 0..n {
        let j = i + pick(rng, slots.len() - i);
        slots.swap(i, j);
    }
    slots.truncate(n);
    slots.sort_unstable();
    slots
}

/// A strumming figure: the downbeat strummed down, and its drawn share of
/// the bar's later eighths, down on a beat and up off it, as a strumming
/// hand swings "alternating down and up eighth note strokes"
/// (<https://en.wikipedia.org/wiki/Strum>).
fn strummed(rng: &mut NoiseStream, share: Spread) -> Figure {
    let later: Vec<usize> = (1..EIGHTHS_PER_BAR).collect();
    let n = (share.draw(rng) * later.len() as f32).round() as usize;
    let eighths = std::iter::once(0).chain(chosen(rng, later, n));
    let strokes = eighths
        .map(|e| (2 * e, if e % 2 == 0 { Stroke::Down } else { Stroke::Up }))
        .collect();
    Figure {
        strokes,
        pair: STEPS_PER_BEAT,
    }
}

/// A picking figure: the thumb on every beat, and its drawn share of the
/// sixteenths off the beat picked by the fingers, rising through the treble
/// strings within each beat, as an arpeggio's notes sound "in a progressive
/// rising or descending order" (<https://en.wikipedia.org/wiki/Arpeggio>).
fn picked(rng: &mut NoiseStream, share: Spread) -> Figure {
    let off: Vec<usize> = (0..SIXTEENTHS_PER_BAR)
        .filter(|slot| slot % STEPS_PER_BEAT != 0)
        .collect();
    let n = (share.draw(rng) * off.len() as f32).round() as usize;
    let fingers = chosen(rng, off, n);
    let mut strokes = Vec::new();
    for beat in 0..SIXTEENTHS_PER_BAR / STEPS_PER_BEAT {
        let on = beat * STEPS_PER_BEAT;
        strokes.push((on, Stroke::Thumb(beat)));
        let in_beat = fingers
            .iter()
            .filter(|&&slot| slot / STEPS_PER_BEAT == beat);
        strokes.extend(
            in_beat
                .enumerate()
                .map(|(n, &slot)| (slot, Stroke::Finger(n))),
        );
    }
    Figure {
        strokes,
        pair: STEPS_PER_BEAT / 2,
    }
}

impl GuitarPart {
    /// The part over each bar's chord.
    pub(super) fn write(self, rng: &mut NoiseStream, bars: &[Chord], beat_s: f32) -> Vec<Note> {
        let hand = hand(bars);
        let figure = if chance(rng, self.strum_share) {
            strummed(rng, self.strums)
        } else {
            picked(rng, self.picks)
        };
        let bar_s = beat_s * BEATS_PER_BAR;
        let sixteenth = beat_s * SIXTEENTH_BEATS;
        let eighth = 2.0 * sixteenth;
        let mut out = Vec::new();
        for (bar, shape) in hand.iter().enumerate() {
            let start = bar as f32 * bar_s;
            let strings = sounding(shape);
            let mut notes: Vec<Note> = Vec::new();
            for &(slot, stroke) in &figure.strokes {
                let mut at = start + slot as f32 * sixteenth;
                if figure.swung(slot) {
                    at += swing_delay(SWING_COMP, eighth);
                }
                at += COMP_LAG.draw(rng);
                let vel = self.velocity.draw(rng);
                let struck: Vec<(f32, u8, f32)> = match stroke {
                    Stroke::Down | Stroke::Up => {
                        let (order, vel): (Vec<u8>, f32) = if stroke == Stroke::Down {
                            (strings.iter().map(|s| s.1).collect(), vel)
                        } else {
                            (
                                strings.iter().rev().map(|s| s.1).collect(),
                                vel * UPSTROKE_SOFTER,
                            )
                        };
                        let gap = STRUM_SHARE * eighth;
                        (order.into_iter().enumerate())
                            .map(|(k, midi)| (at + k as f32 * gap, midi, vel))
                            .collect()
                    }
                    Stroke::Thumb(beat) => vec![(at, strings[beat % THUMB_STRINGS].1, vel)],
                    Stroke::Finger(n) => {
                        let trebles = &strings[THUMB_STRINGS..];
                        vec![(at, trebles[n % trebles.len()].1, vel)]
                    }
                };
                notes.extend(struck.into_iter().map(|(at, midi, vel)| Note {
                    at,
                    midi,
                    vel,
                    dur: 0.0,
                }));
            }
            // a string rings until it is struck again or the hand leaves the
            // shape for the next bar's; a shape sounds no pitch twice, so a
            // pitch is its string
            let end = start + bar_s;
            for i in 0..notes.len() {
                let next = (notes[i + 1..].iter())
                    .find(|n| n.midi == notes[i].midi)
                    .map_or(end, |n| n.at);
                notes[i].dur = next.min(end) - notes[i].at;
            }
            out.extend(notes);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{GEN_LOOP_BARS, MAJOR_LOOPS, MINOR_LOOPS};
    use super::*;

    /// Every chord the grammars voice, in every key.
    fn chords() -> impl Iterator<Item = Chord> {
        (MAJOR_LOOPS.iter().chain(&MINOR_LOOPS))
            .flat_map(|l| l.iter())
            .flat_map(|degree| (0..OCTAVE).map(|key| degree.voiced(key)))
    }

    /// A guitar finds a shape for every chord a song plays, each one the
    /// paper's playable set holds and a strum crosses whole.
    #[test]
    fn every_chord_has_a_shape_and_each_is_playable() {
        for chord in chords() {
            let found = shapes(&chord);
            assert!(!found.is_empty(), "{chord:?} has no shape");
            let tones = chord.notes.map(|n| n % OCTAVE);
            let (third, seventh) = shell_of(&chord);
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
                for tone in [third, seventh] {
                    assert!(pcs.contains(&(tone % OCTAVE)), "{shape:?} lacks {tone}");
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
                        assert!(clear(a, b), "{shape:?}: {a} and {b} sound muddy");
                    }
                }
            }
        }
    }

    /// The shapes a guitarist reaches for first are among a chord's: the
    /// open Cmaj7 (x32000), Am7 (x02010) and Dm7 (xx0211).
    #[test]
    fn a_chords_shapes_hold_its_open_shape() {
        let c = super::super::C.voiced(0);
        let a_min = super::super::A_MIN.voiced(0);
        let d_min = super::super::D_MIN.voiced(0);
        for (chord, shape) in [
            (c, [None, Some(3), Some(2), Some(0), Some(0), Some(0)]),
            (a_min, [None, Some(0), Some(2), Some(0), Some(1), Some(0)]),
            (d_min, [None, None, Some(0), Some(2), Some(1), Some(1)]),
        ] {
            assert!(shapes(&chord).contains(&shape), "{chord:?} lacks {shape:?}");
        }
    }

    /// The total cost of playing `hand` over its chords.
    fn cost(hand: &[Shape]) -> f32 {
        let moves: f32 = hand.windows(2).map(|w| move_cost(&w[0], &w[1])).sum();
        start(&hand[0]) + hand.iter().map(emission).sum::<f32>() + moves
    }

    /// The hand is the least costly over a loop's chords: no pair of shapes
    /// for its first two chords costs less.
    #[test]
    fn the_hand_costs_least() {
        for degrees in MAJOR_LOOPS.iter().chain(&MINOR_LOOPS) {
            for key in [0, 5, 7] {
                let chords = [degrees[0].voiced(key), degrees[1].voiced(key)];
                let got = cost(&hand(&chords));
                let (a, b) = (shapes(&chords[0]), shapes(&chords[1]));
                let least = (a.iter())
                    .flat_map(|x| b.iter().map(move |y| cost(&[*x, *y])))
                    .fold(f32::INFINITY, f32::min);
                assert_eq!(got, least, "{degrees:?} in {key}");
            }
        }
    }

    /// A strumming song's part, and a picking one's, over a loop.
    fn part(strum: bool, seed: u64) -> (Vec<Note>, Vec<Shape>, f32) {
        let harmony = super::super::harmony(
            &mut NoiseStream::new(seed),
            &crate::style::HIPHOP.writing.harmony,
        );
        let guitar = GuitarPart {
            strum_share: if strum { 1.0 } else { 0.0 },
            strums: Spread::between(0.7, 1.0),
            picks: Spread::between(0.4, 1.0),
            velocity: Spread::between(0.4, 0.7),
        };
        let beat_s = 60.0 / 75.0;
        let bars = harmony.bars;
        let notes = guitar.write(&mut NoiseStream::new(seed), &bars, beat_s);
        (notes, hand(&bars), beat_s)
    }

    /// The notes of `notes` in bar `bar`.
    fn in_bar(notes: &[Note], bar: usize, beat_s: f32) -> Vec<Note> {
        let bar_s = beat_s * BEATS_PER_BAR;
        let range = bar as f32 * bar_s..(bar + 1) as f32 * bar_s;
        notes
            .iter()
            .copied()
            .filter(|n| range.contains(&n.at))
            .collect()
    }

    /// A strum sounds its bar's whole shape, down low to high or up high to
    /// low, a string every [`STRUM_SHARE`] of an eighth, and each bar opens
    /// on a downstroke.
    #[test]
    fn a_strum_crosses_its_shape_a_string_at_a_time() {
        for seed in 0..16 {
            let (notes, hand, beat_s) = part(true, seed);
            let gap = STRUM_SHARE * beat_s / 2.0;
            for (bar, shape) in hand.iter().enumerate() {
                let pitches: Vec<u8> = sounding(shape).iter().map(|s| s.1).collect();
                let played = in_bar(&notes, bar, beat_s);
                assert_eq!(played.len() % pitches.len(), 0, "seed {seed} bar {bar}");
                for (k, strum) in played.chunks(pitches.len()).enumerate() {
                    let got: Vec<u8> = strum.iter().map(|n| n.midi).collect();
                    let down = got == pitches;
                    let up = got.iter().rev().eq(pitches.iter());
                    assert!(
                        down || up,
                        "seed {seed} bar {bar}: {got:?} over {pitches:?}"
                    );
                    assert!(k > 0 || down, "seed {seed} bar {bar} opens on an upstroke");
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
            let (notes, hand, beat_s) = part(false, seed);
            for (bar, shape) in hand.iter().enumerate() {
                let strings: Vec<u8> = sounding(shape).iter().map(|s| s.1).collect();
                let played = in_bar(&notes, bar, beat_s);
                let bar_start = bar as f32 * beat_s * BEATS_PER_BAR;
                for beat in 0..4 {
                    let on = bar_start + beat as f32 * beat_s;
                    let thumb = played
                        .iter()
                        .find(|n| {
                            (n.at - on - COMP_LAG.base) >= -1e-4 && n.at - on <= COMP_LAG.hi()
                        })
                        .unwrap_or_else(|| {
                            panic!("seed {seed} bar {bar}: no thumb on beat {beat}")
                        });
                    assert_eq!(
                        thumb.midi,
                        strings[beat % THUMB_STRINGS],
                        "seed {seed} bar {bar}"
                    );
                }
                let bass = &strings[..THUMB_STRINGS];
                let off_beat = played.iter().filter(|n| {
                    let beats = (n.at - bar_start) / beat_s;
                    beats - beats.floor() > SIXTEENTH_BEATS / 2.0
                });
                for n in off_beat {
                    assert!(
                        !bass.contains(&n.midi),
                        "seed {seed} bar {bar}: a finger on the bass"
                    );
                }
            }
        }
    }

    /// A string rings until it is struck again or its bar ends, where the
    /// hand moves to the next bar's shape.
    #[test]
    fn a_string_rings_until_struck_again_or_its_bar_ends() {
        for strum in [true, false] {
            for seed in 0..16 {
                let (notes, _, beat_s) = part(strum, seed);
                for bar in 0..GEN_LOOP_BARS {
                    let played = in_bar(&notes, bar, beat_s);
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

    /// A song keeps its figure: every bar strikes on the same sixteenths.
    #[test]
    fn a_song_keeps_its_figure_every_bar() {
        for strum in [true, false] {
            for seed in 0..16 {
                let (notes, hand, beat_s) = part(strum, seed);
                let sixteenth = beat_s * SIXTEENTH_BEATS;
                let slots = |bar: usize| -> Vec<usize> {
                    let start = bar as f32 * beat_s * BEATS_PER_BAR;
                    let size = if strum { sounding(&hand[bar]).len() } else { 1 };
                    (in_bar(&notes, bar, beat_s).chunks(size))
                        .map(|stroke| ((stroke[0].at - start) / sixteenth) as usize)
                        .collect()
                };
                for bar in 1..GEN_LOOP_BARS {
                    assert_eq!(slots(bar), slots(0), "seed {seed} bar {bar}");
                }
            }
        }
    }
}
