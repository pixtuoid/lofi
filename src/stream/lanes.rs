//! Each lane's chain for one song: its recipe from `synth`, then the tape and
//! the tilt every musical lane shares, over causal filters. A song's chains
//! start at rest on its first frame, so how it sounds never depends on the
//! songs before it.

use std::ops::Range;

use super::delay::DelayLine;
use super::rain;
use super::ramp::{Ramp, Shape};
use crate::compose::{Chair, Lane, Score};
use crate::dsp::biquad::{Cascade, Lowpass, butter_lowpass, cookbook_bandpass};
use crate::dsp::gain_of_db;
use crate::dsp::onepole::Tilt;
use crate::synth::{DRIVE, Gains, PadTone, Part, Recipe, WowFlutter, part, samples_at};

/// The order of a lane's tone and of the tape's rolloff: 24 dB an octave.
const ORDER: usize = 4;

/// The tape's head bump: the band it lifts, low enough to catch the bass
/// fundamentals (`.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md`
/// §4), and how much of that band adds back.
const HEAD_BUMP_HZ: (f32, f32) = (60.0, 120.0);
const HEAD_BUMP_MIX: f32 = 0.35;

/// Where the tape's top rolls off.
pub(crate) const ROLLOFF_HZ: f32 = 6500.0;

/// The one-pole tilt shelf every lane plays through: its corner, and how far
/// above it the top lifts, which [`rain::lift`] moves.
const TILT_HZ: f32 = 1200.0;
pub(super) const TILT_LIFT: f32 = 0.8;

/// The sidechain every lane but the drums and the crackle sits under: what
/// Lofi Girl's stems do around a kick (LOFI-BIBLE.md §2, measured in the commit
/// that set these). Its attack keeps a held chord from clicking.
const SIDECHAIN_DB: f32 = -6.0;
pub(super) const SIDECHAIN_ATTACK_S: f32 = 0.01;
const SIDECHAIN_RELEASE_S: f32 = 0.19;

/// Whether `lane` plays under the kicks' sidechain.
fn sidechained(lane: Lane) -> bool {
    matches!(lane, Lane::Pad | Lane::Sparkle | Lane::Comp | Lane::Bass)
}

/// A lane's gain `since` samples into a duck to `floor`.
fn sidechain_gain(since: usize, floor: f64, attack: usize, release: usize) -> f64 {
    if since < attack {
        1.0 - (1.0 - floor) * since as f64 / attack as f64
    } else if since < attack + release {
        floor + (1.0 - floor) * (since - attack) as f64 / release as f64
    } else {
        1.0
    }
}

/// How often, in frames from the song's first, a swept lane recomputes its
/// tone's coefficients: each step moves the corner a small fraction of an
/// octave. Opinion.
pub(crate) const COEFF_BLOCK: usize = 32;

/// The first frame of frame `n`'s coefficient block.
const fn block_of(n: usize) -> usize {
    n - n % COEFF_BLOCK
}

/// The first frame of the coefficient block after frame `n`'s, or `end` if
/// that comes first.
fn next_block(n: usize, end: usize) -> usize {
    (block_of(n) + COEFF_BLOCK).min(end)
}

/// The corner a filtered edge or a dip low-passes a music lane at. Opinion: a
/// muffle like Neal's verse piano, "run through a lowpass filter with a
/// roll-off around 800 Hz" (Organised Sound 27(1), 2022, §3.1).
pub(crate) const FILTERED_HZ: f32 = 800.0;

/// One lane's chain for one song, from the song's first frame.
#[derive(Debug)]
pub(crate) enum Chain {
    Tape(Box<Tape>),
    /// The tilt alone: the crackle is the record's own noise, not the music on
    /// it, so no tape plays it and no kick ducks it, and a pop holds its level.
    Crackle(Tilt),
}

impl Chain {
    /// `lane`'s chain in a song of `score`'s at `sr`, picked by its [`part`],
    /// in its lane's recipe; the sidechained lanes duck under each onset in
    /// `kicks`.
    pub(crate) fn new(score: &Score, lane: Lane, kicks: &[usize], sr: u32) -> Self {
        // a chain reads its lane's recipe, which no chair moves
        let part = part(score, lane, Chair::First);
        let darkens = rain::darkens(lane);
        let duck = sidechained(lane).then(|| Duck::new(kicks, sr));
        let tape = |recipe, pad| Self::Tape(Box::new(Tape::new(recipe, pad, darkens, duck, sr)));
        match part {
            Part::Chords { sound, .. } => {
                let pad = sound.pad;
                let recipe = Recipe {
                    cutoff_hz: pad.cutoff_hz,
                    drive: DRIVE,
                    gains: pad.gains,
                };
                tape(recipe, Some(pad))
            }
            Part::Notes { recipe, .. } | Part::Hits { recipe, .. } => tape(recipe, None),
            Part::Crackle { .. } => Self::Crackle(Tilt::new(TILT_HZ, f64::from(TILT_LIFT), sr)),
        }
    }

    /// Whether rain darkens the lane's tilt.
    #[cfg(test)]
    pub(crate) fn darkens(&self) -> bool {
        matches!(self, Self::Tape(tape) if tape.darkens)
    }

    /// The corner the lane's tone is tuned to, if it has one.
    #[cfg(test)]
    pub(crate) fn tuned_hz(&self) -> Option<f32> {
        match self {
            Self::Tape(tape) => Some(tape.tuned),
            Self::Crackle(_) => None,
        }
    }

    /// Plays the lane's frames from song frame `from` in place, under
    /// `automation`, working in `work`; a lane that ducks does so under the
    /// kicks in them if `drums_present`.
    pub(crate) fn process(
        &mut self,
        buf: &mut [f64],
        from: usize,
        automation: &Automation,
        drums_present: bool,
        work: &mut Vec<f64>,
    ) {
        match self {
            Self::Tape(tape) => tape.process(buf, from, automation, drums_present, work),
            Self::Crackle(tilt) => tilt.process(buf),
        }
    }

    /// Whether silence in plays exact silence out, for good.
    pub(crate) fn at_rest(&self) -> bool {
        match self {
            Self::Tape(tape) => tape.at_rest(),
            Self::Crackle(tilt) => tilt.at_rest(),
        }
    }
}

/// `buf` through `tanh(x·drive)`, normalized so a full-scale input stays
/// full scale.
fn saturate(buf: &mut [f64], drive: f64) {
    let norm = drive.tanh();
    for x in buf {
        *x = (*x * drive).tanh() / norm;
    }
}

/// What a song's chains play under, each one timeline on the song's clock,
/// as an `AudioParam` "maintains a list of zero or more automation events"
/// (<https://webaudio.github.io/web-audio-api/>) however many nodes it
/// moves: the form's low-pass sweep, read once per coefficient block, and the
/// rain the tilts darken by and the wow and flutter of the one tape the song is
/// on, read on every frame.
#[derive(Clone, Debug)]
pub(crate) struct Automation {
    rain: Ramp,
    sweep: Option<Sweep>,
    wow_flutter: WowFlutter,
}

impl Automation {
    /// Holding `rain` from the song's first frame, with the form's `sweep`, if
    /// it has one, on a tape of `wow_flutter`.
    pub(crate) fn new(rain: f32, sweep: Option<Sweep>, wow_flutter: WowFlutter) -> Self {
        Self {
            rain: Ramp::held(f64::from(rain), Shape::Linear),
            sweep,
            wow_flutter,
        }
    }

    /// From frame `at`, darkens toward `rain` over `ramp` frames.
    pub(crate) fn latch(&mut self, at: usize, rain: f32, ramp: usize) {
        self.rain.toward(at, f64::from(rain), ramp);
    }

    /// Holds the rain where it is on frame `at`, the song's end.
    pub(crate) fn freeze(&mut self, at: usize) {
        self.rain.hold(at);
    }

    /// How far behind the song the tape's head reads at time `t`, in seconds.
    pub(super) fn lag_s(&self, t: f64) -> f64 {
        WowFlutter::REACH_S - self.wow_flutter.lead_s(t)
    }

    /// The rain, on every frame.
    pub(crate) fn rain(&self) -> &Ramp {
        &self.rain
    }
}

/// A song's low-pass automation on its music lanes: how open each lane's tone
/// is, from 0 at [`FILTERED_HZ`] to 1 at its own corner, at breakpoints in
/// song frames, linear between them, open before the first and held past the
/// last. Read once per coefficient block.
#[derive(Clone, Debug)]
pub(crate) struct Sweep(Vec<Point>);

/// A sweep's breakpoint: `(frame in the song, openness)`.
type Point = (usize, f64);

impl Sweep {
    /// The sweep through `points`, `(frame, openness)` in frame order.
    pub(crate) fn new(points: Vec<Point>) -> Self {
        debug_assert!(points.is_sorted_by_key(|&(at, _)| at));
        Self(points)
    }

    /// The breakpoints on either side of frame `n`: the last at or before it
    /// and the first after it.
    fn around(&self, n: usize) -> (Option<Point>, Option<Point>) {
        let i = self.0.partition_point(|&(at, _)| at <= n);
        (i.checked_sub(1).map(|i| self.0[i]), self.0.get(i).copied())
    }

    /// How open frame `n` plays: its segment's at the start of `n`'s
    /// coefficient block or of the segment, whichever is later, so a
    /// breakpoint's openness is exact from its frame on.
    fn at(&self, n: usize) -> f64 {
        match self.around(n) {
            (None, _) => 1.0,
            (Some((_, x)), None) => x,
            (Some((a, xa)), Some((b, xb))) => {
                let m = block_of(n).max(a);
                xa + (xb - xa) * (m - a) as f64 / (b - a) as f64
            }
        }
    }

    /// The frame after `n` from which [`at`](Self::at) may differ, or `None`
    /// once it holds.
    fn next_change(&self, n: usize) -> Option<usize> {
        match self.around(n) {
            (_, None) => None,
            (None, Some((b, _))) => Some(b),
            (Some((_, xa)), Some((b, xb))) if xa == xb => Some(b),
            (Some(_), Some((b, _))) => Some(next_block(n, b)),
        }
    }
}

/// A lane's tone corner `own`, opened `x` of the way from [`FILTERED_HZ`] to
/// it in octaves: the lower of the lane's own corner and the sweep's, as FMOD
/// combines a cutoff automated twice ("The lowest curve value is used",
/// <https://fmod.com/docs/2.03/studio/advanced-topics.html#automation-curve-combination>).
/// Its ends return without a `powf`, whose precision "is non-deterministic"
/// (<https://doc.rust-lang.org/std/primitive.f64.html#method.powf>).
fn swept(own: f32, x: f64) -> f32 {
    if x >= 1.0 || FILTERED_HZ >= own {
        own
    } else if x <= 0.0 {
        FILTERED_HZ
    } else {
        (f64::from(own).powf(x) * f64::from(FILTERED_HZ).powf(1.0 - x)) as f32
    }
}

/// `len` frames from frame `from`, cut wherever `sweep` may move a tone's corner:
/// each piece's range from `from`, and its first frame, which the whole piece is
/// read at.
fn pieces(
    sweep: Option<&Sweep>,
    from: usize,
    len: usize,
) -> impl Iterator<Item = (Range<usize>, usize)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        (at < len).then(|| {
            let n = from + at;
            let next = (sweep.and_then(|sweep| sweep.next_change(n)))
                .map_or(len, |next| (next - from).min(len));
            let piece = (at..next, n);
            at = next;
            piece
        })
    })
}

/// A musical lane's chain: its own low-pass, then the tape's drive, head bump
/// and rolloff, then the tilt.
#[derive(Debug)]
pub(crate) struct Tape {
    tone: Lowpass,
    /// Its tone's own corner, its drive and its gains.
    recipe: Recipe,
    /// Whether the song's rain darkens its tilt.
    darkens: bool,
    /// The pad's slow swell.
    pad: Option<PadTone>,
    /// The sidechain it plays under, if any.
    duck: Option<Duck>,
    /// The corner the tone is tuned to.
    tuned: f32,
    /// Reads [`WowFlutter::REACH_S`] late, so the head can lead by as much and
    /// stay causal.
    warp: DelayLine,
    bump: Cascade,
    rolloff: Lowpass,
    tilt: Tilt,
    sr: u32,
}

impl Tape {
    fn new(
        recipe: Recipe,
        pad: Option<PadTone>,
        darkens: bool,
        duck: Option<Duck>,
        sr: u32,
    ) -> Self {
        Self {
            tone: butter_lowpass(recipe.cutoff_hz, ORDER, sr),
            recipe,
            tuned: recipe.cutoff_hz,
            darkens,
            pad,
            duck,
            warp: DelayLine::new(2.0 * WowFlutter::REACH_S * f64::from(sr)),
            bump: cookbook_bandpass(HEAD_BUMP_HZ.0, HEAD_BUMP_HZ.1, sr),
            rolloff: butter_lowpass(ROLLOFF_HZ, ORDER, sr),
            tilt: Tilt::new(TILT_HZ, f64::from(TILT_LIFT), sr),
            sr,
        }
    }

    /// Plays `buf`, song frames from `from` on, under `automation`, its head
    /// bump's band in `band`, and under its sidechain if `drums_present`.
    fn process(
        &mut self,
        buf: &mut [f64],
        from: usize,
        automation: &Automation,
        drums_present: bool,
        band: &mut Vec<f64>,
    ) {
        let Recipe {
            cutoff_hz,
            drive,
            gains: Gains { into_tape, out },
        } = self.recipe;
        let len = buf.len();
        let sweep = automation.sweep.as_ref();
        for (range, n) in pieces(sweep, from, len) {
            let corner = swept(cutoff_hz, sweep.map_or(1.0, |sweep| sweep.at(n)));
            if corner != self.tuned {
                self.tone.retune(corner, self.sr);
                self.tuned = corner;
            }
            self.tone.process(&mut buf[range]);
        }
        for (n, x) in (from..).zip(buf.iter_mut()) {
            *x *= self.swell(n) * into_tape;
        }
        let rate = f64::from(self.sr);
        (self.warp).process(buf, |n| automation.lag_s(n as f64 / rate) * rate);
        saturate(buf, f64::from(drive));
        band.clear();
        band.extend_from_slice(buf);
        self.bump.process(band);
        for (x, b) in buf.iter_mut().zip(band.iter()) {
            *x += f64::from(HEAD_BUMP_MIX) * b;
        }
        self.rolloff.process(buf);
        let rain = automation.rain();
        match self.darkens {
            true if rain.end() > from => {
                self.tilt
                    .process_lifted(buf, |i| rain::lift(rain.at(from + i)));
            }
            true => {
                let lift = rain::lift(rain.to());
                self.tilt.process_lifted(buf, |_| lift);
            }
            false => self.tilt.process(buf),
        }
        for x in buf.iter_mut() {
            *x *= out;
        }
        if let Some(duck) = &mut self.duck {
            duck.reach(from + len, drums_present);
            for (n, x) in (from..).zip(buf.iter_mut()) {
                *x *= duck.gain(n);
            }
        }
    }

    /// The pad's swell on frame `n`; 1 on every other lane.
    fn swell(&self, n: usize) -> f64 {
        self.pad.map_or(1.0, |pad| {
            let phase = super::phase(f64::from(pad.swell_hz), n as u64, self.sr);
            f64::from(pad.swell(phase as f32))
        })
    }

    fn at_rest(&self) -> bool {
        self.tone.at_rest()
            && self.warp.at_rest()
            && self.bump.at_rest()
            && self.rolloff.at_rest()
            && self.tilt.at_rest()
    }
}

/// A lane's dip under its song's kicks.
#[derive(Debug)]
pub(crate) struct Duck {
    /// The kick onsets, in order, each with whether it sounded once the lane
    /// reached it: a kick struck while the drums are absent is silent, and a
    /// duck under it would pump the lane with no beat.
    kicks: Vec<(usize, bool)>,
    /// The first of `kicks` the lane hasn't reached.
    reached: usize,
    /// The first of `kicks` whose duck still releases.
    ducking: usize,
    /// The floor gain, and the attack and release in frames.
    floor: f64,
    attack: usize,
    release: usize,
}

impl Duck {
    /// The sidechain's dip under each onset in `kicks`.
    pub(crate) fn new(kicks: &[usize], sr: u32) -> Self {
        Self {
            kicks: kicks.iter().map(|&kick| (kick, false)).collect(),
            reached: 0,
            ducking: 0,
            floor: gain_of_db(f64::from(SIDECHAIN_DB)),
            attack: samples_at(SIDECHAIN_ATTACK_S, sr),
            release: samples_at(SIDECHAIN_RELEASE_S, sr),
        }
    }

    /// Marks the kicks before song frame `end` as sounded or not, which a
    /// step holds from one latch to the next.
    pub(crate) fn reach(&mut self, end: usize, drums_present: bool) {
        while let Some(kick) = self.kicks.get_mut(self.reached)
            && kick.0 < end
        {
            kick.1 = drums_present;
            self.reached += 1;
        }
    }

    /// The gain on frame `n`: each sounded kick's dip, multiplied where they
    /// overlap.
    pub(crate) fn gain(&mut self, n: usize) -> f64 {
        let span = self.attack + self.release;
        while self
            .kicks
            .get(self.ducking)
            .is_some_and(|&(kick, _)| kick + span <= n)
        {
            self.ducking += 1;
        }
        let (floor, attack, release) = (self.floor, self.attack, self.release);
        self.kicks[self.ducking..]
            .iter()
            .take_while(|&&(kick, _)| kick <= n)
            .filter(|&&(_, sounded)| sounded)
            .map(|&(kick, _)| sidechain_gain(n - kick, floor, attack, release))
            .product()
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{PI, TAU};

    use super::*;
    use crate::Controls;
    use crate::compose::song::tests::test_score;
    use crate::compose::{DrumKind, HeldChord, Hit, Kit, Note};
    use crate::dsp::{NoiseStream, SAMPLE_RATE, band_energy_share, centroid_hz};
    use crate::stream::BLOCK;
    use crate::stream::schedule::{Queue, Schedule, UNITY, lane_alone, spanning_seed};
    use crate::style::{HIPHOP, Style};
    use crate::synth::FLUTTER_PEAK;

    /// A tape played at the level it is given.
    const AS_IT_COMES: Gains = Gains {
        into_tape: 1.0,
        out: 1.0,
    };

    /// A tape's wow and flutter, for a chain outside a song.
    fn wow_flutter() -> WowFlutter {
        WowFlutter::new(&mut NoiseStream::new(1))
    }

    #[test]
    fn a_kick_never_pre_echoes() {
        let sr = SAMPLE_RATE;
        let onset = samples_at(0.5, sr);
        let hits = [Hit {
            at: 0.0,
            kind: DrumKind::Kick,
            gain: 1.0,
        }];
        let part = Part::Hits {
            hits: &hits,
            kit: Kit::UNIT,
            recipe: HIPHOP.sound.drums,
        };
        let (kick, gain) = part.note(0, &mut NoiseStream::new(9), sr);
        let mut echoes = Vec::new();
        for style in crate::style::STYLES {
            let mut drums = vec![0.0; onset + kick.len()];
            for (slot, &s) in drums[onset..].iter_mut().zip(&kick) {
                *slot = f64::from(s * gain);
            }
            let automation = Automation::new(0.0, None, wow_flutter());
            let mut chain = Chain::new(&test_score(style), Lane::Drums, &[], sr);
            chain.process(&mut drums, 0, &automation, true, &mut Vec::new());
            // from rest, a causal chain is exactly silent until the tape's
            // head reads between the last silent frame and the kick's first
            let heard = (onset..)
                .find(|&n| {
                    let rate = f64::from(sr);
                    let lag = automation.lag_s(n as f64 / rate) * rate;
                    n as f64 - lag > onset as f64 - 1.0
                })
                .expect("the head reaches the kick");
            let first = drums.iter().position(|&v| v != 0.0);
            if first.is_none_or(|f| f < heard) {
                echoes.push(format!("{style:?}: first sound at {first:?}, not {heard}"));
            }
        }
        assert!(echoes.is_empty(), "kick pre-echoes: {echoes:?}");
    }

    /// A tape as a song plays it: under the song's automation, on its clock.
    struct Playing {
        tape: Tape,
        automation: Automation,
        at: usize,
        work: Vec<f64>,
    }

    impl Playing {
        fn process(&mut self, buf: &mut [f64]) {
            (self.tape).process(buf, self.at, &self.automation, false, &mut self.work);
            self.at += buf.len();
        }
    }

    /// `lane`'s tape in a `style` song under `rain`.
    fn tape(style: &'static Style, lane: Lane, rain: f32) -> Playing {
        match Chain::new(&test_score(style), lane, &[], SAMPLE_RATE) {
            Chain::Tape(tape) => Playing {
                tape: *tape,
                automation: Automation::new(rain, None, wow_flutter()),
                at: 0,
                work: Vec::new(),
            },
            Chain::Crackle { .. } => panic!("{lane:?} plays through no tape"),
        }
    }

    #[test]
    fn rain_darkens_the_sparkle_comp_and_drums_top_and_leaves_the_rest() {
        let n = samples_at(2.0, SAMPLE_RATE);
        let mut rng = NoiseStream::new(21);
        let noise: Vec<f64> = (0..n).map(|_| f64::from(rng.norm()) * 0.3).collect();
        for lane in [
            Lane::Pad,
            Lane::Sparkle,
            Lane::Comp,
            Lane::Drums,
            Lane::Bass,
        ] {
            let [dry, wet] = [0.0, 1.0].map(|rain| {
                let mut tape = tape(&HIPHOP, lane, rain);
                let mut buf = noise.clone();
                tape.process(&mut buf);
                buf.iter().map(|&v| v as f32).collect::<Vec<f32>>()
            });
            if !rain::DARKENED.contains(&lane) {
                assert_eq!(dry, wet, "rain tilts {lane:?}");
                continue;
            }
            // a ratio, as the tape's own tilt row reads its lift
            let top = |b: &[f32]| {
                band_energy_share(b, 2000.0, 4000.0) / band_energy_share(b, 300.0, 500.0)
            };
            let drop = 10.0 * (top(&wet) / top(&dry)).log10();
            assert!(
                drop < -3.0,
                "rain darkens {lane:?}'s top by only {drop:.2} dB"
            );
        }
    }

    #[test]
    fn a_rain_ramp_darkens_the_tilt_a_sample_at_a_time() {
        let n = samples_at(1.0, SAMPLE_RATE);
        let mut rng = NoiseStream::new(8);
        let noise: Vec<f64> = (0..n).map(|_| f64::from(rng.norm()) * 0.3).collect();
        let latch = n / 2;
        let play = |rain: f32, ramp: bool| {
            let mut tape = tape(&HIPHOP, Lane::Drums, rain);
            if ramp {
                (tape.automation.rain).toward(latch, 1.0, samples_at(4.0, SAMPLE_RATE));
            }
            let mut buf = noise.clone();
            tape.process(&mut buf);
            buf
        };
        let [dry, wet, ramped] = [play(0.0, false), play(1.0, false), play(0.0, true)];
        assert_eq!(
            &ramped[..latch],
            &dry[..latch],
            "the ramp moved before its latch"
        );
        let off = |window: Range<usize>, b: &[f64]| -> f64 {
            window.map(|i| (ramped[i] - b[i]).powi(2)).sum()
        };
        // a tenth of the way in, it has left dry but sits far nearer it
        let early = latch + samples_at(0.4, SAMPLE_RATE);
        let window = early..early + samples_at(0.01, SAMPLE_RATE);
        let (from_dry, from_wet) = (off(window.clone(), &dry), off(window, &wet));
        assert!(from_dry > 0.0, "the tilt never moved off dry");
        assert!(from_dry < from_wet, "the tilt jumped toward its target");
    }

    #[test]
    fn a_lane_plays_its_own_recipe_of_its_songs_sound() {
        for style in crate::style::STYLES {
            let sound = &style.sound;
            for (lane, want) in [
                (Lane::Sparkle, sound.sparkle),
                (Lane::Comp, sound.comp),
                (Lane::Bass, sound.bass),
                (Lane::Drums, sound.drums),
            ] {
                assert_eq!(
                    tape(style, lane, 0.0).tape.recipe,
                    want,
                    "{style:?} {lane:?}"
                );
            }
        }
    }

    #[test]
    fn a_swept_tape_plays_the_same_however_it_is_chunked() {
        let make = || {
            let mut tape = tape(&HIPHOP, Lane::Drums, 0.0);
            // segments that start and end between coefficient blocks
            let points = vec![(0, 0.0), (3001, 1.0), (7013, 1.0), (9029, 0.0)];
            tape.automation.sweep = Some(Sweep::new(points));
            tape
        };
        crate::dsp::assert_chunk_invariant(1, make, |tape, buf| tape.process(buf));
    }

    /// Taken before the tape instead, `out` moves no lane by as much as
    /// `a_voice_sounds_its_note_at_its_level` lets it.
    #[test]
    fn a_tapes_out_gain_moves_its_level_alone() {
        let sr = SAMPLE_RATE;
        let automation = Automation::new(0.0, None, wow_flutter());
        let play = |out| {
            let recipe = Recipe {
                cutoff_hz: 2000.0,
                drive: 1.0,
                gains: Gains { out, ..AS_IT_COMES },
            };
            let mut tape = Tape::new(recipe, None, false, None, sr);
            // loud enough to saturate
            let mut buf: Vec<f64> = (0..samples_at(0.1, sr))
                .map(|i| (2.0 * PI * 440.0 * i as f64 / f64::from(sr)).sin())
                .collect();
            tape.process(&mut buf, 0, &automation, false, &mut Vec::new());
            buf
        };
        for (got, unity) in play(3.0).iter().zip(play(1.0)) {
            assert!(
                (got - 3.0 * unity).abs() < 1e-9,
                "{got} for {}",
                3.0 * unity
            );
        }
    }

    #[test]
    fn a_tape_saturates_bumps_rolls_off_and_tilts() {
        let sr = SAMPLE_RATE;
        // the drums' tone, the brightest, so the roll-off is what shapes the top
        let recipe = Recipe {
            gains: AS_IT_COMES,
            ..HIPHOP.sound.drums
        };
        let play = |input: &[f32]| -> Vec<f32> {
            let automation = Automation::new(0.0, None, wow_flutter());
            let mut tape = Tape::new(recipe, None, false, None, sr);
            let mut buf: Vec<f64> = input.iter().map(|&v| f64::from(v)).collect();
            tape.process(&mut buf, 0, &automation, false, &mut Vec::new());
            buf.iter().map(|&v| v as f32).collect()
        };
        let n = samples_at(2.0, sr);
        let tau = std::f32::consts::TAU;
        let tone: Vec<f32> = (0..n)
            .map(|i| (tau * 440.0 * i as f32 / sr as f32).sin() * 0.8)
            .collect();
        let third = band_energy_share(&play(&tone), 1200.0, 1450.0);
        assert!(
            third > 0.005,
            "tanh drive must write a 3rd harmonic: {third:.4}"
        );
        let mut rng = NoiseStream::new(21);
        let noise: Vec<f32> = (0..n).map(|_| rng.norm() * 0.3).collect();
        let out = play(&noise);
        // a ratio, not a share: the tilt lifts most of the spectrum, so a
        // share's total moves too
        let lift = |hi: (f32, f32), lo: (f32, f32)| {
            let ratio =
                |b: &[f32]| band_energy_share(b, hi.0, hi.1) / band_energy_share(b, lo.0, lo.1);
            10.0 * (ratio(&out) / ratio(&noise)).log10()
        };
        // each end of the band: the whole band's lift holds with either moved in
        for end in [(60.0, 80.0), (100.0, 120.0)] {
            let bump = lift(end, (300.0, 500.0));
            assert!(
                bump > 0.6,
                "the head bump must lift {end:?} Hz: {bump:.2} dB"
            );
        }
        let top = lift((8000.0, 12000.0), (1000.0, 2000.0));
        assert!(
            top < -25.0,
            "the top must roll off past the corner: {top:.2} dB"
        );
        let tilt = lift((2000.0, 4000.0), (300.0, 500.0));
        assert!(tilt > 1.5, "the tilt must lift the top: {tilt:.2} dB");
    }

    /// A tape bends a held tone's pitch by its song's wow and flutter.
    #[test]
    fn a_held_tone_bends_by_its_tapes_wow_and_flutter() {
        // whole periods to a window, so the drive's harmonics cancel out of
        // the phase it reads
        const PERIOD: usize = 20;
        const WINDOW: usize = 20 * PERIOD;
        // opinion: a sixth of the flutter's deviation, the shallower of the two
        // a tape follows
        const WITHIN: f64 = FLUTTER_PEAK / 6.0;
        let per_frame = TAU / PERIOD as f64;
        let mut buf: Vec<f64> = (0..samples_at(4.0, SAMPLE_RATE))
            .map(|n| 0.1 * (per_frame * n as f64).sin())
            .collect();
        let mut playing = tape(&HIPHOP, Lane::Drums, 0.0);
        playing.process(&mut buf);
        // how far the tone's phase leads the input's over each window
        let phases: Vec<f64> = (buf.as_chunks::<WINDOW>().0.iter())
            .map(|window| {
                let (sin, cos) = (window.iter().enumerate()).fold((0.0, 0.0), |(s, c), (n, x)| {
                    let (sin, cos) = (per_frame * n as f64).sin_cos();
                    (s + x * sin, c + x * cos)
                });
                f64::atan2(cos, sin)
            })
            .collect();
        let rate = f64::from(SAMPLE_RATE);
        let lag = |k: usize| {
            let middle = (k * WINDOW) as f64 + WINDOW as f64 / 2.0;
            playing.automation.lag_s(middle / rate) * rate
        };
        // past the first window, where the filters are still filling
        let off: Vec<String> = (phases.windows(2).enumerate().skip(1))
            .filter_map(|(k, pair)| {
                let step = (pair[1] - pair[0] + PI).rem_euclid(TAU) - PI;
                let bend = step / (per_frame * WINDOW as f64);
                let want = (lag(k) - lag(k + 1)) / WINDOW as f64;
                ((bend - want).abs() >= WITHIN).then(|| {
                    let t = ((k + 1) * WINDOW) as f64 / rate;
                    format!("{t:.3} s: bent {bend:.5}, not {want:.5}")
                })
            })
            .collect();
        assert!(off.is_empty(), "the tape's pitch strays: {off:#?}");
    }

    /// A pad's level swells by its tone's depth once each turn of its rate: up
    /// a quarter of the way through, down three quarters.
    #[test]
    fn a_pads_tape_swells_at_its_rate_and_depth() {
        const WINDOW_S: f32 = 0.2;
        // too quiet for the drive to flatten the swell
        const PEAK: f64 = 1e-3;
        // opinion: how much of the depth it may miss by
        const WITHIN: f64 = 0.1;
        let mut off = Vec::new();
        for style in crate::style::STYLES {
            let tone = style.sound.pad;
            let at = |turns: f32| samples_at(turns / tone.swell_hz, SAMPLE_RATE);
            let mut buf: Vec<f64> = (0..at(1.0))
                .map(|n| PEAK * (TAU * 440.0 * n as f64 / f64::from(SAMPLE_RATE)).sin())
                .collect();
            tape(style, Lane::Pad, 0.0).process(&mut buf);
            let window = samples_at(WINDOW_S, SAMPLE_RATE);
            let level = |turns: f32| {
                let heard = &buf[at(turns) - window / 2..][..window];
                heard.iter().map(|x| x * x).sum::<f64>().sqrt()
            };
            let depth = f64::from(tone.swell_depth);
            for (turns, want) in [(0.25, 1.0 + depth), (0.75, 1.0 - depth)] {
                let got = level(turns) / level(0.5);
                // a silent tape reads NaN, which the bound alone doesn't fail
                if !got.is_finite() || (got - want).abs() >= WITHIN * depth {
                    off.push(format!(
                        "{style:?}, {turns} of a turn in: {got:.4}, not {want:.4}"
                    ));
                }
            }
        }
        assert!(off.is_empty(), "the pad's swell strays: {off:#?}");
    }

    #[test]
    fn the_song_clock_keeps_its_precision_past_2_24_frames() {
        // 2²⁴ frames is f32's last exact integer, under three minutes at 96 kHz
        let sr = 96_000;
        let exact = |hz: f32, n: usize| {
            (TAU * f64::from(hz) * n as f64 / f64::from(sr)).rem_euclid(TAU) as f32
        };
        let pad = HIPHOP.sound.pad;
        let Chain::Tape(tape) = Chain::new(&test_score(&HIPHOP), Lane::Pad, &[], sr) else {
            panic!("the pad plays through no tape");
        };
        // a step and a half of f32 near 1, so a phase that rounds the other
        // way still passes
        let tolerance = 1.5 * f64::from(f32::EPSILON);
        let mut off = Vec::new();
        for n in [(1 << 24) + 1, (1 << 24) + 3, (1 << 26) + 5, (1 << 27) + 7] {
            let want = f64::from(pad.swell(exact(pad.swell_hz, n)));
            let got = tape.swell(n);
            if (got - want).abs() >= tolerance {
                off.push(format!("swell at {n}: {:e} off", (got - want).abs()));
            }
        }
        assert!(off.is_empty(), "the song clock slipped: {off:#?}");
    }

    #[test]
    fn a_sweep_runs_straight_between_its_points() {
        let block = COEFF_BLOCK;
        // shutting, held, then opening from halfway through a block
        let sweep = Sweep::new(vec![
            (4 * block, 1.0),
            (12 * block, 0.25),
            (20 * block + block / 2, 0.25),
            (36 * block + block / 2, 0.75),
        ]);
        for (n, want) in [
            (0, 1.0),
            (4 * block, 1.0),
            (8 * block, 0.625),
            (9 * block - 1, 0.625),
            (12 * block, 0.25),
            (16 * block, 0.25),
            (21 * block - 1, 0.25),
            (28 * block, 0.25 + 0.5 * 7.5 / 16.0),
            (36 * block + block / 2, 0.75),
            (40 * block, 0.75),
        ] {
            assert_eq!(sweep.at(n), want, "at frame {n}");
        }
    }

    /// Opening by equal steps moves a corner by equal intervals.
    #[test]
    fn a_swept_corner_moves_evenly_in_octaves() {
        let own = 4.0 * FILTERED_HZ;
        for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let octaves = f64::from(swept(own, x) / FILTERED_HZ).log2();
            assert!((octaves - 2.0 * x).abs() < 1e-6, "{x} open: {octaves}");
        }
    }

    #[test]
    fn a_corner_under_the_sweeps_stays_where_it_is() {
        let own = FILTERED_HZ / 2.0;
        for x in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert_eq!(swept(own, x), own, "{x} open");
        }
    }

    /// The drums' presence holds from a latch to the next, so each kick takes
    /// its own step's, and one on a step's end the next step's.
    #[test]
    fn a_duck_dips_under_the_kicks_that_sounded() {
        let sr = 1000;
        // the last two overlap
        let kicks = [0, 1000, 2000, 2050];
        let mut duck = Duck::new(&kicks, sr);
        for (end, drums_present) in [(1000, true), (2000, false), (3000, true)] {
            duck.reach(end, drums_present);
        }
        let floor = gain_of_db(f64::from(SIDECHAIN_DB));
        let [attack, release] =
            [SIDECHAIN_ATTACK_S, SIDECHAIN_RELEASE_S].map(|s| samples_at(s, sr));
        for n in 0..3000 {
            let want: f64 = ([0, 2000, 2050].into_iter())
                .filter(|&kick| kick <= n)
                .map(|kick| sidechain_gain(n - kick, floor, attack, release))
                .product();
            assert_eq!(duck.gain(n), want, "at frame {n}");
        }
    }

    #[test]
    fn every_lane_stays_finite_for_ten_minutes() {
        let sr = SAMPLE_RATE;
        // finite over songs with no form proves nothing of one
        let of_each = crate::audition::STYLES
            .map(|(_, daylight)| Controls::default().with_daylight(daylight));
        let two_a_style = [of_each; 2];
        let asked = two_a_style.as_flattened();
        let seed = spanning_seed(|seed| {
            let mut queue = Queue::from(seed);
            asked.iter().map(|&c| queue.next(c)).collect::<Vec<_>>()
        });
        let mut run = Schedule::new(seed, sr);
        let mut peaks = [0.0f64; Lane::ALL.len()];
        let (mut played, mut songs) = (0, 0);
        while played < samples_at(600.0, sr) || songs < asked.len() || run.song_left() > 0 {
            if run.song_left() == 0 {
                run.start_song_at(asked[songs % asked.len()], UNITY);
                songs += 1;
            }
            let n = run.song_left().min(BLOCK);
            for ((lane, sum), peak) in Lane::ALL.iter().zip(run.play(n)).zip(&mut peaks) {
                if let Some(v) = sum.iter().find(|v| !v.is_finite()) {
                    panic!("{lane:?} plays {v} by frame {played}");
                }
                *peak = sum.iter().fold(*peak, |p, v| p.max(v.abs()));
            }
            played += n;
        }
        for (lane, peak) in Lane::ALL.iter().zip(peaks) {
            assert!(peak > 0.0, "{lane:?} was silent: finite proves nothing");
        }
    }

    #[test]
    fn a_sidechain_falls_to_its_floor_and_comes_back_whole() {
        let (floor, attack, release) = (0.5, 10, 100);
        assert_eq!(sidechain_gain(0, floor, attack, release), 1.0);
        assert_eq!(sidechain_gain(attack / 2, floor, attack, release), 0.75);
        assert_eq!(sidechain_gain(attack, floor, attack, release), floor);
        assert_eq!(
            sidechain_gain(attack + release / 2, floor, attack, release),
            0.75
        );
        assert_eq!(
            sidechain_gain(attack + release, floor, attack, release),
            1.0
        );
        assert_eq!(sidechain_gain(0, floor, 0, release), floor);
    }

    /// The lead sounds over the pad it sings over, the kick holds the drums'
    /// low end, and the bass owns the sub.
    #[test]
    fn a_songs_lanes_keep_to_their_registers() {
        for score in crate::style::STYLES.map(test_score) {
            let style = score.style;
            let phrase = samples_at(score.phrase_secs(), SAMPLE_RATE);
            let stem = |lane| lane_alone(&score, lane, phrase);
            let [pad, lead] = [Lane::Pad, Lane::Sparkle].map(|lane| centroid_hz(&stem(lane)));
            assert!(
                lead > 1.5 * pad,
                "{style:?}: the lead at {lead:.0} Hz, over a pad at {pad:.0}"
            );
            let share = |stem: &[f32], lo, hi| band_energy_share(stem, lo, hi);
            let drums = stem(Lane::Drums);
            let (low, mid) = (share(&drums, 62.5, 125.0), share(&drums, 125.0, 250.0));
            assert!(
                low > 0.2 && low > mid * 0.8,
                "{style:?}: the drums lost the kick's floor ({low:.3}/{mid:.3})"
            );
            let bass = stem(Lane::Bass);
            let sub = share(&bass, 31.0, 125.0);
            assert!(
                sub > 0.35 && sub > share(&bass, 250.0, 1000.0),
                "{style:?}: the bass must own the sub ({sub:.3})"
            );
        }
    }

    /// The tape adds little to the bass's own 3rd harmonic, so its lane
    /// sounds what its voice is fitted to: the shared drive's tanh wrote a 3rd
    /// of its own over it.
    #[test]
    fn the_bass_lanes_tape_adds_little_third() {
        const A1: u8 = 33;
        const DUR_S: f32 = 2.0;
        let mut score = test_score(&HIPHOP);
        score.bass = vec![Note {
            at: 0.0,
            midi: A1,
            vel: 0.8,
            dur: DUR_S,
        }];
        let (voice, _) =
            part(&score, Lane::Bass, Chair::First).note(0, &mut NoiseStream::new(0), SAMPLE_RATE);
        let lane = lane_alone(&score, Lane::Bass, voice.len());
        let f = crate::synth::midi_freq(f32::from(A1));
        let third_db = |buf: &[f32]| {
            let at = |hz: f32| band_energy_share(buf, hz * 0.95, hz * 1.05);
            10.0 * (at(3.0 * f) / at(f)).log10()
        };
        let added = third_db(&lane) - third_db(&voice);
        // 3 dB, twice its power, is a harmonic the tape writes (opinion)
        assert!(added < 3.0, "the tape adds {added:.1} dB of 3rd harmonic");
    }

    /// A lane's level is given ([`Gains`]), never read off what it plays: with
    /// every note from halfway through its first phrase on struck twice at once,
    /// it sounds up to there as it did.
    #[test]
    fn a_lane_plays_a_note_as_loud_whatever_else_it_plays() {
        fn double<T: Clone>(events: &mut Vec<T>, late: impl Fn(&T) -> bool) {
            let twice: Vec<T> = events.iter().filter(|e| late(e)).cloned().collect();
            events.extend(twice);
        }
        for style in crate::style::STYLES {
            let score = test_score(style);
            let late_s = score.phrase_secs() / 2.0;
            for lane in Lane::ALL {
                let mut doubled = score.clone();
                match lane {
                    Lane::Sparkle => double(&mut doubled.sparkle, |n| n.at >= late_s),
                    Lane::Comp => double(&mut doubled.comps[0].notes, |n| n.at >= late_s),
                    Lane::Bass => double(&mut doubled.bass, |n| n.at >= late_s),
                    Lane::Drums => double(&mut doubled.drums, |h| h.at >= late_s),
                    Lane::Pad => double(&mut doubled.chords, |c| c.at >= late_s),
                    // the crackle plays no note to strike twice
                    Lane::Texture => continue,
                }
                let frames = samples_at(score.secs(), SAMPLE_RATE);
                let [once, twice] = [&score, &doubled].map(|s| lane_alone(s, lane, frames));
                let clear = samples_at(late_s, SAMPLE_RATE);
                assert!(
                    once[..clear].iter().any(|&v| v != 0.0) && once[..clear] == twice[..clear],
                    "{style:?}'s {lane:?} is silent, or moved by what it plays later"
                );
                // power, for the tape holds the drums' peaks down
                let power = |b: &[f32]| b.iter().map(|v| v * v).sum::<f32>();
                assert!(
                    power(&twice[clear..]) > 1.5 * power(&once[clear..]),
                    "{style:?}'s {lane:?} plays its later notes no louder struck twice"
                );
            }
        }
    }

    /// How loud each voice sounds one note through its lane's chain: what a mix
    /// is balanced on, so a voice retuned at its lane's old gains moves the
    /// mix, and a part rewritten doesn't. A row holds its own voice alone: over
    /// the 400 ms it is read, two voices rank otherwise than a model of the ear
    /// ranks them (#242 holds both readings).
    #[test]
    fn a_voice_sounds_its_note_at_its_level() {
        use crate::audition::loudest_lufs;
        use crate::compose::{Comp, Instrument};
        use crate::style::SLEEP;
        use crate::synth::AUDIBLE_STEP_DB;
        // each lane's note, amid those its songs play
        let note = |midi, vel, dur| Note {
            at: 0.0,
            midi,
            vel,
            dur,
        };
        let comp = note(60, 0.5, 1.0);
        // past every note's end
        let frames = samples_at(6.0, SAMPLE_RATE);
        let song = |style| Score {
            // the pad's level moves with how long it holds a chord
            chords: vec![HeldChord {
                at: 0.0,
                dur: 3.0,
                notes: vec![60, 64, 67, 71],
            }],
            sparkle: vec![note(72, 0.35, 2.0)],
            bass: vec![note(33, 0.65, 0.5)],
            kit: Kit::UNIT,
            ..test_score(style)
        };
        type Row = (Lane, Option<Instrument>, f64);
        let hiphop: &[Row] = &[
            (Lane::Pad, None, -8.6),
            (Lane::Drums, None, -6.2),
            (Lane::Bass, None, -10.2),
            (Lane::Sparkle, Some(Instrument::Pluck), -14.3),
            (Lane::Sparkle, Some(Instrument::Kalimba), -14.1),
            (Lane::Sparkle, Some(Instrument::EpVel), -14.1),
            (Lane::Comp, Some(Instrument::EpVel), -14.7),
            (Lane::Comp, Some(Instrument::Guitar), -17.9),
            (Lane::Comp, Some(Instrument::Piano), -17.9),
            (Lane::Comp, Some(Instrument::Nylon), -14.6),
        ];
        let sleep: &[Row] = &[
            (Lane::Pad, None, -11.2),
            (Lane::Drums, None, -7.3),
            (Lane::Bass, None, -10.2),
            (Lane::Sparkle, Some(Instrument::Vibraphone), -16.2),
            (Lane::Sparkle, Some(Instrument::EpVel), -15.9),
            (Lane::Comp, Some(Instrument::EpVel), -17.7),
            (Lane::Comp, Some(Instrument::Nylon), -17.6),
        ];
        let mut off = Vec::new();
        for (style, rows) in [(&HIPHOP, hiphop), (&SLEEP, sleep)] {
            let song = song(style);
            let kick = Score {
                drums: vec![Hit {
                    at: 0.0,
                    kind: DrumKind::Kick,
                    gain: 1.0,
                }],
                ..song.clone()
            };
            let mut strikes = vec![
                (Lane::Pad, None, song.clone()),
                (Lane::Bass, None, song.clone()),
                (Lane::Drums, None, kick),
            ];
            for &lead_instrument in style.playing.lead.instruments {
                let score = Score {
                    lead_instrument,
                    ..song.clone()
                };
                strikes.push((Lane::Sparkle, Some(lead_instrument), score));
            }
            for instrument in style.playing.comp.iter().map(|comp| comp.instrument) {
                let mut score = song.clone();
                score.comps[Chair::First as usize] = Comp {
                    instrument,
                    notes: vec![comp],
                };
                strikes.push((Lane::Comp, Some(instrument), score));
            }
            for (lane, instrument, score) in strikes {
                let got = loudest_lufs(&lane_alone(&score, lane, frames));
                let row = rows.iter().find(|&&(l, i, _)| (l, i) == (lane, instrument));
                if row.is_none_or(|&(.., want)| (got - want).abs() > AUDIBLE_STEP_DB) {
                    let instrument = instrument
                        .map_or("None".to_owned(), |i| format!("Some(Instrument::{i:?})"));
                    off.push(format!(
                        "{style:?}: (Lane::{lane:?}, {instrument}, {got:.1}), for {row:?}"
                    ));
                }
            }
        }
        assert!(
            off.is_empty(),
            "voices off their level, or without a row: if you meant that, set the rows these lines give: {off:#?}"
        );
    }

    /// A clap is as loud as the snare it stands in for and a shaker as a closed
    /// hat, so that a gain says one loudness whichever is struck at it.
    #[test]
    fn a_clap_is_as_loud_as_a_snare_and_a_shaker_as_a_hat() {
        use crate::audition::mono_lufs;
        use crate::synth::AUDIBLE_STEP_DB;
        // enough that a hit's draws average out, each past the last one's end
        const HITS: usize = 32;
        const APART_S: f32 = 0.5;
        let lufs = |kind| {
            let song = test_score(&HIPHOP);
            let gain = HIPHOP.playing.drums.snare_gain;
            let drums = (0..HITS).map(|i| Hit {
                at: i as f32 * APART_S,
                kind,
                gain,
            });
            let score = Score {
                drums: drums.collect(),
                kit: Kit::UNIT,
                ..song
            };
            let frames = samples_at(HITS as f32 * APART_S, SAMPLE_RATE);
            mono_lufs(&lane_alone(&score, Lane::Drums, frames))
        };
        let over = [
            (DrumKind::Clap, DrumKind::Snare),
            (DrumKind::Shaker, DrumKind::Hat),
        ]
        .map(|(kind, like)| (kind, lufs(kind) - lufs(like)));
        assert!(
            over.iter().all(|(_, db)| db.abs() < AUDIBLE_STEP_DB),
            "dB over the one it stands in for: {over:.1?}"
        );
    }

    /// A style strikes its lead's line at one velocity on every instrument that
    /// can play it (its [`LeadStyle`](crate::compose::LeadStyle)), so each has to
    /// sound it as loud, or how far a song's lead stands from its band turns on
    /// what plays it. Read over a line, in LUFS, as the voices' levels were set.
    #[test]
    fn a_styles_leads_sound_a_line_as_loud() {
        use crate::audition::mono_lufs;
        use crate::style::STYLES;
        use crate::synth::AUDIBLE_STEP_DB;
        let mut apart = Vec::new();
        for style in STYLES {
            let song = test_score(style);
            let frames = samples_at(song.secs(), SAMPLE_RATE);
            let mut leads: Vec<_> = (style.playing.lead.instruments.iter())
                .map(|&lead_instrument| {
                    let on = Score {
                        lead_instrument,
                        ..song.clone()
                    };
                    let lane = lane_alone(&on, Lane::Sparkle, frames);
                    (mono_lufs(&lane), lead_instrument)
                })
                .collect();
            leads.sort_by(|a, b| a.0.total_cmp(&b.0));
            if leads[leads.len() - 1].0 - leads[0].0 > AUDIBLE_STEP_DB {
                apart.push(format!("{style:?}: {leads:.1?}"));
            }
        }
        assert!(
            apart.is_empty(),
            "a lead's instruments apart on one line: set a new one's level constant in \
             `synth::voices` until it reads as the others do, in LUFS: {apart:#?}"
        );
    }

    /// The texture holds the crackle alone, so between two pops it plays
    /// nothing: the owner had a hum, then a hiss, taken out from under the
    /// music (LOFI-BIBLE.md §3, Texture).
    #[test]
    fn the_texture_is_silent_between_its_pops() {
        let sr = SAMPLE_RATE;
        let mut heard = Vec::new();
        for style in crate::style::STYLES {
            let score = test_score(style);
            let frames = samples_at(score.secs(), sr);
            let texture = lane_alone(&score, Lane::Texture, frames);
            assert!(texture.iter().any(|&v| v != 0.0), "{style:?}: no pop");
            // pops fill a small share of a lane, so the median window holds none
            let windows = texture.chunks_exact(samples_at(0.01, sr));
            let peak = |w: &[f32]| f64::from(w.iter().fold(0.0f32, |m, v| m.max(v.abs())));
            let peak = crate::audition::median(windows.map(peak).collect());
            if peak > 0.0 {
                heard.push(format!("{style:?}: {peak:.1e}"));
            }
        }
        assert!(
            heard.is_empty(),
            "between its pops the texture plays {heard:?}"
        );
    }
}
