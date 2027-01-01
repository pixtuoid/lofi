//! A stretch of sound's power by frequency.

use pixtuoid_lofi::audition;
use pixtuoid_lofi::dsp::SAMPLE_RATE;

/// A power spectrum: bins `0..=n/2` of an `n`-point transform.
#[derive(Debug)]
pub(crate) struct Spectrum {
    power: Vec<f64>,
    hz_per_bin: f64,
}

impl Spectrum {
    /// `buf`'s spectrum.
    pub(crate) fn of<T: Copy + Into<f64>>(buf: &[T]) -> Self {
        let (re, im) = audition::transform(buf);
        let n = re.len();
        Self {
            power: (0..=n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect(),
            hz_per_bin: f64::from(SAMPLE_RATE) / n as f64,
        }
    }

    /// `(Hz, power)` per bin, DC left out: it carries no pitch.
    fn bins(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        (1..self.power.len()).map(|k| (k as f64 * self.hz_per_bin, self.power[k]))
    }

    /// The power in `[lo, hi)` Hz.
    pub(crate) fn power(&self, lo: f64, hi: f64) -> f64 {
        (self.bins())
            .filter(|&(f, _)| f >= lo && f < hi)
            .map(|(_, p)| p)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lands_in_its_band() {
        let step = std::f64::consts::TAU * 100.0 / f64::from(SAMPLE_RATE);
        let tone: Vec<f64> = (0..1 << 16).map(|i| (step * f64::from(i)).sin()).collect();
        let s = Spectrum::of(&tone);
        let share = s.power(62.0, 125.0) / s.power(0.0, f64::INFINITY);
        assert!(share > 0.99, "{share}");
    }

    #[test]
    fn two_bands_that_meet_share_no_bin() {
        let click = [1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let s = Spectrum::of(&click);
        let (meet, _) = s.bins().nth(1).expect("a bin to meet at");
        let all = s.power(0.0, f64::INFINITY);
        assert_eq!(s.power(0.0, meet) + s.power(meet, f64::INFINITY), all);
    }
}
