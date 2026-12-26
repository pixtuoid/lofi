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

/// How long a lane takes to dip under a kick, which keeps a held chord from
/// clicking.
pub(super) const SIDECHAIN_ATTACK_S: f32 = 0.01;
/// How long it takes to come back, as the stems of hiphop's playlist do
/// (LOFI-BIBLE.md §2, measured in the PR that set it, #63).
const SIDECHAIN_RELEASE_S: f32 = 0.19;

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
    /// in its lane's recipe, dipping under each onset in `kicks` as far as its
    /// style says.
    pub(crate) fn new(score: &Score, lane: Lane, kicks: &[usize], sr: u32) -> Self {
        // a chain reads its lane's recipe, which no chair moves
        let part = part(score, lane, Chair::First);
        let moved = Moved {
            rain: rain::darkens(lane),
            filter: score.style.sound.filtered.contains(&lane),
        };
        let duck_db = score.style.sound.duck_db.of(lane);
        let duck = duck_db.map(|db| Duck::new(kicks, db, sr));
        let tape = |recipe, pad| Self::Tape(Box::new(Tape::new(recipe, pad, moved, duck, sr)));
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
        matches!(self, Self::Tape(tape) if tape.moved.rain)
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
    /// `automation`, whose [`lags`](Automation::lags) over them are `lags`,
    /// working in `work`; a lane that ducks does so under the kicks in them if
    /// `drums_present`.
    pub(crate) fn process(
        &mut self,
        buf: &mut [f64],
        from: usize,
        automation: &Automation,
        lags: &[f64],
        drums_present: bool,
        work: &mut Vec<f64>,
    ) {
        match self {
            Self::Tape(tape) => tape.process(buf, from, automation, lags, drums_present, work),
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
/// moves: the sweep of the form's filter, read once per coefficient block, and
/// the rain the tilts darken by and the wow and flutter of the one tape the song
/// is on, read on every frame.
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

    /// How many frames behind the song the tape's head reads on each of the `n`
    /// from `from`, into `lags`, once for every lane on the tape.
    pub(super) fn lags(&self, from: usize, n: usize, sr: u32, lags: &mut Vec<f64>) {
        let rate = f64::from(sr);
        let lag_s = |t| WowFlutter::REACH_S - self.wow_flutter.lead_s(t);
        lags.clear();
        lags.extend((from..from + n).map(|n| lag_s(n as f64 / rate) * rate));
    }

    /// The rain, on every frame.
    pub(crate) fn rain(&self) -> &Ramp {
        &self.rain
    }
}

/// A song's filter over the lanes its style's `filtered` names: the corner it
/// stands at, at breakpoints in song frames, straight in octaves between two,
/// and held before the first and past the last. Read once per coefficient block.
#[derive(Clone, Debug)]
pub(crate) struct Sweep(Vec<Point>);

/// A sweep's breakpoint: `(frame in the song, corner in hertz)`, with no corner
/// where the filter stands open.
type Point = (usize, Option<f32>);

impl Sweep {
    /// The sweep through `points`, in frame order.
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

    /// The corner a lane whose own is `own` plays frame `n` at: the lower of its
    /// own, where an open filter stands for it, and the filter's, as FMOD
    /// combines a cutoff automated twice ("The lowest curve value is used",
    /// <https://fmod.com/docs/2.03/studio/advanced-topics.html#automation-curve-combination>).
    /// The filter's is its segment's at the start of `n`'s coefficient block or
    /// of the segment, whichever is later, so a breakpoint's is exact from its
    /// frame on.
    fn corner(&self, own: f32, n: usize) -> f32 {
        let filters = match self.around(n) {
            (None, None) => own,
            (None, Some((_, hz))) | (Some((_, hz)), None) => hz.unwrap_or(own),
            (Some((a, from)), Some((b, to))) => {
                let m = block_of(n).max(a);
                let t = (m - a) as f64 / (b - a) as f64;
                between(from.unwrap_or(own), to.unwrap_or(own), t)
            }
        };
        filters.min(own)
    }

    /// The frame after `n` from which [`corner`](Self::corner) may differ, or
    /// `None` once it holds.
    fn next_change(&self, n: usize) -> Option<usize> {
        match self.around(n) {
            (_, None) => None,
            (None, Some((b, _))) => Some(b),
            (Some((_, from)), Some((b, to))) if from == to => Some(b),
            (Some(_), Some((b, _))) => Some(next_block(n, b)),
        }
    }
}

/// The corner `t` of the way from `from` to `to`, short of it, in octaves. A
/// corner that doesn't move returns without a `powf`, whose precision "is
/// non-deterministic"
/// (<https://doc.rust-lang.org/std/primitive.f64.html#method.powf>).
fn between(from: f32, to: f32, t: f64) -> f32 {
    if from == to || t <= 0.0 {
        from
    } else {
        (f64::from(from).powf(1.0 - t) * f64::from(to).powf(t)) as f32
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

/// Which of its song's automation moves a tape.
#[derive(Clone, Copy, Debug)]
struct Moved {
    /// Whether the rain darkens its tilt.
    rain: bool,
    /// Whether the filter shuts its tone.
    filter: bool,
}

/// A musical lane's chain: its own low-pass, then the tape's drive, head bump
/// and rolloff, then the tilt.
#[derive(Debug)]
pub(crate) struct Tape {
    tone: Lowpass,
    /// Its tone's own corner, its drive and its gains.
    recipe: Recipe,
    moved: Moved,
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
        moved: Moved,
        duck: Option<Duck>,
        sr: u32,
    ) -> Self {
        Self {
            tone: butter_lowpass(recipe.cutoff_hz, ORDER, sr),
            recipe,
            tuned: recipe.cutoff_hz,
            moved,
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
    /// `lags` behind, its head bump's band in `band`, and under its sidechain if
    /// `drums_present`.
    fn process(
        &mut self,
        buf: &mut [f64],
        from: usize,
        automation: &Automation,
        lags: &[f64],
        drums_present: bool,
        band: &mut Vec<f64>,
    ) {
        let Recipe {
            cutoff_hz,
            drive,
            gains: Gains { into_tape, out },
        } = self.recipe;
        let len = buf.len();
        let sweep = automation.sweep.as_ref().filter(|_| self.moved.filter);
        for (range, n) in pieces(sweep, from, len) {
            let corner = sweep.map_or(cutoff_hz, |sweep| sweep.corner(cutoff_hz, n));
            if corner != self.tuned {
                self.tone.retune(corner, self.sr);
                self.tuned = corner;
            }
            self.tone.process(&mut buf[range]);
        }
        for (n, x) in (from..).zip(buf.iter_mut()) {
            *x *= self.swell(n) * into_tape;
        }
        self.warp.process(buf, lags);
        saturate(buf, f64::from(drive));
        band.clear();
        band.extend_from_slice(buf);
        self.bump.process(band);
        for (x, b) in buf.iter_mut().zip(band.iter()) {
            *x += f64::from(HEAD_BUMP_MIX) * b;
        }
        self.rolloff.process(buf);
        let rain = automation.rain();
        match self.moved.rain {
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
    /// A dip of `db`, a depth, under each onset in `kicks`.
    pub(crate) fn new(kicks: &[usize], db: f32, sr: u32) -> Self {
        debug_assert!(db >= 0.0, "a duck of {db} dB would lift its lane");
        Self {
            kicks: kicks.iter().map(|&kick| (kick, false)).collect(),
            reached: 0,
            ducking: 0,
            floor: gain_of_db(f64::from(-db)),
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
    use crate::compose::song::tests::test_score;
    use crate::compose::{DrumKind, HeldChord, Hit, Kit, Note};
    use crate::dsp::{NoiseStream, SAMPLE_RATE, band_energy_share, centroid_hz};
    use crate::stream::schedule::lane_alone;
    use crate::style::{HIPHOP, Style, UNEVEN_LANES};
    use crate::synth::{FLUTTER_PEAK, Sound};

    /// A tape neither the rain nor the filter moves.
    const UNMOVED: Moved = Moved {
        rain: false,
        filter: false,
    };

    /// A tape played at the level it is given.
    const AS_IT_COMES: Gains = Gains {
        into_tape: 1.0,
        out: 1.0,
    };

    /// A tape's wow and flutter, for a chain outside a song.
    fn wow_flutter() -> WowFlutter {
        WowFlutter::new(&mut NoiseStream::new(1))
    }

    /// `automation`'s lags over the song's first `n` frames.
    fn lags(automation: &Automation, n: usize) -> Vec<f64> {
        let mut lags = Vec::new();
        automation.lags(0, n, SAMPLE_RATE, &mut lags);
        lags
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
        for &style in Style::ALL {
            let mut drums = vec![0.0; onset + kick.len()];
            for (slot, &s) in drums[onset..].iter_mut().zip(&kick) {
                *slot = f64::from(s * gain);
            }
            let automation = Automation::new(0.0, None, wow_flutter());
            let lags = lags(&automation, drums.len());
            let mut chain = Chain::new(&test_score(style), Lane::Drums, &[], sr);
            chain.process(&mut drums, 0, &automation, &lags, true, &mut Vec::new());
            // from rest, a causal chain is exactly silent until the tape's
            // head reads between the last silent frame and the kick's first
            let heard = (onset..drums.len())
                .find(|&n| n as f64 - lags[n] > onset as f64 - 1.0)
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
        lags: Vec<f64>,
        work: Vec<f64>,
    }

    impl Playing {
        fn process(&mut self, buf: &mut [f64]) {
            let Self {
                tape,
                automation,
                at,
                lags,
                work,
            } = self;
            automation.lags(*at, buf.len(), SAMPLE_RATE, lags);
            tape.process(buf, *at, automation, lags, false, work);
            *at += buf.len();
        }
    }

    /// `lane`'s tape in a `style` song under `rain`.
    fn tape(style: &'static Style, lane: Lane, rain: f32) -> Playing {
        match Chain::new(&test_score(style), lane, &[], SAMPLE_RATE) {
            Chain::Tape(tape) => Playing {
                tape: *tape,
                automation: Automation::new(rain, None, wow_flutter()),
                at: 0,
                lags: Vec::new(),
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
        for &style in Style::ALL {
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
            let points = vec![
                (0, Some(800.0)),
                (3001, None),
                (7013, None),
                (9029, Some(500.0)),
            ];
            tape.automation.sweep = Some(Sweep::new(points));
            tape
        };
        crate::dsp::assert_chunk_invariant(1, make, |tape, buf| tape.process(buf));
    }

    #[test]
    fn a_shut_filter_dulls_only_the_lanes_its_style_names() {
        static PAD_ALONE: Style = Style {
            draft: None,
            sound: Sound {
                filtered: &[Lane::Pad],
                ..HIPHOP.sound
            },
            ..HIPHOP
        };
        for &lane in HIPHOP.sound.filtered {
            let play = |corner_hz: Option<f32>| {
                let mut tape = tape(&PAD_ALONE, lane, 0.0);
                tape.automation.sweep = Some(Sweep::new(vec![(0, corner_hz)]));
                let mut rng = NoiseStream::new(6);
                let n = samples_at(0.1, SAMPLE_RATE);
                let mut buf: Vec<f64> = (0..n).map(|_| f64::from(rng.norm())).collect();
                tape.process(&mut buf);
                buf
            };
            let dulled = play(Some(300.0)) != play(None);
            assert_eq!(dulled, lane == Lane::Pad, "{lane:?}");
        }
    }

    /// Taken before the tape instead, `out` moves most lanes by less than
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
            let mut tape = Tape::new(recipe, None, UNMOVED, None, sr);
            // loud enough to saturate
            let mut buf: Vec<f64> = (0..samples_at(0.1, sr))
                .map(|i| (2.0 * PI * 440.0 * i as f64 / f64::from(sr)).sin())
                .collect();
            let lags = lags(&automation, buf.len());
            tape.process(&mut buf, 0, &automation, &lags, false, &mut Vec::new());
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
            let mut tape = Tape::new(recipe, None, UNMOVED, None, sr);
            let mut buf: Vec<f64> = input.iter().map(|&v| f64::from(v)).collect();
            let lags = lags(&automation, buf.len());
            tape.process(&mut buf, 0, &automation, &lags, false, &mut Vec::new());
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
        let lags = lags(&playing.automation, buf.len());
        let lag = |k: usize| lags[k * WINDOW + WINDOW / 2];
        // past the first window, where the filters are still filling
        let off: Vec<String> = (phases.windows(2).enumerate().skip(1))
            .filter_map(|(k, pair)| {
                let step = (pair[1] - pair[0] + PI).rem_euclid(TAU) - PI;
                let bend = step / (per_frame * WINDOW as f64);
                let want = (lag(k) - lag(k + 1)) / WINDOW as f64;
                ((bend - want).abs() >= WITHIN).then(|| {
                    let t = ((k + 1) * WINDOW) as f64 / f64::from(SAMPLE_RATE);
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
        for &style in Style::ALL {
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
    fn a_sweep_runs_straight_in_octaves_between_its_points() {
        let block = COEFF_BLOCK;
        // shutting two octaves from open, held, then opening one of them from
        // halfway through a block
        let own = 3200.0;
        let shut = Some(own / 4.0);
        let sweep = Sweep::new(vec![
            (4 * block, None),
            (12 * block, shut),
            (20 * block + block / 2, shut),
            (36 * block + block / 2, Some(own / 2.0)),
        ]);
        for (n, down) in [
            (0, 0.0),
            (4 * block, 0.0),
            (8 * block, 1.0),
            (9 * block - 1, 1.0),
            (12 * block, 2.0),
            (16 * block, 2.0),
            (21 * block - 1, 2.0),
            (28 * block, 2.0 - 7.5 / 16.0),
            (36 * block + block / 2, 1.0),
            (40 * block, 1.0),
        ] {
            let got = f64::from(own / sweep.corner(own, n)).log2();
            assert!(
                (got - down).abs() < 1e-6,
                "at frame {n}: {got} octaves down"
            );
        }
    }

    #[test]
    fn a_sweep_holds_before_its_first_point_and_past_its_last() {
        let sweep = Sweep::new(vec![(100, Some(500.0)), (200, Some(1000.0))]);
        assert_eq!([0, 99, 100].map(|n| sweep.corner(3200.0, n)), [500.0; 3]);
        assert_eq!([200, 9999].map(|n| sweep.corner(3200.0, n)), [1000.0; 2]);
    }

    /// A lane under the filter's corner has nothing to shut, at a breakpoint or
    /// on the way between two.
    #[test]
    fn a_lane_plays_no_higher_than_its_own_corner() {
        let sweep = Sweep::new(vec![(0, Some(900.0)), (4 * COEFF_BLOCK, None)]);
        for n in 0..5 {
            assert_eq!(sweep.corner(700.0, n * COEFF_BLOCK), 700.0);
        }
    }

    /// A lane whose own corner the filter passes follows the filter up to it, as
    /// a brighter lane does, not a slower line of its own.
    #[test]
    fn a_lane_follows_the_filter_until_it_passes_the_lanes_own_corner() {
        let sweep = Sweep::new(vec![(0, Some(400.0)), (4 * COEFF_BLOCK, Some(1600.0))]);
        let at = |n: usize| sweep.corner(900.0, n * COEFF_BLOCK);
        assert_eq!([0, 3, 4].map(at), [400.0, 900.0, 900.0]);
        assert!((at(2) - 800.0).abs() < 1e-3, "{} halfway", at(2));
    }

    /// The drums' presence holds from a latch to the next, so each kick takes
    /// its own step's, and one on a step's end the next step's.
    #[test]
    fn a_duck_dips_under_the_kicks_that_sounded() {
        const DEEP_DB: f32 = 13.0;
        let sr = 1000;
        // the last two overlap
        let kicks = [0, 1000, 2000, 2050];
        let mut duck = Duck::new(&kicks, DEEP_DB, sr);
        for (end, drums_present) in [(1000, true), (2000, false), (3000, true)] {
            duck.reach(end, drums_present);
        }
        let floor = gain_of_db(f64::from(-DEEP_DB));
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

    /// Each lane's level at a kick's bottom is its level with no kick, down by
    /// what its style's record says.
    #[test]
    fn a_lane_dips_as_far_as_its_record_says() {
        let sr = SAMPLE_RATE;
        let kick = 1000;
        let bottom = kick + samples_at(SIDECHAIN_ATTACK_S, sr);
        let score = test_score(&UNEVEN_LANES);
        let play = |lane, kicks: &[usize]| {
            let automation = Automation::new(0.0, None, wow_flutter());
            let mut chain = Chain::new(&score, lane, kicks, sr);
            let mut rng = NoiseStream::new(3);
            let mut buf: Vec<f64> = (0..=bottom).map(|_| f64::from(rng.norm())).collect();
            let lags = lags(&automation, buf.len());
            chain.process(&mut buf, 0, &automation, &lags, true, &mut Vec::new());
            buf[bottom]
        };
        let ducks = UNEVEN_LANES.sound.duck_db;
        for (lane, duck_db) in [
            (Lane::Pad, ducks.melodic),
            (Lane::Sparkle, ducks.melodic),
            (Lane::Comp, ducks.melodic),
            (Lane::Bass, ducks.bass),
            (Lane::Drums, 0.0),
            (Lane::Texture, 0.0),
        ] {
            let want = play(lane, &[]) * gain_of_db(f64::from(-duck_db));
            assert_eq!(play(lane, &[kick]), want, "{lane:?}");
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
        for score in Style::ALL.iter().map(|&style| test_score(style)) {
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
        for &style in Style::ALL {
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
            (Lane::Sparkle, Some(Instrument::Archtop), -16.2),
            (Lane::Comp, Some(Instrument::EpVel), -17.7),
            (Lane::Comp, Some(Instrument::Nylon), -17.6),
        ];
        let bossa: &[Row] = &[
            (Lane::Pad, None, -8.6),
            (Lane::Drums, None, -6.5),
            (Lane::Bass, None, -10.6),
            (Lane::Sparkle, Some(Instrument::Saxophone), -13.7),
            (Lane::Sparkle, Some(Instrument::Vibraphone), -12.6),
            (Lane::Sparkle, Some(Instrument::EpVel), -11.8),
            (Lane::Comp, Some(Instrument::Nylon), -15.1),
            (Lane::Comp, Some(Instrument::Piano), -18.4),
        ];
        let jazz: &[Row] = &[
            (Lane::Pad, None, -8.6),
            (Lane::Drums, None, -8.1),
            (Lane::Bass, None, -12.5),
            (Lane::Sparkle, Some(Instrument::Saxophone), -15.5),
            (Lane::Sparkle, Some(Instrument::Piano), -13.2),
            (Lane::Comp, Some(Instrument::Piano), -16.3),
            (Lane::Comp, Some(Instrument::Guitar), -16.3),
        ];
        // in `Style::ALL`'s order
        let rows: [&[Row]; Style::ALL.len()] = [hiphop, sleep, bossa, jazz];
        let mut off = Vec::new();
        for (&style, rows) in Style::ALL.iter().zip(rows) {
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

    /// A clap and a cross-stick are as loud as the snare they stand in for and
    /// a shaker as a closed hat, so that a gain says one loudness whichever is
    /// struck at it.
    #[test]
    fn a_drum_is_as_loud_as_the_one_it_stands_in_for() {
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
            (DrumKind::CrossStick, DrumKind::Snare),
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
        use crate::compose::song::tests::song_on;
        use crate::synth::AUDIBLE_STEP_DB;
        let mut apart = Vec::new();
        for &style in Style::ALL {
            let instruments = style.playing.lead.instruments;
            for (instrument, _) in style.sound.lead_gains_db {
                assert!(
                    instruments.contains(instrument),
                    "{style:?}'s `lead_gains_db` names {instrument:?}, which leads none of its songs"
                );
            }
            let mut leads: Vec<_> = (instruments.iter())
                .map(|&lead| {
                    // struck on each: a blown lead's next note ends the one before
                    let song = song_on(style, lead).strike(0);
                    let frames = samples_at(song.secs(), SAMPLE_RATE);
                    (mono_lufs(&lane_alone(&song, Lane::Sparkle, frames)), lead)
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
             `synth::voices` if no other style plays it, else its gain in this style's \
             `lead_gains_db`, until it reads as the others do, in LUFS: {apart:#?}"
        );
    }

    /// The texture holds the crackle alone, so between two pops it plays
    /// nothing: the owner had a hum, then a hiss, taken out from under the
    /// music (LOFI-BIBLE.md §3, Texture).
    #[test]
    fn the_texture_is_silent_between_its_pops() {
        let sr = SAMPLE_RATE;
        let mut heard = Vec::new();
        for &style in Style::ALL {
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
