//! The composer: a [`Score`] from a song written in a file ([`song`]) and the
//! seed its hands strike it by ([`hands`]), or, in a style that has no songs
//! written yet, from a seed alone.
//!
//! From a seed alone it is generative lofi as constrained sampling, a pure
//! function `seed -> Score`. Harmony walks a measured loop grammar, and the
//! lead follows melody rules: chord tones on strong beats, diatonic passing
//! tones, leaps resolved by a step and within a fifth where the chord has a
//! tone that near, and a statement and its answer, the answer quoting the
//! statement, peaking, and closing the period when its last bar sings. A
//! quoted, peaking or closing note may leap further, and a resolving step may
//! land off the chord; the tests pin each rule with its exceptions.
//!
//! Quality contract: a generator with unbounded output can't pass a per-take
//! gate, so its gate is STATISTICAL — `ab_judge.py` judges a batch of seeds
//! (`lofi_audition`, in `tools/`), and the generator as a whole passes or regresses.
//! The frozen takes are `#[cfg(test)]` fingerprint anchors, not a fallback.
//!
//! Both are DETERMINISTIC: the same seed composes the same score, or strikes
//! the same song the same way, everywhere.

use std::ops::{Range, RangeInclusive};

use super::dsp::{NoiseStream, splitmix_draw, splitmix64};
use super::style::Style;

mod bass;
pub(crate) mod desk;
pub(crate) mod draft;
mod drums;
mod form;
mod hands;
mod harmony;
mod sheet;
pub(crate) mod song;

pub use bass::BASS_LOW;
pub(crate) use bass::BassChances;
pub(crate) use drums::{DrumStyle, GrooveChances, HatFigure};
pub(crate) use form::{Edge, FormChances, Layer, LeadEntry, PHRASE_BARS, arrange};
pub use form::{Form, spans_a_form};
use harmony::{Chord, FIFTH, Harmony, MAJOR_THIRD, Span, VOICING_FLOOR};
pub(crate) use harmony::{Degree, HarmonyChances};

/// One lane of a song. A song forks each lane's noise in [`Lane::ALL`] order,
/// so that order is part of the sound; its form names which of their layers
/// strike in each bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Sustained chord bed.
    Pad,
    /// The lead's melody.
    Sparkle,
    /// The comp under the melody, over the song's chords.
    Comp,
    /// The drum kit.
    Drums,
    /// The vinyl's crackle.
    Texture,
    /// The bass line.
    Bass,
}

impl Lane {
    /// Every lane, in render order, which is also each lane's index.
    pub const ALL: [Lane; 6] = [
        Lane::Pad,
        Lane::Sparkle,
        Lane::Comp,
        Lane::Drums,
        Lane::Texture,
        Lane::Bass,
    ];

    /// Each lane's name in [`Lane::ALL`] order: the ONE spelling lofi prints
    /// and its tools' `--solo` accepts.
    pub const NAMES: [&'static str; Lane::ALL.len()] =
        ["pad", "sparkle", "comp", "drums", "texture", "bass"];

    /// The lane's name.
    pub const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// An instrument the lead or the comp sounds on. Adding one:
/// `CONTRIBUTING.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Instrument {
    /// An electric piano, its 2nd harmonic keyed to the velocity.
    EpVel,
    /// Plucked-string lead.
    Pluck,
    /// Plucked tine.
    Kalimba,
    /// Struck bar — double-octave tuned partials with the fan tremolo baked
    /// in.
    Vibraphone,
    /// A clean electric guitar's plucked string.
    Guitar,
    /// A piano's struck strings.
    Piano,
    /// A nylon-string guitar, plucked by the fingers.
    Nylon,
}

impl Instrument {
    /// Whether a comp strums it: a hand's notes on it sound together or across
    /// its strings, where it rolls a chord on keys.
    const fn strums(self) -> bool {
        match self {
            Instrument::Guitar | Instrument::Nylon => true,
            Instrument::EpVel
            | Instrument::Pluck
            | Instrument::Kalimba
            | Instrument::Vibraphone
            | Instrument::Piano => false,
        }
    }

    /// The instrument's display name.
    const fn name(self) -> &'static str {
        match self {
            Instrument::EpVel => "ep",
            Instrument::Pluck => "pluck",
            Instrument::Kalimba => "kalimba",
            Instrument::Vibraphone => "vibe",
            Instrument::Guitar => "guitar",
            Instrument::Piano => "piano",
            Instrument::Nylon => "nylon",
        }
    }
}

/// Which of its song's two comps plays a bar, as a band seats its first and
/// second chairs: the form hands the comp from one to the other, as a thinner
/// core may replace "the brassy harmony with a lighter plucked one"
/// (Fields-Meyer 2025, p.131).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Chair {
    First,
    Second,
}

impl Chair {
    /// Both chairs, each at its index.
    pub(crate) const ALL: [Chair; 2] = [Chair::First, Chair::Second];
}

/// Beats in one bar (4/4).
pub(super) const BEATS_PER_BAR: f32 = 4.0;

/// Eighth notes in one bar.
const EIGHTHS_PER_BAR: usize = 8;
/// Sixteenth notes in one bar, the steps the chords and the parts keep to.
const SIXTEENTHS_PER_BAR: usize = 2 * EIGHTHS_PER_BAR;

/// Drum event kinds. Sleep plays no open hat (the sleepy register).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DrumKind {
    Kick,
    Snare,
    Hat,
    OpenHat,
}

#[cfg(test)]
impl DrumKind {
    /// Every kind, which the tests sweep.
    pub(super) const ALL: [DrumKind; 4] = [
        DrumKind::Kick,
        DrumKind::Snare,
        DrumKind::Hat,
        DrumKind::OpenHat,
    ];
}

/// One note a lane plays: when it sounds, in seconds into the loop, its
/// pitch (MIDI), its velocity and how long it's held, in seconds. A note's
/// end is the score's, as MIDI's Note Off is a message of its own
/// (<https://midi.org/summary-of-midi-1-0-messages>), so a line can articulate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Note {
    pub(super) at: f32,
    pub(super) midi: u8,
    pub(super) vel: f32,
    pub(super) dur: f32,
}

/// One of a song's comps: the instrument it plays on, and the part written
/// for it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Comp {
    pub(super) instrument: Instrument,
    pub(super) notes: Vec<Note>,
}

/// One drum hit: when it lands, in seconds into the loop, its drum and its
/// gain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Hit {
    pub(super) at: f32,
    pub(super) kind: DrumKind,
    pub(super) gain: f32,
}

/// A chord the pad holds: when in the loop it strikes and how long it is
/// held, in seconds, and its notes, lowest first.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeldChord {
    pub(crate) at: f32,
    pub(crate) dur: f32,
    pub(crate) notes: Vec<u8>,
}

impl HeldChord {
    /// `notes` held through the sixteenths `steps`.
    fn over(steps: &Range<usize>, notes: Vec<u8>, beat_s: f32) -> Self {
        let seconds = |steps: usize| steps as f32 * SIXTEENTH_BEATS * beat_s;
        Self {
            at: seconds(steps.start),
            dur: seconds(steps.len()),
            notes,
        }
    }
}

/// One song — tempo, chords, every lane's events, and the instruments
/// and kit they sound on — that `synth`'s voices play.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub(super) style: &'static Style,
    pub(super) bpm: f32,
    /// Bars in its loop, which a longer song plays round.
    pub(super) loop_bars: usize,
    /// The loop's chords, which the pad holds.
    pub(super) chords: Vec<HeldChord>,
    /// The lead melody (the sparkle lane).
    pub(super) sparkle: Vec<Note>,
    /// Its two comps, at each [`Chair`]'s index: a written song's second is
    /// silent where it names one, and a composed song's is its first again.
    pub(super) comps: [Comp; Chair::ALL.len()],
    pub(super) drums: Vec<Hit>,
    pub(super) bass: Vec<Note>,
    /// Which instrument sings the lead.
    pub(super) lead_instrument: Instrument,
    /// The kit the drums play.
    pub(super) kit: Kit,
    /// Its key's tonic, which the scorecard's batch picks seeds by.
    pub(super) tonic_pc: u8,
}

/// Bars in the loop `compose` writes every lane over in lockstep, which each
/// song's bars cut from: neither the form's phrase nor the lead's period.
const GEN_LOOP_BARS: usize = 8;

/// Bars in the lead's statement, and in its answer, and those the kick's
/// figures run over.
const STATEMENT_BARS: usize = 4;

/// Bars the lead sings before its line comes round: a statement and its
/// answer, which begin alike ([`QUOTE_NOTES`]), as a period's antecedent and
/// consequent each begin "with the same basic motif"
/// (<https://en.wikipedia.org/wiki/Period_(music)>).
const PERIOD_BARS: usize = 2 * STATEMENT_BARS;

// the loop holds whole periods, so none is cut where the loop comes round
const _: () = assert!(GEN_LOOP_BARS.is_multiple_of(PERIOD_BARS));

/// How far a hat may land from its slot, end to end: each lands within half of
/// it either side, so a downbeat's hat may sound that much before its bar.
pub(crate) const HAT_JITTER_S: f32 = 0.012;

/// How long before its line a bar begins, for what sounds from there to be its
/// own: as early as a downbeat hat may anticipate it.
pub(crate) const ANTICIPATION_S: f32 = HAT_JITTER_S / 2.0;

impl Score {
    /// Tempo in beats per minute.
    pub fn bpm(&self) -> f32 {
        self.bpm
    }

    pub(super) fn beat_s(&self) -> f32 {
        60.0 / self.bpm
    }

    pub(super) fn bar_s(&self) -> f32 {
        self.beat_s() * BEATS_PER_BAR
    }

    /// The loop's length in seconds: the material every bar of the song cuts
    /// from.
    pub fn loop_secs(&self) -> f32 {
        self.bar_s() * self.loop_bars as f32
    }

    /// A phrase's length in seconds, `PHRASE_BARS` at the score's tempo:
    /// what a song's tails rest within and a measurement spans, a length the
    /// loop's growing leaves alone.
    pub fn phrase_secs(&self) -> f32 {
        self.bar_s() * PHRASE_BARS as f32
    }

    /// Display name of its lead instrument.
    pub fn lead_instrument_name(&self) -> &'static str {
        self.lead_instrument.name()
    }

    /// Display name of its first comp's instrument.
    pub fn comp_instrument_name(&self) -> &'static str {
        self.comps[Chair::First as usize].instrument.name()
    }

    /// Display name of its second comp's instrument, where that is another:
    /// the comp plays it over the bars its form hands it on.
    pub fn second_comp_instrument_name(&self) -> Option<&'static str> {
        let [first, second] = &self.comps;
        (second.instrument != first.instrument).then(|| second.instrument.name())
    }

    /// Display names of the instruments a lead of this score's style can play.
    pub fn playable_leads(&self) -> Vec<&'static str> {
        (self.style.playing.lead.instruments.iter())
            .map(|instrument| instrument.name())
            .collect()
    }

    /// Display names of the instruments a comp of this score's style can play.
    pub fn playable_comps(&self) -> Vec<&'static str> {
        (self.style.playing.comp.iter())
            .map(|comp| comp.instrument.name())
            .collect()
    }

    /// The name of the style this score was written in.
    pub fn style_name(&self) -> &'static str {
        self.style.name
    }

    /// The key's tonic pitch class: the major tonic, or over a minor loop
    /// its relative minor's.
    pub fn tonic_pc(&self) -> u8 {
        self.tonic_pc
    }

    /// Every kick's time in the loop, in order.
    #[cfg(test)]
    pub(super) fn kicks(&self) -> impl Iterator<Item = f32> {
        kicks(&self.drums).into_iter()
    }
}

/// The times in the loop `hits` kick, in order.
pub(crate) fn kicks(hits: &[Hit]) -> Vec<f32> {
    let mut kicks: Vec<f32> = (hits.iter())
        .filter(|hit| hit.kind == DrumKind::Kick)
        .map(|hit| hit.at)
        .collect();
    kicks.sort_by(f32::total_cmp);
    kicks
}

/// How a style's band plays its songs, whoever wrote their notes.
pub(crate) struct Playing {
    pub(crate) lead: LeadStyle,
    /// How a song's comps may be played, an entry an instrument.
    pub(crate) comp: &'static [CompStyle],
    /// The swing the comps play in, and a written song's lead.
    pub(crate) hands_swing: PartSwing,
    pub(crate) drums: DrumStyle,
    /// The swing of a bass note with no kick under it.
    pub(crate) bass_swing: PartSwing,
    /// How far behind its kick, or where its swing puts it, each of the bass's
    /// notes lands, in seconds: about its tracks' median, its spread opinion.
    pub(crate) bass_lag: Spread,
    /// How fast its songs go, in beats per minute: a seed draws one a song,
    /// rounded, and the desk holds a written song's to it, as it does its kit.
    pub(crate) bpm: Spread,
    /// The kits its songs play on, drawn or written.
    pub(crate) kit: Kit<Spread>,
}

/// What a seed draws of a style's song before a note of it is chosen, but for its
/// tempo and its kit, whose spreads [`Playing`] holds: a writer is given it as a
/// draft.
#[derive(Debug)]
pub(crate) struct SongChances {
    /// The instruments a seed's leads play, of those [`Playing`] has, each with
    /// its weight.
    pub(crate) lead_instruments: &'static [(Instrument, u32)],
    /// Those its comps play, the same way.
    pub(crate) comp_instruments: &'static [(Instrument, u32)],
    pub(crate) harmony: HarmonyChances,
    pub(crate) drums: GrooveChances,
    pub(crate) form: FormChances,
}

impl Playing {
    /// How a comp plays `instrument`.
    fn comp_on(&self, instrument: Instrument) -> CompStyle {
        let mut comps = self.comp.iter().copied();
        (comps.find(|comp| comp.instrument == instrument))
            .expect("a seed draws what the band plays")
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LeadStyle {
    /// The lowest and highest notes the lead sings (MIDI).
    pub(crate) lo: u8,
    pub(crate) hi: u8,
    pub(crate) velocity: Spread,
    /// How long a note is held, in seconds, where its song doesn't say.
    pub(crate) dur: f32,
    /// The instruments a song's lead may play.
    pub(crate) instruments: &'static [Instrument],
}

/// How a style plays a comp: the instrument, and how it is struck there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CompStyle {
    pub(crate) instrument: Instrument,
    pub(crate) velocity: Spread,
    /// How long a note is held, in seconds, where its song doesn't say, or none
    /// where it rings until its pitch is struck again or its chord ends.
    pub(crate) dur: Option<f32>,
}

impl CompStyle {
    /// Holds each of a chord's `notes`, in the order struck, as long as `dur`
    /// says, the chord ending at `end`.
    fn hold(self, notes: &mut [Note], end: f32) {
        hold_until_restruck(notes, end);
        for note in notes {
            note.dur = self.dur.unwrap_or(note.dur);
        }
    }
}

/// The chances a style's songs are composed by, from a seed.
#[derive(Debug)]
pub(crate) struct Composer {
    pub(crate) song: SongChances,
    pub(crate) lead: LeadChances,
    /// The chance each eighth strikes one of its chord's tones on the comp: one,
    /// since the sleepy register must not thicken.
    pub(crate) comp_p: f32,
    pub(crate) bass: BassChances,
}

#[derive(Debug)]
pub(crate) struct LeadChances {
    /// The chance a statement bar rests.
    pub(crate) rest_p: f32,
    /// The chance each slot of [`LEAD_GRID`] sounds in a bar that doesn't
    /// rest.
    pub(crate) note_p: f32,
}

/// The most any song has of what `said` reads off a written one, or `drawn` off
/// the spread its style's are drawn over.
#[cfg(test)]
fn most(said: fn(&song::WrittenSong) -> f32, drawn: fn(&Playing) -> Spread) -> f32 {
    use super::style::{STYLES, Songs};
    let of = |style: &'static Style| match style.songs {
        Songs::Written { .. } => (super::songs::written_in(style).into_iter())
            .map(|file| song::WrittenSong::read(file.text).expect("a song reads"))
            .map(|song| said(&song))
            .fold(0.0, f32::max),
        Songs::Composed(_) => drawn(&style.playing).hi(),
    };
    STYLES.into_iter().map(of).fold(0.0, f32::max)
}

/// The fastest any song plays, in beats per minute.
#[cfg(test)]
pub(crate) fn fastest_bpm() -> f32 {
    most(|song| song.bpm, |playing| playing.bpm)
}

/// The highest any song's kit raises the hats' band.
#[cfg(test)]
pub(crate) fn highest_hat_band() -> f32 {
    most(|song| song.kit.hat_band, |playing| playing.kit.hat_band)
}

/// A uniform draw from `base` up to `base + span`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spread {
    pub(crate) base: f32,
    pub(crate) span: f32,
}

impl Spread {
    /// The draw from `lo` up to `hi`.
    pub(crate) const fn between(lo: f32, hi: f32) -> Self {
        Self {
            base: lo,
            span: hi - lo,
        }
    }

    /// The draw that is always `at`.
    const fn only(at: f32) -> Self {
        Self::between(at, at)
    }

    /// The draw's top end.
    pub(crate) const fn hi(self) -> f32 {
        self.base + self.span
    }

    pub(crate) fn draw(self, rng: &mut NoiseStream) -> f32 {
        self.base + self.span * rng.unit()
    }

    /// `t`, delayed by a draw.
    fn after(self, t: f32, rng: &mut NoiseStream) -> f32 {
        t + self.base + self.span * rng.unit()
    }
}

/// Where the sum of two draws may fall.
impl std::ops::Add for Spread {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            base: self.base + other.base,
            span: self.span + other.span,
        }
    }
}

/// A song's own kit, as multiples of the drum voices' own falls and noise
/// bands: how long each piece takes to fall, and where its noise's band sits.
/// A style's record holds a [`Spread`] of each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Kit<T = f32> {
    pub(crate) kick_fall: T,
    pub(crate) snare_fall: T,
    pub(crate) snare_band: T,
    pub(crate) hat_fall: T,
    pub(crate) hat_band: T,
}

#[cfg(test)]
impl Kit {
    /// The drum voices' own kit, each factor 1.
    pub(crate) const UNIT: Self = Self {
        kick_fall: 1.0,
        snare_fall: 1.0,
        snare_band: 1.0,
        hat_fall: 1.0,
        hat_band: 1.0,
    };
}

impl<T: Copy> Kit<T> {
    /// Its factors, as a written song's file lists them.
    pub(crate) fn factors(self) -> [T; 5] {
        [
            self.kick_fall,
            self.snare_fall,
            self.snare_band,
            self.hat_fall,
            self.hat_band,
        ]
    }
}

impl Kit<Spread> {
    /// A song's kit, its factors drawn in the order they're written:
    /// "Expressions taking multiple operands are evaluated left to right as
    /// written in the source code"
    /// (<https://doc.rust-lang.org/reference/expressions.html#evaluation-order-of-operands>).
    fn draw(self, rng: &mut NoiseStream) -> Kit {
        Kit {
            kick_fall: self.kick_fall.draw(rng),
            snare_fall: self.snare_fall.draw(rng),
            snare_band: self.snare_band.draw(rng),
            hat_fall: self.hat_fall.draw(rng),
            hat_band: self.hat_band.draw(rng),
        }
    }
}

/// The pitch classes in an octave.
pub const OCTAVE: u8 = 12;

/// The stages a song is composed in. Each draws from its own stream, keyed
/// by its fixed id, so a change to one stage's draws moves no other stage's,
/// and a stage can join, leave or move without re-rolling the rest.
#[derive(Clone, Copy)]
pub(crate) enum Stage {
    Form = 1,
    Harmony = 2,
    Tempo = 3,
    Lead = 4,
    Comp = 5,
    Drums = 6,
    Bass = 7,
    LeadInstrument = 8,
    Kit = 9,
    CompInstruments = 10,
}

impl Stage {
    /// The stage's stream for song seed `seed`: the id folded into the hashed
    /// seed, never added to the raw one, whose neighbours' streams would
    /// overlap.
    pub(crate) fn stream(self, seed: u64) -> NoiseStream {
        NoiseStream::new(splitmix_draw(splitmix64(seed), self as u64))
    }
}

/// Which of `n` as likely as each other one unit draw `u` falls on.
fn nth(u: f32, n: usize) -> usize {
    ((u * n as f32) as usize).min(n.saturating_sub(1))
}

fn pick(rng: &mut NoiseStream, n: usize) -> usize {
    nth(rng.unit(), n)
}

fn chance(rng: &mut NoiseStream, p: f32) -> bool {
    rng.unit() < p
}

/// A fair coin.
fn coin(rng: &mut NoiseStream) -> bool {
    chance(rng, 0.5)
}

/// The band one unit draw `u` falls in, each band as wide as its weight.
fn band(u: f32, weights: &[u32]) -> usize {
    let total: u32 = weights.iter().sum();
    let at = ((u * total as f32) as u32).min(total - 1);
    let mut below = 0;
    weights
        .iter()
        .position(|&w| {
            below += w;
            at < below
        })
        .unwrap_or(weights.len() - 1)
}

/// The row of `table` one unit draw falls in.
fn kind<T: Copy>(u: f32, table: &[(T, u32)]) -> T {
    let weights: Vec<u32> = table.iter().map(|&(_, w)| w).collect();
    table[band(u, &weights)].0
}

/// The pitch with class `pc` in the octave from `lo` up.
fn in_octave_from(lo: u8, pc: u8) -> u8 {
    lo + (pc + OCTAVE - lo % OCTAVE) % OCTAVE
}

fn chord_tones_in(chord: &Chord, lo: u8, hi: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for mut n in chord.notes() {
        while n < lo {
            n += OCTAVE;
        }
        while n <= hi {
            out.push(n);
            n += OCTAVE;
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Nearest member of `pool` to `target`; ties resolve low.
fn nearest(pool: &[u8], target: u8) -> u8 {
    *pool
        .iter()
        .min_by_key(|&&n| ((i16::from(n) - i16::from(target)).abs(), n))
        .expect("pool is never empty within the register windows")
}

/// Nearest member of `pool` to `target`, unless that member lies past a
/// fifth from `prev`: then the one nearest `prev`, itself past a fifth where
/// `pool` holds nothing nearer.
fn nearest_unless_past_a_fifth(pool: &[u8], prev: u8, target: u8) -> u8 {
    let n = nearest(pool, target);
    if (i16::from(n) - i16::from(prev)).abs() > i16::from(FIFTH) {
        nearest(pool, prev)
    } else {
        n
    }
}

/// Nearest note of `pool`'s pitch classes to `n` inside `[lo, hi]`: a
/// pentatonic's widest gap is a minor third, so the outward search lands
/// within ±2.
fn snap_to_scale(n: i16, pool: &[u8], lo: u8, hi: u8) -> u8 {
    for d in 0..=i16::from(OCTAVE / 2) {
        for cand in [n - d, n + d] {
            if cand >= i16::from(lo)
                && cand <= i16::from(hi)
                && pool.contains(&(cand.rem_euclid(OCTAVE.into()) as u8))
            {
                return cand as u8;
            }
        }
    }
    lo // unreachable for a pool of 5 or more with hi-lo >= 12; safe fallback
}

/// Step `k` of `pool`'s degrees from `note` (k may be negative), clamped to
/// the register window. Stays in the pool by construction.
fn scale_step(note: u8, k: i8, pool: &[u8], lo: u8, hi: u8) -> u8 {
    let mut n = i16::from(note);
    let mut remaining = k.abs();
    let dir = if k >= 0 { 1 } else { -1 };
    while remaining > 0 {
        n += dir;
        if n < i16::from(lo) || n > i16::from(hi) {
            n -= dir;
            break;
        }
        if pool.contains(&(n.rem_euclid(OCTAVE.into()) as u8)) {
            remaining -= 1;
        }
    }
    snap_to_scale(n, pool, lo, hi)
}

/// The friendly beat grid a lead note may land on (0.0 is the kick's).
const LEAD_GRID: [f32; 7] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5];

/// The lofi push: the chance an on-beat note lands a 16th ahead.
const PUSH_P: f32 = 0.15;
const SIXTEENTH_BEATS: f32 = 0.25;

/// Two of a bar's notes closer than this, in beats, merge into the first.
const MIN_GAP_BEATS: f32 = 0.5;

/// The answer's variations on its statement bar: the chance a note shifts an
/// eighth either way, and the chance one is dropped.
const SHIFT_P: f32 = 0.2;
const EIGHTH_BEATS: f32 = 0.5;
const DROP_P: f32 = 0.10;

/// The statement a song sings when its draws leave it fewer notes: a bar and
/// a beat each, in the statement's first and third bars.
const FALLBACK_STATEMENT: [(usize, f32); 2] = [(0, 1.0), (2, 2.0)];

/// How many of the statement's first bar's notes, at most, the answer's first
/// bar opens by quoting: as many as both bars sing.
const QUOTE_NOTES: usize = 2;
/// The answer's peak, in the bar after the quote.
const PEAK_BAR: usize = STATEMENT_BARS + 1;

/// The lead starts on the first chord's tone in its register's top octave
/// nearest this far over the register's middle.
const START_LIFT: u8 = 2;
/// The peak's lift over the last note, in semitones, onto a chord tone.
const PEAK_LIFT: RangeInclusive<i16> = 3..=5;
/// A move wider than this, in semitones, is a leap the next note resolves.
const LEAP: i16 = MAJOR_THIRD as i16;
/// How far a chord-tone note wanders from the last, in semitones.
const DRIFT: RangeInclusive<i16> = -4..=4;
/// The chance an off-beat note is a chord tone, not a passing one.
const CHORD_TONE_P: f32 = 0.55;
/// The chance a passing tone skips a degree.
const SKIP_P: f32 = 0.3;
/// The peak note's velocity over its draw.
const PEAK_ACCENT: f32 = 0.06;

/// How far behind the grid a lead note sounds, in seconds, and how a hand's
/// velocity swells or softens as it plays: the lead's, and a written song's
/// comps' and bass's.
const LEAD_LAG: Spread = Spread {
    base: 0.008,
    span: 0.014,
};
const HAND_ACCENT: Spread = Spread {
    base: 0.92,
    span: 0.16,
};

/// What a note does in the melody, which picks its pitch: the first of these,
/// in order, that applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// The answer's opening quote of the statement, at most [`QUOTE_NOTES`]
    /// long.
    Quote,
    /// The period's last bar's last note returns near the opening, onto a chord
    /// tone.
    Close,
    /// The answer's peak: a lift onto a chord tone.
    Peak,
    /// After a leap, a step against it.
    Resolve,
    /// A chord tone near the last note, within a fifth where there is one.
    ChordTone,
    /// A scale step or two from the last note.
    Passing,
}

/// One melody note before it is played: its bar, beat in the bar, pitch and
/// velocity.
struct LeadNote {
    bar: usize,
    beat: f32,
    note: u8,
    vel: f32,
}

/// The lead stage: a melody over `harmony`, as played behind the grid.
fn lead(
    rng: &mut NoiseStream,
    harmony: &Harmony,
    lead_style: &LeadStyle,
    chances: &LeadChances,
    beat_s: f32,
) -> Vec<Note> {
    let statement = statement(rng, chances);
    let answer = answer(rng, &statement);
    let line = melody(rng, &[statement, answer].concat(), harmony, lead_style);
    let bar_s = beat_s * BEATS_PER_BAR;
    (line.into_iter())
        .map(|n| {
            let at = LEAD_LAG.after(n.bar as f32 * bar_s + n.beat * beat_s, rng);
            Note {
                at,
                midi: n.note,
                vel: n.vel * HAND_ACCENT.draw(rng),
                dur: lead_style.dur,
            }
        })
        .collect()
}

/// The statement's rhythm: each of its bars' beats.
fn statement(rng: &mut NoiseStream, chances: &LeadChances) -> Vec<Vec<f32>> {
    let mut bars: Vec<Vec<f32>> = (0..STATEMENT_BARS)
        .map(|_| {
            if chance(rng, chances.rest_p) {
                return Vec::new();
            }
            let mut beats: Vec<f32> = (LEAD_GRID.iter().copied())
                .filter(|_| chance(rng, chances.note_p))
                .collect();
            for b in &mut beats {
                push(rng, b);
            }
            settle(&mut beats);
            beats
        })
        .collect();
    // a lead that rests can rest through the whole statement, and a take with no
    // lead has lost its singable identity
    if bars.iter().map(Vec::len).sum::<usize>() < FALLBACK_STATEMENT.len() {
        for (bar, beat) in FALLBACK_STATEMENT {
            bars[bar] = vec![beat];
        }
    }
    bars
}

/// The answer's rhythm: each statement bar's, varied.
fn answer(rng: &mut NoiseStream, statement: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let grid = LEAD_GRID[0]..=LEAD_GRID[LEAD_GRID.len() - 1];
    (statement.iter())
        .map(|bar| {
            let mut beats = bar.clone();
            for b in &mut beats {
                if chance(rng, SHIFT_P) {
                    let shift = if coin(rng) {
                        EIGHTH_BEATS
                    } else {
                        -EIGHTH_BEATS
                    };
                    *b = (*b + shift).clamp(*grid.start(), *grid.end());
                }
                push(rng, b);
            }
            if !beats.is_empty() && chance(rng, DROP_P) {
                beats.remove(pick(rng, beats.len()));
            }
            settle(&mut beats);
            beats
        })
        .collect()
}

/// The lofi push.
fn push(rng: &mut NoiseStream, beat: &mut f32) {
    if beat.fract() == 0.0 && chance(rng, PUSH_P) {
        *beat -= SIXTEENTH_BEATS;
    }
}

/// A bar's beats in order, each a gap from the last.
fn settle(beats: &mut Vec<f32>) {
    beats.sort_by(f32::total_cmp);
    beats.dedup_by(|a, b| (*a - *b).abs() < MIN_GAP_BEATS);
}

/// Each note of `rhythm`'s pitch and velocity, by its [`Role`].
fn melody(
    rng: &mut NoiseStream,
    rhythm: &[Vec<f32>],
    harmony: &Harmony,
    lead_style: &LeadStyle,
) -> Vec<LeadNote> {
    let (lo, hi) = (lead_style.lo, lead_style.hi);
    let pool = &harmony.melody_pcs[..];
    let sung = |mut notes: Vec<u8>| {
        notes.retain(|n| pool.contains(&(n % OCTAVE)));
        notes
    };
    let start_pool = sung(chord_tones_in(
        harmony.chord_at(0),
        lo.max(hi.saturating_sub(OCTAVE)),
        hi,
    ));
    let mut prev = nearest(&start_pool, u8::midpoint(lo, hi) + START_LIFT);
    let mut last_leap: i16 = 0;
    let mut head: Vec<u8> = Vec::new();
    let mut out: Vec<LeadNote> = Vec::new();
    let last_bar = rhythm.len() - 1;
    for (bar, beats) in rhythm.iter().enumerate() {
        for (i, &beat) in beats.iter().enumerate() {
            let last = bar == last_bar && i == beats.len() - 1;
            // an anticipation is a pushed strong beat, not a passing tone, over
            // the chord of the beat it anticipates
            let pushed = beat.fract() == 1.0 - SIXTEENTH_BEATS;
            let strong = beat.fract() == 0.0 || pushed;
            let sung_beat = if pushed { beat.ceil() } else { beat };
            let step = bar * SIXTEENTHS_PER_BAR + (sung_beat / SIXTEENTH_BEATS) as usize;
            let chord = harmony.chord_at(step);
            let tones = sung(chord_tones_in(chord, lo, hi));
            // R9: a strong beat sings a chord tone other than its root, where
            // the pool holds one near enough
            let strong_tones: Vec<u8> = (tones.iter().copied())
                .filter(|n| n % OCTAVE != chord.root_pc)
                .collect();
            let role = if bar == STATEMENT_BARS && i < head.len() && !last {
                Role::Quote
            } else if last {
                Role::Close
            } else if bar == PEAK_BAR && i == 0 {
                Role::Peak
            } else if last_leap.abs() > LEAP {
                Role::Resolve
            } else if strong || chance(rng, CHORD_TONE_P) {
                Role::ChordTone
            } else {
                Role::Passing
            };
            let note = match role {
                Role::Quote => head[i],
                Role::Close => nearest(&tones, out.first().map_or(prev, |n| n.note)),
                Role::Peak => {
                    let lift = *PEAK_LIFT.start() + pick(rng, PEAK_LIFT.count()) as i16;
                    nearest(
                        &strong_tones,
                        (i16::from(prev) + lift).min(i16::from(hi)) as u8,
                    )
                }
                Role::Resolve => scale_step(prev, -last_leap.signum() as i8, pool, lo, hi),
                Role::ChordTone => {
                    // a triad may leave one such tone, over a fifth from the
                    // last note: then the root may be sung
                    let near = strong_tones.iter().any(|&n| n.abs_diff(prev) <= FIFTH);
                    let tones = if strong && near {
                        &strong_tones
                    } else {
                        &tones
                    };
                    let drift = *DRIFT.start() + pick(rng, DRIFT.count()) as i16;
                    let target = (i16::from(prev) + drift).clamp(i16::from(lo), i16::from(hi));
                    nearest_unless_past_a_fifth(tones, prev, target as u8)
                }
                Role::Passing => {
                    let k = if coin(rng) { 1 } else { -1 };
                    scale_step(prev, k * (1 + i8::from(chance(rng, SKIP_P))), pool, lo, hi)
                }
            };
            last_leap = i16::from(note) - i16::from(prev);
            prev = note;
            if bar == 0 && head.len() < QUOTE_NOTES {
                head.push(note);
            }
            let base = lead_style.velocity.draw(rng);
            let vel = if role == Role::Peak {
                base + PEAK_ACCENT
            } else {
                base
            };
            out.push(LeadNote {
                bar,
                beat,
                note,
                vel,
            });
        }
    }
    out
}

/// The note whose pairs swing, and where in its pair the second falls: the
/// share of it the first takes, which Roger Linn's drum machines count in
/// percent, 50 straight and 66 a triplet's
/// (<https://www.attackmagazine.com/features/interview/roger-linn-swing-groove-magic-mpc-timing/>).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Swing {
    Straight,
    /// Each off-eighth at this share of its beat, and each odd 16th still
    /// halfway between its neighbours.
    Eighths(f32),
    /// Each odd 16th at this share of its eighth.
    Sixteenths(f32),
}

impl Swing {
    /// How late the second of a pair falls.
    fn delay_s(self, beat_s: f32) -> f32 {
        match self {
            Self::Straight => 0.0,
            Self::Eighths(at) => (at - 0.5) * beat_s,
            Self::Sixteenths(at) => (at - 0.5) * beat_s / 2.0,
        }
    }

    /// How far past the grid 16th `step` falls.
    fn late_s(self, step: usize, beat_s: f32) -> f32 {
        // how much of the delay each 16th of a beat takes
        let shares: [f32; STEPS_PER_BEAT] = match self {
            Self::Straight => [0.0; STEPS_PER_BEAT],
            Self::Eighths(_) => [0.0, 0.5, 1.0, 0.5],
            Self::Sixteenths(_) => [0.0, 1.0, 0.0, 1.0],
        };
        shares[step % STEPS_PER_BEAT] * self.delay_s(beat_s)
    }

    /// When 16th `step` falls.
    fn at(self, step: usize, beat_s: f32) -> f32 {
        step as f32 * SIXTEENTH_BEATS * beat_s + self.late_s(step, beat_s)
    }
}

/// The swing a part plays in.
#[derive(Clone, Copy)]
pub(crate) enum PartSwing {
    /// Its song's, as the hats do.
    Songs,
    /// Its own, whatever its song's is.
    Own(Swing),
}

impl PartSwing {
    /// The part's swing in a song of `swing`.
    fn within(self, swing: Swing) -> Swing {
        match self {
            Self::Songs => swing,
            Self::Own(own) => own,
        }
    }
}

/// The 16ths in a beat.
const STEPS_PER_BEAT: usize = (1.0 / SIXTEENTH_BEATS) as usize;
const STEPS_PER_EIGHTH: usize = STEPS_PER_BEAT / 2;

/// The comp's lag behind the grid, in seconds.
const COMP_LAG: Spread = Spread {
    base: 0.010,
    span: 0.020,
};

/// Holds each of a chord's `notes`, in the order struck, until its pitch is
/// struck again or the chord ends at `end`.
fn hold_until_restruck(notes: &mut [Note], end: f32) {
    for i in 0..notes.len() {
        let next = (notes[i + 1..].iter())
            .find(|n| n.midi == notes[i].midi)
            .map_or(end, |n| n.at);
        notes[i].dur = next.min(end) - notes[i].at;
    }
}

/// Whether each of a chord's `notes`, in the order struck, sounds until its
/// pitch is struck again or the chord ends at `end`, as
/// [`hold_until_restruck`] leaves them.
#[cfg(test)]
fn held_until_restruck(notes: &[Note], end: f32) -> bool {
    const SLACK_S: f32 = 1e-4;
    (notes.iter().enumerate()).all(|(i, n)| {
        let next = notes[i + 1..].iter().find(|m| m.midi == n.midi);
        let until = next.map_or(end, |m| m.at);
        n.dur > 0.0 && (n.at + n.dur - until).abs() < SLACK_S
    })
}

/// The sixteenth of the loop `note` is struck on, which it lags by less than a
/// sixteenth.
#[cfg(test)]
fn struck_on(note: &Note, beat_s: f32) -> usize {
    (note.at / (beat_s * SIXTEENTH_BEATS)) as usize
}

/// The comp stage: `comp_style` in `swing` over each of the loop's chords, one
/// of its tones on each eighth the chance `p` strikes.
fn comp(
    rng: &mut NoiseStream,
    spans: &[Span],
    (comp_style, swing): (CompStyle, Swing),
    p: f32,
    beat_s: f32,
) -> Vec<Note> {
    let sixteenth = beat_s * SIXTEENTH_BEATS;
    let mut out = Vec::new();
    for Span { steps, chord } in spans {
        let mut notes = Vec::new();
        for step in steps.clone().step_by(STEPS_PER_EIGHTH) {
            if !chance(rng, p) {
                continue;
            }
            let at = swing.at(step, beat_s) + COMP_LAG.draw(rng);
            let tones = chord.notes();
            notes.push(Note {
                at,
                midi: tones[pick(rng, tones.len())],
                vel: comp_style.velocity.draw(rng),
                dur: 0.0,
            });
        }
        comp_style.hold(&mut notes, steps.end as f32 * sixteenth);
        out.extend(notes);
    }
    out
}

/// What a seed draws of a style's song before a note of it is chosen, its
/// drums and its form aside.
struct Drawn {
    harmony: Harmony,
    bpm: f32,
    lead_instrument: Instrument,
    /// The first comp's, then another instrument's of the rest of the pool, or
    /// the first's again where the pool holds one.
    comp_styles: [CompStyle; Chair::ALL.len()],
    kit: Kit,
}

impl Drawn {
    fn of(chances: &SongChances, playing: &Playing, seed: u64) -> Self {
        let stream = |stage: Stage| stage.stream(seed);
        Self {
            harmony: Harmony::draw(&mut stream(Stage::Harmony), &chances.harmony),
            bpm: playing.bpm.draw(&mut stream(Stage::Tempo)).round(),
            lead_instrument: kind(
                stream(Stage::LeadInstrument).unit(),
                chances.lead_instruments,
            ),
            comp_styles: comp_instruments(
                &mut stream(Stage::CompInstruments),
                chances.comp_instruments,
            )
            .map(|instrument| playing.comp_on(instrument)),
            kit: playing.kit.draw(&mut stream(Stage::Kit)),
        }
    }
}

/// The score `composer` composes in `style` from a seed — deterministic, no
/// clock and no I/O. A [`Performance`](crate::Performance) plays it.
pub(crate) fn compose(style: &'static Style, composer: &Composer, seed: u64) -> Score {
    composed(style, composer, seed).0
}

/// [`compose`]'s score, and the harmony it is written over, whose roots and key
/// the score's voices don't read.
fn composed(style: &'static Style, composer: &Composer, seed: u64) -> (Score, Harmony) {
    let (chances, playing) = (&composer.song, &style.playing);
    let Drawn {
        harmony,
        bpm,
        lead_instrument,
        comp_styles: [comp_style, _],
        kit,
    } = Drawn::of(chances, playing, seed);
    let stream = |stage: Stage| stage.stream(seed);
    let beat_s = 60.0 / bpm;
    let (groove, mut drummer) = (chances.drums).groove(seed);
    let sparkle = lead(
        &mut stream(Stage::Lead),
        &harmony,
        &playing.lead,
        &composer.lead,
        beat_s,
    );
    let comp = Comp {
        instrument: comp_style.instrument,
        notes: comp(
            &mut stream(Stage::Comp),
            &harmony.spans,
            (comp_style, playing.hands_swing.within(groove.touch.swing)),
            composer.comp_p,
            beat_s,
        ),
    };
    let drums = groove.lay(&mut drummer, &playing.drums, beat_s);
    let bass = (composer.bass).write(
        &mut stream(Stage::Bass),
        &harmony.spans,
        &drums,
        playing.bass_swing.within(groove.touch.swing),
        playing.bass_lag,
        beat_s,
    );
    let score = Score {
        style,
        bpm,
        loop_bars: GEN_LOOP_BARS,
        chords: harmony.held(beat_s),
        sparkle,
        comps: [comp.clone(), comp],
        drums,
        bass,
        lead_instrument,
        kit,
        tonic_pc: harmony.tonic_pc,
    };
    (score, harmony)
}

/// The instruments a seed's comps draw from `pool`, by weight.
fn comp_instruments(
    rng: &mut NoiseStream,
    pool: &[(Instrument, u32)],
) -> [Instrument; Chair::ALL.len()] {
    let (first, u) = (kind(rng.unit(), pool), rng.unit());
    let rest: Vec<(Instrument, u32)> = (pool.iter().copied())
        .filter(|&(instrument, _)| instrument != first)
        .collect();
    [
        first,
        if rest.is_empty() {
            first
        } else {
            kind(u, &rest)
        },
    ]
}

/// Asserts that `words`, a record of what the songs play, still hash to
/// `golden`, by FNV-1a's step taken a 64-bit word at a time, not an octet.
#[cfg(test)]
#[track_caller]
pub(crate) fn assert_golden(words: impl IntoIterator<Item = u64>, golden: u64) {
    /// FNV-1a's 64-bit offset basis (<https://www.rfc-editor.org/rfc/rfc9923#section-5>).
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    /// Its 64-bit prime, from the same section.
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let h = words
        .into_iter()
        .fold(OFFSET_BASIS, |h, w| (h ^ w).wrapping_mul(PRIME));
    assert_eq!(
        h, golden,
        "the songs play something else now: if you meant that, set the golden this line names to {h:#018x}"
    );
}

#[cfg(test)]
mod tests;
