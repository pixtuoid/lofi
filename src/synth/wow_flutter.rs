//! The tape's wow and flutter, which the whole-lane chain and the stream's both
//! read: how far the read head strays from where a tape at a steady speed
//! would hold it.

use std::f64::consts::{SQRT_2, TAU};

use crate::dsp::{NoiseStream, splitmix_draw, unit_of};

/// The wow's pitch deviation, rms. Opinion: that of the 0.7 Hz sine the owner
/// ratified, and no more, since most of the playlists' tracks read under it
/// (LOFI-BIBLE.md §3, Tape chain).
const WOW_RMS: f64 = 0.0018;

/// How far apart the wow's knots sit, in seconds: a cubic B-spline over noise
/// this far apart is noise low-passed near 1 Hz, where a tape's speed has "a
/// sharp cutoff" (Downing & Terjesen, "Real-Time Digital Modeling of the Roland
/// Space Echo", §3.1,
/// <https://hajim.rochester.edu/ece/sites/zduan/teaching/ece472/projects/2016/Downing_Terjesen_paper.pdf>).
const KNOT_S: f64 = 0.5;

/// The wow's furthest excursion, in seconds: a uniform cubic B-spline whose
/// control points draw evenly in ±1 moves √2/3 a knot, rms, and never over
/// 3/2, so no swing bends the pitch past 3.2 times [`WOW_RMS`].
const WOW_S: f64 = WOW_RMS * KNOT_S * 3.0 / SQRT_2;

/// The flutter's rate: a sine, since a capstan turns at one rate (opinion).
const FLUTTER_HZ: f64 = 8.0;

/// The flutter's peak pitch deviation, a fraction of the pitch.
pub(crate) const FLUTTER_PEAK: f64 = 0.0006;

/// The flutter's furthest excursion, in seconds: the sine whose slope peaks at
/// [`FLUTTER_PEAK`].
const FLUTTER_S: f64 = FLUTTER_PEAK / (TAU * FLUTTER_HZ);

/// One tape's wow and flutter: a pure function of the time, so neither how the
/// frames are chunked nor the song before moves it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WowFlutter {
    seed: u64,
}

impl WowFlutter {
    /// The furthest the head strays, either way, in seconds.
    pub(crate) const REACH_S: f64 = WOW_S + FLUTTER_S;

    /// The wow of `rng`'s next draw.
    pub(crate) fn new(rng: &mut NoiseStream) -> Self {
        Self {
            seed: rng.next_u64(),
        }
    }

    /// How far ahead of a steady tape's the head reads at time `t`, in seconds.
    pub(crate) fn lead_s(self, t: f64) -> f64 {
        WOW_S * self.wow(t / KNOT_S) + FLUTTER_S * (TAU * FLUTTER_HZ * t).sin()
    }

    /// The uniform cubic B-spline over the seed's control points at `x` knots,
    /// within ±1 as they are.
    fn wow(self, x: f64) -> f64 {
        let (first, t) = (x.floor() as u64, x.fract());
        let u = 1.0 - t;
        let weights = [
            u * u * u,
            t * t * (3.0 * t - 6.0) + 4.0,
            u * u * (3.0 * u - 6.0) + 4.0,
            t * t * t,
        ];
        let point = |n| 2.0 * f64::from(unit_of(splitmix_draw(self.seed, n))) - 1.0;
        (weights.iter().zip(first + 1..))
            .map(|(w, n)| w / 6.0 * point(n))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::power;

    /// How often a second the tests read the pitch: over twice the flutter's
    /// rate.
    const READS: u32 = 100;
    const HOUR_S: u32 = 3600;

    fn wow_flutter(seed: u64) -> WowFlutter {
        WowFlutter::new(&mut NoiseStream::new(seed))
    }

    /// The pitch deviation of `seed`'s tape over `secs`: how fast its head's
    /// lead grows from each read to the next.
    fn pitch(seed: u64, secs: u32) -> Vec<f64> {
        let tape = wow_flutter(seed);
        let leads: Vec<f64> = (0..=secs * READS)
            .map(|n| tape.lead_s(f64::from(n) / f64::from(READS)))
            .collect();
        (leads.windows(2))
            .map(|pair| (pair[1] - pair[0]) * f64::from(READS))
            .collect()
    }

    /// `a`'s correlation with `b`, whose means are 0.
    fn correlation(a: &[f64], b: &[f64]) -> f64 {
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    }

    /// The wow strays by its rms and the flutter by its peak, at its rate.
    #[test]
    fn the_pitch_strays_as_deep_as_its_wow_and_its_flutter() {
        let pitch = pitch(1, HOUR_S);
        let n = pitch.len() as f64;
        let flutter = 2.0 * power(&pitch, READS, FLUTTER_HZ).sqrt() / n;
        let square = pitch.iter().map(|p| p * p).sum::<f64>() / n;
        let wow = (square - flutter * flutter / 2.0).sqrt();
        for (name, got, want) in [("wow", wow, WOW_RMS), ("flutter", flutter, FLUTTER_PEAK)] {
            // opinion: over how far an hour's draws stray
            assert!(
                (got / want - 1.0).abs() < 0.03,
                "the {name} strays by {got:.6}, not {want:.6}"
            );
        }
    }

    /// The pitch never comes round again: a wow of one rate, or a drawn one on
    /// a loop, matches itself a period later.
    #[test]
    fn the_pitch_never_repeats() {
        // opinion: halfway to the 1 a loop matches itself by
        const REPEATS: f64 = 0.5;
        let pitch = pitch(1, 600);
        let half = pitch.len() / 2;
        // every loop of 1 s to 2 minutes, twenty to a second
        let lags = (READS as usize..120 * READS as usize).step_by(READS as usize / 20);
        let again: Vec<String> = lags
            .map(|lag| (lag, correlation(&pitch[..half], &pitch[lag..lag + half])))
            .filter(|&(_, r)| r > REPEATS)
            .map(|(lag, r)| format!("{:.2} s: {r:.2}", lag as f64 / f64::from(READS)))
            .take(8)
            .collect();
        assert!(again.is_empty(), "the pitch repeats after {again:?}");
    }

    /// Two songs' wows part, or every song would bend alike.
    #[test]
    fn two_wows_part() {
        // opinion: four times what the flutter, which every tape shares, reads
        const ALIKE: f64 = 0.2;
        let r = correlation(&pitch(1, HOUR_S), &pitch(2, HOUR_S));
        assert!(r.abs() < ALIKE, "two tapes' pitch correlates by {r:.2}");
    }

    /// The head stays within its reach, which sizes the stream's delay line,
    /// and comes near it, or the lane lags for nothing.
    #[test]
    fn the_head_stays_within_its_reach() {
        let tape = wow_flutter(1);
        let furthest = (0..HOUR_S * READS)
            .map(|n| tape.lead_s(f64::from(n) / f64::from(READS)).abs())
            .fold(0.0, f64::max);
        let share = furthest / WowFlutter::REACH_S;
        assert!((0.8..=1.0).contains(&share), "{share:.3} of the reach");
    }
}
