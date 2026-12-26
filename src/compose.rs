//! A [`Score`] from a song written in a file ([`song`]) and the seed its hands
//! strike it by ([`hands`]): the same seed strikes the same song the same way
//! everywhere.
//!
//! A seed also deals a song's writer what isn't left to them, as a file to fill
//! in ([`draft`]): its key, chords, tempo, drums and instruments, and who plays
//! when ([`arrange`]).

use std::ops::Range;

use super::dsp::{NoiseStream, splitmix_draw, splitmix64};
use super::style::Style;
use super::synth::{LONGEST_DRUM_LEAD_IN_S, part};

mod arrange;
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

pub(crate) use arrange::{Edge, FormChances, Layer, LeadEntry};
pub(crate) use bass::BassStyle;
pub(crate) use drums::{DrumStyle, GrooveChances, HatFigure, Looseness, SIXTEENTH_SOFTER};
pub(crate) use form::{FilterPoint, PHRASE_BARS};
pub use form::{Form, spans_a_form};
use harmony::Harmony;
pub(crate) use harmony::{Degree, HarmonyChances, VOICING_FLOOR};

/// One lane of a song. A song forks each lane's noise in [`Lane::ALL`] order,
/// so that order is part of the sound.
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
    /// A hollow-bodied electric guitar, plucked by the thumb.
    Archtop,
    /// A tenor saxophone, blown.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no style names it: the first that does takes this out, and its entry in the tests' `every_instrument`"
        )
    )]
    Saxophone,
}

impl Instrument {
    /// Whether a comp strums it: a hand's notes on it sound together or across
    /// its strings, where it rolls a chord on keys.
    const fn strums(self) -> bool {
        match self {
            Instrument::Guitar | Instrument::Nylon | Instrument::Archtop => true,
            Instrument::EpVel
            | Instrument::Pluck
            | Instrument::Kalimba
            | Instrument::Vibraphone
            | Instrument::Piano
            | Instrument::Saxophone => false,
        }
    }

    /// Whether a breath sounds it, so a written song's lead sounds one note at a
    /// time on it ([`WrittenSong::ends`](song::WrittenSong::ends)).
    pub(crate) const fn blown(self) -> bool {
        match self {
            Instrument::Saxophone => true,
            Instrument::EpVel
            | Instrument::Pluck
            | Instrument::Kalimba
            | Instrument::Vibraphone
            | Instrument::Guitar
            | Instrument::Piano
            | Instrument::Nylon
            | Instrument::Archtop => false,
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
            Instrument::Archtop => "archtop",
            Instrument::Saxophone => "sax",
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
pub(crate) const SIXTEENTHS_PER_BAR: usize = 2 * EIGHTHS_PER_BAR;

/// Drum event kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DrumKind {
    Kick,
    Snare,
    Hat,
    OpenHat,
    Shaker,
    Clap,
    CrossStick,
}

impl DrumKind {
    pub(super) const ALL: [DrumKind; 7] = [
        DrumKind::Kick,
        DrumKind::Snare,
        DrumKind::Hat,
        DrumKind::OpenHat,
        DrumKind::Shaker,
        DrumKind::Clap,
        DrumKind::CrossStick,
    ];
}

/// One note a lane plays: when it sounds, in seconds into the song, its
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

/// One drum hit: when it lands, in seconds into the song, its drum and its
/// gain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Hit {
    pub(super) at: f32,
    pub(super) kind: DrumKind,
    pub(super) gain: f32,
}

/// A chord the pad holds: when in the song it strikes and how long it is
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
    pub(super) bars: usize,
    /// The chords the pad holds.
    pub(super) chords: Vec<HeldChord>,
    /// The lead melody (the sparkle lane).
    pub(super) sparkle: Vec<Note>,
    /// Its two comps, at each [`Chair`]'s index: the second is silent in every bar
    /// the song writes no `comp2` for.
    pub(super) comps: [Comp; Chair::ALL.len()],
    pub(super) drums: Vec<Hit>,
    pub(super) bass: Vec<Note>,
    /// Which instrument sings the lead.
    pub(super) lead_instrument: Instrument,
    /// The kit the drums play.
    pub(super) kit: Kit,
}

/// Bars in the loop a seed deals its chords and drums over, which a draft's
/// bars cut from: not the form's phrase.
const GEN_LOOP_BARS: usize = 8;

/// Bars in a statement: the kick's figures run over one.
const STATEMENT_BARS: usize = 4;

/// How far a hand's hats land from their slots, end to end: each within half of
/// it either side, so a downbeat's may sound that much before its bar.
pub(crate) const HAT_JITTER_S: f32 = 0.012;

/// How long before its line a bar begins, for what sounds from there to be its
/// own: as early as a hand's downbeat hat may anticipate it, and any style's
/// drums, their voices' longest lead-in before that.
pub(crate) const ANTICIPATION_S: f32 = HAT_JITTER_S / 2.0 + LONGEST_DRUM_LEAD_IN_S;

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

    /// The song's length in seconds.
    pub fn secs(&self) -> f32 {
        self.bar_s() * self.bars as f32
    }

    /// A phrase's length in seconds, `PHRASE_BARS` at the score's tempo:
    /// what a song's tails rest within and a measurement spans.
    pub fn phrase_secs(&self) -> f32 {
        self.bar_s() * PHRASE_BARS as f32
    }

    /// Whether `lane` has anything to play in it, in either chair. A written song
    /// may leave any lane but the texture's out.
    pub fn plays(&self, lane: Lane) -> bool {
        (Chair::ALL.into_iter()).any(|chair| part(self, lane, chair).plays())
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

    /// The style this score was written in.
    pub fn style(&self) -> &'static Style {
        self.style
    }

    /// Every kick's time in the song, in order.
    #[cfg(test)]
    pub(super) fn kicks(&self) -> impl Iterator<Item = f32> {
        kicks(&self.drums).into_iter()
    }
}

/// The times in the song `hits` kick, in order.
pub(crate) fn kicks(hits: &[Hit]) -> Vec<f32> {
    let mut kicks: Vec<f32> = (hits.iter())
        .filter(|hit| hit.kind == DrumKind::Kick)
        .map(|hit| hit.at)
        .collect();
    kicks.sort_by(f32::total_cmp);
    kicks
}

/// How a style's band plays its songs.
#[derive(Clone, Copy)]
pub(crate) struct Playing {
    pub(crate) lead: LeadStyle,
    /// How a song's comps may be played, an entry an instrument.
    pub(crate) comp: &'static [CompStyle],
    /// How long after the voice under it each voice of a comp's chord on the keys
    /// is struck, in seconds.
    pub(crate) roll: Spread,
    /// The lowest note a writer gives its pad.
    pub(crate) pad_lo: u8,
    /// The highest note a writer gives its comps.
    pub(crate) comp_hi: u8,
    /// The velocity of a comp's stroke off its chord's first 16th, over one on
    /// it.
    pub(crate) comp_answer_gain: f32,
    /// The swing the comps and the lead play in.
    pub(crate) comp_swing: PartSwing,
    pub(crate) drums: DrumStyle,
    pub(crate) bass: BassStyle,
    /// How fast its songs go, in beats per minute: a seed draws one a song,
    /// rounded, and the desk holds a written song's to it, as it does its kit.
    pub(crate) bpm: Spread,
    /// The kits its songs play on, drawn or written.
    pub(crate) kit: Kit<Spread>,
}

/// What a seed draws of a style's song before a note of it is chosen, but for its
/// tempo, its kit and its hats' levels, whose spreads [`Playing`] holds: a writer is
/// given it as a draft.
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
    /// where its chord holds it ([`Hold::Chord`](song::Hold::Chord)), unless its
    /// pitch is struck again before.
    pub(crate) dur: Option<f32>,
}

/// The most any song has of what `said` reads off it.
#[cfg(test)]
fn most(said: fn(&song::WrittenSong) -> f32) -> f32 {
    let files = (Style::ALL.iter()).flat_map(|&style| super::songs::written_in(style));
    let songs = files.map(|file| song::WrittenSong::read(file.text).expect("a song reads"));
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
#[derive(Clone, Copy, Debug, PartialEq)]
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

/// The stages a seed deals a song in. Each draws from its own stream, keyed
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

pub(crate) const SIXTEENTH_BEATS: f32 = 0.25;

/// How far behind the grid a lead note sounds, in seconds, and how a hand's
/// velocity swells or softens as it plays: the lead's, the comps' and the
/// bass's.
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

/// The swing a part plays in.
#[derive(Clone, Copy)]
pub(crate) enum PartSwing {
    /// Its song's, as the hats do.
    Song,
    /// Its own, whatever its song's is.
    Own(Swing),
}

impl PartSwing {
    /// The part's swing in a song of `swing`.
    fn within(self, swing: Swing) -> Swing {
        match self {
            Self::Song => swing,
            Self::Own(own) => own,
        }
    }
}

/// The 16ths in a beat.
pub(crate) const STEPS_PER_BEAT: usize = (1.0 / SIXTEENTH_BEATS) as usize;
const STEPS_PER_EIGHTH: usize = STEPS_PER_BEAT / 2;

/// The comp's lag behind the grid, in seconds.
const COMP_LAG: Spread = Spread {
    base: 0.010,
    span: 0.020,
};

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

/// Asserts that `words`, what a test keeps a record of, still hash to `golden`,
/// by FNV-1a's step taken a 64-bit word at a time, not an octet.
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
        "what this golden records has changed: if you meant that, set the one this line names to {h:#018x}"
    );
}

#[cfg(test)]
mod tests;
