//! The theory-constrained COMPOSER — generative lofi as constrained sampling:
//! a pure function `seed -> Score`. Harmony walks a measured loop grammar,
//! and the lead follows melody rules: chord tones on strong beats,
//! diatonic passing tones, leaps bounded to a fifth and resolved by a step,
//! and a statement and its answer, the answer quoting the statement, peaking,
//! and closing the period when its last bar sings. A quoted, peaking or closing note may
//! leap further, and a resolving step may land off the chord; the tests pin
//! each rule with its exceptions.
//!
//! Quality contract: a generator with unbounded output can't pass a per-take
//! gate, so its gate is STATISTICAL — `ab_judge.py` judges a batch of seeds
//! (`lofi_audition`, in `tools/`), and the generator as a whole passes or regresses.
//! The frozen takes are `#[cfg(test)]` fingerprint anchors, not a fallback.
//!
//! The seed fully determines the song, so generation is DETERMINISTIC — a
//! caller that wants a new song picks a new seed; the same seed composes the same
//! score everywhere.

use std::ops::RangeInclusive;

use super::dsp::{NoiseStream, splitmix_draw, splitmix64};
use super::style::Style;

mod form;
mod guitar;
mod piano;

pub(crate) use form::{Edge, FormStyle, Layer, LeadEntry, PHRASE_BARS, arrange};
pub use form::{Form, spans_a_form};
pub(crate) use guitar::GuitarPart;
pub(crate) use piano::PianoPart;

/// One lane of a generated take. A take's lanes render in [`Lane::ALL`] order
/// from one rng stream, so that order is part of the sound; a song's form
/// names which of their layers strike in each bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    /// Sustained chord bed.
    Pad,
    /// The lead's melody.
    Sparkle,
    /// The comp under the melody, over each bar's chord.
    Comp,
    /// The drum kit.
    Drums,
    /// The ambient texture bed.
    Texture,
    /// The bass, as its style plays it: a line or a pedal.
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
    /// The velocity-keyed EP (the ratified night/day-take Rhodes).
    EpVel,
    /// Plucked-string lead ("nylon" family).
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
}

impl Instrument {
    /// The instrument's display name.
    const fn name(self) -> &'static str {
        match self {
            Instrument::EpVel => "ep",
            Instrument::Pluck => "pluck",
            Instrument::Kalimba => "kalimba",
            Instrument::Vibraphone => "vibe",
            Instrument::Guitar => "guitar",
            Instrument::Piano => "piano",
        }
    }
}

/// Which of its song's two comps plays a bar, as a band seats its first
/// and second chairs: the one the song opens on, or the one the form hands
/// the comp to, as a thinner core may
/// replace "the brassy harmony with a lighter plucked one" (Fields-Meyer
/// 2025, p.131).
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

/// Eighth notes in one bar: the keys', a strum's and the hats' slots.
const EIGHTHS_PER_BAR: usize = 8;
/// Sixteenth notes in one bar: the bass's steps and the piano's slots.
const SIXTEENTHS_PER_BAR: usize = 2 * EIGHTHS_PER_BAR;

/// Drum event kinds. The sleep groove plays no open hat (the sleepy register);
/// the hiphop grooves carry the full kit.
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

/// One composed song — tempo, chords, every lane's events, and the instruments
/// and kit they sound on — that `synth`'s voices play.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub(super) style: &'static Style,
    pub(super) bpm: f32,
    /// Each bar's chord, which the pad holds.
    pub(super) bar_chords: [[u8; 4]; GEN_LOOP_BARS],
    /// The lead melody (the sparkle lane).
    pub(super) sparkle: Vec<Note>,
    /// Its two comps, at each [`Chair`]'s index: the second on another of its
    /// pool's instruments, with a part of its own, or where the pool holds
    /// one instrument, the first again.
    pub(super) comps: [Comp; Chair::ALL.len()],
    pub(super) drums: Vec<Hit>,
    /// The bass lane, as its style's [`BassStyle`] plays it: a line's notes,
    /// or a pedal's tonic struck each bar and held through it.
    pub(super) bass: Vec<Note>,
    /// Which instrument sings the lead.
    pub(super) lead_instrument: Instrument,
    /// The kit the drums play.
    pub(super) kit: Kit,
    /// [`Harmony`]'s tonic, which the pedal holds and the scorecard's batch
    /// picks seeds by.
    pub(super) tonic_pc: u8,
}

/// Bars in the loop every lane plays in lockstep, which each song's bars cut
/// from: neither the form's phrase nor the lead's period, so it can lengthen
/// alone (#86).
pub(super) const GEN_LOOP_BARS: usize = 8;

/// Bars in the lead's statement, and in its answer: the hiphop kit's ghost
/// kick and open hat mark each one's end.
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
        self.bar_s() * GEN_LOOP_BARS as f32
    }

    /// A phrase's length in seconds, `PHRASE_BARS` at the score's tempo:
    /// what a song's tails rest within and a measurement spans, a length the
    /// loop's growing leaves alone.
    pub fn phrase_secs(&self) -> f32 {
        self.bar_s() * PHRASE_BARS as f32
    }

    /// Display name of the lead instrument this score drew.
    pub fn lead_instrument_name(&self) -> &'static str {
        self.lead_instrument.name()
    }

    /// Display name of the instrument the comp opens on in this score.
    pub fn comp_instrument_name(&self) -> &'static str {
        self.comps[Chair::First as usize].instrument.name()
    }

    /// Display name of its second comp's instrument, where that is another:
    /// the comp plays it over the bars its form hands it on.
    pub fn second_comp_instrument_name(&self) -> Option<&'static str> {
        let [first, second] = &self.comps;
        (second.instrument != first.instrument).then(|| second.instrument.name())
    }

    /// Display names of the instruments this score's style draws its lead
    /// from, every one its pool holds, drawn or not.
    pub fn lead_pool_names(&self) -> Vec<&'static str> {
        (self.style.writing.lead.instruments.iter())
            .map(|&(instrument, _)| instrument.name())
            .collect()
    }

    /// Display names of the instruments this score's style draws its comp
    /// from, every one its pool holds, drawn or not.
    pub fn comp_pool_names(&self) -> Vec<&'static str> {
        (self.style.writing.comp_instruments())
            .map(|(instrument, _)| instrument.name())
            .collect()
    }

    /// The name of the style this score was written in.
    pub fn style_name(&self) -> &'static str {
        self.style.name
    }

    /// `lane`'s fixed gains `[in, out]` in the stream, which stand in for the
    /// whole-lane render's peak normalizations.
    pub fn staging(&self, lane: Lane) -> [f64; 2] {
        self.style.staging[lane as usize]
    }

    /// The key's tonic pitch class: the major tonic, or over a minor loop
    /// its relative minor's.
    pub fn tonic_pc(&self) -> u8 {
        self.tonic_pc
    }

    /// This score with its drums gone: what a room whose drums don't sound
    /// plays, so no lane ducks under a kick nobody hears.
    pub(crate) fn unbeaten(&self) -> Self {
        Self {
            drums: Vec::new(),
            ..self.clone()
        }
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

/// Every knob a style's songs are written with.
pub(crate) struct Writing {
    pub(crate) harmony: HarmonyStyle,
    /// The tempo window, in beats per minute, drawn once a song and rounded.
    pub(crate) bpm: Spread,
    pub(crate) lead: LeadStyle,
    /// The parts its songs' comps draw from, each with its weight: a comp's
    /// part is written for the instrument it plays on.
    pub(crate) comp: &'static [(CompPart, u32)],
    pub(crate) drums: Grooves,
    pub(crate) bass: BassStyle,
    /// The spread its songs' kits are drawn over; with none, each plays
    /// [`Kit::UNIT`].
    pub(crate) kit: Option<Kit<Spread>>,
    pub(crate) form: FormStyle,
}

impl Writing {
    /// The instrument each part of the comp's pool plays on, with its weight.
    pub(crate) fn comp_instruments(&self) -> impl Iterator<Item = (Instrument, u32)> {
        (self.comp.iter()).map(|&(part, weight)| (part.instrument(), weight))
    }
}

pub(crate) struct HarmonyStyle {
    /// The share of its songs a style writes over [`MAJOR_LOOPS`], the rest
    /// over [`MINOR_LOOPS`].
    pub(crate) major_share: f32,
}

pub(crate) struct LeadStyle {
    /// The lowest and highest notes the lead sings (MIDI): the span of the
    /// style's frozen take's lead, which LOFI-BIBLE R7's judging held.
    pub(crate) lo: u8,
    pub(crate) hi: u8,
    /// The chance a statement bar rests, where the style rests at all.
    pub(crate) rest_p: Option<f32>,
    /// The chance each slot of [`LEAD_GRID`] sounds in a bar that doesn't
    /// rest: by day, LOFI-BIBLE R10's density.
    pub(crate) note_p: f32,
    pub(crate) velocity: Spread,
    /// How long each note is held, in seconds.
    pub(crate) dur: f32,
    /// The instruments the lead's songs draw from, each with its weight.
    pub(crate) instruments: &'static [(Instrument, u32)],
}

/// A comp's part: the instrument it plays on and how it is written for it.
#[derive(Clone, Copy)]
pub(crate) enum CompPart {
    Keys(KeysPart),
    Guitar(GuitarPart),
    Piano(PianoPart),
}

impl CompPart {
    /// The instrument the part plays on.
    pub(crate) const fn instrument(self) -> Instrument {
        match self {
            CompPart::Keys(keys) => keys.instrument,
            CompPart::Guitar(_) => Instrument::Guitar,
            CompPart::Piano(_) => Instrument::Piano,
        }
    }

    /// The part over each bar's chord, drawn from its chair's stream.
    fn write(self, rng: &mut NoiseStream, bars: &[Chord; GEN_LOOP_BARS], beat_s: f32) -> Vec<Note> {
        match self {
            CompPart::Keys(keys) => keys.write(rng, bars, beat_s),
            CompPart::Guitar(guitar) => guitar.write(rng, bars, beat_s),
            CompPart::Piano(piano) => piano.write(rng, bars, beat_s),
        }
    }
}

/// A keys part: struck on the eighths, as its `voicing` says.
#[derive(Clone, Copy)]
pub(crate) struct KeysPart {
    pub(crate) instrument: Instrument,
    /// The chance each eighth strikes.
    pub(crate) density: Density,
    pub(crate) velocity: Spread,
    pub(crate) voicing: Voicing,
    /// How long each note is held, in seconds.
    pub(crate) dur: f32,
}

/// How a keys part sets its density.
#[derive(Clone, Copy)]
pub(crate) enum Density {
    /// Drawn once a song.
    Drawn(Spread),
    /// The same every song, drawing nothing.
    Fixed(f32),
}

/// What a keys part strikes on an eighth.
#[derive(Clone, Copy)]
pub(crate) enum Voicing {
    /// A rolled rootless shell, the chord's 3rd and 7th, the 7th sometimes
    /// lifted to the 9th: comping means chords, and the pad and bass own the
    /// low end, so two voices keep 250-500 Hz controlled.
    Shell,
    /// One chord tone: the sleepy register must not thicken.
    Single,
}

/// How a style picks its groove.
pub(crate) enum Grooves {
    /// One of these, drawn once a song.
    Drawn(&'static [GrooveTemplate]),
    /// This one every song, drawing nothing.
    Fixed(&'static GrooveTemplate),
}

/// How a style's bass plays.
pub(crate) enum BassStyle {
    /// A line under each bar's chord, [`bass_line`]'s.
    Line(BassLine),
    /// A pedal, "a sustained tone, typically in the bass", "usually on either
    /// the tonic or the dominant" (<https://en.wikipedia.org/wiki/Pedal_point>):
    /// the key's tonic, held through every bar, whatever its chord.
    Pedal,
}

pub(crate) struct BassLine {
    /// The chance a note after the root is the fifth, not the root again.
    pub(crate) fifth_p: f32,
    /// The chance a bar's last note, where it falls in the last beat, picks
    /// up into the next bar a semitone under its root.
    pub(crate) pickup_p: f32,
    /// The root's velocity; a later note's is [`LATER_SOFTER`] under it.
    pub(crate) velocity: Spread,
}

/// The fastest any song plays, in beats per minute.
#[cfg(test)]
pub(crate) fn fastest_bpm() -> f32 {
    (crate::style::STYLES.iter())
        .map(|style| style.writing.bpm.hi())
        .fold(0.0, f32::max)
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

    /// The draw's top end.
    #[cfg(test)]
    pub(crate) const fn hi(self) -> f32 {
        self.base + self.span
    }

    fn draw(self, rng: &mut NoiseStream) -> f32 {
        self.base + self.span * rng.unit()
    }

    /// `t`, delayed by a draw.
    fn after(self, t: f32, rng: &mut NoiseStream) -> f32 {
        t + self.base + self.span * rng.unit()
    }
}

/// A song's own kit, as multiples of the drum voices' own falls and noise
/// bands: how long each piece takes to fall, and where its noise's band sits. A style whose kits
/// spread draws each from a [`Spread`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Kit<T = f32> {
    pub(crate) kick_fall: T,
    pub(crate) snare_fall: T,
    pub(crate) snare_band: T,
    pub(crate) hat_fall: T,
    pub(crate) hat_band: T,
}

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

#[cfg(test)]
impl<T: Copy> Kit<T> {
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

/// A timing jitter `width` wide, `early` of it landing before the grid.
#[derive(Clone, Copy)]
struct Jitter {
    early: f32,
    width: f32,
}

impl Jitter {
    fn draw(self, rng: &mut NoiseStream) -> f32 {
        (rng.unit() - self.early) * self.width
    }
}

/// Intervals above a root, in semitones.
const MINOR_THIRD: u8 = 3;
const MAJOR_THIRD: u8 = 4;
const FIFTH: u8 = 7;
const MINOR_SEVENTH: u8 = 10;
const MAJOR_SEVENTH: u8 = 11;
/// A ninth's pitch class above the root's: a whole tone.
const NINTH: u8 = 2;
/// The pitch classes in an octave.
pub const OCTAVE: u8 = 12;

/// The lowest note each interval, in semitones up to a major tenth, sounds
/// clear from as its lower note, 0 where none is set: Hoffmann's chart of low
/// interval limits (<https://robin-hoffmann.com/dfsb/low-interval-limits/>).
/// The 9 semitones are its major 6th's: its diminished 7th sits a semitone
/// higher.
const LOW_INTERVAL_LIMITS: [u8; 17] = [
    0, 52, 51, 48, 46, 46, 46, 34, 43, 41, 41, 41, 0, 40, 39, 36, 34,
];

/// Whether two voices sound muddy together: the lower one under its
/// interval's floor in [`LOW_INTERVAL_LIMITS`].
#[cfg(test)]
fn muddy(a: u8, b: u8) -> bool {
    let (lo, hi) = (a.min(b), a.max(b));
    (LOW_INTERVAL_LIMITS.get(usize::from(hi - lo))).is_some_and(|&floor| lo < floor)
}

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
    CompPart = 10,
    SecondComp = 11,
}

impl Stage {
    /// The stage's stream for song seed `seed`: the id folded into the hashed
    /// seed, never added to the raw one, whose neighbours' streams would
    /// overlap.
    pub(crate) fn stream(self, seed: u64) -> NoiseStream {
        NoiseStream::new(splitmix_draw(splitmix64(seed), self as u64))
    }
}

/// One chord: its notes and its root's pitch class, which the bass and the
/// comp read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chord {
    notes: [u8; 4],
    root_pc: u8,
}

/// The key's pentatonic, as pitch classes over its major tonic: LOFI-BIBLE
/// R9's melody pool, which a major key and its relative minor share.
const PENTATONIC: [u8; 5] = [0, 2, 4, 7, 9];

/// A song's pool starts on its key's major tonic, which the tests read its key
/// off.
const _: () = assert!(PENTATONIC[0] == 0);

/// One chord of the grammar in C: the loops name no key, so a song draws one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Degree {
    root_pc: u8,
    third: u8,
    seventh: u8,
}

const C: Degree = Degree {
    root_pc: 0,
    third: MAJOR_THIRD,
    seventh: MAJOR_SEVENTH,
};
const D_MIN: Degree = Degree {
    root_pc: 2,
    third: MINOR_THIRD,
    seventh: MINOR_SEVENTH,
};
const E_MIN: Degree = Degree {
    root_pc: 4,
    third: MINOR_THIRD,
    seventh: MINOR_SEVENTH,
};
const F: Degree = Degree {
    root_pc: 5,
    third: MAJOR_THIRD,
    seventh: MAJOR_SEVENTH,
};
const G: Degree = Degree {
    root_pc: 7,
    third: MAJOR_THIRD,
    seventh: MINOR_SEVENTH,
};
const A_MIN: Degree = Degree {
    root_pc: 9,
    third: MINOR_THIRD,
    seventh: MINOR_SEVENTH,
};

/// The major loops, one bar a chord, every row as likely as the next: their
/// lengths and roots hold the shares LOFI-BIBLE R3 measures.
const MAJOR_LOOPS: [&[Degree]; 16] = [
    &[C, F],
    &[C, A_MIN],
    &[C, C, F, F],
    &[F, G, C, A_MIN],
    &[C, A_MIN, F, G],
    &[C, G, A_MIN, F],
    &[C, D_MIN, F, C],
    &[D_MIN, F, C, C],
    &[C, E_MIN, F, C],
    &[F, C, A_MIN, C],
    &[F, E_MIN, D_MIN, C],
    &[C, F, C, F, A_MIN, F, G, G],
    &[C, D_MIN, F, C, C, E_MIN, F, G],
    &[F, C, F, C, D_MIN, F, G, G],
    &[C, C, F, F, D_MIN, D_MIN, G, G],
    &[C, F, D_MIN, F, C, F, E_MIN, F],
];

/// The minor loops, on the same chords with A the home they turn on, by the
/// same rule as [`MAJOR_LOOPS`].
const MINOR_LOOPS: [&[Degree]; 15] = [
    &[A_MIN, F],
    &[A_MIN, D_MIN],
    &[A_MIN, A_MIN, F, F],
    &[A_MIN, F, D_MIN, A_MIN],
    &[A_MIN, D_MIN, F, A_MIN],
    &[A_MIN, F, G, A_MIN],
    &[A_MIN, C, F, G],
    &[A_MIN, D_MIN, F, G],
    &[A_MIN, E_MIN, F, D_MIN],
    &[F, G, A_MIN, A_MIN],
    &[F, E_MIN, D_MIN, A_MIN],
    &[A_MIN, F, A_MIN, F, D_MIN, F, G, G],
    &[A_MIN, D_MIN, F, A_MIN, A_MIN, D_MIN, E_MIN, E_MIN],
    &[A_MIN, F, D_MIN, A_MIN, F, C, G, E_MIN],
    &[A_MIN, A_MIN, F, F, D_MIN, D_MIN, E_MIN, E_MIN],
];

/// The lowest a chord's root sits: as low as a minor third sounds clear.
/// Every key folds into the octave above it, so a key moves no chord's
/// register.
const VOICING_FLOOR: u8 = LOW_INTERVAL_LIMITS[MINOR_THIRD as usize];

impl Degree {
    /// This chord in `key`, in root position with its 7th (LOFI-BIBLE R1, R8).
    fn voiced(self, key: u8) -> Chord {
        let root_pc = (self.root_pc + key) % OCTAVE;
        let root = in_octave_from(VOICING_FLOOR, root_pc);
        Chord {
            notes: [root, root + self.third, root + FIFTH, root + self.seventh],
            root_pc,
        }
    }
}

fn pick(rng: &mut NoiseStream, n: usize) -> usize {
    ((rng.unit() * n as f32) as usize).min(n.saturating_sub(1))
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

/// A song's harmony: its key, and the bars every lane reads.
#[derive(Debug)]
struct Harmony {
    /// The pitch classes the lead sings, LOFI-BIBLE R9's pool: the key's
    /// [`PENTATONIC`], and over a major loop its major seventh.
    melody_pcs: Vec<u8>,
    /// The drawn loop's chords, cycled.
    bars: [Chord; GEN_LOOP_BARS],
    /// The key's tonic: the major tonic, or over a minor loop its relative
    /// minor's.
    tonic_pc: u8,
}

/// A loop of the grammar `style` weighs.
fn drawn_loop(rng: &mut NoiseStream, style: &HarmonyStyle) -> &'static [Degree] {
    let loops: &[&'static [Degree]] = if chance(rng, style.major_share) {
        &MAJOR_LOOPS
    } else {
        &MINOR_LOOPS
    };
    loops[pick(rng, loops.len())]
}

/// The harmony stage: a loop in a drawn key.
fn harmony(rng: &mut NoiseStream, style: &HarmonyStyle) -> Harmony {
    let degrees = drawn_loop(rng, style);
    let key = pick(rng, OCTAVE.into()) as u8;
    let major = MAJOR_LOOPS.contains(&degrees);
    let melody_pcs = melody_pcs(key, major);
    let bars = std::array::from_fn(|bar| degrees[bar % degrees.len()].voiced(key));
    let tonic = if major { C } else { A_MIN };
    Harmony {
        melody_pcs,
        bars,
        tonic_pc: (tonic.root_pc + key) % OCTAVE,
    }
}

/// LOFI-BIBLE R9's pool in `key`: its [`PENTATONIC`], and over a `major`
/// loop its major seventh.
fn melody_pcs(key: u8, major: bool) -> Vec<u8> {
    let colour = major.then_some(MAJOR_SEVENTH);
    (PENTATONIC.into_iter().chain(colour))
        .map(|pc| (pc + key) % OCTAVE)
        .collect()
}

/// The rootless comp shell: the chord's 3rd and 7th, found degree-aware from
/// the harmonic root.
fn shell_of(chord: &Chord) -> (u8, u8) {
    let find = |offsets: [u8; 2]| {
        (chord.notes.iter().copied())
            .find(|&n| {
                offsets
                    .iter()
                    .any(|&o| n % OCTAVE == (chord.root_pc + o) % OCTAVE)
            })
            .expect("every chord sounds its third and seventh")
    };
    (
        find([MINOR_THIRD, MAJOR_THIRD]),
        find([MINOR_SEVENTH, MAJOR_SEVENTH]),
    )
}

fn chord_tones_in(chord: &[u8; 4], lo: u8, hi: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for &c in chord {
        let mut n = c;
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

/// How far behind the grid a lead note sounds, in seconds, and how its
/// velocity swells or softens as played.
const LEAD_LAG: Spread = Spread {
    base: 0.008,
    span: 0.014,
};
const LEAD_ACCENT: Spread = Spread {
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
    /// A chord tone near the last note, the leap bounded to a fifth.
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
fn lead(rng: &mut NoiseStream, harmony: &Harmony, style: &LeadStyle, beat_s: f32) -> Vec<Note> {
    let statement = statement(rng, style);
    let answer = answer(rng, &statement);
    let line = melody(rng, &[statement, answer].concat(), harmony, style);
    let bar_s = beat_s * BEATS_PER_BAR;
    (line.into_iter())
        .map(|n| {
            let at = LEAD_LAG.after(n.bar as f32 * bar_s + n.beat * beat_s, rng);
            Note {
                at,
                midi: n.note,
                vel: n.vel * LEAD_ACCENT.draw(rng),
                dur: style.dur,
            }
        })
        .collect()
}

/// The statement's rhythm: each of its bars' beats.
fn statement(rng: &mut NoiseStream, style: &LeadStyle) -> Vec<Vec<f32>> {
    let mut bars: Vec<Vec<f32>> = (0..STATEMENT_BARS)
        .map(|_| {
            if style.rest_p.is_some_and(|p| chance(rng, p)) {
                return Vec::new();
            }
            let mut beats: Vec<f32> = (LEAD_GRID.iter().copied())
                .filter(|_| chance(rng, style.note_p))
                .collect();
            for b in &mut beats {
                push(rng, b);
            }
            settle(&mut beats);
            beats
        })
        .collect();
    // a style that rests can rest through the whole statement, and a take with no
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
    style: &LeadStyle,
) -> Vec<LeadNote> {
    let (lo, hi) = (style.lo, style.hi);
    let pool = &harmony.melody_pcs[..];
    let sung = |mut notes: Vec<u8>| {
        notes.retain(|n| pool.contains(&(n % OCTAVE)));
        notes
    };
    let start_pool = sung(chord_tones_in(
        &harmony.bars[0].notes,
        lo.max(hi.saturating_sub(OCTAVE)),
        hi,
    ));
    let mut prev = nearest(&start_pool, u8::midpoint(lo, hi) + START_LIFT);
    let mut last_leap: i16 = 0;
    let mut head: Vec<u8> = Vec::new();
    let mut out: Vec<LeadNote> = Vec::new();
    let last_bar = rhythm.len() - 1;
    for (bar, beats) in rhythm.iter().enumerate() {
        let chord = &harmony.bars[bar];
        let tones = sung(chord_tones_in(&chord.notes, lo, hi));
        // R9: a strong beat sings a chord tone other than its root, where the
        // pool holds one
        let rootless: Vec<u8> = (tones.iter().copied())
            .filter(|n| n % OCTAVE != chord.root_pc)
            .collect();
        let strong_tones = if rootless.is_empty() {
            &tones
        } else {
            &rootless
        };
        for (i, &beat) in beats.iter().enumerate() {
            let last = bar == last_bar && i == beats.len() - 1;
            // an anticipation is a pushed strong beat, not a passing tone
            let strong = beat.fract() == 0.0 || beat.fract() == 1.0 - SIXTEENTH_BEATS;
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
                        strong_tones,
                        (i16::from(prev) + lift).min(i16::from(hi)) as u8,
                    )
                }
                Role::Resolve => scale_step(prev, -last_leap.signum() as i8, pool, lo, hi),
                Role::ChordTone => {
                    let tones = if strong { strong_tones } else { &tones };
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
            let base = style.velocity.draw(rng);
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

/// One groove: where its kicks, snares and hats land, and how they swing and
/// drag.
pub(crate) struct GrooveTemplate {
    /// The bar's downbeat kick, then its second.
    kicks: [Kick; 2],
    /// Whether a ghost kick picks up out of each statement and answer.
    ghost_pickup: bool,
    /// How far behind the grid the kicks land, in seconds.
    drag_s: f32,
    /// The beats the snare lands on, and how hard.
    snares: &'static [f32],
    snare_gain: f32,
    hats: Hats,
    /// Whether each statement's and answer's last hat opens.
    open_hat: bool,
}

/// A kick: the beat it lands on in even bars and in odd ones, and its gain.
struct Kick {
    beats: [f32; 2],
    gain: f32,
}

struct Hats {
    /// Whether only the off-eighths may strike, skipping the rest unseen.
    off_eighths_only: bool,
    /// The chance a slot that may strike stays silent.
    skip_p: f32,
    /// The off-eighths' swing, as [`swing_delay`] reads it.
    swing: f32,
    velocity: Spread,
}

const DOWNBEAT: f32 = 0.0;

pub(crate) const HIPHOP_GROOVES: [GrooveTemplate; 4] = [
    // boom-bap: backbeats on 2&4
    GrooveTemplate {
        kicks: [
            Kick {
                beats: [DOWNBEAT; 2],
                gain: 0.82,
            },
            Kick {
                beats: [2.25, 2.5],
                gain: 0.70,
            },
        ],
        ghost_pickup: true,
        drag_s: DRAG_KICK_S,
        snares: &[1.0, 3.0],
        snare_gain: SNARE_GAIN,
        hats: HIPHOP_HATS.skipping(0.15),
        open_hat: true,
    },
    // boom-bap again, its hats dragged as far as about a quarter of
    // LOFI-BIBLE.md §2's tracks drag theirs
    GrooveTemplate {
        kicks: [
            Kick {
                beats: [DOWNBEAT; 2],
                gain: 0.82,
            },
            Kick {
                beats: [2.25, 2.5],
                gain: 0.70,
            },
        ],
        ghost_pickup: true,
        drag_s: DRAG_KICK_S,
        snares: &[1.0, 3.0],
        snare_gain: SNARE_GAIN,
        hats: SWUNG_HATS.skipping(0.15),
        open_hat: true,
    },
    // half-time: the lazy backbeat
    GrooveTemplate {
        kicks: [
            Kick {
                beats: [DOWNBEAT; 2],
                gain: 0.82,
            },
            Kick {
                beats: [2.75; 2],
                gain: 0.7,
            },
        ],
        ghost_pickup: false,
        drag_s: DRAG_KICK_S,
        snares: &[2.0],
        snare_gain: SNARE_GAIN,
        hats: HIPHOP_HATS.skipping(0.30),
        open_hat: true,
    },
    // sparse: quiet-focus, on the backbeat most of Lofi Girl's tracks keep
    GrooveTemplate {
        kicks: [
            Kick {
                beats: [DOWNBEAT; 2],
                gain: 0.78,
            },
            Kick {
                beats: [2.5; 2],
                gain: 0.6,
            },
        ],
        ghost_pickup: false,
        drag_s: DRAG_KICK_S,
        snares: &[1.0, 3.0],
        snare_gain: SNARE_GAIN,
        hats: HIPHOP_HATS.skipping(0.45),
        open_hat: false,
    },
];

/// The hiphop kit's hats, but for how often they skip.
const HIPHOP_HATS: Hats = Hats {
    off_eighths_only: false,
    skip_p: 0.0,
    swing: 0.56,
    velocity: Spread {
        base: 0.4,
        span: 0.2,
    },
};

/// [`HIPHOP_HATS`] swung hard.
const SWUNG_HATS: Hats = Hats {
    swing: 0.74,
    ..HIPHOP_HATS
};

impl Hats {
    const fn skipping(self, skip_p: f32) -> Self {
        Self { skip_p, ..self }
    }
}

/// The sleep groove: kick, soft closed hats and a backbeat under the hiphop
/// grooves' by LOFI-BIBLE.md §3's sleepy snare (the sleepy register).
pub(crate) const SLEEP_GROOVE: GrooveTemplate = GrooveTemplate {
    kicks: [
        Kick {
            beats: [DOWNBEAT; 2],
            gain: 0.5,
        },
        Kick {
            beats: [2.5; 2],
            gain: 0.38,
        },
    ],
    ghost_pickup: false,
    // a separate lag on purpose, not a drifted copy of DRAG_KICK_S
    drag_s: 0.018,
    snares: &[1.0, 3.0],
    snare_gain: SLEEP_SNARE_GAIN,
    hats: Hats {
        off_eighths_only: true,
        skip_p: 0.45,
        swing: 0.58,
        velocity: Spread {
            base: 0.40,
            span: 0.24,
        },
    },
    open_hat: false,
};

const DRAG_KICK_S: f32 = 0.015;
const SWING_KICK: f32 = 0.53;
/// The comp's swing: its own knob, set where the kick's is.
const SWING_COMP: f32 = 0.53;

const GHOST_KICK: Kick = Kick {
    beats: [3.75; 2],
    gain: 0.35,
};

/// How far behind the grid a snare lands, in seconds.
const SNARE_DRAG_S: f32 = 0.008;
const SNARE_GAIN: f32 = 0.85;
const SLEEP_SNARE_GAIN: f32 = 0.43;

/// Each bar's velocity wobble, which all its hits share, and each hit's own.
const WOBBLE: Spread = Spread {
    base: 0.9,
    span: 0.2,
};
const HIT_ACCENT: Spread = Spread {
    base: 0.95,
    span: 0.1,
};

/// How far each hit lands from its slot, the kick and snare mostly late.
const KICK_JITTER: Jitter = Jitter {
    early: 0.3,
    width: 0.010,
};
const SNARE_JITTER: Jitter = Jitter {
    early: 0.3,
    width: 0.008,
};
const HAT_JITTER: Jitter = Jitter {
    early: 0.5,
    width: HAT_JITTER_S,
};

/// The delay of a pair's second note at swing `s`: the BIBLE's
/// `(s − 0.5) × 8th`, which it gives for a 16th pair. An eighth pair spans a
/// quarter, so an off-eighth delayed by this sits at `0.5 + (s − 0.5) / 2` of
/// its pair.
fn swing_delay(s: f32, eighth_s: f32) -> f32 {
    (s - 0.5) * eighth_s
}

/// One bar of a groove: where it starts, how long its beats are, and the
/// velocity wobble every hit in it shares.
#[derive(Clone, Copy)]
struct Bar {
    start: f32,
    beat_s: f32,
    wobble: f32,
}

impl Bar {
    /// The time of bar-relative beat `beat`.
    fn at(self, beat: f32) -> f32 {
        self.start + beat * self.beat_s
    }

    /// An eighth note's length: the swing's unit.
    fn eighth(self) -> f32 {
        self.beat_s / 2.0
    }
}

/// Place ONE humanized kick at bar-relative beat `at_beat`. The RNG DRAW
/// ORDER is LOAD-BEARING (frozen-seed fidelity): the jitter draw FIRST, then
/// the gain-wobble draw.
fn push_kick(
    out: &mut Vec<Hit>,
    bar: Bar,
    drag: f32,
    at_beat: f32,
    gain: f32,
    rng: &mut NoiseStream,
) {
    let mut at = bar.at(at_beat) + drag;
    if at_beat.fract() != 0.0 {
        at += swing_delay(SWING_KICK, bar.eighth());
    }
    let at = (at + KICK_JITTER.draw(rng)).max(0.0);
    out.push(Hit {
        at,
        kind: DrumKind::Kick,
        gain: gain * bar.wobble * HIT_ACCENT.draw(rng),
    });
}

/// The drums stage: a groove of the style's, laid.
fn drums(rng: &mut NoiseStream, grooves: &Grooves, beat_s: f32) -> Vec<Hit> {
    let g = match *grooves {
        Grooves::Drawn(pool) => &pool[pick(rng, pool.len())],
        Grooves::Fixed(g) => g,
    };
    groove(rng, g, beat_s)
}

/// The kit `g` lays, clamped non-negative so a bar-0 jitter can't leave the
/// loop.
fn groove(rng: &mut NoiseStream, g: &GrooveTemplate, beat_s: f32) -> Vec<Hit> {
    let bar_s = beat_s * BEATS_PER_BAR;
    let mut out = Vec::new();
    for bar in 0..GEN_LOOP_BARS {
        let at = Bar {
            start: bar as f32 * bar_s,
            beat_s,
            wobble: WOBBLE.draw(rng),
        };
        let statement_end = bar % STATEMENT_BARS == STATEMENT_BARS - 1;
        let ghost = (g.ghost_pickup && statement_end).then_some(&GHOST_KICK);
        for kick in g.kicks.iter().chain(ghost) {
            push_kick(&mut out, at, g.drag_s, kick.beats[bar % 2], kick.gain, rng);
        }
        for &sb in g.snares {
            let t = at.at(sb) + SNARE_DRAG_S + SNARE_JITTER.draw(rng);
            out.push(Hit {
                at: t.max(0.0),
                kind: DrumKind::Snare,
                gain: g.snare_gain * at.wobble * HIT_ACCENT.draw(rng),
            });
        }
        let hats = &g.hats;
        for e in 0..EIGHTHS_PER_BAR {
            if (hats.off_eighths_only && e % 2 == 0) || chance(rng, hats.skip_p) {
                continue;
            }
            let mut t = at.start + e as f32 * at.eighth();
            if e % 2 == 1 {
                t += swing_delay(hats.swing, at.eighth());
            }
            t += HAT_JITTER.draw(rng);
            let kind = if g.open_hat && statement_end && e == EIGHTHS_PER_BAR - 1 {
                DrumKind::OpenHat
            } else {
                DrumKind::Hat
            };
            out.push(Hit {
                at: t.max(0.0),
                kind,
                gain: hats.velocity.draw(rng) * at.wobble,
            });
        }
    }
    out
}

/// A bass line's lowest root, F1: a root folds into the octave from here,
/// and a pickup a semitone under it plays a four-string bass's lowest note,
/// E1 (its strings "tuned E1–A1–D2–G2",
/// <https://en.wikipedia.org/wiki/Bass_guitar>). The playlist's bass stems
/// hold more of their power under 45 Hz and less at 62-90 Hz than ours did
/// from G1 (`study/score.sh`'s `bass under 45 Hz %` and `bass 62-90 Hz %`),
/// as the commit that set it measures.
pub const BASS_LOW: u8 = 29;

/// A chord that reached into the bass window would muddy both.
const _: () = assert!(BASS_LOW + OCTAVE <= VOICING_FLOOR);

/// Fold a pitch class into a bass line's window.
fn bass_pitch(pc: u8) -> u8 {
    in_octave_from(BASS_LOW, pc)
}

/// The pedal window's lowest note, D1: the sleep ambient playlist's pedals sound from
/// D1 to C2 (LOFI-BIBLE §3). A held tone, not a four-string bass, so
/// `BASS_LOW`'s floor doesn't bind it.
pub(crate) const PEDAL_LOW: u8 = 26;

/// A pedal that reached into the chords would muddy both.
const _: () = assert!(PEDAL_LOW + OCTAVE <= VOICING_FLOOR);

/// Fold a pitch class into the pedal window.
fn pedal_pitch(pc: u8) -> u8 {
    in_octave_from(PEDAL_LOW, pc)
}

/// How far behind the beat each note of a line lands, in seconds, so the kick keeps
/// the transient.
const BASS_LAG: Spread = Spread {
    base: 0.014,
    span: 0.010,
};
/// A later note's velocity under the root's.
const LATER_SOFTER: f32 = 0.14;
/// The pickup's lag and velocity.
const PICKUP_LAG: Spread = Spread {
    base: 0.012,
    span: 0.008,
};
const PICKUP_VELOCITY: Spread = Spread {
    base: 0.34,
    span: 0.06,
};

/// Each 16th of a bar from its downbeat, the chance a line's bar starts a
/// note there: the tracks' mean bass onsets a bar on each, as basic-pitch read
/// them.
const BASS_STEP_P: [f32; SIXTEENTHS_PER_BAR] = [
    0.392, 0.226, 0.122, 0.111, 0.191, 0.119, 0.163, 0.117, 0.210, 0.150, 0.128, 0.133, 0.191,
    0.131, 0.130, 0.125,
];

/// The 16ths in a beat.
const STEPS_PER_BEAT: usize = (1.0 / SIXTEENTH_BEATS) as usize;

/// How much of the time to its next note a line's note is held (opinion; a
/// line's `bass legato` on the card reads it).
const BASS_GATE: f32 = 0.9;

/// A bar of a line, as 16ths from its downbeat: the root's in the first beat,
/// picked as [`BASS_STEP_P`] weighs them, then each later 16th that sounds by
/// its chance.
fn bass_rhythm(rng: &mut NoiseStream) -> Vec<usize> {
    let (first, rest) = BASS_STEP_P.split_at(STEPS_PER_BEAT);
    // each step by its weight over the steps left, so each is picked by its
    // share of them all
    let mut left: f32 = first.iter().sum();
    let mut root = 0;
    for (step, &p) in first.iter().enumerate() {
        root = step;
        if chance(rng, p / left) {
            break;
        }
        left -= p;
    }
    let later = (STEPS_PER_BEAT..).zip(rest);
    std::iter::once(root)
        .chain(
            later
                .filter(|&(_, &p)| chance(rng, p))
                .map(|(step, _)| step),
        )
        .collect()
}

/// The bass stage, as the style plays its bass.
fn bass(rng: &mut NoiseStream, harmony: &Harmony, style: &BassStyle, beat_s: f32) -> Vec<Note> {
    match style {
        BassStyle::Line(line) => bass_line(rng, &harmony.bars, line, beat_s),
        BassStyle::Pedal => pedal(harmony.tonic_pc, beat_s),
    }
}

/// The pedal: the tonic struck on every bar and held through it, so the form
/// can drop it bar by bar as it drops a line's notes.
fn pedal(tonic_pc: u8, beat_s: f32) -> Vec<Note> {
    let bar_s = beat_s * BEATS_PER_BAR;
    (0..GEN_LOOP_BARS)
        .map(|bar| Note {
            at: bar as f32 * bar_s,
            midi: pedal_pitch(tonic_pc),
            vel: 1.0,
            dur: bar_s,
        })
        .collect()
}

/// A bass line: each bar of the loop a rhythm of its own, the root on its
/// first note, then the root or its fifth, and a pickup a semitone under the
/// next bar's root on a last-beat last note — a floor, not a melody. A bar
/// each, not one a song: the tracks' bass holds its share of beats and
/// off-eighths across a track, which one bar of two or three notes, played
/// throughout, can't.
fn bass_line(
    rng: &mut NoiseStream,
    bars: &[Chord; GEN_LOOP_BARS],
    style: &BassLine,
    beat_s: f32,
) -> Vec<Note> {
    let bar_s = beat_s * BEATS_PER_BAR;
    let step_s = SIXTEENTH_BEATS * beat_s;
    let loop_s = bar_s * GEN_LOOP_BARS as f32;
    let bar_steps = BASS_STEP_P.len();
    // every bar's rhythm before any note, so a bar's last note knows where
    // the next bar's root falls
    let rhythms: Vec<Vec<usize>> = bars.iter().map(|_| bass_rhythm(rng)).collect();
    let onsets: Vec<usize> = (rhythms.iter().enumerate())
        .flat_map(|(bar, steps)| steps.iter().map(move |&step| bar * bar_steps + step))
        .collect();
    let later_velocity = Spread {
        base: style.velocity.base - LATER_SOFTER,
        span: style.velocity.span,
    };
    let mut out = Vec::new();
    for (i, &onset) in onsets.iter().enumerate() {
        let (bar, step) = (onset / bar_steps, onset % bar_steps);
        let chord = &bars[bar];
        let root = bass_pitch(chord.root_pc);
        // the loop repeats, so the last note's next is the first bar's root
        let next = (onsets.get(i + 1).copied()).unwrap_or(onsets[0] + GEN_LOOP_BARS * bar_steps);
        let gap = (next - onset) as f32 * step_s;
        let on = bar as f32 * bar_s + step as f32 * step_s;
        let ends_bar = onsets.get(i + 1).is_none_or(|&n| n / bar_steps != bar);
        let last_beat = step >= bar_steps - STEPS_PER_BEAT;
        let (at, midi, vel) = if step == rhythms[bar][0] {
            (BASS_LAG.after(on, rng), root, style.velocity.draw(rng))
        } else if ends_bar
            && last_beat
            && chance(rng, style.pickup_p)
            && let Some(next) = bars.get(bar + 1)
        {
            // literal semitone below the folded next root (pc-folding
            // rendered an 11-semitone drop); no last-bar pickup, whose next
            // root is the loop's first
            let midi = bass_pitch(next.root_pc) - 1;
            (PICKUP_LAG.after(on, rng), midi, PICKUP_VELOCITY.draw(rng))
        } else {
            let midi = if chance(rng, style.fifth_p) {
                bass_pitch(chord.root_pc + FIFTH)
            } else {
                root
            };
            (BASS_LAG.after(on, rng), midi, later_velocity.draw(rng))
        };
        // place() clips at the loop end, so no note rings into the seam
        let dur = (gap * BASS_GATE).min(loop_s - at);
        out.push(Note { at, midi, vel, dur });
    }
    out
}

/// The comp's lag behind the grid, its roll between the shell's two voices,
/// both in seconds, and the rolled voice's softer velocity.
const COMP_LAG: Spread = Spread {
    base: 0.010,
    span: 0.020,
};
const ROLL: Spread = Spread {
    base: 0.012,
    span: 0.008,
};
const ROLLED_SOFTER: f32 = 0.9;

/// When a comp stroke set on the grid at `at` sounds: a pair's second
/// `swung` late by the comp's swing, and every stroke late by a drawn
/// [`COMP_LAG`].
fn comp_onset(rng: &mut NoiseStream, at: f32, swung: bool, eighth_s: f32) -> f32 {
    let swing = if swung {
        swing_delay(SWING_COMP, eighth_s)
    } else {
        0.0
    };
    at + swing + COMP_LAG.draw(rng)
}

/// A dyad a hand strikes at `at`, `first` and then `second` [`ROLL`] after
/// it and softer: a hand rolls the dyad; a sequencer stamps it.
fn rolled(
    rng: &mut NoiseStream,
    at: f32,
    (first, second): (u8, u8),
    vel: f32,
    dur: f32,
) -> [Note; 2] {
    [
        Note {
            at,
            midi: first,
            vel,
            dur,
        },
        Note {
            at: ROLL.after(at, rng),
            midi: second,
            vel: vel * ROLLED_SOFTER,
            dur,
        },
    ]
}

/// Holds each of a bar's `notes`, in the order struck, until its pitch is
/// struck again or the bar ends at `end`.
fn hold_until_restruck(notes: &mut [Note], end: f32) {
    for i in 0..notes.len() {
        let next = (notes[i + 1..].iter())
            .find(|n| n.midi == notes[i].midi)
            .map_or(end, |n| n.at);
        notes[i].dur = next.min(end) - notes[i].at;
    }
}

/// Whether each of a bar's `notes`, in the order struck, sounds until its
/// pitch is struck again or the bar ends at `end`: what a part that calls
/// [`hold_until_restruck`] writes.
#[cfg(test)]
fn held_until_restruck(notes: &[Note], end: f32) -> bool {
    const SLACK_S: f32 = 1e-4;
    (notes.iter().enumerate()).all(|(i, n)| {
        let next = notes[i + 1..].iter().find(|m| m.midi == n.midi);
        let until = next.map_or(end, |m| m.at);
        n.dur > 0.0 && (n.at + n.dur - until).abs() < SLACK_S
    })
}

/// The notes of `notes` in bar `bar`.
#[cfg(test)]
fn in_bar(notes: &[Note], bar: usize, beat_s: f32) -> Vec<Note> {
    let bar_s = beat_s * BEATS_PER_BAR;
    let range = bar as f32 * bar_s..(bar + 1) as f32 * bar_s;
    notes
        .iter()
        .copied()
        .filter(|n| range.contains(&n.at))
        .collect()
}

/// The chance a shell's 7th lifts to the 9th.
const NINTH_P: f32 = 0.2;

impl KeysPart {
    /// The part over each bar's chord.
    fn write(self, rng: &mut NoiseStream, bars: &[Chord; GEN_LOOP_BARS], beat_s: f32) -> Vec<Note> {
        let bar_s = beat_s * BEATS_PER_BAR;
        let eighth = beat_s / 2.0;
        let density = match self.density {
            Density::Drawn(spread) => spread.draw(rng),
            Density::Fixed(p) => p,
        };
        let mut out = Vec::new();
        for (bar, chord) in bars.iter().enumerate() {
            for e in 0..EIGHTHS_PER_BAR {
                if !chance(rng, density) {
                    continue;
                }
                let at = comp_onset(
                    rng,
                    bar as f32 * bar_s + e as f32 * eighth,
                    e % 2 == 1,
                    eighth,
                );
                match self.voicing {
                    Voicing::Shell => {
                        let (third, seventh) = shell_of(chord);
                        let upper = if chance(rng, NINTH_P) {
                            in_octave_from(seventh, (chord.root_pc + NINTH) % OCTAVE)
                        } else {
                            seventh
                        };
                        let vel = self.velocity.draw(rng);
                        out.extend(rolled(rng, at, (third, upper), vel, self.dur));
                    }
                    Voicing::Single => {
                        let note = chord.notes[pick(rng, chord.notes.len())];
                        out.push(Note {
                            at,
                            midi: note,
                            vel: self.velocity.draw(rng),
                            dur: self.dur,
                        });
                    }
                }
            }
        }
        out
    }
}

/// Compose one full take from a seed — deterministic, no clock and no I/O.
/// A [`Performance`](crate::Performance) plays it;
/// [`render_lane`](super::synth::render_lane) renders one lane whole.
pub(crate) fn compose(style: &'static Style, seed: u64) -> Score {
    composed(style, seed).0
}

/// The score `seed` composes in `style`, and the harmony it is written over,
/// whose roots and key the score's voices don't read.
fn composed(style: &'static Style, seed: u64) -> (Score, Harmony) {
    composed_with(style, seed, comp_parts(style, seed))
}

/// The parts `seed`'s comps draw in `style`, by weight: the first's, then
/// another instrument's of the rest, or the first's again where the pool
/// holds one instrument.
fn comp_parts(style: &Style, seed: u64) -> [CompPart; Chair::ALL.len()] {
    let (mut rng, pool) = (Stage::CompPart.stream(seed), style.writing.comp);
    let (first, u) = (kind(rng.unit(), pool), rng.unit());
    let rest: Vec<(CompPart, u32)> = (pool.iter().copied())
        .filter(|&(part, _)| part.instrument() != first.instrument())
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

/// The score `seed` composes in `style`, its first comp playing `part`
/// whichever its style would draw.
#[cfg(test)]
pub(crate) fn compose_with(style: &'static Style, seed: u64, part: CompPart) -> Score {
    let [_, second] = comp_parts(style, seed);
    composed_with(style, seed, [part, second]).0
}

/// [`composed`], its comps playing `parts` whichever its style would draw.
fn composed_with(
    style: &'static Style,
    seed: u64,
    parts: [CompPart; Chair::ALL.len()],
) -> (Score, Harmony) {
    let writing = &style.writing;
    let stream = |stage: Stage| stage.stream(seed);
    let harmony = harmony(&mut stream(Stage::Harmony), &writing.harmony);
    let bpm = writing.bpm.draw(&mut stream(Stage::Tempo)).round();
    let beat_s = 60.0 / bpm;
    let sparkle = lead(&mut stream(Stage::Lead), &harmony, &writing.lead, beat_s);
    let first_notes = parts[0].write(&mut stream(Stage::Comp), &harmony.bars, beat_s);
    let drums = drums(&mut stream(Stage::Drums), &writing.drums, beat_s);
    let bass = bass(&mut stream(Stage::Bass), &harmony, &writing.bass, beat_s);
    let lead_instrument = kind(
        stream(Stage::LeadInstrument).unit(),
        writing.lead.instruments,
    );
    let [first, second] = parts.map(CompPart::instrument);
    let second_notes = if second == first {
        first_notes.clone()
    } else {
        parts[1].write(&mut stream(Stage::SecondComp), &harmony.bars, beat_s)
    };
    let comps = [
        Comp {
            instrument: first,
            notes: first_notes,
        },
        Comp {
            instrument: second,
            notes: second_notes,
        },
    ];
    let kit = (writing.kit).map_or(Kit::UNIT, |kit| kit.draw(&mut stream(Stage::Kit)));
    let score = Score {
        style,
        bpm,
        bar_chords: harmony.bars.map(|c| c.notes),
        sparkle,
        comps,
        drums,
        bass,
        lead_instrument,
        kit,
        tonic_pc: harmony.tonic_pc,
    };
    (score, harmony)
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
