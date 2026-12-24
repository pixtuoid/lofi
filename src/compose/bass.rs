//! A bass's part: a line that follows the drums' kicks. Every chord has its
//! root on its first sixteenth; then notes with its other kicks and on the
//! eighths no kick is near, by its style's chances, the root again or another
//! of the chord's tones; and before a new chord a pickup may end it. Each
//! note is held to the next. Its chances, tones, pickups and lag are the
//! playlists' bass stems' (LOFI-BIBLE §3).

use std::collections::BTreeMap;

use super::drums::kicks_by_step;
use super::{
    BEATS_PER_BAR, GEN_LOOP_BARS, Hit, Note, OCTAVE, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR,
    STEPS_PER_EIGHTH, Span, Spread, VOICING_FLOOR, in_octave_from, kind,
};
use crate::dsp::NoiseStream;

/// A bass's part, played as its style's tracks play theirs.
pub(crate) struct BassPart {
    /// The chance a kick after a chord's first sixteenth has a note struck
    /// with it, drawn once a song: the tracks' run from almost none of their
    /// kicks to most.
    pub(crate) on_kick_p: Spread,
    /// The chance an eighth no kick is near has a note, drawn once a song.
    pub(crate) off_kick_p: Spread,
    /// The chance a note after a chord's first, a pickup aside, is another of
    /// the chord's tones, by [`BASS_TONE_WEIGHTS`], not the root again.
    pub(crate) tone_p: f32,
    /// The chance a chord before a new one ends in one of the [`PICKUPS`].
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
pub(super) const DOWNBEAT_VELOCITY: Spread = Spread::between(0.55, 0.75);

/// How far under a downbeat's a later note's velocity is (opinion).
const LATER_SOFTER: f32 = 0.2;
pub(super) const LATER_VELOCITY: Spread = Spread {
    base: DOWNBEAT_VELOCITY.base - LATER_SOFTER,
    ..DOWNBEAT_VELOCITY
};

/// The velocity of a note on the sixteenth `step`.
pub(super) fn velocity(step: usize) -> Spread {
    if step.is_multiple_of(SIXTEENTHS_PER_BAR) {
        DOWNBEAT_VELOCITY
    } else {
        LATER_VELOCITY
    }
}

/// How often a note after a chord's first that leaves the root plays the
/// chord's third, its fifth, and its 7th where it has one: one table for both
/// styles, each tone weighed between the two playlists' shares (LOFI-BIBLE §3).
const BASS_TONE_WEIGHTS: [u32; 3] = [2, 3, 2];

/// How long a pickup into the next chord lasts: the chord's last eighth.
const PICKUP_STEPS: usize = STEPS_PER_EIGHTH;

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
    /// When a note written on the sixteenth `step` sounds: behind the one of
    /// `kicks` there, or behind the grid, which without a kick stays straight,
    /// however the kicks swing (LOFI-BIBLE §3).
    pub(super) fn onset(
        &self,
        rng: &mut NoiseStream,
        step: usize,
        kicks: &BTreeMap<usize, f32>,
        beat_s: f32,
    ) -> f32 {
        let on_grid = step as f32 * (SIXTEENTH_BEATS * beat_s);
        self.lag
            .after(kicks.get(&step).copied().unwrap_or(on_grid), rng)
    }

    /// The part over the loop, its kicks those of `drums`.
    pub(super) fn write(
        &self,
        rng: &mut NoiseStream,
        spans: &[Span],
        drums: &[Hit],
        beat_s: f32,
    ) -> Vec<Note> {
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
        let nexts = spans.iter().cycle().skip(1);
        for (Span { steps, chord }, Span { chord: next, .. }) in spans.iter().zip(nexts) {
            let figure = &figures[BASS_FIGURES[steps.start / SIXTEENTHS_PER_BAR]];
            let tones: Vec<(u8, u32)> = (chord.pcs().into_iter().skip(1))
                .zip(BASS_TONE_WEIGHTS)
                .collect();
            // on more chords' first 16ths than the tracks' basses play, so that a
            // chord never starts without its root in the bass (opinion)
            line.push((steps.start, bass_pitch(chord.root_pc)));
            for step in steps.clone().skip(1) {
                if step == steps.end - PICKUP_STEPS
                    && next.root_pc != chord.root_pc
                    && figure.pickup < self.pickup_p
                {
                    let from_root = kind(figure.pickup / self.pickup_p, &PICKUPS);
                    let pickup = bass_pitch(next.root_pc).saturating_add_signed(from_root);
                    // under the window's lowest root there is no semitone to play
                    line.push((step, pickup.max(BASS_LOW)));
                    break;
                }
                let slot = step % SIXTEENTHS_PER_BAR;
                if figure.starts[slot] < starts_p(step) {
                    let tone = figure.tones[slot];
                    let pc = if tone < self.tone_p {
                        kind(tone / self.tone_p, &tones)
                    } else {
                        chord.root_pc
                    };
                    line.push((step, bass_pitch(pc)));
                }
            }
        }
        let mut notes: Vec<Note> = Vec::with_capacity(line.len());
        for (onset, midi) in line {
            let at = self.onset(rng, onset, &kicks, beat_s);
            if let Some(last) = notes.last_mut() {
                last.dur = at - last.at;
            }
            notes.push(Note {
                at,
                midi,
                vel: velocity(onset).draw(rng),
                // to the loop's end, unless a note follows
                dur: beat_s * BEATS_PER_BAR * GEN_LOOP_BARS as f32 - at,
            });
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ops::Range;

    use super::super::tests::{BAND_SIGMAS, SHARE_SEEDS, SWEEP, songs};
    use super::super::{Chord, DrumKind, Harmony, Score, compose, composed, struck_on};
    use super::*;
    use crate::style::{HIPHOP, SLEEP, STYLES};

    /// Well over what rounding puts between two readings of one time in a loop.
    const ROUNDING_S: f32 = 1e-4;

    /// The 16th of the loop each of a line's `notes` is struck on.
    fn steps(notes: &[Note], beat_s: f32) -> Vec<usize> {
        notes.iter().map(|n| struck_on(n, beat_s)).collect()
    }

    fn bass_steps(s: &Score) -> Vec<usize> {
        steps(&s.bass, s.beat_s())
    }

    /// The 16th and the pitch of each note `part` writes over `s`, whose chords
    /// are `h`'s.
    fn written(part: &BassPart, seed: u64, s: &Score, h: &Harmony) -> Vec<(usize, u8)> {
        let line = part.write(&mut NoiseStream::new(seed), &h.spans, &s.drums, s.beat_s());
        let pitches = line.iter().map(|note| note.midi);
        steps(&line, s.beat_s()).into_iter().zip(pitches).collect()
    }

    /// No less than the variance of how many of `n` slots play at chance `p`:
    /// the bars that share a figure share its draws, one draw for at most
    /// `a_bar` of a bar's slots, and each bar is counted as if its figure had
    /// as many bars as the commonest one.
    fn figures_var(n: f64, p: f64, a_bar: usize) -> f64 {
        let bars_of = |figure| BASS_FIGURES.iter().filter(|&&f| f == figure).count();
        let shared = a_bar * (0..FIGURE_COUNT).map(bars_of).max().unwrap();
        shared as f64 * n * p * (1.0 - p)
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

    /// The chord after `span`'s, the loop's first after its last.
    fn next_chord<'a>(h: &'a Harmony, span: &Span) -> &'a Chord {
        h.chord_at(span.steps.end % (GEN_LOOP_BARS * SIXTEENTHS_PER_BAR))
    }

    /// Whether a new chord follows `span`'s.
    fn moves_on(h: &Harmony, span: &Span) -> bool {
        next_chord(h, span).root_pc != span.chord.root_pc
    }

    /// The 16ths of the loop its chords start on.
    fn chord_starts(h: &Harmony) -> impl Iterator<Item = usize> {
        h.spans.iter().map(|span| span.steps.start)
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
    /// any 16th but a chord's first, a kick or an eighth no kick is near would be
    /// a rhythm of the bass's own.
    #[test]
    fn every_kick_and_free_eighth_may_have_a_bass_note() {
        let part = BassPart {
            on_kick_p: Spread::only(1.0),
            off_kick_p: Spread::only(1.0),
            pickup_p: 0.0,
            ..HIPHOP.writing.bass
        };
        for (style, seed) in songs() {
            let (s, h) = composed(style, seed);
            let kicks = kick_steps(&s);
            let places: BTreeSet<usize> = chord_starts(&h)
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
            // a kick after a chord's first 16th and an eighth no kick is near: how
            // many there are, how many have a note, and the first count's square
            // summed over the songs
            let mut counts = [(bass.on_kick_p, 0, 0, 0), (bass.off_kick_p, 0, 0, 0)];
            for seed in 0..SHARE_SEEDS {
                let (s, h) = composed(style, seed);
                let struck: BTreeSet<usize> = bass_steps(&s).into_iter().collect();
                // a chord always starts on its root, and a pickup may take its
                // last eighth
                let by_chance = |onset: &usize| {
                    let span = h.span_at(*onset);
                    let Range { start, end } = span.steps;
                    *onset != start && !(moves_on(&h, span) && *onset >= end - PICKUP_STEPS)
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
                let (n, width) = (slots as f64, f64::from(p.span));
                let p = f64::from(p.base) + width / 2.0;
                // each song draws its own chance, uniform over the width, which
                // adds this to the variance
                let drawn = width.powi(2) / 12.0 * squares as f64;
                let sd = (figures_var(n, p, 1) + drawn).sqrt();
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
                off_kick_p: Spread::only(0.0),
                pickup_p: 0.0,
                ..HIPHOP.writing.bass
            },
            |off_kick_p| BassPart {
                on_kick_p: Spread::only(0.0),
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
                        let later = |p| written(&part(p), *seed, s, h).len() - h.spans.len();
                        let places = later(Spread::only(1.0));
                        (places > 0).then(|| later(p) as f64 / places as f64)
                    })
                    .collect();
                let n = shares.len() as f64;
                let mean = shares.iter().sum::<f64>() / n;
                shares.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n
            };
            let own = variance(Spread::between(0.0, 1.0));
            let shared = variance(Spread::only(0.5));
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
            on_kick_p: Spread::only(1.0),
            off_kick_p: Spread::only(1.0),
            tone_p: LEAVES_P,
            pickup_p: 0.0,
            ..*bass
        };
        let pickups = BassPart {
            on_kick_p: Spread::only(0.0),
            off_kick_p: Spread::only(0.0),
            pickup_p: LEAVES_P,
            ..*bass
        };
        // how often each tone and pickup played, how often its weight says, and
        // that count's variance
        let mut played = [[0.0; 3]; BASS_TONE_WEIGHTS.len()];
        let mut picked = [[0.0; 3]; PICKUPS.len()];
        let count = |counts: &mut [f64; 3], hit: bool, weight: u32, total: u32, a_bar| {
            let p = f64::from(LEAVES_P) * f64::from(weight) / f64::from(total);
            counts[0] += f64::from(u8::from(hit));
            counts[1] += p;
            counts[2] += figures_var(1.0, p, a_bar);
        };
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(&HIPHOP, seed);
            for (onset, midi) in written(&tones, seed, &s, &h) {
                let Span { steps, chord } = h.span_at(onset);
                if onset == steps.start {
                    continue;
                }
                let over_root = &chord.pcs()[1..];
                let total = BASS_TONE_WEIGHTS[..over_root.len()].iter().sum();
                for ((counts, &pc), weight) in
                    played.iter_mut().zip(over_root).zip(BASS_TONE_WEIGHTS)
                {
                    count(counts, midi == bass_pitch(pc), weight, total, 1);
                }
            }
            let line = written(&pickups, seed, &s, &h);
            for span @ Span { steps, .. } in &h.spans {
                let root = bass_pitch(next_chord(&h, span).root_pc);
                // into the window's lowest root, a semitone under plays the root
                if !moves_on(&h, span) || root == BASS_LOW {
                    continue;
                }
                let last = steps.end - PICKUP_STEPS;
                let total = PICKUPS.iter().map(|(_, weight)| weight).sum();
                for (counts, (from_root, weight)) in picked.iter_mut().zip(PICKUPS) {
                    let pickup = (last, root.saturating_add_signed(from_root));
                    // one draw for every chord of its bar
                    let a_bar = SIXTEENTHS_PER_BAR / steps.len();
                    count(counts, line.contains(&pickup), weight, total, a_bar);
                }
            }
        }
        for (what, counts) in [("tones", played), ("pickups", picked)] {
            for [hits, expected, var] in counts {
                assert!(
                    (hits - expected).abs() <= BAND_SIGMAS * var.sqrt(),
                    "{what}: {hits} vs {expected:.1} in {counts:.1?}"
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
            on_kick_p: Spread::only(0.5),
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
            let starts: BTreeSet<usize> = chord_starts(&h).collect();
            for first in (0..GEN_LOOP_BARS).map(|bar| bar * SIXTEENTHS_PER_BAR) {
                let on_root = |slot: usize| {
                    let root = bass_pitch(h.chord_at(first + slot).root_pc);
                    line.get(&(first + slot)).map(|&midi| midi == root)
                };
                // a chord's first 16th plays its root whatever its draw
                let drawn = |slot: usize| !starts.contains(&(first + slot));
                for (a, b) in later_pairs().filter(|&(a, b)| drawn(a) && drawn(b)) {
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
            on_kick_p: Spread::only(0.5),
            tone_p: 0.5,
            pickup_p: 0.5,
            ..HIPHOP.writing.bass
        };
        // on the same draws, one whose only later notes are the first's pickups
        let pickups = BassPart {
            on_kick_p: Spread::only(0.0),
            ..part
        };
        // the 16ths struck after a chord's first, and those struck off the root,
        // under the chords before a new one that no pickup ends
        let (mut struck, mut off_root) = (BTreeSet::new(), BTreeSet::new());
        for seed in 0..SHARE_SEEDS {
            let (s, h) = kicked_on_every_16th(seed);
            let picked: BTreeSet<usize> = (written(&pickups, seed, &s, &h).into_iter())
                .map(|(onset, _)| (onset, h.span_at(onset).steps.start))
                .filter(|(onset, start)| onset != start)
                .map(|(_, start)| start)
                .collect();
            for (onset, midi) in written(&part, seed, &s, &h) {
                let span @ Span { steps, chord } = h.span_at(onset);
                if onset != steps.start && moves_on(&h, span) && !picked.contains(&steps.start) {
                    struck.insert(onset % SIXTEENTHS_PER_BAR);
                    if midi != bass_pitch(chord.root_pc) {
                        off_root.insert(onset % SIXTEENTHS_PER_BAR);
                    }
                }
            }
        }
        for slot in 1..SIXTEENTHS_PER_BAR {
            assert!(
                struck.contains(&slot),
                "16th {slot} is silent without a pickup"
            );
            assert!(
                off_root.contains(&slot),
                "16th {slot} is a root without a pickup"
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

    /// A pickup under a chord that stays would leave that chord to lead into it
    /// again.
    #[test]
    fn a_bass_may_pick_up_into_any_new_chord_and_no_other() {
        let part = BassPart {
            on_kick_p: Spread::only(0.0),
            off_kick_p: Spread::only(0.0),
            pickup_p: 1.0,
            ..HIPHOP.writing.bass
        };
        let mut staying = 0;
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(&HIPHOP, seed);
            let line = written(&part, seed, &s, &h);
            for span in &h.spans {
                let last = span.steps.end - PICKUP_STEPS;
                let picks_up = line.iter().any(|&(onset, _)| onset == last);
                assert_eq!(picks_up, moves_on(&h, span), "seed {seed}: {span:?}");
                staying += u32::from(!picks_up);
            }
        }
        assert!(staying > 0, "no chord stays for a second bar");
    }

    /// A note of the old chord struck after a pickup would take back the chord
    /// it had just moved to.
    #[test]
    fn a_pickup_ends_its_chord() {
        let part = BassPart {
            on_kick_p: Spread::only(1.0),
            pickup_p: 1.0,
            ..HIPHOP.writing.bass
        };
        let mut kicks_after = 0;
        for seed in 0..SHARE_SEEDS {
            let (s, h) = composed(&HIPHOP, seed);
            let (line, kicks) = (written(&part, seed, &s, &h), kick_steps(&s));
            for Span { steps, .. } in h.spans.iter().filter(|span| moves_on(&h, span)) {
                let after = steps.end - PICKUP_STEPS + 1..steps.end;
                kicks_after += kicks.range(after.clone()).count();
                assert!(
                    !line.iter().any(|(onset, _)| after.contains(onset)),
                    "seed {seed}: the chord of {steps:?} plays on after its pickup"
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
            into_the_lowest_root += (h.spans.iter())
                .filter(|span| {
                    moves_on(&h, span) && bass_pitch(next_chord(&h, span).root_pc) == BASS_LOW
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

    /// A bar's kicks and notes on the 16ths [`figured_bars`] compares.
    #[derive(Debug, PartialEq)]
    struct FiguredBar {
        /// The bar's 16ths a kick strikes.
        kicks: Vec<usize>,
        /// Each note's 16th of the bar, and whether it leaves its chord's root.
        /// Not which tone it leaves for: one draw picks different tones in a
        /// triad and in a chord with its 7th.
        notes: Vec<(usize, bool)>,
    }

    /// Each of `bars` as it plays its figure, but for the 16ths a chord of
    /// either bar sets: where it starts, on its root, and its last eighth, where
    /// a pickup sounds only before a new chord.
    fn figured_bars(
        h: &Harmony,
        kicks: &BTreeSet<usize>,
        line: &[(usize, u8)],
        bars: [usize; 2],
    ) -> [FiguredBar; 2] {
        let by_figures = |slot: usize| {
            bars.iter().all(|bar| {
                let onset = bar * SIXTEENTHS_PER_BAR + slot;
                let steps = &h.span_at(onset).steps;
                onset != steps.start && onset < steps.end - PICKUP_STEPS
            })
        };
        bars.map(|bar| {
            let slot = |onset: usize| {
                let slot = onset % SIXTEENTHS_PER_BAR;
                (onset / SIXTEENTHS_PER_BAR == bar && by_figures(slot)).then_some(slot)
            };
            let kicks = kicks.iter().filter_map(|&onset| slot(onset)).collect();
            let notes = (line.iter())
                .filter_map(|&(onset, midi)| {
                    let root = bass_pitch(h.chord_at(onset).root_pc);
                    slot(onset).map(|slot| (slot, midi != root))
                })
                .collect();
            FiguredBar { kicks, notes }
        })
    }

    /// A bass whose bars never came round would never settle into a line: the
    /// tracks' basses repeat a bar's rhythm most from the statement before.
    #[test]
    fn a_bass_repeats_its_figures() {
        // chances that leave each draw as likely one way as the other
        let part = BassPart {
            on_kick_p: Spread::only(0.5),
            off_kick_p: Spread::only(0.5),
            tone_p: 0.5,
            pickup_p: 0.5,
            ..HIPHOP.writing.bass
        };
        let mut over_the_same_chords = 0;
        for (style, seed) in songs() {
            let (s, h) = composed(style, seed);
            let (line, kicks) = (written(&part, seed, &s, &h), kick_steps(&s));
            for (one, two) in [(0, 2), (0, 4), (0, 6), (1, 5)] {
                let (song, bars) = (
                    format!("{} seed {seed}: bars {one}, {two}", style.name),
                    [one, two],
                );
                let [first, again] = figured_bars(&h, &kicks, &line, bars);
                assert_eq!(first, again, "{song}");
                // over the same chords, and into the same next one, the notes
                // come round too, a pickup among them
                let [chords_one, chords_two] = bars.map(|bar| -> Vec<&Chord> {
                    (bar * SIXTEENTHS_PER_BAR..=(bar + 1) * SIXTEENTHS_PER_BAR)
                        .map(|step| h.chord_at(step % (GEN_LOOP_BARS * SIXTEENTHS_PER_BAR)))
                        .collect()
                });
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
            on_kick_p: Spread::only(0.5),
            off_kick_p: Spread::only(0.5),
            tone_p: 0.0,
            ..HIPHOP.writing.bass
        };
        let tones = BassPart {
            on_kick_p: Spread::only(1.0),
            off_kick_p: Spread::only(1.0),
            tone_p: 0.5,
            ..HIPHOP.writing.bass
        };
        let pickups = BassPart {
            on_kick_p: Spread::only(0.0),
            off_kick_p: Spread::only(0.0),
            pickup_p: 0.5,
            ..HIPHOP.writing.bass
        };
        for (one, two) in [(0, 1), (0, 3), (0, 7), (1, 3), (1, 7), (3, 7)] {
            for (part, what) in [(&starts, "starts"), (&tones, "tones")] {
                let apart = songs().any(|(style, seed)| {
                    let (s, h) = composed(style, seed);
                    let (line, kicks) = (written(part, seed, &s, &h), kick_steps(&s));
                    let [first, second] = figured_bars(&h, &kicks, &line, [one, two]);
                    first.kicks == second.kicks && first.notes != second.notes
                });
                assert!(apart, "bars {one} and {two} share their notes' {what}");
            }
            let pickups_apart = songs().any(|(style, seed)| {
                let (s, h) = composed(style, seed);
                let line = written(&pickups, seed, &s, &h);
                let [one, two] =
                    [one, two].map(|bar| (bar + 1) * SIXTEENTHS_PER_BAR - PICKUP_STEPS);
                let picks_up = |last: usize| line.iter().any(|&(onset, _)| onset == last);
                [one, two].map(|last| moves_on(&h, h.span_at(last))) == [true; 2]
                    && picks_up(one) != picks_up(two)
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

    /// Each chord's root is on its first 16th, every other note is one of the
    /// chord's tones or a pickup into the next, and all lie in the bass's
    /// register.
    #[test]
    fn every_bass_plays_its_chords() {
        for (style, seed) in songs() {
            let (s, h) = composed(style, seed);
            let onsets = bass_steps(&s);
            for Span { steps, chord } in &h.spans {
                let first = onsets.iter().position(|&onset| onset == steps.start);
                assert_eq!(
                    first.map(|i| s.bass[i].midi),
                    Some(bass_pitch(chord.root_pc)),
                    "{style:?} seed {seed}: no root on 16th {}",
                    steps.start
                );
            }
            for (note, onset) in s.bass.iter().zip(onsets) {
                let span @ Span { steps, chord } = h.span_at(onset);
                let picks_up = onset == steps.end - PICKUP_STEPS && moves_on(&h, span);
                let pickups = PICKUPS.map(|(semitones, _)| {
                    (bass_pitch(next_chord(&h, span).root_pc).saturating_add_signed(semitones))
                        .max(BASS_LOW)
                });
                assert!(
                    (chord.pcs().into_iter()).any(|pc| bass_pitch(pc) == note.midi)
                        || picks_up && pickups.contains(&note.midi),
                    "{style:?} seed {seed}: bass note {} on 16th {onset} is no tone of {chord:?} or pickup",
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
