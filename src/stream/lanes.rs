//! Each lane's chain for one song: the whole-lane recipe (`synth`'s lane
//! recipes, `lofi_post`, `master` and `brighten`) over causal filters. A
//! song's chains start at rest on its first frame, so how it sounds never
//! depends on the songs before it.

use std::f64::consts::{FRAC_PI_2, TAU};
use std::ops::Range;

use super::BLOCK;
use super::delay::DelayLine;
use super::hiss::Hiss;
use super::onepole::Tilt;
use super::rain;
use super::ramp::{Ramp, Shape};
use crate::Controls;
use crate::compose::{Chair, Lane, Score};
use crate::dsp::biquad::{Cascade, Lowpass, butter_lowpass, cookbook_bandpass};
use crate::dsp::{NoiseStream, gain_of_db};
use crate::style::{HIPHOP, SLEEP, Style};
use crate::synth::{
    DRIVE, DUCK_DB, DUCK_RELEASE_S, Gains, HEAD_BUMP_HZ, HEAD_BUMP_MIX, HISS_HZ, HISS_LEVEL,
    PadTone, Part, ROLLOFF_HZ, SIDECHAIN_ATTACK_S, SIDECHAIN_DB, SIDECHAIN_RELEASE_S, TEXTURE_GAIN,
    TILT_HZ, TILT_LIFT, WARPS, part, samples_at, sidechain_gain, sidechained,
};

/// The order of each slope that stands in for a whole-lane brickwall.
const ORDER: usize = 4;

/// How often, in frames from the song's first, a grading lane recomputes its
/// tone's coefficients and its drive: each step moves the corner a small
/// fraction of an octave. Opinion.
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

/// How long a song's texture bed crossfades into the next song's, so its
/// hiss doesn't cut off mid-wave, a click at every seam. The length is
/// opinion: no measurement or LISTEN set it.
const BED_CROSSFADE_S: f32 = 0.03;

/// One lane's chain for one song, from the song's first frame.
#[derive(Debug)]
pub(crate) enum Chain {
    Tape(Tape),
    Room(Room),
}

impl Chain {
    /// `lane`'s chain in a song of `score`'s `len` frames long at `sr`,
    /// picked by its [`part`] as `render_lane` picks its whole-lane core, at
    /// the gains its part names, the texture's room at [`TEXTURE_GAIN`],
    /// playing under `automation` from its first frame; the sidechained lanes
    /// and a breathing texture duck under each onset in `kicks`, and the
    /// texture's room forks its side's noise from `noise`.
    pub(crate) fn new(
        score: &Score,
        lane: Lane,
        len: usize,
        kicks: &[usize],
        automation: &Automation,
        noise: &mut NoiseStream,
        sr: u32,
    ) -> Self {
        // a chain reads its lane's recipe, which no chair moves
        let part = part(score, lane, Chair::First);
        let darkens = rain::darkens(lane);
        let duck = sidechained(lane).then(|| {
            Duck::new(
                kicks,
                SIDECHAIN_DB,
                SIDECHAIN_ATTACK_S,
                SIDECHAIN_RELEASE_S,
                sr,
            )
        });
        let tape = |own, pad, gains, duck| {
            Self::Tape(Tape::new(own, pad, darkens, gains, duck, automation, sr))
        };
        match part {
            Part::Chords { sound, .. } => {
                let pad = sound.pad;
                let own = Tone::Fixed {
                    corner_hz: pad.cutoff_hz,
                    drive: f64::from(DRIVE),
                };
                tape(own, Some(pad), pad.gains, duck)
            }
            Part::Notes { recipe, sound, .. } | Part::Hits { recipe, sound, .. } => {
                let [night, day] = Grade::ENDS.map(|style| recipe(&style.sound));
                tape(
                    Tone::Graded(Grade::new(
                        [night.cutoff_hz, day.cutoff_hz],
                        [night.drive, day.drive],
                    )),
                    None,
                    recipe(sound).gains,
                    duck,
                )
            }
            Part::Bed { .. } => {
                let kicks = if part.ducks().is_empty() { &[] } else { kicks };
                Self::Room(Room::new(len, kicks, noise.fork(), sr))
            }
        }
    }

    /// Whether the lane's colour grades with the daylight.
    #[cfg(test)]
    pub(crate) fn grades(&self) -> bool {
        matches!(
            self,
            Self::Tape(Tape {
                own: Tone::Graded(_),
                ..
            })
        )
    }

    /// Whether rain darkens the lane's tilt.
    #[cfg(test)]
    pub(crate) fn darkens(&self) -> bool {
        matches!(self, Self::Tape(Tape { darkens: true, .. }))
    }

    /// The corner the lane's tone is tuned to, if it has one.
    #[cfg(test)]
    pub(crate) fn tuned_hz(&self) -> Option<f32> {
        match self {
            Self::Tape(tape) => Some(tape.tuned),
            Self::Room(_) => None,
        }
    }

    /// Plays the lane's frames from song frame `from` in place, under
    /// `automation`, working in `work`; the texture draws its hiss from
    /// `noise`; a lane that ducks does so under the kicks in them if
    /// `drums_present`.
    pub(crate) fn process(
        &mut self,
        buf: &mut [f64],
        from: usize,
        automation: &Automation,
        noise: &mut NoiseStream,
        drums_present: bool,
        work: &mut Vec<f64>,
    ) {
        match self {
            Self::Tape(tape) => tape.process(buf, from, automation, drums_present, work),
            Self::Room(room) => room.process(buf, from, noise, drums_present, work),
        }
    }

    /// The lane's own side over the frames it last played: the room's, a
    /// tape's none, its sources mono.
    pub(crate) fn side(&self) -> &[f64] {
        match self {
            Self::Tape(_) => &[],
            Self::Room(room) => &room.side.out,
        }
    }

    /// Whether silence in from song frame `at` on plays exact silence out,
    /// for good.
    pub(crate) fn at_rest(&self, at: usize) -> bool {
        match self {
            Self::Tape(tape) => tape.at_rest(),
            Self::Room(room) => room.at_rest(at),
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

/// A lane's tone corner and drive between its recipes in [`Grade::ENDS`],
/// whatever its song's style, graded with the daylight: `night + (day −
/// night)·daylight`, the corner in octaves, each exact at both ends.
#[derive(Debug)]
pub(crate) struct Grade {
    corners_hz: [f32; 2],
    drives: [f32; 2],
}

/// What a song's chains play under, each one timeline on the song's clock,
/// as an `AudioParam` "maintains a list of zero or more automation events"
/// (<https://webaudio.github.io/web-audio-api/>) however many nodes it
/// moves: the daylight the colours grade to and the form's low-pass sweep,
/// read once per coefficient block, and the rain the tilts darken by, read
/// on every frame.
#[derive(Clone, Debug)]
pub(crate) struct Automation {
    daylight: Ramp,
    rain: Ramp,
    sweep: Option<Sweep>,
}

impl Automation {
    /// Holding `controls`' daylight and rain from the song's first frame,
    /// with the form's `sweep`, if it has one.
    pub(crate) fn new(controls: Controls, sweep: Option<Sweep>) -> Self {
        Self {
            daylight: Ramp::held(f64::from(controls.daylight), Shape::Linear),
            rain: Ramp::held(f64::from(controls.rain), Shape::Linear),
            sweep,
        }
    }

    /// From frame `at`, grades toward `controls`' daylight over `grade_ramp`
    /// frames and darkens toward their rain over `rain_ramp` frames.
    pub(crate) fn latch(
        &mut self,
        at: usize,
        controls: Controls,
        grade_ramp: usize,
        rain_ramp: usize,
    ) {
        self.daylight
            .toward(at, f64::from(controls.daylight), grade_ramp);
        self.rain.toward(at, f64::from(controls.rain), rain_ramp);
    }

    /// Holds every timeline where it is on frame `at`, the song's end.
    pub(crate) fn freeze(&mut self, at: usize) {
        self.daylight.hold(at);
        self.rain.hold(at);
    }

    /// The rain, on every frame.
    pub(crate) fn rain(&self) -> &Ramp {
        &self.rain
    }

    /// The daylight frame `n` plays at: the ramp's at the start of `n`'s
    /// coefficient block, or its target exactly from its end on.
    fn daylight(&self, n: usize) -> f64 {
        if n >= self.daylight.end() {
            self.daylight.to()
        } else {
            self.daylight.at(block_of(n))
        }
    }

    /// The frame after `n` from which [`daylight`](Self::daylight) may
    /// differ, or `None` once it holds.
    fn daylight_changes(&self, n: usize) -> Option<usize> {
        let end = self.daylight.end();
        (n < end).then(|| next_block(n, end))
    }

    /// The frame the daylight holds from.
    #[cfg(test)]
    pub(crate) fn graded_until(&self) -> usize {
        self.daylight.end()
    }
}

/// A song's low-pass automation on its music lanes: how open each lane's tone
/// is, from 0 at [`FILTERED_HZ`] to 1 at its own corner, at breakpoints in
/// song frames, linear between them, open before the first and held past the
/// last. Read once per coefficient block, as a grade is.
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

/// A tape's own tone corner and drive: set once, or graded with the daylight.
#[derive(Debug)]
enum Tone {
    Fixed { corner_hz: f32, drive: f64 },
    Graded(Grade),
}

impl Tone {
    /// The tone's own corner and drive on frame `n` under `automation`.
    fn at(&self, n: usize, automation: &Automation) -> (f32, f64) {
        match self {
            Self::Fixed { corner_hz, drive } => (*corner_hz, *drive),
            Self::Graded(grade) => {
                let t = automation.daylight(n);
                (grade.corner_hz(t), grade.drive(t))
            }
        }
    }

    /// The frame after `n` from which [`at`](Self::at) may differ, or `None`
    /// once it holds.
    fn next_change(&self, n: usize, automation: &Automation) -> Option<usize> {
        match self {
            Self::Fixed { .. } => None,
            Self::Graded(_) => automation.daylight_changes(n),
        }
    }
}

/// `len` frames from frame `from`, cut wherever `automation` may move
/// `tone`, by its grade or its sweep: each piece's range from `from`, and its
/// first frame, which both read the whole piece at.
fn pieces<'a>(
    tone: &'a Tone,
    automation: &'a Automation,
    from: usize,
    len: usize,
) -> impl Iterator<Item = (Range<usize>, usize)> + 'a {
    let mut at = 0;
    std::iter::from_fn(move || {
        (at < len).then(|| {
            let n = from + at;
            let next = [
                tone.next_change(n, automation),
                (automation.sweep.as_ref()).and_then(|sweep| sweep.next_change(n)),
            ];
            let next =
                (next.into_iter().flatten().min()).map_or(len, |next| (next - from).min(len));
            let piece = (at..next, n);
            at = next;
            piece
        })
    })
}

impl Grade {
    /// The styles whose recipes a grade runs between, at no daylight and at
    /// full daylight.
    const ENDS: [&Style; 2] = [&SLEEP, &HIPHOP];

    fn new(corners_hz: [f32; 2], drives: [f32; 2]) -> Self {
        Self { corners_hz, drives }
    }

    fn corner_hz(&self, t: f64) -> f32 {
        let [night, day] = self.corners_hz;
        if t <= 0.0 {
            night
        } else if t >= 1.0 {
            day
        } else {
            (f64::from(night) * (f64::from(day) / f64::from(night)).powf(t)) as f32
        }
    }

    fn drive(&self, t: f64) -> f64 {
        let [night, day] = self.drives.map(f64::from);
        if t <= 0.0 {
            night
        } else if t >= 1.0 {
            day
        } else {
            night * (1.0 - t) + day * t
        }
    }
}

/// A musical lane's chain: its own low-pass, then `lofi_post`'s tape, then
/// the tilt.
#[derive(Debug)]
pub(crate) struct Tape {
    tone: Lowpass,
    /// The tone's own corner and drive.
    own: Tone,
    /// Whether the song's rain darkens its tilt.
    darkens: bool,
    /// The pad's slow swell.
    pad: Option<PadTone>,
    /// The sidechain it plays under, if any.
    duck: Option<Duck>,
    /// The corner the tone is tuned to.
    tuned: f32,
    gains: Gains,
    warp: DelayLine,
    /// Wow and flutter, each `(radians per frame, read-head excursion in
    /// frames)`.
    warps: [(f64, f64); WARPS.len()],
    /// The sum of the excursions: `warp_resample` reads that far either side
    /// of now, so a causal line reads that late, and the tape lags by it.
    reach: f64,
    bump: Cascade,
    rolloff: Lowpass,
    tilt: Tilt,
    sr: u32,
}

impl Tape {
    /// A tape whose tone starts at `own`'s first frame under `automation`.
    fn new(
        own: Tone,
        pad: Option<PadTone>,
        darkens: bool,
        gains: Gains,
        duck: Option<Duck>,
        automation: &Automation,
        sr: u32,
    ) -> Self {
        let (cutoff_hz, _) = own.at(0, automation);
        let rate = f64::from(sr);
        // the excursion `warp_resample` gives a `(hz, dev)` pair
        let warps = WARPS.map(|(hz, dev)| {
            let w = TAU * f64::from(hz);
            (w / rate, f64::from(dev) * rate / w)
        });
        let reach = warps.iter().map(|&(_, a)| a).sum();
        Self {
            tone: butter_lowpass(cutoff_hz, ORDER, sr),
            own,
            tuned: cutoff_hz,
            darkens,
            pad,
            duck,
            gains,
            warp: DelayLine::new(2.0 * reach),
            warps,
            reach,
            bump: cookbook_bandpass(HEAD_BUMP_HZ.0, HEAD_BUMP_HZ.1, sr),
            rolloff: butter_lowpass(ROLLOFF_HZ, ORDER, sr),
            tilt: Tilt::new(TILT_HZ, f64::from(TILT_LIFT), sr),
            sr,
        }
    }

    /// The tape's grade, if its tone grades.
    #[cfg(test)]
    fn grade(&self) -> Option<&Grade> {
        match &self.own {
            Tone::Graded(grade) => Some(grade),
            Tone::Fixed { .. } => None,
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
        let Gains { into_tape, out } = self.gains;
        let len = buf.len();
        let sweep = automation.sweep.as_ref();
        for (range, n) in pieces(&self.own, automation, from, len) {
            let (own, _) = self.own.at(n, automation);
            let corner = swept(own, sweep.map_or(1.0, |sweep| sweep.at(n)));
            if corner != self.tuned {
                self.tone.retune(corner, self.sr);
                self.tuned = corner;
            }
            self.tone.process(&mut buf[range]);
        }
        for (n, x) in (from..).zip(buf.iter_mut()) {
            *x *= self.swell(n) * into_tape;
        }
        let (warps, reach) = (self.warps, self.reach);
        self.warp.process(buf, |n| {
            warps
                .iter()
                .fold(reach, |d, &(w, a)| d - a * (w * n as f64).sin())
        });
        for (range, n) in pieces(&self.own, automation, from, len) {
            let (_, drive) = self.own.at(n, automation);
            saturate(&mut buf[range], drive);
        }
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

/// A lane's dip under the kicks the form strikes.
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
    pub(crate) fn new(kicks: &[usize], db: f32, attack_s: f32, release_s: f32, sr: u32) -> Self {
        Self {
            kicks: kicks.iter().map(|&kick| (kick, false)).collect(),
            reached: 0,
            ducking: 0,
            floor: gain_of_db(f64::from(db)),
            attack: samples_at(attack_s, sr),
            release: samples_at(release_s, sr),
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
    /// overlap, as the whole-lane lanes duck.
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

/// The texture's chain: its bed of hiss and the lane's crackle,
/// crossfaded at the song's ends and ducked under the night kicks, then the
/// tilt; and its side.
#[derive(Debug)]
pub(crate) struct Room {
    hiss: Hiss,
    side: Box<Side>,
    duck: Duck,
    tilt: Tilt,
    /// The song's length, and the bed's crossfade past each end, in frames.
    len: usize,
    crossfade: usize,
}

/// The room's side: a hiss as loud as the bed's, drawn from a stream of its
/// own, so the two channels hiss apart, `L = M + S` and `R = M − S`
/// uncorrelated, as two tracks of tape do (opinion; the references' "other"
/// stems, their beds among them, read nearly uncorrelated, as the PR that
/// added it measured). The crackle stays in the bed, centred.
#[derive(Debug)]
struct Side {
    hiss: Hiss,
    noise: NoiseStream,
    tilt: Tilt,
    /// The frames last played.
    out: Vec<f64>,
}

impl Room {
    fn new(len: usize, kicks: &[usize], noise: NoiseStream, sr: u32) -> Self {
        let tilt = || Tilt::new(TILT_HZ, f64::from(TILT_LIFT), sr);
        Self {
            hiss: Hiss::new(HISS_HZ, sr),
            side: Box::new(Side {
                hiss: Hiss::new(HISS_HZ, sr),
                noise,
                tilt: tilt(),
                out: Vec::with_capacity(BLOCK),
            }),
            duck: Duck::new(kicks, DUCK_DB, 0.0, DUCK_RELEASE_S, sr),
            tilt: tilt(),
            len,
            crossfade: samples_at(BED_CROSSFADE_S, sr),
        }
    }

    /// The bed's frames end here, a crossfade into the next song.
    fn end(&self) -> usize {
        self.len + self.crossfade
    }

    /// Plays the bed over `buf`, song frames from `from` on, which holds the
    /// lane's crackle, its hiss drawn from `noise` into `hissed`, and the
    /// side under the same gains: ducked under the kicks in them if
    /// `drums_present`, which a step holds from one latch to the next.
    fn process(
        &mut self,
        buf: &mut [f64],
        from: usize,
        noise: &mut NoiseStream,
        drums_present: bool,
        hissed: &mut Vec<f64>,
    ) {
        self.duck.reach(from + buf.len(), drums_present);
        let end = self.end();
        let bed = end.saturating_sub(from).min(buf.len());
        for hiss in [&mut *hissed, &mut self.side.out] {
            hiss.clear();
            hiss.resize(buf.len(), 0.0);
        }
        self.hiss.fill(&mut hissed[..bed], noise);
        let side = &mut self.side;
        side.hiss.fill(&mut side.out[..bed], &mut side.noise);
        for (i, n) in (from..from + bed).enumerate() {
            let gain = self.crossfade_gain(n) * TEXTURE_GAIN * self.duck.gain(n);
            let sum = hissed[i] * f64::from(HISS_LEVEL) + buf[i];
            buf[i] = sum * gain;
            let hiss = &mut self.side.out[i];
            *hiss *= f64::from(HISS_LEVEL) * gain;
        }
        buf[bed..].fill(0.0);
        self.tilt.process(buf);
        self.side.tilt.process(&mut self.side.out);
    }

    /// The bed's gain on frame `n`: an equal-power fade in from the song's
    /// start and out past its end, since two songs' hiss is uncorrelated and
    /// its powers add.
    fn crossfade_gain(&self, n: usize) -> f64 {
        let (fade, len) = (self.crossfade as f64, self.len);
        let x = if n < self.crossfade {
            n as f64 / fade
        } else if n >= len {
            1.0 - (n - len) as f64 / fade
        } else {
            return 1.0;
        };
        (x * FRAC_PI_2).sin()
    }

    /// Whether the bed is past its end at song frame `at` with its tilts at
    /// rest.
    fn at_rest(&self, at: usize) -> bool {
        at >= self.end() && self.tilt.at_rest() && self.side.tilt.at_rest()
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;
    use crate::Controls;
    use crate::compose::{DrumKind, Hit, Kit, spans_a_form};
    use crate::dsp::{SAMPLE_RATE, band_energy_share};
    use crate::stream::BLOCK;
    use crate::stream::schedule::{Schedule, UNITY, song_form};
    use crate::synth::WOW;

    /// A tape played at the level it is given.
    const AS_IT_COMES: Gains = Gains {
        into_tape: 1.0,
        out: 1.0,
    };

    /// A daylight a `style` song is chosen at.
    fn controls(style: &Style) -> Controls {
        let (_, daylight) = (crate::audition::STYLES.into_iter())
            .find(|&(name, _)| name == style.name)
            .expect("a daylight plays every style");
        Controls::default().with_daylight(daylight)
    }

    /// `run`'s next `frames` frames, each lane's apart.
    fn lanes(run: &mut Schedule, frames: usize) -> Vec<Vec<f32>> {
        let mut out = vec![Vec::with_capacity(frames); Lane::ALL.len()];
        let mut left = frames;
        while left > 0 {
            let n = left.min(BLOCK);
            for (lane, sum) in out.iter_mut().zip(run.play(n)) {
                lane.extend(sum.iter().map(|&v| v as f32));
            }
            left -= n;
        }
        out
    }

    #[test]
    fn a_kick_never_pre_echoes() {
        let sr = SAMPLE_RATE;
        // a quarter of the wow's cycle in, where the warp lags least, within
        // the flutter's swing of a frame: a stage sounding even one frame
        // early sounds before the kick
        let onset = samples_at(0.25 / WOW.0, sr);
        let hits = [Hit {
            at: 0.0,
            kind: DrumKind::Kick,
            gain: 1.0,
        }];
        let part = Part::Hits {
            hits: &hits,
            kit: Kit::UNIT,
            recipe: |sound| sound.drums,
            sound: &HIPHOP.sound,
        };
        let (kick, gain) = part.note(0, &mut NoiseStream::new(9), sr);
        let mut echoes = Vec::new();
        for style in crate::style::STYLES {
            let mut drums = vec![0.0; onset + kick.len()];
            for (slot, &s) in drums[onset..].iter_mut().zip(&kick) {
                *slot = f64::from(s * gain);
            }
            let automation = Automation::new(controls(style), None);
            let score = crate::compose::compose(style, 0);
            let (mut noise, mut work) = (NoiseStream::new(0), Vec::new());
            let mut chain = Chain::new(
                &score,
                Lane::Drums,
                drums.len(),
                &[],
                &automation,
                &mut noise,
                sr,
            );
            chain.process(&mut drums, 0, &automation, &mut noise, true, &mut work);
            // from rest, a causal chain is exactly silent until its input
            let first = drums.iter().position(|&v| v != 0.0);
            if first.is_none_or(|f| f < onset) {
                echoes.push(format!(
                    "{style:?}: first sound at {first:?}, onset {onset}"
                ));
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

        /// The tone's own corner and drive on the frame it plays next.
        fn own(&self) -> (f32, f64) {
            self.tape.own.at(self.at, &self.automation)
        }
    }

    /// `lane`'s tape in a `style` song at `daylight`, a minute long.
    fn graded_tape(style: &'static Style, lane: Lane, daylight: f32) -> Playing {
        tape(style, lane, Controls::default().with_daylight(daylight))
    }

    /// `lane`'s tape in a `style` song under `controls`, a minute long.
    fn tape(style: &'static Style, lane: Lane, controls: Controls) -> Playing {
        let score = crate::compose::compose(style, 0);
        let len = samples_at(60.0, SAMPLE_RATE);
        let automation = Automation::new(controls, None);
        let mut noise = NoiseStream::new(0);
        match Chain::new(&score, lane, len, &[], &automation, &mut noise, SAMPLE_RATE) {
            Chain::Tape(tape) => Playing {
                tape,
                automation,
                at: 0,
                work: Vec::new(),
            },
            Chain::Room(_) => panic!("{lane:?} plays through a room"),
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
                let mut tape = tape(&HIPHOP, lane, Controls::default().with_rain(rain));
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
        let play = |rain: f64, ramp: bool| {
            let mut tape = tape(
                &HIPHOP,
                Lane::Drums,
                Controls::default().with_rain(rain as f32),
            );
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

    /// The lanes whose colour grades with the daylight.
    const GRADED: [Lane; 4] = [Lane::Sparkle, Lane::Comp, Lane::Bass, Lane::Drums];

    /// `lane`'s tone corner and drive in `style`'s recipe.
    fn recipe(style: &Style, lane: Lane) -> (f32, f64) {
        let sound = &style.sound;
        let r = match lane {
            Lane::Drums => sound.drums,
            Lane::Sparkle => sound.sparkle,
            Lane::Comp => sound.comp,
            Lane::Bass => sound.bass,
            Lane::Pad | Lane::Texture => panic!("{lane:?} doesn't grade"),
        };
        (r.cutoff_hz, f64::from(r.drive))
    }

    #[test]
    fn a_grade_is_its_ends_recipe_at_each_end_and_moves_one_way_between() {
        for lane in GRADED {
            // in a song of either style, as the grade reads no song's style
            for (end, daylight) in Grade::ENDS.into_iter().zip([0.0, 1.0]) {
                for style in crate::style::STYLES {
                    let tape = graded_tape(style, lane, daylight);
                    let grade = tape.tape.grade().expect("the lane grades");
                    let got = (tape.tape.tuned, tape.own().1);
                    assert_eq!(tape.tape.tuned, grade.corner_hz(f64::from(daylight)));
                    assert_eq!(got, recipe(end, lane), "{style:?} {lane:?} at {daylight}");
                }
            }
            let tape = graded_tape(&HIPHOP, lane, 1.0);
            let grade = tape.tape.grade().expect("the lane grades");
            let (corners, drives): (Vec<f32>, Vec<f64>) = (0..=16)
                .map(|i| f64::from(i) / 16.0)
                .map(|t| (grade.corner_hz(t), grade.drive(t)))
                .unzip();
            assert!(
                corners.is_sorted_by(|a, b| a < b) && drives.is_sorted(),
                "{lane:?} grades out of order: {corners:?} {drives:?}"
            );
            // halfway in daylight is halfway in octaves
            let [night, day] = grade.corners_hz.map(f64::from);
            let half = f64::from(grade.corner_hz(0.5));
            assert!(
                (half - (night * day).sqrt()).abs() < 1e-3,
                "{lane:?} halfway at {half} Hz"
            );
        }
        for lane in [Lane::Pad, Lane::Texture] {
            let score = crate::compose::compose(&HIPHOP, 0);
            let automation = Automation::new(Controls::default().with_daylight(0.5), None);
            let mut noise = NoiseStream::new(0);
            let chain = Chain::new(&score, lane, 1, &[], &automation, &mut noise, SAMPLE_RATE);
            assert!(!chain.grades(), "{lane:?} grades");
        }
    }

    #[test]
    fn a_grade_lands_on_its_target_at_its_end_and_tunes_to_it_exactly() {
        let mut tape = graded_tape(&HIPHOP, Lane::Drums, 0.6);
        let (latch, over) = (1000, samples_at(2.0, SAMPLE_RATE));
        tape.automation.daylight.toward(latch, 1.0, over);
        let mut rng = NoiseStream::new(4);
        let mut buf: Vec<f64> = (0..latch + over + BLOCK)
            .map(|_| f64::from(rng.norm()))
            .collect();
        for chunk in buf.chunks_mut(BLOCK) {
            tape.process(chunk);
        }
        let grade = tape.tape.grade().expect("the lane grades");
        assert!(
            tape.automation.daylight(latch + over - 1) < 1.0,
            "the grade ends early"
        );
        assert_eq!(tape.automation.daylight(latch + over), 1.0);
        assert_eq!(
            tape.tape.tuned,
            grade.corner_hz(1.0),
            "no recompute at the ramp's end"
        );
        assert_eq!(tape.own().1, recipe(&HIPHOP, Lane::Drums).1);
    }

    #[test]
    fn a_swept_grading_tape_plays_the_same_however_it_is_chunked() {
        let make = || {
            let mut tape = graded_tape(&HIPHOP, Lane::Drums, 1.0);
            tape.automation.daylight.toward(1001, 0.0, 5003);
            // segments that start and end between coefficient blocks, one
            // across the grade's ramp
            let points = vec![(0, 0.0), (3001, 1.0), (7013, 1.0), (9029, 0.0)];
            tape.automation.sweep = Some(Sweep::new(points));
            tape
        };
        crate::dsp::assert_chunk_invariant(1, make, |tape, buf| tape.process(buf));
    }

    #[test]
    fn a_grading_tape_plays_the_same_however_it_is_chunked() {
        let make = || {
            let mut tape = graded_tape(&HIPHOP, Lane::Drums, 1.0);
            // through odd lengths, so the ramp starts and ends between
            // coefficient blocks
            tape.automation.daylight.toward(1001, 0.0, 5003);
            tape
        };
        crate::dsp::assert_chunk_invariant(1, make, |tape, buf| tape.process(buf));
    }

    #[test]
    fn a_grading_ramp_stays_within_its_ends_high_band_energy() {
        // opinion: how far over the louder end a ramp's top may sound
        const MARGIN_DB: f64 = 1.0;
        let window = samples_at(0.01, SAMPLE_RATE);
        let (latch, over) = (window * 10 + 7, samples_at(2.0, SAMPLE_RATE));
        let mut rng = NoiseStream::new(12);
        let noise: Vec<f64> = (0..latch + over + window * 10)
            .map(|_| f64::from(rng.norm()) * 0.3)
            .collect();
        let play = |from: f32, to: Option<f32>| {
            let mut tape = graded_tape(&HIPHOP, Lane::Drums, from);
            if let Some(to) = to {
                tape.automation.daylight.toward(latch, f64::from(to), over);
            }
            let mut buf = noise.clone();
            for chunk in buf.chunks_mut(BLOCK) {
                tape.process(chunk);
            }
            buf
        };
        let tops = |buf: &[f64]| -> Vec<f64> {
            (buf.windows(2)
                .map(|w| (w[1] - w[0]).powi(2))
                .collect::<Vec<_>>())
            .chunks(window)
            .map(|w| w.iter().sum())
            .collect()
        };
        for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
            let [ramped, a, b] =
                [play(from, Some(to)), play(from, None), play(to, None)].map(|b| tops(&b));
            let off: Vec<String> = (ramped.iter().zip(a.iter().zip(&b)).enumerate())
                .filter(|&(_, (&r, (&a, &b)))| 10.0 * (r / a.max(b)).log10() > MARGIN_DB)
                .map(|(i, (r, (a, b)))| format!("window {i}: {r:.3e} over {a:.3e}, {b:.3e}"))
                .collect();
            assert!(off.is_empty(), "{from} to {to}: {off:#?}");
        }
    }

    /// Within a rounding, where `every_lane_plays_at_its_whole_lane_level`
    /// can't hear one of the small gains left out or taken twice.
    #[test]
    fn a_tape_takes_each_gain_once() {
        let sr = SAMPLE_RATE;
        let automation = Automation::new(Controls::default(), None);
        let play = |gains, level: f64| {
            let own = Tone::Fixed {
                corner_hz: 2000.0,
                drive: 1.0,
            };
            let mut tape = Tape::new(own, None, false, gains, None, &automation, sr);
            // loud enough to saturate, so a gain on the wrong side shows
            let mut buf: Vec<f64> = (0..samples_at(0.1, sr))
                .map(|i| level * (2.0 * PI * 440.0 * i as f64 / f64::from(sr)).sin())
                .collect();
            tape.process(&mut buf, 0, &automation, false, &mut Vec::new());
            buf
        };
        let (into_tape, out) = (0.5, 3.0);
        let got = play(Gains { into_tape, out }, 1.0);
        for (got, bare) in got.iter().zip(play(AS_IT_COMES, into_tape)) {
            assert!((got - bare * out).abs() < 1e-9, "{got} for {}", bare * out);
        }
    }

    #[test]
    fn a_tape_saturates_bumps_rolls_off_and_tilts() {
        let sr = SAMPLE_RATE;
        // the drums' tone, the brightest, so the roll-off is what shapes the top
        let crate::synth::Recipe {
            cutoff_hz: cutoff,
            drive,
            ..
        } = HIPHOP.sound.drums;
        let play = |input: &[f32]| -> Vec<f32> {
            let own = Tone::Fixed {
                corner_hz: cutoff,
                drive: f64::from(drive),
            };
            let automation = Automation::new(Controls::default(), None);
            let mut tape = Tape::new(own, None, false, AS_IT_COMES, None, &automation, sr);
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
        let bump = lift((60.0, 120.0), (300.0, 500.0));
        assert!(
            bump > 0.6,
            "the head bump must lift 60-120 Hz: {bump:.2} dB"
        );
        let top = lift((8000.0, 12000.0), (1000.0, 2000.0));
        assert!(
            top < -18.0,
            "the top must roll off past the corner: {top:.2} dB"
        );
        let tilt = lift((2000.0, 4000.0), (300.0, 500.0));
        assert!(tilt > 1.5, "the tilt must lift the top: {tilt:.2} dB");
    }

    /// Each of [`WARPS`] bends a held tone's pitch by its deviation, at its
    /// rate.
    #[test]
    fn a_held_tone_wows_and_flutters() {
        // whole periods to a window, so the drive's harmonics cancel out of
        // the phase it reads
        const PERIOD: usize = 20;
        const WINDOW: usize = 20 * PERIOD;
        // opinion: a sixth of the shallowest pair's deviation, so a tape
        // without that pair strays past it
        let shallowest = WARPS.iter().map(|&(_, dev)| dev).fold(f32::MAX, f32::min);
        let within = f64::from(shallowest) / 6.0;
        let per_frame = TAU / PERIOD as f64;
        let mut buf: Vec<f64> = (0..samples_at(2.0 / WOW.0, SAMPLE_RATE))
            .map(|n| 0.1 * (per_frame * n as f64).sin())
            .collect();
        tape(&HIPHOP, Lane::Drums, Controls::default()).process(&mut buf);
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
        // past the first window, where the filters are still filling
        let off: Vec<String> = (phases.windows(2).enumerate().skip(1))
            .filter_map(|(k, pair)| {
                let step = (pair[1] - pair[0] + PI).rem_euclid(TAU) - PI;
                let bend = step / (per_frame * WINDOW as f64);
                let t = ((k + 1) * WINDOW) as f64 / f64::from(SAMPLE_RATE);
                let want: f64 = (WARPS.iter())
                    .map(|&(hz, dev)| f64::from(dev) * (TAU * f64::from(hz) * t).cos())
                    .sum();
                ((bend - want).abs() >= within)
                    .then(|| format!("{t:.3} s: bent {bend:.5}, not {want:.5}"))
            })
            .collect();
        assert!(off.is_empty(), "the tape's pitch strays: {off:#?}");
    }

    #[test]
    fn the_song_clock_keeps_its_precision_past_2_24_frames() {
        // 2²⁴ frames is f32's last exact integer, under three minutes at 96 kHz
        let sr = 96_000;
        let exact = |hz: f32, n: usize| {
            (TAU * f64::from(hz) * n as f64 / f64::from(sr)).rem_euclid(TAU) as f32
        };
        let pad = HIPHOP.sound.pad;
        let own = Tone::Fixed {
            corner_hz: pad.cutoff_hz,
            drive: f64::from(DRIVE),
        };
        let automation = Automation::new(Controls::default(), None);
        let tape = Tape::new(own, Some(pad), false, AS_IT_COMES, None, &automation, sr);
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

    /// The drums' presence holds from a latch to the next, so each kick takes
    /// its own step's, and one on a step's end the next step's.
    #[test]
    fn a_duck_dips_under_the_kicks_that_sounded() {
        // the last two overlap
        let kicks = [0, 1000, 2000, 2050];
        let mut duck = Duck::new(&kicks, -6.0, 0.01, 0.1, 1000);
        for (end, drums_present) in [(1000, true), (2000, false), (3000, true)] {
            duck.reach(end, drums_present);
        }
        let floor = gain_of_db(-6.0);
        for n in 0..3000 {
            let want: f64 = ([0, 2000, 2050].into_iter())
                .filter(|&kick| kick <= n)
                .map(|kick| sidechain_gain(n - kick, floor, 10, 100))
                .product();
            assert_eq!(duck.gain(n), want, "at frame {n}");
        }
    }

    /// The bed and the side a room `len` frames long plays from its first frame
    /// to `to`, no crackle in it, the drums present in each step
    /// `drums_present` holds for the first frame of.
    fn bed_and_side(
        len: usize,
        kicks: &[usize],
        to: usize,
        drums_present: impl Fn(usize) -> bool,
    ) -> [Vec<f64>; 2] {
        let mut room = Room::new(len, kicks, NoiseStream::new(1), SAMPLE_RATE);
        let (mut noise, mut work) = (NoiseStream::new(2), Vec::new());
        let (mut bed, mut side, mut buf) = (Vec::new(), Vec::new(), Vec::new());
        for from in (0..to).step_by(BLOCK) {
            buf.clear();
            buf.resize(BLOCK.min(to - from), 0.0);
            room.process(&mut buf, from, &mut noise, drums_present(from), &mut work);
            bed.extend_from_slice(&buf);
            side.extend_from_slice(&room.side.out);
        }
        [bed, side]
    }

    /// Two songs' beds cross at one power, the next rising from silence as the
    /// last falls past its song's end, and a bed holds in between.
    #[test]
    fn two_songs_beds_cross_at_one_power() {
        let len = samples_at(60.0, SAMPLE_RATE);
        let room = Room::new(len, &[], NoiseStream::new(1), SAMPLE_RATE);
        assert_eq!(room.crossfade_gain(0), 0.0, "the bed enters on a step");
        for n in 0..room.crossfade {
            let (enters, leaves) = (room.crossfade_gain(n), room.crossfade_gain(len + n));
            let power = enters.powi(2) + leaves.powi(2);
            assert!((power - 1.0).abs() < 1e-12, "frame {n}: {power}");
        }
        for n in [room.crossfade, len / 2, len] {
            assert_eq!(room.crossfade_gain(n), 1.0, "at frame {n}");
        }
    }

    /// A bed holds to its song's last frame, then fades past it, half its
    /// power over the crossfade.
    #[test]
    fn a_bed_plays_on_past_its_songs_end() {
        let (len, fade) = (
            samples_at(4.0, SAMPLE_RATE),
            samples_at(BED_CROSSFADE_S, SAMPLE_RATE),
        );
        let power = |x: &[f64]| x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64;
        for (name, x) in ["bed", "side"]
            .iter()
            .zip(bed_and_side(len, &[], len + fade, |_| false))
        {
            let held = power(&x[fade..len - fade]);
            for (from, want) in [(len - fade, 1.0), (len, 0.5)] {
                let off = 10.0 * (power(&x[from..from + fade]) / (want * held)).log10();
                assert!(off.abs() < 1.5, "the {name} from {from}: {off:.2} dB off");
            }
        }
    }

    /// A kick the drums left before ducks neither the bed nor its side.
    #[test]
    fn a_bed_dips_under_no_kick_after_the_drums_leave() {
        let [kick, leave, late, len] = [1.0, 2.0, 3.0, 4.0].map(|s| samples_at(s, SAMPLE_RATE));
        let play = |kicks: &[usize]| bed_and_side(len, kicks, len, |from| from < leave);
        assert!(
            play(&[kick, late]) == play(&[kick]),
            "the bed ducked under a kick no drum sounded"
        );
    }

    #[test]
    fn the_rooms_side_hisses_apart_from_its_bed() {
        let len = samples_at(60.0, SAMPLE_RATE);
        let [bed, side] = bed_and_side(len, &[], len, |_| false);
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        let level = 10.0 * (dot(&side, &side) / dot(&bed, &bed)).log10();
        assert!(
            level.abs() < 0.5,
            "the side hisses {level:.2} dB off the bed"
        );
        let r = dot(&bed, &side) / (dot(&bed, &bed) * dot(&side, &side)).sqrt();
        assert!(r.abs() < 0.01, "the side follows the bed: r = {r:.4}");
    }

    /// The room's side ducks as its bed does, or it holds while the bed dips
    /// under each kick and the room swings wide on every beat: the dip each
    /// plays after a kick, against the same frames with the drums absent.
    #[test]
    fn the_rooms_side_ducks_as_its_bed_does() {
        let sr = SAMPLE_RATE;
        let (len, kick) = (samples_at(4.0, sr), samples_at(2.0, sr));
        let play = |drums_present| bed_and_side(len, &[kick], len, |_| drums_present);
        let (ducked, free) = (play(true), play(false));
        let after = kick..kick + samples_at(DUCK_RELEASE_S, sr);
        let energy = |x: &[f64]| x[after.clone()].iter().map(|v| v * v).sum::<f64>();
        let [bed, side] = [0, 1].map(|k| (energy(&ducked[k]) / energy(&free[k])).sqrt());
        assert!(bed < 1.0, "the bed never ducks, so nothing proves its side");
        assert!(
            (side - bed).abs() < 0.02,
            "the side dips to {side:.3}, its bed to {bed:.3}"
        );
    }

    #[test]
    fn every_lane_stays_finite_for_ten_minutes() {
        let sr = SAMPLE_RATE;
        const SEED: u64 = 11;
        let mut run = Schedule::new(SEED, 0, sr);
        let mut styles = crate::style::STYLES.into_iter().cycle();
        let mut peaks = [0.0f64; Lane::ALL.len()];
        let (mut played, mut forms) = (0, Vec::new());
        while played < samples_at(600.0, sr) {
            if run.song_left() == 0 {
                let c = controls(styles.next().unwrap());
                run.start_song_at(c, UNITY);
                forms.push(song_form(SEED, forms.len() as u64, c));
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
        // finite over songs with no form proves nothing of one
        spans_a_form(&forms).unwrap();
        for (lane, peak) in Lane::ALL.iter().zip(peaks) {
            assert!(peak > 0.0, "{lane:?} was silent: finite proves nothing");
        }
    }

    /// A song's stream and its whole-lane render play one recipe, so each
    /// lane's first phrase, which no earlier one rings into, reads as loud as
    /// its whole loop.
    #[test]
    fn every_lane_plays_at_its_whole_lane_level() {
        // opinion: causal filters in place of brickwalls move a phrase by
        // less, a bass's the most, at the head bump's edges, and the pad's and
        // comp's gains missed or taken twice move theirs by more
        const TOLERANCE_LU: f64 = 1.5;
        let sr = SAMPLE_RATE;
        let mut off = Vec::new();
        for style in crate::style::STYLES {
            for seed in 0..6 {
                let mut run = Schedule::plain(seed, 0, sr);
                run.start_song_at(controls(style), UNITY);
                let score = run.playing().expect("a song plays").clone();
                let phrase = samples_at(score.phrase_secs(), sr);
                for (lane, stream) in Lane::ALL.into_iter().zip(lanes(&mut run, phrase)) {
                    let mut noise = NoiseStream::new(seed);
                    let whole = crate::synth::render_lane(&score, lane, &mut noise);
                    let [stream, whole] =
                        [stream, whole].map(|b| crate::audition::gated_lufs(&[&b], sr));
                    // a silent phrase reads −∞ and a broken one NaN, neither of
                    // which a bound alone fails
                    let gap = (stream - whole).abs();
                    if !gap.is_finite() || gap > TOLERANCE_LU {
                        off.push(format!(
                            "{style:?} seed {seed} {lane:?}: {stream:.2} for {whole:.2}"
                        ));
                    }
                }
            }
        }
        assert!(off.is_empty(), "lanes off their whole-lane level: {off:#?}");
    }

    /// The strongest line in `buf`'s mean spectrum: a bin's power, summed
    /// over `buf`'s whole `WINDOW`s, in dB over the median of the bins within
    /// `REACH_HZ` of it.
    fn line_db(buf: &[f32], sr: u32) -> f64 {
        const WINDOW: usize = 1 << 16;
        // wide enough that a line near `LINE_DB` leaves the median alone (an
        // untapered window's leakage lifts it under a louder line), narrow
        // enough that the bed's own slope does (opinion)
        const REACH_HZ: f64 = 10.0;
        let mut power = vec![0.0f64; WINDOW / 2];
        for window in buf.as_chunks::<WINDOW>().0 {
            let (re, im) = crate::audition::transform(window);
            for (p, (r, i)) in power.iter_mut().zip(re.iter().zip(&im)) {
                *p += r * r + i * i;
            }
        }
        let reach = (REACH_HZ * WINDOW as f64 / f64::from(sr)).round() as usize;
        (reach..WINDOW / 2 - reach)
            .map(|k| {
                let median = crate::audition::median(power[k - reach..=k + reach].to_vec());
                10.0 * (power[k] / median).log10()
            })
            .fold(f64::NEG_INFINITY, f64::max)
    }

    #[test]
    fn the_texture_sounds_no_pitch_in_either_chain() {
        // everything pitched is the score's, in its song's key, so a fixed
        // line in the bed sits off every key but its own; a bed of noise
        // reads its bins' scatter, which the bound sits over (opinion)
        const LINE_DB: f64 = 12.0;
        let sr = SAMPLE_RATE;
        let texture = Lane::Texture as usize;
        let mut lines = Vec::new();
        for style in crate::style::STYLES {
            for seed in [0, 7] {
                let score = crate::compose::compose(style, seed);
                let whole =
                    crate::synth::render_lane(&score, Lane::Texture, &mut NoiseStream::new(seed));
                let mut run = Schedule::plain(seed, 0, sr);
                run.start_song_at(controls(style), UNITY);
                let stream = lanes(&mut run, whole.len()).swap_remove(texture);
                for (chain, buf) in [("whole-lane", whole), ("stream", stream)] {
                    lines.push((format!("{style:?} seed {seed} {chain}"), line_db(&buf, sr)));
                }
            }
        }
        // a bed too short for a window, or silent, reads no line at all
        let off: Vec<_> = (lines.iter())
            .filter(|(_, db)| !(db.is_finite() && *db <= LINE_DB))
            .collect();
        assert!(off.is_empty(), "the texture sounds a line: {lines:#?}");
    }
}
