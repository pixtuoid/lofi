//! The lattice all-pass both the plate's diffusers and the widener's
//! decorrelator are made of.

use super::delay::DelayLine;
use crate::dsp::flush;

/// A lattice all-pass, `w = x + g·d`, `y = d − g·w`, `d` being `w` delayed:
/// flat in magnitude, so it diffuses without colouring.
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
