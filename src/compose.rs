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

use std::ops::Range;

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

pub(crate) use drums::{DrumPart, GrooveChances, HatFigure};
pub(crate) use form::{Edge, FormStyle, Layer, LeadEntry, PHRASE_BARS};
pub use form::{Form, spans_a_form};
pub(crate) use harmony::{Degree, HarmonyStyle};
use harmony::{Harmony, VOICING_FLOOR};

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
            .map(|&(instrument, _)| instrument.name())
            .collect()
    }

    /// Display names of the instruments a comp of this score's style can play.
    pub fn playable_comps(&self) -> Vec<&'static str> {
        (self.style.playing.every_comp())
            .map(|part| part.instrument.name())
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
    /// The parts a seed draws a song's comps from, each with its weight.
    pub(crate) comp: &'static [(CompPart, u32)],
    /// The parts only a song's writer picks.
    pub(crate) written_comp: &'static [CompPart],
    pub(crate) drums: DrumPart,
    /// How far behind its kick, or its place on the grid, each of the bass's
    /// notes lands, in seconds: about its tracks' median, its spread opinion.
    pub(crate) bass_lag: Spread,
}

/// What a seed draws of a style's song before a note of it is chosen, but for its
/// instruments, whose weights stand beside them in [`Playing`]: a writer is given
/// it as a draft, and the desk holds a written song's tempo and kit to it.
pub(crate) struct Writing {
    pub(crate) harmony: HarmonyStyle,
    /// What LOFI-BIBLE's tempo row says the style draws, in beats per minute,
    /// once a song and rounded.
    pub(crate) bpm: Spread,
    pub(crate) drums: GrooveChances,
    /// The spread its songs' kits are drawn over.
    pub(crate) kit: Kit<Spread>,
    pub(crate) form: FormStyle,
}

impl Playing {
    /// Every part a comp of the style can play, drawn or picked.
    pub(crate) fn every_comp(&self) -> impl Iterator<Item = CompPart> + Clone {
        (self.comp.iter().map(|&(part, _)| part)).chain(self.written_comp.iter().copied())
    }
}

pub(crate) struct LeadStyle {
    /// The lowest and highest notes the lead sings (MIDI).
    pub(crate) lo: u8,
    pub(crate) hi: u8,
    pub(crate) velocity: Spread,
    /// How long a note is held, in seconds, where its song doesn't say.
    pub(crate) dur: f32,
    /// The instruments a song's lead may play on, each with its weight in a
    /// seed's draw.
    pub(crate) instruments: &'static [(Instrument, u32)],
}

/// A comp's part: the instrument it plays on, and how it is struck there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CompPart {
    pub(crate) instrument: Instrument,
    pub(crate) velocity: Spread,
    /// How long a note is held, in seconds, where its song doesn't say, or none
    /// where it rings until its pitch is struck again or its chord ends.
    pub(crate) dur: Option<f32>,
}

impl CompPart {
    /// Holds each of a chord's `notes`, in the order struck, as long as the part
    /// does, the chord ending at `end`.
    fn hold(self, notes: &mut [Note], end: f32) {
        hold_until_restruck(notes, end);
        for note in notes {
            note.dur = self.dur.unwrap_or(note.dur);
        }
    }
}

/// The most any song has of what `said` reads off it.
#[cfg(test)]
fn most(said: fn(&song::WrittenSong) -> f32) -> f32 {
    let songs = super::style::STYLES.into_iter().flat_map(|style| {
        (style.songs.iter())
            .map(move |file| song::WrittenSong::read(style, file.text).expect("a song reads"))
    });
    songs.map(|song| said(&song)).fold(0.0, f32::max)
}

/// The fastest any song plays, in beats per minute.
#[cfg(test)]
pub(crate) fn fastest_bpm() -> f32 {
    most(|song| song.bpm)
}

/// The highest any song's kit raises the hats' band.
#[cfg(test)]
pub(crate) fn highest_hat_band() -> f32 {
    most(|song| song.kit.hat_band)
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
/// A style draws each from a [`Spread`].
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
    Drums = 6,
    LeadInstrument = 8,
    Kit = 9,
    CompPart = 10,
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

pub(crate) fn pick(rng: &mut NoiseStream, n: usize) -> usize {
    nth(rng.unit(), n)
}

fn chance(rng: &mut NoiseStream, p: f32) -> bool {
    rng.unit() < p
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

const SIXTEENTH_BEATS: f32 = 0.25;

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

/// The comp's swing, and a written lead's: the median of hiphop's tracks'
/// comps, apart from the drums', since over those tracks the two show no link,
/// and sleep's are too few to tell (LOFI-BIBLE §2).
const SWING_COMP: Swing = Swing::Eighths(0.515);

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

/// What `seed` draws of a song in `style` before a note of it is chosen, its
/// drums and its form aside.
struct Drawn {
    harmony: Harmony,
    bpm: f32,
    lead_instrument: Instrument,
    /// The first comp's part, then another instrument's of the rest of the
    /// pool, or the first's again where the pool holds one.
    comp_parts: [CompPart; Chair::ALL.len()],
    kit: Kit,
}

impl Drawn {
    fn of(style: &Style, seed: u64) -> Self {
        let (writing, playing) = (&style.writing, &style.playing);
        let stream = |stage: Stage| stage.stream(seed);
        Self {
            harmony: Harmony::draw(&mut stream(Stage::Harmony), &writing.harmony),
            bpm: writing.bpm.draw(&mut stream(Stage::Tempo)).round(),
            lead_instrument: kind(
                stream(Stage::LeadInstrument).unit(),
                playing.lead.instruments,
            ),
            comp_parts: comp_parts(&mut stream(Stage::CompPart), playing.comp),
            kit: writing.kit.draw(&mut stream(Stage::Kit)),
        }
    }
}

/// The parts a song's comps draw from `pool`, by weight.
fn comp_parts(rng: &mut NoiseStream, pool: &[(CompPart, u32)]) -> [CompPart; Chair::ALL.len()] {
    let (first, u) = (kind(rng.unit(), pool), rng.unit());
    let rest: Vec<(CompPart, u32)> = (pool.iter().copied())
        .filter(|&(part, _)| part.instrument != first.instrument)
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
