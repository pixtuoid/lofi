//! A take's power by frequency.

use pixtuoid_lofi::audition;
use pixtuoid_lofi::dsp::SAMPLE_RATE;

/// A buffer's DFT, zero-padded to a power of two.
#[derive(Debug)]
pub struct Transform {
    re: Vec<f64>,
    im: Vec<f64>,
}

impl Transform {
    /// `buf`'s transform.
    pub fn of<T: Copy + Into<f64>>(buf: &[T]) -> Self {
        let (re, im) = audition::transform(buf);
        Self { re, im }
    }
}

/// A power spectrum: bins `0..=n/2` of an `n`-point [`Transform`].
#[derive(Debug)]
pub struct Spectrum {
    power: Vec<f64>,
    hz_per_bin: f64,
}

impl Spectrum {
    /// `buf`'s spectrum.
    pub fn of<T: Copy + Into<f64>>(buf: &[T]) -> Self {
        let transform = Transform::of(buf);
        Self::cross(&transform, &transform)
    }

    /// `a`'s cross-power with `b`, Re(A·B̄) per bin: `a`'s power when `b` is
    /// `a`, and over parts that sum to `b`, summing to `b`'s power where the
    /// parts' own powers would miss the terms between them.
    ///
    /// # Panics
    ///
    /// If `a` and `b` are of different lengths, whose bins differ.
    pub fn cross(a: &Transform, b: &Transform) -> Self {
        let n = a.re.len();
        assert_eq!(n, b.re.len(), "transforms of different lengths");
        let power = (0..=n / 2)
            .map(|k| a.re[k] * b.re[k] + a.im[k] * b.im[k])
            .collect();
        Self {
            power,
            hz_per_bin: f64::from(SAMPLE_RATE) / n as f64,
        }
    }

    /// `(Hz, power)` per bin, DC left out: it carries no pitch.
    pub fn bins(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        (1..self.power.len()).map(|k| (k as f64 * self.hz_per_bin, self.power[k]))
    }

    /// The power in `[lo, hi)` Hz.
    pub fn power(&self, lo: f64, hi: f64) -> f64 {
        (self.bins())
            .filter(|&(f, _)| f >= lo && f < hi)
            .map(|(_, p)| p)
            .sum()
    }

    /// The fraction of the power in `[lo, hi)` Hz.
    pub fn share(&self, lo: f64, hi: f64) -> f64 {
        self.power(lo, hi) / self.power(0.0, f64::INFINITY)
    }

    /// The mean frequency in Hz, each bin's weighed by its power.
    pub fn centroid(&self) -> f64 {
        let (mut num, mut den) = (0.0, 0.0);
        for (f, p) in self.bins() {
            num += f * p;
            den += p;
        }
        num / den
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lands_in_its_band_at_its_frequency() {
        let step = std::f64::consts::TAU * 100.0 / f64::from(SAMPLE_RATE);
        let tone: Vec<f64> = (0..1 << 16).map(|i| (step * f64::from(i)).sin()).collect();
        let s = Spectrum::of(&tone);
        assert!(s.share(62.0, 125.0) > 0.99, "{}", s.share(62.0, 125.0));
        assert!((s.centroid() - 100.0).abs() < 1.0, "{}", s.centroid());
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
