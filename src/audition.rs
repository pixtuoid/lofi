//! Score access and per-lane renders for lofi's own tools (`tools/`, `bench/`
//! and `examples/`) to solo, mute and measure, and the loudness bounds lofi's gates
//! share. Not a contract: any release may change it.

use std::collections::VecDeque;
use std::ops::Range;

mod loudness;

pub use loudness::{channels, fold, gated_lufs, mono_lufs};
#[cfg(test)]
pub(crate) use loudness::{loudest_lufs, momentary_lufs};

pub use crate::compose::Lane;
pub use crate::compose::{BASS_LOW, Form, OCTAVE, Score, spans_a_form};
pub use crate::stream::master::TIER_INTENSITIES;
pub use crate::stream::plate::wet as plate_wet;
pub use crate::stream::schedule::{bar_frames, song_form, song_score};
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

/// `lane`'s gain in a song that starts under `controls`.
pub fn lane_gain(lane: Lane, controls: Controls) -> f32 {
    master::lane_gain(song_style(controls), lane, controls.intensity)
}

/// `db` decibels as an amplitude gain, as the engine converts them.
pub fn gain_of_db(db: f64) -> f64 {
    crate::dsp::gain_of_db(db)
}

/// `score` as a room whose drums don't sound plays it.
pub fn unbeaten(score: &Score) -> Score {
    score.unbeaten()
}

use crate::dsp::SAMPLE_RATE;
use crate::perform::Probe;
use crate::stream::LANES;
use crate::stream::master::{self, lookahead};
use crate::stream::schedule::{lane_and_return, song_style};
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

/// How far each wet lane's plate return at unity reads under the lane on the
/// fold, in LU: a reading for each of `PLATE_SEEDS` in each of [`STYLES`],
/// which the plate's sends are set from. They are read in the empty room,
/// where a form rests none of them and no kick dips one.
pub fn returns_under() -> Vec<(Lane, Vec<f64>)> {
    let sent = (Lane::ALL.into_iter()).filter(|&lane| plate_wet(lane).is_some());
    sent.map(|lane| {
        let read = STYLES.into_iter().flat_map(|(_, daylight)| {
            let controls = Controls::default()
                .with_daylight(daylight)
                .with_intensity(TIER_INTENSITIES[0]);
            PLATE_SEEDS.map(move |seed| return_under(seed, controls, lane))
        });
        (lane, read.collect())
    })
    .collect()
}

/// How far under `lane` its plate return at unity reads, as `seed`'s first
/// song plays the two under `controls`: over the song's second phrase, the
/// first one its own tails ring into.
fn return_under(seed: u64, controls: Controls, lane: Lane) -> f64 {
    let phrase = samples_at(song_score(seed, 0, controls).phrase_secs(), SAMPLE_RATE);
    let (dry, wet) = lane_and_return(seed, 0, controls, lane, 2 * phrase);
    mono_lufs(&dry[phrase..]) - mono_lufs(&wet[phrase..])
}

/// The median of `values`, the middle two's mean when they are even.
pub fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[mid - 1], values[mid])
    } else {
        values[mid]
    }
}

/// The gated loudness `lofi_audition` renders a mix take at, its peak allowing,
/// so a blind A/B compares takes, not gain: inside LOFI-BIBLE.md §4's loudness
/// target.
pub const TARGET_LUFS: f64 = -16.0;

/// The seeds [`WHOLE_LANE_LUFS_SD`] was measured over, each seed's first
/// song.
pub const LUFS_SEEDS: Range<u64> = 0..24;

/// The seeds the plate's sends were measured over, each seed's first song.
const PLATE_SEEDS: Range<u64> = 0..6;

/// How much the whole-lane mix's gated loudness varied across
/// [`LUFS_SEEDS`], as [`lufs_sd`] reads it, at an intensity and a daylight:
/// `(intensity, daylight, LU)`. A `Performance`'s phrase, unarranged, varies
/// no more than [`lufs_sd_bound`] allows over it: `lofi_measure --pins` prints
/// today's beside this. A non-regression, not a target: a run re-pins a row,
/// but not for a rise the stream's songs don't share, which would only loosen
/// their bound.
pub const WHOLE_LANE_LUFS_SD: [(f32, f32, f64); 2] = [
    (TIER_INTENSITIES[1], 1.0, 0.4367),
    (TIER_INTENSITIES[1], 0.0, 0.2768),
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
    use crate::dsp::bandpass;
    use crate::stream::plate;
    use crate::synth::AUDIBLE_STEP_DB;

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
        let seed = (0..512)
            .find(|&seed| song_len(seed, 0, day) < song_len(seed, 0, night))
            .expect("a seed whose night song is the longer");
        let night_len = song_len(seed, 0, night);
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

    /// A note of sleep's comp or lead seldom lifts the whole of its mix, as the
    /// owner heard one do: what covers a note is the rest of the mix, so another
    /// lane turned down brings it out as surely as its own turned up.
    #[test]
    fn sleeps_notes_seldom_lift_its_mix() {
        const SONGS: u64 = 3;
        const BODY_S: usize = 60;
        // what counts as lifted, in LU: by the note's lane, and over the song's
        // median (opinion)
        const LIFTED_LU: f64 = 3.0;
        // the most blocks that may be lifted, as a share: under what the mix
        // reads with the pad set back without the comp, the lead or both (the PR
        // that added this holds the readings)
        const MOST: f64 = 0.001;
        // with the bass's fundamentals in, the comp turned back up would pass
        let level = |x: &[f32]| momentary_lufs(&bandpass(x, 100.0, 20_000.0));
        let night = Controls::default().with_daylight(0.0);
        let (mut lifted, mut blocks) = (0, 0);
        for controls in TIER_INTENSITIES.map(|intensity| night.with_intensity(intensity)) {
            for seed in 0..SONGS {
                let body = bar_frames(seed, 0, controls)[song_form(seed, 0, controls).intro()];
                let mut out = vec![Frame::default(); body + BODY_S * SAMPLE_RATE as usize];
                let mut stems = Stems::default();
                stems.render(&mut Performance::new(seed, controls), &mut out);
                let mix = fold(&out[body..]);
                let mix_level = level(&mix);
                let over = median(mix_level.clone()) + LIFTED_LU;
                blocks += mix_level.len();
                for lane in [Lane::Comp, Lane::Sparkle] {
                    let stem = &stems.lanes()[lane as usize][body..];
                    let rest: Vec<f32> = mix.iter().zip(stem).map(|(m, x)| m - x).collect();
                    lifted += (mix_level.iter().zip(level(&rest)))
                        .filter(|&(&all, others)| all >= over && all - others >= LIFTED_LU)
                        .count();
                }
            }
        }
        assert!(
            lifted as f64 <= MOST * blocks as f64,
            "a note lifts sleep's mix in {lifted} of {blocks} blocks: a lane turned up, or one that covers it turned down"
        );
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

    /// The targets are the depth the judge took the plate to: a send edited
    /// alone, or a lane's writing moved under it, leaves that depth.
    #[test]
    fn every_wet_lanes_return_reads_its_target_under_its_lane() {
        let returns = returns_under();
        assert_eq!(
            returns.iter().map(|&(lane, _)| lane).collect::<Vec<_>>(),
            [Lane::Pad, Lane::Sparkle, Lane::Comp],
            "a wet lane is dry, or a dry one wet"
        );
        for (lane, gaps) in returns {
            let (_, under) = plate_wet(lane).expect("a wet lane sends");
            // the gain a song's lane goes in at, not `wet`'s dB behind it
            let send = 20.0 * plate::send(lane).expect("a wet lane sends").log10();
            let read: Vec<f64> = gaps.into_iter().map(|gap| gap - send).collect();
            assert!(
                read.iter().all(|gap| gap.is_finite()),
                "a silent {}: {read:.2?}",
                lane.name()
            );
            let median = median(read);
            assert!(
                (median - under).abs() < AUDIBLE_STEP_DB,
                "the {}'s return reads {median:.2} LU under it, for {under}: \
                 `lofi_measure --pins` prints the send that puts it there",
                lane.name()
            );
        }
    }

    #[test]
    fn a_median_is_the_middle_value_or_the_middle_twos_mean() {
        assert_eq!(median(vec![4.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(vec![8.0, 1.0, 2.0, 4.0]), 3.0);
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
