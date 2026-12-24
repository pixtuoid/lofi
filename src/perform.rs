//! The public engine: a [`Performance`] streams a seed's songs as [`Frame`]s
//! under the listener's [`Controls`].

use std::fmt;

use crate::dsp::SAMPLE_RATE;
use crate::stream::master::{Ceiling, TIER_INTENSITIES};
use crate::stream::schedule::Schedule;
use crate::stream::{BLOCK, LANES};

/// One stereo frame, `[left, right]`, each from -1 to 1, at [`SAMPLE_RATE`].
pub type Frame = [f32; 2];

/// What the music follows: the time of day, how busy the room is, and rain.
///
/// Each runs from 0 to 1. A value past either end counts as that end, and NaN
/// as the [default](Self::default).
///
/// ```
/// use pixtuoid_lofi::Controls;
///
/// let rainy_night = Controls::default().with_daylight(0.0).with_rain(1.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Controls {
    /// 0 = night … 1 = full day: the sound darkens toward the night. A song
    /// that starts below [`DUSK`](Self::DUSK) is a sleepy one, any other a
    /// hip-hop one.
    pub daylight: f32,
    /// 0 = an empty room … 1 = a busy one: at 0 the drums are silent and the
    /// rhythm of the chords is at its softest, and both get louder as it rises.
    pub intensity: f32,
    /// 0 = dry … 1 = raining: the playing song grows darker and softer, its
    /// notes and its tempo kept. lofi plays no rain sound itself.
    pub rain: f32,
}

impl Default for Controls {
    /// Full day, a half-busy room, no rain.
    fn default() -> Self {
        // the taste anchor (docs/phase0-ratification.md)
        let [_, moderate, _] = TIER_INTENSITIES;
        Self {
            daylight: 1.0,
            intensity: moderate,
            rain: 0.0,
        }
    }
}

impl Controls {
    /// The [`daylight`](Self::daylight) below which the next song is a sleepy
    /// one. The song already playing keeps its notes.
    pub const DUSK: f32 = 0.5;

    /// These controls with `daylight` replaced.
    #[must_use]
    pub const fn with_daylight(self, daylight: f32) -> Self {
        Self { daylight, ..self }
    }

    /// These controls with `intensity` replaced.
    #[must_use]
    pub const fn with_intensity(self, intensity: f32) -> Self {
        Self { intensity, ..self }
    }

    /// These controls with `rain` replaced.
    #[must_use]
    pub const fn with_rain(self, rain: f32) -> Self {
        Self { rain, ..self }
    }

    fn clamped(self) -> Self {
        let default = Self::default();
        let unit = |v: f32, default: f32| {
            if v.is_nan() {
                default
            } else {
                v.clamp(0.0, 1.0)
            }
        };
        Self {
            daylight: unit(self.daylight, default.daylight),
            intensity: unit(self.intensity, default.intensity),
            rain: unit(self.rain, default.rain),
        }
    }
}

/// What [`Performance::render_probed`] shows of the mix as it plays.
pub(crate) trait Probe {
    /// The lanes' sums, in [`Lane::ALL`](crate::compose::Lane::ALL) order,
    /// and the plates' mid over a step, as they enter the mix: before
    /// [`Performance::MASTER_GAIN`] and the ceiling. The songs' side enters
    /// too, but cancels on the fold.
    fn step(&mut self, lanes: &[Vec<f64>; LANES], plate: &[f64]);

    /// The gain the ceiling plays the next frame out at, a step's frames each
    /// heard after the step.
    fn gain(&mut self, gain: f64);

    /// A step's frames as they enter the ceiling.
    fn mixed(&mut self, _frames: &[[f64; 2]]) {}

    /// A step's frames as the ceiling's limiter plays them, before its clamp.
    fn limited(&mut self, _frames: &[[f64; 2]]) {}
}

/// What [`Performance::render`] shows: nothing.
impl Probe for () {
    fn step(&mut self, _: &[Vec<f64>; LANES], _: &[f64]) {}

    fn gain(&mut self, _: f64) {}
}

/// An endless run of songs, one after another.
///
/// [`new`](Self::new) starts it, [`render`](Self::render) gives the next bit
/// of sound, and [`set_controls`](Self::set_controls) tells it when the room
/// changes.
///
/// ```
/// use pixtuoid_lofi::{Controls, Frame, Performance};
///
/// let day = Controls::default();
/// let mut music = Performance::new(7, day);
/// let mut chunk = [Frame::default(); 1024];
/// music.render(&mut chunk);
///
/// // night falls: this song grows darker, and the next one is sleepy
/// music.set_controls(day.with_daylight(0.0));
/// music.render(&mut chunk);
/// ```
///
/// What it plays depends only on the seed, the starting controls, and each
/// [`set_controls`](Self::set_controls) call with the
/// [`position`](Self::position) it is made at.
pub struct Performance {
    /// The latest controls asked for, which the next bar latches.
    asked: Controls,
    position: u64,
    schedule: Schedule,
    /// The mix over a step, a stereo frame each.
    mix: Vec<[f64; 2]>,
    ceiling: Ceiling,
}

// Losing `Send` is silent here and breaks only a consumer that renders off-thread.
const _: fn() = || {
    fn s<T: Send>() {}
    s::<Performance>();
};

// each lane's ring holds seconds of samples, which a derived `Debug` would print
impl fmt::Debug for Performance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Performance")
            .field("asked", &self.asked)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

impl Performance {
    /// The gain [`render`](Self::render) has already applied to the music.
    ///
    /// It is here for a program that plays sounds of its own beside the music:
    /// multiply by it a sound made at full level, its peak near 1. A sound set
    /// by ear against what [`render`](Self::render) gives needs no gain.
    // the level pixtuoid's office has played the lanes at
    // (<https://github.com/pixtuoid/pixtuoid/blob/a63f1782f477c357666e71a9c1147090b47fe17d/crates/pixtuoid-scene/src/audio/mixer.rs#L63-L65>),
    // which leaves the ceiling a rare backstop
    pub const MASTER_GAIN: f64 = 0.35;

    /// Starts at the first of `seed`'s songs.
    ///
    /// The seed picks every song that follows. lofi reads no clock, so for
    /// other songs each time, pass a seed that changes, such as the time.
    pub fn new(seed: u64, controls: Controls) -> Self {
        Self::from_song(seed, 0, controls)
    }

    /// [`new`](Self::new), every song playing each of its loop's lanes in
    /// every bar: what a test of a mechanism a form would mute plays.
    #[cfg(test)]
    pub(crate) fn plain(seed: u64, controls: Controls) -> Self {
        let mut performance = Self::new(seed, controls);
        performance.schedule = Schedule::plain(seed, 0, SAMPLE_RATE);
        performance
    }

    /// A performance of `seed`'s run from song `first` on.
    pub(crate) fn from_song(seed: u64, first: u64, controls: Controls) -> Self {
        Self {
            asked: controls,
            position: 0,
            schedule: Schedule::new(seed, first, SAMPLE_RATE),
            mix: Vec::with_capacity(BLOCK),
            ceiling: Ceiling::new(SAMPLE_RATE),
        }
    }

    /// Asks for new controls, which the music takes up at the next bar.
    ///
    /// It moves to them smoothly: the levels within a beat, the daylight's
    /// colour within a bar, the rain over a few bars. A change of style waits
    /// for the next song. Of several calls before one bar, the last wins, and
    /// one before the first [`render`](Self::render) replaces the controls
    /// [`new`](Self::new) was given.
    pub fn set_controls(&mut self, controls: Controls) {
        self.asked = controls;
    }

    /// Fills `out` with the next frames, the same ones however many each call
    /// asks for.
    ///
    /// They are already at the level of background music: play them at the
    /// listener's volume, with no further trim. A call may allocate memory, so
    /// render ahead of time, not inside a real-time audio callback.
    pub fn render(&mut self, out: &mut [Frame]) {
        self.render_probed(out, &mut ());
    }

    /// [`render`](Self::render), showing `probe` the mix as it plays.
    pub(crate) fn render_probed(&mut self, out: &mut [Frame], probe: &mut impl Probe) {
        let mut done = 0;
        while done < out.len() {
            self.mix_next(out.len() - done);
            probe.step(self.schedule.sums(), self.schedule.returned());
            probe.mixed(&self.mix);
            self.ceiling
                .limit_heard(&mut self.mix, |gain| probe.gain(gain));
            probe.limited(&self.mix);
            for (frame, x) in out[done..].iter_mut().zip(&self.mix) {
                *frame = x.map(|x| self.ceiling.clamp(x));
            }
            done += self.mix.len();
        }
        self.position += out.len() as u64;
    }

    /// Mixes the lanes' next frames into `mix` at [`Self::MASTER_GAIN`]: at most
    /// `max`, [`BLOCK`] and the frames to the playing song's next latch, so
    /// each bar latches on its own frame however the calls chunk the render.
    fn mix_next(&mut self, max: usize) {
        let n = self.schedule.step(self.asked.clamped(), max);
        let (lanes, plate) = (self.schedule.sums(), self.schedule.returned());
        let side = self.schedule.side();
        self.mix.clear();
        self.mix.extend((0..n).map(|i| {
            let mid = lanes.iter().map(|lane| lane[i]).sum::<f64>() + plate[i];
            // the side added left and taken right, so it cancels on the fold
            [mid + side[i], mid - side[i]].map(|x| x * Self::MASTER_GAIN)
        }));
    }

    /// How many frames have been rendered so far, [`SAMPLE_RATE`] of them a
    /// second.
    pub fn position(&self) -> u64 {
        self.position
    }

    /// The frames from [`position`](Self::position) to the next song's first
    /// bar, the song at `position` started first if it is due.
    pub(crate) fn finish_song(&mut self) -> Vec<Frame> {
        self.schedule.start_if_due(self.asked.clamped());
        let mut out = vec![Frame::default(); self.schedule.song_left()];
        self.render(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audition;
    use crate::compose::Lane;
    use crate::compose::{Edge, Form};
    use crate::dsp::NoiseStream;
    use crate::stream::schedule::{ANTICIPATION_S, bars_and_len};

    /// The bars' first frames of song `k` of `seed`'s run under `c` playing
    /// [`Form::plain`], and its length.
    fn plain_bars(seed: u64, k: u64, c: Controls) -> (Vec<usize>, usize) {
        bars_and_len(
            &audition::song_score(seed, k, c),
            &Form::plain(),
            SAMPLE_RATE,
        )
    }

    /// A phrase of song `k` under `c`, in frames.
    fn phrase_frames(seed: u64, k: u64, c: Controls) -> usize {
        audition::samples_at(audition::song_score(seed, k, c).phrase_secs(), SAMPLE_RATE)
    }

    /// Asserts `songs`, `(seed, k, the controls k's first bar latches)`, span
    /// a form, so an invariance proven over them is proven over one.
    fn assert_spans_a_form(songs: &[(u64, u64, Controls)]) {
        let forms: Vec<Form> = (songs.iter())
            .map(|&(seed, k, c)| audition::song_form(seed, k, c))
            .collect();
        audition::spans_a_form(&forms).unwrap();
    }

    /// The first seed whose `songs` span a form: a fixture chosen by the
    /// property its proof needs, so a recomposition re-picks it.
    fn spanning_seed(songs: impl Fn(u64) -> Vec<(u64, u64, Controls)>) -> u64 {
        (0..64)
            .find(|&seed| {
                let forms: Vec<Form> = (songs(seed).into_iter())
                    .map(|(seed, k, c)| audition::song_form(seed, k, c))
                    .collect();
                audition::spans_a_form(&forms).is_ok()
            })
            .expect("a seed's songs span a form")
    }

    fn night() -> Controls {
        Controls::default().with_daylight(0.0)
    }

    /// `p`'s next `frames` frames, in one call.
    fn next(p: &mut Performance, frames: usize) -> Vec<Frame> {
        let mut out = vec![Frame::default(); frames];
        p.render(&mut out);
        out
    }

    /// The first frame at which `a` and `b` differ in a bit.
    fn first_diff(a: &[Frame], b: &[Frame]) -> Option<usize> {
        a.iter()
            .zip(b)
            .position(|(x, y)| x.map(f32::to_bits) != y.map(f32::to_bits))
    }

    fn audible(frames: &[Frame]) -> bool {
        audition::fold(frames).iter().any(|&x| x != 0.0)
    }

    /// The parts of a mix: the lanes' dry sum, the songs' side, and the
    /// plates' mid.
    #[derive(Default)]
    struct Parts {
        dry: Vec<f64>,
        side: Vec<f64>,
        plate: Vec<f64>,
    }

    /// `p`'s next `frames` frames: its mix before the ceiling, and the parts
    /// it is made of.
    fn mixed(p: &mut Performance, frames: usize) -> (Vec<[f64; 2]>, Parts) {
        let (mut mix, mut parts) = (Vec::new(), Parts::default());
        while mix.len() < frames {
            p.mix_next(frames - mix.len());
            mix.extend_from_slice(&p.mix);
            let (lanes, wet) = (p.schedule.sums(), p.schedule.returned());
            let n = p.mix.len();
            (parts.dry).extend((0..n).map(|i| lanes.iter().map(|lane| lane[i]).sum::<f64>()));
            parts.side.extend_from_slice(p.schedule.side());
            parts.plate.extend_from_slice(wet);
        }
        (mix, parts)
    }

    #[test]
    fn the_intensity_anchors_play_their_tiers_lane_for_lane() {
        // `tier_gains`, each tier's lanes in `Lane::ALL` order: hiphop's pad
        // sits further under its beat than sleep's
        let hiphop: [(f32, [f32; Lane::ALL.len()]); 3] = [
            (0.0, [0.75, 0.70, 0.40, 0.0, 0.78, 0.60]),
            (0.5, [0.225, 0.50, 0.60, 0.65, 0.84, 0.70]),
            (1.0, [0.20, 0.55, 0.70, 0.80, 0.78, 0.75]),
        ];
        let sleep = std::array::from_fn(|i| {
            let (intensity, mut gains) = hiphop[i];
            gains[0] = [0.75, 0.45, 0.40][i];
            (intensity, gains)
        });
        for (daylight, tiers) in [(1.0, hiphop), (0.0, sleep)] {
            assert_plays_its_tiers(Controls::default().with_daylight(daylight), tiers);
        }
    }

    /// Asserts that a song under `controls` plays each lane at its gain in
    /// `tiers` at each intensity there, and that [`audition::lane_gain`] is
    /// midway between two neighbours' at their midpoint.
    fn assert_plays_its_tiers(controls: Controls, tiers: [(f32, [f32; Lane::ALL.len()]); 3]) {
        let seed = 2;
        // the first phrase, before any song but the first plays
        let frames = phrase_frames(seed, 0, controls);
        for (intensity, gains) in tiers {
            let c = controls.with_intensity(intensity);
            assert_eq!(
                Lane::ALL.map(|lane| audition::lane_gain(lane, c)),
                gains,
                "{c:?}"
            );
            // only the lanes this tier plays, since a lane ducks only under a
            // kick that sounds
            let mut whole = Schedule::plain(seed, 0, SAMPLE_RATE);
            whole.start_song_at(c, gains.map(|gain| f64::from(u8::from(gain > 0.0))));
            let mut unity = vec![Vec::with_capacity(frames); Lane::ALL.len()];
            while unity[0].len() < frames {
                let n = BLOCK.min(frames - unity[0].len());
                for (lane, sum) in unity.iter_mut().zip(whole.play(n)) {
                    lane.extend_from_slice(sum);
                }
            }
            let (_, Parts { dry: got, .. }) = mixed(&mut Performance::plain(seed, c), frames);
            let first_diff = (0..frames).position(|i| {
                let lanes: f64 = (unity.iter().zip(gains))
                    .map(|(lane, gain)| f64::from(gain) * lane[i])
                    .sum();
                got[i] != lanes
            });
            assert_eq!(first_diff, None, "{c:?}: lanes off their gains");
        }
        for ((below, low), (above, high)) in tiers.iter().zip(&tiers[1..]) {
            let between = controls.with_intensity(f32::midpoint(*below, *above));
            assert_eq!(
                Lane::ALL.map(|lane| audition::lane_gain(lane, between)),
                std::array::from_fn(|i| f32::midpoint(low[i], high[i])),
                "{between:?} isn't halfway between its anchors' gains"
            );
        }
    }

    #[test]
    fn the_limiter_is_a_rare_backstop_at_every_corner_across_a_song_boundary() {
        // opinion: the ceiling is a rare backstop, as pixtuoid's bus limiter
        // has been, so the limiter turns down few frames, and not far
        const MOST_LIMITED_SHARE: f64 = 0.001;
        const DEEPEST_REDUCTION_DB: f64 = 1.0;
        let corners: Vec<Controls> = (0..4u8)
            .map(|bits| {
                let on = |bit: u8| f32::from((bits >> bit) & 1);
                Controls::default()
                    .with_daylight(on(0))
                    .with_intensity(on(1))
            })
            .collect();
        // each corner's song into the opposite corner's, whose first phrase
        // the first one's tails ring over
        let runs: Vec<(u64, Controls, Controls)> = (0..2)
            .flat_map(|seed| {
                (corners.iter().zip(corners.iter().rev())).map(move |(&a, &b)| (seed, a, b))
            })
            .collect();
        let songs: Vec<(u64, u64, Controls)> = runs
            .iter()
            .flat_map(|&(seed, a, b)| [(seed, 0, a), (seed, 1, b)])
            .collect();
        assert_spans_a_form(&songs);
        let heard: Vec<Heard> = std::thread::scope(|scope| {
            let runs: Vec<_> = (runs.iter())
                .map(|&(seed, a, b)| {
                    scope.spawn(move || {
                        let span = audition::song_len(seed, 0, a) + phrase_frames(seed, 1, b);
                        // past song 0's last latch, so it plays its corner to
                        // its end and the next song latches the opposite one
                        let bars = audition::bar_frames(seed, 0, a);
                        let last = bars[bars.len() - 1]
                            - crate::synth::samples_at(ANTICIPATION_S, SAMPLE_RATE);
                        let mut p = Performance::new(seed, a);
                        let mut heard = Heard::default();
                        while heard.played < span {
                            if heard.played == last + 1 {
                                p.set_controls(b);
                            }
                            let until = if heard.played <= last { last + 1 } else { span };
                            heard.play(&mut p, until - heard.played);
                            if heard.first.is_none() {
                                heard.first = p.schedule.playing().cloned();
                            }
                        }
                        heard.second = p.schedule.playing().cloned();
                        heard
                    })
                })
                .collect();
            runs.into_iter()
                .map(|run| run.join().expect("a run panicked"))
                .collect()
        });
        assert!(
            heard.iter().all(|h| h.loudest > 0.0),
            "a run plays silence, which no ceiling limits"
        );
        let unpaired: Vec<String> = (runs.iter().zip(&heard))
            .filter(|((seed, a, b), h)| {
                h.first.as_ref() != Some(&audition::song_score(*seed, 0, *a))
                    || h.second.as_ref() != Some(&audition::song_score(*seed, 1, *b))
            })
            .map(|((seed, a, b), _)| format!("seed {seed}, {a:?} into {b:?}"))
            .collect();
        assert!(
            unpaired.is_empty(),
            "runs that didn't play their corner, then the opposite one: {unpaired:#?}"
        );
        let off: Vec<String> = (runs.iter().zip(&heard))
            .filter(|(_, h)| {
                h.limited_share() > MOST_LIMITED_SHARE
                    || h.deepest_db() > DEEPEST_REDUCTION_DB
                    || h.caught > 0
            })
            .map(|((seed, a, b), h)| format!("seed {seed}, {a:?} into {b:?}: {h:?}"))
            .collect();
        assert!(
            off.is_empty(),
            "the ceiling did more than back the mix up: {off:#?}"
        );
    }

    /// What one run's ceiling did.
    #[derive(Debug, Default)]
    struct Heard {
        played: usize,
        /// The loudest sample into the limiter.
        loudest: f64,
        /// Frames the limiter turned down, and the least gain it played.
        limited: usize,
        least_gain: Option<f64>,
        /// Samples the clamp changed after the limiter.
        caught: usize,
        /// The first song's score, and the second's.
        first: Option<audition::Score>,
        second: Option<audition::Score>,
    }

    /// What the ceiling did to a stretch [`Performance::render_probed`]
    /// played.
    #[derive(Default)]
    struct Ceilinged {
        loudest: f64,
        gains: Vec<f64>,
        limited: Vec<[f64; 2]>,
    }

    impl Probe for Ceilinged {
        fn step(&mut self, _: &[Vec<f64>; LANES], _: &[f64]) {}

        fn gain(&mut self, gain: f64) {
            self.gains.push(gain);
        }

        fn mixed(&mut self, frames: &[[f64; 2]]) {
            self.loudest = (frames.iter().flatten()).fold(self.loudest, |m, x| m.max(x.abs()));
        }

        fn limited(&mut self, frames: &[[f64; 2]]) {
            self.limited.extend_from_slice(frames);
        }
    }

    impl Heard {
        /// Renders `n` frames of `p` at most [`BLOCK`] frames per call, hearing
        /// what its ceiling did to each, so no probe holds a whole run's gains
        /// and limited frames at once.
        fn play(&mut self, p: &mut Performance, n: usize) {
            let mut out = vec![Frame::default(); BLOCK];
            for k in (0..n).step_by(BLOCK).map(|at| BLOCK.min(n - at)) {
                let mut probe = Ceilinged::default();
                p.render_probed(&mut out[..k], &mut probe);
                self.loudest = self.loudest.max(probe.loudest);
                for ((&gain, &limited), &clamped) in
                    probe.gains.iter().zip(&probe.limited).zip(&out[..k])
                {
                    self.hear(gain, clamped, limited);
                }
            }
        }

        fn hear(&mut self, gain: f64, clamped: [f32; 2], limited: [f64; 2]) {
            self.played += 1;
            if gain < 1.0 {
                self.limited += 1;
                self.least_gain = Some(self.least_gain.map_or(gain, |g| g.min(gain)));
            }
            self.caught += usize::from(clamped != limited.map(|x| x as f32));
        }

        fn limited_share(&self) -> f64 {
            self.limited as f64 / self.played as f64
        }

        fn deepest_db(&self) -> f64 {
            self.least_gain.map_or(0.0, |g| -20.0 * g.log10())
        }
    }

    #[test]
    fn render_plays_the_mid_and_side_limited_and_clamped() {
        let (seed, c) = (8, Controls::default().with_intensity(1.0));
        let frames = 10 * SAMPLE_RATE as usize;
        let got = next(&mut Performance::new(seed, c), frames);
        let (mut mix, Parts { dry, side, plate }) = mixed(&mut Performance::new(seed, c), frames);
        // the dry lanes and the plates as the mid, the side added left and
        // taken right
        let apart = (0..frames).position(|i| {
            let (mid, gain) = (dry[i] + plate[i], Performance::MASTER_GAIN);
            mix[i] != [(mid + side[i]) * gain, (mid - side[i]) * gain]
        });
        assert_eq!(apart, None, "the mix plays off its mid and side");
        assert!(
            plate.iter().any(|&x| x != 0.0) && side.iter().any(|&s| s != 0.0),
            "no plate or no side plays, so nothing proves the mix"
        );
        let mut ceiling = Ceiling::new(SAMPLE_RATE);
        ceiling.limit(&mut mix);
        let first_diff = (got.iter().zip(&mix)).position(|(frame, x)| {
            frame.map(f32::to_bits) != x.map(|x| ceiling.clamp(x).to_bits())
        });
        assert_eq!(first_diff, None);
    }

    /// `frames` frames of `seed` from `controls`, in calls of `sizes` and then
    /// one for the rest, each of `asks` made once its frame count has played,
    /// which splits the call it falls in.
    fn play(
        seed: u64,
        controls: Controls,
        asks: &[(usize, Controls)],
        sizes: &[usize],
        frames: usize,
    ) -> Vec<Frame> {
        play_from(Performance::new(seed, controls), asks, sizes, frames)
    }

    /// [`play`] from `p`.
    fn play_from(
        mut p: Performance,
        asks: &[(usize, Controls)],
        sizes: &[usize],
        frames: usize,
    ) -> Vec<Frame> {
        let mut out = Vec::with_capacity(frames);
        let mut asks = asks.iter().peekable();
        let mut sizes = sizes.iter();
        let mut left = 0;
        while out.len() < frames {
            while let Some(&&(at, c)) = asks.peek()
                && at == out.len()
            {
                p.set_controls(c);
                asks.next();
            }
            if left == 0 {
                left = sizes.next().copied().unwrap_or(frames);
            }
            let until = asks.peek().map_or(frames, |&&(at, _)| at);
            let n = left.min(until - out.len());
            out.extend(next(&mut p, n));
            left -= n;
        }
        assert_eq!(p.position(), frames as u64);
        out
    }

    #[test]
    fn render_plays_the_same_frames_however_the_calls_chunk_them() {
        let busy = Controls::default().with_intensity(1.0);
        // rain asked mid-song, so its ramps cross a seam
        let order = [
            Controls::default(),
            night().with_rain(1.0),
            busy.with_rain(0.5),
        ];
        let seed = spanning_seed(|seed| [0, 1, 2].map(|k| (seed, k, order[k as usize])).to_vec());
        let lens = [0, 1, 2].map(|k| audition::song_len(seed, k, order[k as usize]));
        let bounds = [lens[0], lens[0] + lens[1]];
        // each song asks for the next one's controls halfway through
        let asks = [(lens[0] / 2, order[1]), (bounds[0] + lens[1] / 2, order[2])];
        // through song 2's first phrase, past every tail of song 1
        let span = bounds[1] + phrase_frames(seed, 2, order[2]);
        let whole = play(seed, order[0], &asks, &[], span);
        assert!(
            [0, bounds[0], bounds[1]]
                .windows(2)
                .all(|w| audible(&whole[w[0]..w[1]]))
                && audible(&whole[bounds[1]..]),
            "an invariance over silence proves nothing"
        );
        let mut rng = NoiseStream::new(1);
        let (mut random, mut total) = (Vec::new(), 0);
        while total < span {
            let size = match (rng.unit() * 4.0) as u32 {
                0 => 1,
                1 => 127,
                2 => 4096,
                _ => 1 + (rng.unit() * 20_000.0) as usize,
            };
            total += size;
            random.push(size);
        }
        let [b0, b1] = bounds;
        // song 0's latch frames, the night's grade ramping from the first
        // past its ask
        let anticipation = crate::synth::samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let latches: Vec<usize> = (audition::bar_frames(seed, 0, order[0]).iter().skip(1))
            .map(|bar| bar - anticipation)
            .collect();
        let cut_at = |cuts: &[usize]| -> Vec<usize> {
            (cuts.iter().scan(0, |at, &cut| {
                let size = cut - *at;
                *at = cut;
                Some(size)
            }))
            .filter(|&size| size > 0)
            .collect()
        };
        let beside: Vec<usize> = latches.iter().flat_map(|&l| [l - 1, l + 1]).collect();
        let block = crate::stream::lanes::COEFF_BLOCK;
        let chunkings = [
            ("random sizes", random),
            ("one frame at each boundary", vec![b0, 1, b1 - b0 - 1, 1]),
            (
                "a call across each boundary",
                vec![b0 - 63, 127, b1 - b0 - 127, 127],
            ),
            ("cut at each latch", cut_at(&latches)),
            ("a frame either side of each latch", cut_at(&beside)),
            (
                "a frame off each coefficient block",
                [block - 1, block + 1].repeat(span / (2 * block) + 1),
            ),
        ];
        let off: Vec<String> = std::thread::scope(|scope| {
            let runs: Vec<_> = (chunkings.iter())
                .map(|(name, sizes)| {
                    let got = scope.spawn(|| play(seed, order[0], &asks, sizes, span));
                    (name, got)
                })
                .collect();
            runs.into_iter()
                .filter_map(|(name, got)| {
                    let got = got.join().expect("a run panicked");
                    first_diff(&got, &whole).map(|at| format!("{name}: frame {at}"))
                })
                .collect()
        });
        assert!(off.is_empty(), "the first frame that differs: {off:#?}");
    }

    #[test]
    fn every_edge_plays_the_same_however_it_is_chunked() {
        let c = Controls::default();
        type Kind = (&'static str, fn(&Form) -> bool);
        let kinds: [Kind; 5] = [
            ("fade-in", |f| f.intro_edge() == Some(Edge::Fade)),
            ("filtered intro", |f| f.intro_edge() == Some(Edge::Filter)),
            ("dip", |f| f.dip().is_some()),
            ("fade-out", |f| f.outro_edge() == Some(Edge::Fade)),
            ("filtered outro", |f| f.outro_edge() == Some(Edge::Filter)),
        ];
        let mut rng = NoiseStream::new(2);
        for (name, kind) in kinds {
            let seed = (0..512)
                .find(|&seed| kind(&audition::song_form(seed, 0, c)))
                .expect("a seed draws the edge");
            let whole = audition::song(seed, 0, c, &[]);
            let mut p = Performance::from_song(seed, 0, c);
            let mut chunked = Vec::with_capacity(whole.len());
            while chunked.len() < whole.len() {
                let size = (1 + (rng.unit() * 6000.0) as usize).min(whole.len() - chunked.len());
                chunked.extend(next(&mut p, size));
            }
            assert_eq!(first_diff(&chunked, &whole), None, "{name}");
        }
    }

    #[test]
    fn a_cold_start_after_a_ringing_or_fading_close_plays_as_it_does_alone() {
        type Close = (&'static str, fn(&Form) -> bool);
        let c = Controls::default();
        let closes: [Close; 2] = [
            ("ring-out", Form::rings_out),
            ("fade-out", |f| f.outro_edge() == Some(Edge::Fade)),
        ];
        for (name, closes) in closes {
            let (seed, k) = (0..64)
                .flat_map(|seed| (0..6).map(move |k| (seed, k)))
                .find(|&(seed, k)| {
                    closes(&audition::song_form(seed, k, c))
                        && audition::song_form(seed, k + 1, c).intro() == 0
                })
                .expect("a seed plays the pair");
            let mut playing = Performance::from_song(seed, k, c);
            let closing = playing.finish_song();
            let reached = playing.finish_song();
            let alone = audition::song(seed, k + 1, c, &[]);
            assert_eq!(reached.len(), alone.len(), "{name}");
            let first_phrase = phrase_frames(seed, k + 1, c);
            assert_eq!(
                first_diff(&reached[first_phrase..], &alone[first_phrase..]),
                None,
                "{name}: the cold start after its first phrase"
            );
            // the join steps no further than the closing song itself does
            let step = |frames: &[Frame]| {
                (frames.windows(2))
                    .flat_map(|w| [0, 1].map(|channel| (w[1][channel] - w[0][channel]).abs()))
                    .fold(0.0f32, f32::max)
            };
            let join: Vec<Frame> = (closing[closing.len() - BLOCK..].iter())
                .chain(&reached[..BLOCK])
                .copied()
                .collect();
            let (at_join, within) = (step(&join), step(&closing));
            assert!(
                at_join <= within,
                "{name}: the join steps {at_join}, the song {within}"
            );
        }
    }

    #[test]
    fn a_song_plays_the_same_reached_by_playback_or_alone() {
        let c = Controls::default();
        let seed = spanning_seed(|seed| {
            vec![
                (seed, 0, night().with_intensity(0.0)),
                (seed, 1, c.with_intensity(1.0)),
                (seed, 2, c),
            ]
        });
        // songs before it at other controls, which it must not remember
        let mut playing = Performance::new(seed, night().with_intensity(0.0));
        playing.finish_song();
        playing.set_controls(c.with_intensity(1.0));
        playing.finish_song();
        playing.set_controls(c);
        let reached = playing.finish_song();
        let alone = audition::song(seed, 2, c, &[]);
        assert!(audible(&alone));
        assert_eq!(reached.len(), alone.len());
        let first_phrase = phrase_frames(seed, 2, c);
        assert!(
            first_diff(&reached[..first_phrase], &alone[..first_phrase]).is_some(),
            "song 1's tails ring into song 2"
        );
        assert_eq!(
            first_diff(&reached[first_phrase..], &alone[first_phrase..]),
            None,
            "song 2 after the tails, from its second phrase"
        );
    }

    /// `song`'s gated loudness, in LUFS, which must be finite: a silent or a
    /// NaN song's would make [`audition::lufs_sd`] NaN, which no bound fails.
    fn lufs(song: &[Frame]) -> f64 {
        let [left, right] = audition::channels(song);
        let lufs = audition::gated_lufs(&[&left, &right], SAMPLE_RATE);
        assert!(lufs.is_finite(), "a song reads {lufs} LUFS");
        lufs
    }

    #[test]
    fn songs_vary_in_loudness_no_more_than_the_whole_lane_mix() {
        let off: Vec<String> = (audition::WHOLE_LANE_LUFS_SD.iter())
            .filter_map(|&(intensity, daylight, whole_lane)| {
                let c = Controls::default()
                    .with_intensity(intensity)
                    .with_daylight(daylight);
                let songs: Vec<f64> = std::thread::scope(|scope| {
                    let runs: Vec<_> = audition::LUFS_SEEDS
                        .map(|seed| {
                            scope.spawn(move || {
                                // song 0's second phrase, the first its own
                                // tails ring into, as they do every later one
                                let phrase = phrase_frames(seed, 0, c);
                                let mut p = Performance::plain(seed, c);
                                next(&mut p, phrase);
                                lufs(&next(&mut p, phrase))
                            })
                        })
                        .collect();
                    (runs.into_iter())
                        .map(|run| run.join().expect("a song panicked"))
                        .collect()
                });
                let (sd, bound) = (
                    audition::lufs_sd(&songs),
                    audition::lufs_sd_bound(whole_lane, songs.len()),
                );
                (sd > bound).then(|| format!("daylight {daylight}: {sd:.4} LU over {bound:.4}"))
            })
            .collect();
        assert!(off.is_empty(), "songs vary more: {off:#?}");
    }

    #[test]
    fn ten_minutes_of_changing_controls_play_finite() {
        // every song asks the next for other controls, so each boundary
        // changes the mood or the room
        let asks = [
            Controls::default(),
            night().with_intensity(0.0),
            Controls::default().with_intensity(1.0),
        ];
        let ten = 10 * 60 * u64::from(SAMPLE_RATE);
        // as many songs as start inside ten minutes at their own lengths
        let starting = |seed| {
            let (mut songs, mut start) = (Vec::new(), 0);
            while start < ten {
                let k = songs.len() as u64;
                let c = asks[k as usize % asks.len()];
                start += audition::song_len(seed, k, c) as u64;
                songs.push((seed, k, c));
            }
            songs
        };
        let seed = spanning_seed(starting);
        let want = starting(seed).len() as u64;
        let mut p = Performance::new(seed, asks[0]);
        let mut songs = 0;
        while p.position() < ten {
            let from = p.position();
            let song = p.finish_song();
            songs += 1;
            p.set_controls(asks[songs % asks.len()]);
            if let Some(i) = song.iter().position(|f| !f.iter().all(|v| v.is_finite())) {
                panic!("frame {} plays {:?}", from + i as u64, song[i]);
            }
            assert!(
                audible(&song),
                "song {songs} is silent: finite proves nothing"
            );
        }
        assert!(
            want > 2,
            "ten minutes crossed only {} songs' boundaries",
            want - 1
        );
        assert_eq!(songs as u64, want, "the songs ten minutes played");
    }

    #[test]
    fn a_seed_always_plays_the_same_and_seeds_play_apart() {
        let play = |seed| next(&mut Performance::new(seed, Controls::default()), 1 << 17);
        let one = play(1);
        assert_eq!(first_diff(&one, &play(1)), None);
        assert!(first_diff(&one, &play(2)).is_some());
    }

    #[test]
    fn controls_clamp_into_range_and_read_nan_as_the_default() {
        let wild = Controls {
            daylight: f32::NAN,
            intensity: 7.0,
            rain: f32::NAN,
        };
        assert_eq!(
            wild.clamped(),
            Controls {
                daylight: 1.0,
                intensity: 1.0,
                rain: 0.0,
            }
        );
        let wild = Controls {
            daylight: -0.5,
            intensity: f32::NAN,
            rain: 3.0,
        };
        assert_eq!(
            wild.clamped(),
            Controls {
                daylight: 0.0,
                intensity: 0.5,
                rain: 1.0,
            }
        );
        assert_eq!(Controls::default().rain, 0.0, "the default rains");
        assert_eq!(Controls::default().with_rain(0.3).rain, 0.3);
    }

    #[test]
    fn a_performance_hears_nan_controls_as_the_default() {
        let play = |c| next(&mut Performance::new(4, c), SAMPLE_RATE as usize);
        let day = play(Controls::default());
        let nan = Controls::default()
            .with_daylight(f32::NAN)
            .with_intensity(f32::NAN);
        assert_eq!(first_diff(&play(nan), &day), None);
        assert!(first_diff(&play(night()), &day).is_some());
        // and a bar latches them alike
        let bars = audition::bar_frames(4, 0, Controls::default());
        let busy = Controls::default().with_intensity(1.0);
        let asked = |c| self::play(4, busy, &[(bars[2], c)], &[], bars[5]);
        assert_eq!(first_diff(&asked(nan), &asked(Controls::default())), None);
    }

    /// How late the ceiling plays the mix, in frames.
    fn lookahead() -> usize {
        crate::stream::master::lookahead(SAMPLE_RATE)
    }

    #[test]
    fn a_call_is_heard_from_the_next_bars_latch_and_the_last_call_before_it_wins() {
        let (seed, c) = (6, Controls::default());
        let busy = c.with_intensity(1.0);
        let (bars, _) = plain_bars(seed, 0, c);
        let anticipation = crate::synth::samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let [previous, latch, after] = [3, 4, 5].map(|bar| bars[bar] - anticipation);
        let frames = bars[6];
        let play = |seed, c, asks: &[(usize, Controls)], sizes: &[usize], frames| {
            play_from(Performance::plain(seed, c), asks, sizes, frames)
        };
        let unasked = play(seed, c, &[], &[], frames);
        let at_latch = play(seed, c, &[(latch, busy)], &[], frames);
        let heard = first_diff(&at_latch, &unasked);
        assert!(
            heard.is_some_and(|at| at >= latch + lookahead()),
            "heard at {heard:?}, latched at {latch}"
        );
        for at in [previous + 1, previous.midpoint(latch)] {
            let early = play(seed, c, &[(at, busy)], &[], frames);
            assert_eq!(
                first_diff(&early, &at_latch),
                None,
                "a call at {at} isn't the bar's"
            );
        }
        let late = play(seed, c, &[(latch + 1, busy)], &[], frames);
        let heard = first_diff(&late, &unasked);
        assert!(
            heard.is_some_and(|at| at >= after + lookahead()),
            "a call past the latch is heard at {heard:?}, before the next bar's"
        );
        let calls = [(previous + 1, night().with_intensity(0.0)), (latch, busy)];
        assert_eq!(
            first_diff(&play(seed, c, &calls, &[], frames), &at_latch),
            None,
            "the last call didn't win"
        );
        // the first bar latches the controls a call before the first render asks for
        let mut first = Performance::plain(seed, c);
        first.set_controls(night());
        let second = SAMPLE_RATE as usize;
        assert_eq!(
            first_diff(
                &next(&mut first, second),
                &next(&mut Performance::plain(seed, night()), second)
            ),
            None,
            "a call before the first render missed the first bar"
        );
    }

    #[test]
    fn the_daylight_grades_the_playing_song_and_picks_the_next_songs_style() {
        let seed = 6;
        let (bars, boundary) = plain_bars(seed, 0, Controls::default());
        let anticipation = crate::synth::samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let latch = bars[8] - anticipation;
        let mut p = Performance::plain(seed, Controls::default());
        let mut heard = next(&mut p, latch);
        p.set_controls(night());
        heard.extend(next(&mut p, boundary - latch));
        assert_eq!(
            p.schedule.playing(),
            Some(&audition::song_score(seed, 0, Controls::default()))
        );
        let unasked = next(&mut Performance::plain(seed, Controls::default()), boundary);
        let graded = first_diff(&heard, &unasked);
        assert!(
            graded.is_some_and(|at| at >= latch + lookahead()),
            "the colour moved at {graded:?}, latched at {latch}"
        );
        next(&mut p, 1);
        assert_eq!(
            p.schedule.playing(),
            Some(&audition::song_score(seed, 1, night())),
            "the next song isn't the night's"
        );
    }

    #[test]
    fn a_song_plays_its_timeline_the_same_reached_by_playback_or_alone() {
        let c = Controls::default();
        let into = night().with_intensity(0.2).with_rain(1.0);
        let seed = spanning_seed(|seed| vec![(seed, 0, c), (seed, 1, into)]);
        let k0 = audition::bar_frames(seed, 0, c);
        let anticipation = crate::synth::samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let boundary = audition::song_len(seed, 0, c);
        // asked at song 0's last latch, so its last bar plays `into` and song
        // 1 starts under it, while song 0's rain still ramps
        let last = k0[k0.len() - 1] - anticipation;
        let mut playing = Performance::new(seed, c);
        next(&mut playing, last);
        playing.set_controls(into);
        next(&mut playing, boundary - last);
        let k1 = audition::bar_frames(seed, 1, into);
        let calls = [
            (k1[3], into.with_intensity(1.0)),
            (k1[9], c.with_daylight(0.3)),
            (k1[12], c.with_rain(0.4)),
        ];
        let mut reached = Vec::new();
        for &(at, controls) in &calls {
            reached.extend(next(&mut playing, at - reached.len()));
            playing.set_controls(controls);
        }
        reached.extend(playing.finish_song());
        let alone = audition::song(seed, 1, into, &calls);
        assert_eq!(reached.len(), alone.len());
        let first_phrase = phrase_frames(seed, 1, into);
        assert!(
            first_diff(&reached[..first_phrase], &alone[..first_phrase]).is_some(),
            "song 0's tails ring into song 1"
        );
        assert_eq!(
            first_diff(&reached[first_phrase..], &alone[first_phrase..]),
            None,
            "song 1 after the tails, from its second phrase"
        );
    }

    #[test]
    fn the_ceiling_stays_a_backstop_under_random_timelines_across_seams() {
        // opinion, as the corners' row: few frames turned down, and not far
        const MOST_LIMITED_SHARE: f64 = 0.001;
        const DEEPEST_REDUCTION_DB: f64 = 1.0;
        // the timelines' random intensities are above 0, where every song
        // plays the form it draws
        assert_spans_a_form(
            &(0..4)
                .flat_map(|seed| (0..3).map(move |k| (seed, k, Controls::default())))
                .collect::<Vec<_>>(),
        );
        let runs: Vec<Heard> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..4u64)
                .map(|seed| {
                    scope.spawn(move || {
                        let mut rng = NoiseStream::new(seed + 40);
                        let span = (0..3)
                            .map(|k| audition::song_len(seed, k, Controls::default()))
                            .sum::<usize>();
                        let mut p = Performance::new(seed, Controls::default());
                        let mut heard = Heard::default();
                        let mut next_call = 0;
                        while heard.played < span {
                            if heard.played >= next_call {
                                p.set_controls(
                                    Controls::default()
                                        .with_daylight(rng.unit())
                                        .with_intensity(rng.unit())
                                        .with_rain(rng.unit()),
                                );
                                next_call += 1 + (rng.unit() * 4.0 * SAMPLE_RATE as f32) as usize;
                            }
                            let n = (span - heard.played).min(next_call - heard.played);
                            heard.play(&mut p, n);
                        }
                        heard
                    })
                })
                .collect();
            runs.into_iter()
                .map(|run| run.join().expect("a run panicked"))
                .collect()
        });
        let off: Vec<String> = (runs.iter().enumerate())
            .filter(|(_, h)| {
                h.loudest == 0.0
                    || h.limited_share() > MOST_LIMITED_SHARE
                    || h.deepest_db() > DEEPEST_REDUCTION_DB
                    || h.caught > 0
            })
            .map(|(seed, h)| format!("seed {seed}: {h:?}"))
            .collect();
        assert!(
            off.is_empty(),
            "the ceiling did more than back the mix up: {off:#?}"
        );
    }

    /// The Rust API Guidelines' C-DEBUG-NONEMPTY
    /// (<https://rust-lang.github.io/api-guidelines/debuggability.html#debug-representation-is-never-empty-c-debug-nonempty>).
    #[test]
    fn a_performances_debug_is_never_empty() {
        let performance = Performance::new(1, Controls::default());
        assert!(format!("{performance:?}").starts_with("Performance {"));
    }
}
