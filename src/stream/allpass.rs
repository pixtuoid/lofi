//! The lattice all-pass both the plate's diffusers and the widener's
//! decorrelator are made of.

use super::delay::DelayLine;
use crate::dsp::flush;

/// A lattice all-pass, `w = x + g·d`, `y = d − g·w`, `d` being `w` delayed.
#[derive(Debug)]
pub(crate) struct Allpass {
    pub(crate) line: DelayLine,
    delay: usize,
}

impl Allpass {
    /// A lattice `delay` frames long, which may stretch by up to `reach`.
    pub(crate) fn new(delay: usize, reach: f64) -> Self {
        Self {
            line: DelayLine::new(delay as f64 + reach),
            delay,
        }
    }

    /// The next output, `x` in, at coefficient `g`, its line `d` delayed;
    /// `kick` adds to what the line stores.
    fn step_from(&mut self, x: f64, g: f64, d: f64, kick: f64) -> f64 {
        let w = flush(x + g * d) + kick;
        self.line.push(w);
        d - g * w
    }

    /// [`step_from`](Self::step_from) at the lattice's own length.
    pub(crate) fn step(&mut self, x: f64, g: f64, kick: f64) -> f64 {
        let d = self.line.at(self.delay - 1);
        self.step_from(x, g, d, kick)
    }

    /// [`step_from`](Self::step_from) `stretch` frames longer, between frames.
    pub(crate) fn step_stretched(&mut self, x: f64, g: f64, stretch: f64) -> f64 {
        let d = self.line.tap(self.delay as f64 + stretch - 1.0);
        self.step_from(x, g, d, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::NoiseStream;

    #[test]
    fn a_lattice_stretched_by_whole_frames_is_the_lattice_of_that_length() {
        const DELAY: usize = 8;
        const G: f64 = 0.5;
        for len in [DELAY - 3, DELAY, DELAY + 3] {
            let stretch = len as f64 - DELAY as f64;
            let mut stretched = Allpass::new(DELAY, 3.0);
            let mut whole = Allpass::new(len, 0.0);
            let mut noise = NoiseStream::new(1);
            // past the longest lattice's own delay, so what it stores is heard
            for n in 0..4 * DELAY {
                let x = f64::from(noise.norm());
                let got = stretched.step_stretched(x, G, stretch);
                assert_eq!(got, whole.step(x, G, 0.0), "{len} long, frame {n}");
            }
        }
    }
}
