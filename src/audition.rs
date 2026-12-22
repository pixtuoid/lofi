//! Score access and per-lane renders for lofi's own tools (`examples/`,
//! `bench/`) to solo, mute and measure, and the loudness bounds lofi's gates
//! share. Not a contract: any release may change it.

use std::collections::VecDeque;
use std::ops::Range;

mod loudness;

pub use loudness::{channels, fold, gated_lufs};

pub use crate::compose::Lane;
pub use crate::compose::{BASS_LOW, Form, OCTAVE, Score, spans_a_form};
pub use crate::stream::master::{TIER_INTENSITIES, lane_gain};
pub use crate::stream::schedule::{bar_frames, song_bars, song_form, song_score};
pub use crate::synth::{render_lane, samples_at};

use crate::style::{HIPHOP, SLEEP};

/// Each style's name, the tools' `--style` vocabulary, paired with a daylight
/// that plays it.
pub const STYLES: [(&str, f32); 2] = [(HIPHOP.name, 1.0), (SLEEP.name, 0.0)];

/// Each lane's noise for a whole-lane take seeded at `seed`: one fork of the
/// seed's stream a lane, in [`Lane::ALL`] order, as a stream song gives each
/// lane's cues one, so what one lane draws moves no other lane's draws.
pub fn lane_noise(seed: u64) -> [crate::dsp::NoiseStream; Lane::ALL.len()] {
    let mut noise = crate::dsp::NoiseStream::new(seed);
    Lane::ALL.map(|_| noise.fork())
}

/// `score` as a room whose drums don't sound plays it.
pub fn unbeaten(score: &Score) -> Score {
    score.unbeaten()
}

/// [`render_lane`] with the gains its peak normalizations applied, `[in,
/// out]`, which the stream's staging stands in for.
pub fn staged_lane(
    score: &Score,
    lane: Lane,
    rng: &mut crate::dsp::NoiseStream,
) -> (Vec<f32>, [f32; 2]) {
    let staged = crate::synth::staged_lane(score, lane, rng);
    (staged.buf, staged.gains)
}

/// The stream's staging of `lane` in `score`'s style: its fixed gains `[in,
/// out]`, which stand in for those [`staged_lane`] reports.
pub fn staging(score: &Score, lane: Lane) -> [f64; 2] {
    score.style.staging[lane as usize]
}

/// `lane`'s send into the plate in dB, and how far under its dry lane that
/// puts its return on the fold, in LU; `None` for a lane kept dry.
pub fn plate_wet(lane: Lane) -> Option<(f64, f64)> {
    crate::stream::plate::wet(lane)
}

/// A song's plate's return to `send` at unity from its first frame, dipping
/// under `score`'s kicks loop after loop as a playing song's does: the plate
/// is linear, so a lane's own return is the plate on that lane alone.
pub fn plate_return(score: &Score, send: &[f32]) -> Vec<Frame> {
    let mut out = [Vec::new(), Vec::new()];
    let send: Vec<f64> = send.iter().map(|&x| f64::from(x)).collect();
    crate::stream::plate::Plate::new(SAMPLE_RATE).process(&send, &mut out);
    let loop_len = samples_at(score.loop_secs(), SAMPLE_RATE);
    let kicks: Vec<usize> = (0..=send.len() / loop_len)
        .flat_map(|k| {
            let onsets = kicks(&score.drums);
            onsets
                .into_iter()
                .map(move |at| k * loop_len + samples_at(at, SAMPLE_RATE))
        })
        .collect();
    let mut duck = Duck::new(
        &kicks,
        SIDECHAIN_DB,
        SIDECHAIN_ATTACK_S,
        SIDECHAIN_RELEASE_S,
        SAMPLE_RATE,
    );
    duck.reach(send.len(), true);
    let [left, right] = out;
    (left.into_iter().zip(right).enumerate())
        .map(|(n, (l, r))| {
            let gain = duck.gain(n);
            [(l * gain) as f32, (r * gain) as f32]
        })
        .collect()
}

use crate::compose::kicks;
use crate::dsp::SAMPLE_RATE;
use crate::perform::Probe;
use crate::stream::LANES;
use crate::stream::lanes::Duck;
use crate::stream::master::lookahead;
use crate::synth::{SIDECHAIN_ATTACK_S, SIDECHAIN_DB, SIDECHAIN_RELEASE_S};
use crate::{Controls, Frame, Performance};

/// Song `k` of `seed`'s run, from its first bar to the next song's, played
/// from `controls` with no earlier song ringing into it, each of `calls`
/// made to [`Performance::set_controls`] once its frame of the song has
/// played.
///
/// # Panics
///
/// If `calls` aren't in order, or one falls at or past the song's end, which
/// would render a frame twice or another song's.
pub fn song(seed: u64, k: u64, controls: Controls, calls: &[(usize, Controls)]) -> Vec<Frame> {
    assert!(calls.is_sorted_by_key(|&(at, _)| at), "calls out of order");
    // a call before the first render picks the song, as `set_controls` says
    let first = calls.iter().take_while(|&&(at, _)| at == 0).count();
    let (controls, calls) = (
        calls[..first].last().map_or(controls, |&(_, c)| c),
        &calls[first..],
    );
    let len = song_len(seed, k, controls);
    assert!(
        calls.iter().all(|&(at, _)| at < len),
        "a call at or past the song's {len} frames"
    );
    let mut performance = Performance::from_song(seed, k, controls);
    let mut played = Vec::new();
    for &(at, controls) in calls {
        let mut frames = vec![Frame::default(); at - played.len()];
        performance.render(&mut frames);
        played.extend(frames);
        performance.set_controls(controls);
    }
    played.extend(performance.finish_song());
    played
}

/// How many frames song `k` of `seed`'s run lasts under `controls`: where
/// the next song's first bar falls, without rendering a frame.
pub fn song_len(seed: u64, k: u64, controls: Controls) -> usize {
    crate::stream::schedule::song_len(seed, k, controls, SAMPLE_RATE)
}

/// A performance's mix as the sum it is, on the fold a spectrum reads:
/// each lane's dry sum and the plate's return, as the ceiling played them,
/// so a frame's stems sum to its fold but for the rounding each takes.
#[derive(Debug)]
pub struct Stems {
    /// Each stem of the mix the ceiling has yet to play, the lanes then the
    /// plate, starting with the silence it plays first.
    pending: VecDeque<([f64; LANES], f64)>,
    lanes: [Vec<f32>; LANES],
    plate: Vec<f32>,
}

impl Default for Stems {
    /// The stems of a performance yet to play a frame.
    fn default() -> Self {
        Self {
            pending: VecDeque::from(vec![([0.0; LANES], 0.0); lookahead(SAMPLE_RATE)]),
            lanes: std::array::from_fn(|_| Vec::new()),
            plate: Vec::new(),
        }
    }
}

impl Stems {
    /// `performance.render(out)`, each frame's stems added after the ones
    /// before.
    ///
    /// # Panics
    ///
    /// If `performance` rendered frames these stems didn't, which they would
    /// misplace.
    pub fn render(&mut self, performance: &mut Performance, out: &mut [Frame]) {
        assert_eq!(
            performance.position(),
            self.plate.len() as u64,
            "the performance rendered frames these stems didn't"
        );
        performance.render_probed(out, self);
    }

    /// Each lane's stem, in [`Lane::ALL`] order.
    pub fn lanes(&self) -> &[Vec<f32>; LANES] {
        &self.lanes
    }

    /// The plate's return.
    pub fn plate(&self) -> &[f32] {
        &self.plate
    }
}

impl Probe for Stems {
    fn step(&mut self, lanes: &[Vec<f64>; LANES], plate: &[f64]) {
        self.pending.extend(
            (plate.iter().enumerate()).map(|(i, &x)| (lanes.each_ref().map(|lane| lane[i]), x)),
        );
    }

    fn gain(&mut self, gain: f64) {
        // the ceiling plays no frame it hasn't been given
        let (lanes, plate) = self.pending.pop_front().unwrap_or_default();
        let heard = |x: f64| (x * Performance::MASTER_GAIN * gain) as f32;
        for (stem, x) in self.lanes.iter_mut().zip(lanes) {
            stem.push(heard(x));
        }
        self.plate.push(heard(plate));
    }
}

/// `buf` zero-padded to the next power of two through [`dsp`](crate::dsp)'s
/// FFT in f64, `(re, im)`: a whole take's spectrum, whose millions of bins a
/// tool sums past what f32 would keep.
pub fn transform(buf: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let n = buf.len().next_power_of_two();
    let mut re: Vec<f64> = buf.iter().map(|&v| f64::from(v)).collect();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    crate::dsp::fft(&mut re, &mut im, &crate::dsp::twiddles(n), false);
    (re, im)
}

/// The gated loudness `lofi_audition` renders a mix take at, its peak allowing,
/// so a blind A/B compares takes, not gain: inside LOFI-BIBLE.md §4's loudness
/// target.
pub const TARGET_LUFS: f64 = -16.0;

/// The seeds [`WHOLE_LANE_LUFS_SD`] was measured over, each seed's first
/// song.
pub const LUFS_SEEDS: Range<u64> = 0..24;

/// The seeds `lofi_measure --pins` takes the stream's staging over, each
/// seed's first song: a texture bed's peak, which its gain follows, is its
/// loudest few pops, so fewer seeds' median wanders with them.
pub const STAGING_SEEDS: Range<u64> = 0..256;

/// How much the whole-lane mix's gated loudness varied across
/// [`LUFS_SEEDS`], as [`lufs_sd`] reads it, at an intensity and a daylight:
/// `(intensity, daylight, LU)`. What lofi played before it streamed, which a
/// `Performance`'s phrase, unarranged, varies no more than: `lofi_measure
/// --pins` prints it beside this. A non-regression, not a target: a row stays
/// where a run reads higher, since a rise only the whole-lane chain shows would
/// loosen the stream's bound.
pub const WHOLE_LANE_LUFS_SD: [(f32, f32, f64); 2] = [
    (TIER_INTENSITIES[1], 1.0, 0.2702),
    (TIER_INTENSITIES[1], 0.0, 0.8525),
];

/// The most `songs` songs' loudness may vary against `reference`, a row of
/// [`WHOLE_LANE_LUFS_SD`]: two standard errors of the
/// difference over it, of two sample standard deviations each with a
/// standard error of about σ/√(2(n−1)) when the sample is normal (eq. 3 of
/// <https://web.eecs.umich.edu/~fessler/papers/files/tr/stderr.pdf>).
/// That the songs' loudness is normal is assumed, not measured.
pub fn lufs_sd_bound(reference: f64, songs: usize) -> f64 {
    let variance = |n: f64| 1.0 / (2.0 * (n - 1.0));
    let measured = (LUFS_SEEDS.end - LUFS_SEEDS.start) as f64;
    let se = (variance(measured) + variance(songs as f64)).sqrt();
    reference * (1.0 + 2.0 * se)
}

/// How much `lufs` vary: their sample standard deviation, in LU.
pub fn lufs_sd(lufs: &[f64]) -> f64 {
    let n = lufs.len() as f64;
    let mean = lufs.iter().sum::<f64>() / n;
    (lufs.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_name_every_style() {
        let named = STYLES.map(|(name, _)| name);
        assert_eq!(named, crate::style::STYLES.map(|style| style.name));
    }

    #[test]
    fn every_lane_draws_its_own_noise() {
        let firsts: Vec<f32> = lane_noise(9).iter_mut().map(|noise| noise.unit()).collect();
        for (i, a) in firsts.iter().enumerate() {
            assert!(
                firsts[i + 1..].iter().all(|b| a != b),
                "two lanes share a stream: {firsts:?}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "calls out of order")]
    fn a_song_refuses_calls_out_of_order() {
        let c = Controls::default();
        song(1, 0, c, &[(2000, c), (1000, c)]);
    }

    #[test]
    fn a_call_at_frame_0_picks_the_song_and_bounds_its_calls() {
        let (day, night) = (Controls::default(), Controls::default().with_daylight(0.0));
        let (seed, night_len) = (5, song_len(5, 0, night));
        assert!(
            song_len(seed, 0, day) < night_len,
            "seed 5's night song is no longer"
        );
        // the last of the frame-0 calls wins, as before any latch
        let late = [(0, day), (0, night), (night_len - 1, night)];
        assert_eq!(song(seed, 0, day, &late), song(seed, 0, night, &late[2..]));
    }

    #[test]
    fn a_takes_stems_sum_to_its_fold() {
        // f32's rounding, of each stem and of the frame it sums to
        let rounding = 8.0 * f64::from(f32::EPSILON);
        let (seed, busy) = (8, Controls::default().with_intensity(1.0));
        let frames = 20 * SAMPLE_RATE as usize;
        // in two renders, night asked for between them
        let take = |render: &mut dyn FnMut(&mut Performance, &mut [Frame])| {
            let mut performance = Performance::new(seed, busy);
            let mut out = vec![Frame::default(); frames];
            let (head, tail) = out.split_at_mut(frames / 2);
            render(&mut performance, head);
            performance.set_controls(busy.with_daylight(0.0));
            render(&mut performance, tail);
            out
        };
        let mut stems = Stems::default();
        let got = take(&mut |p, out| stems.render(p, out));
        let want = take(&mut |p, out| p.render(out));
        let first_diff =
            (got.iter().zip(&want)).position(|(a, b)| a.map(f32::to_bits) != b.map(f32::to_bits));
        assert_eq!(first_diff, None, "the stems' render played other frames");
        assert!(stems.plate().iter().any(|&x| x != 0.0), "no plate plays");
        let fold = fold(&want);
        let off = (0..frames).position(|i| {
            let sum = stems
                .lanes()
                .iter()
                .map(|stem| f64::from(stem[i]))
                .sum::<f64>()
                + f64::from(stems.plate()[i]);
            (sum - f64::from(fold[i])).abs() > rounding
        });
        assert_eq!(off, None);
    }

    #[test]
    fn a_stem_plays_as_late_as_the_ceiling_and_at_its_gain() {
        // no take turns the ceiling down soon enough to test in one
        let (late, gain) = (lookahead(SAMPLE_RATE), 0.5);
        let lanes: [Vec<f64>; LANES] = std::array::from_fn(|k| vec![k as f64 + 1.0]);
        let mut stems = Stems::default();
        stems.step(&lanes, &[2.0]);
        for _ in 0..late {
            stems.gain(1.0);
        }
        stems.gain(gain);
        let heard = |x: f64| (x * Performance::MASTER_GAIN * gain) as f32;
        let silent = |stem: &[f32]| stem[..late].iter().all(|&x| x == 0.0);
        assert!(stems.lanes().iter().all(|stem| silent(stem)) && silent(stems.plate()));
        assert_eq!(
            stems.lanes().each_ref().map(|stem| stem[late]),
            std::array::from_fn(|k| heard(k as f64 + 1.0))
        );
        assert_eq!(stems.plate()[late], heard(2.0));
    }

    #[test]
    #[should_panic(expected = "rendered frames these stems didn't")]
    fn stems_refuse_a_performance_already_playing() {
        let mut performance = Performance::new(1, Controls::default());
        performance.render(&mut [Frame::default(); 1]);
        Stems::default().render(&mut performance, &mut [Frame::default(); 1]);
    }

    #[test]
    #[should_panic(expected = "a call at or past the song's")]
    fn a_song_refuses_a_call_past_its_end() {
        let c = Controls::default();
        song(1, 0, c, &[(song_len(1, 0, c), c)]);
    }

    /// Three readings a unit apart spread by exactly one over n − 1, the
    /// sample's divisor, where the population's would read √(2/3).
    #[test]
    fn lufs_vary_by_their_sample_standard_deviation() {
        assert_eq!(lufs_sd(&[-23.0, -24.0, -25.0]), 1.0);
    }

    /// Worked from [`lufs_sd_bound`]'s doc apart from its code, and at a
    /// second song count, since at the measured count a bound that ignored
    /// `songs` would pass.
    #[test]
    fn the_loudness_bound_is_two_standard_errors_over_the_reference() {
        let measured = LUFS_SEEDS.count();
        let relative = |n: usize| (2.0 * (n as f64 - 1.0)).sqrt().recip();
        for &(.., reference) in &WHOLE_LANE_LUFS_SD {
            for songs in [measured, 6] {
                let se = reference * relative(measured).hypot(relative(songs));
                let want = reference + 2.0 * se;
                let got = lufs_sd_bound(reference, songs);
                assert!(
                    (got - want).abs() < 1e-12,
                    "{songs} songs against {reference} LU: {got}, not {want}"
                );
            }
        }
    }
}
