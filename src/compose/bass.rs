//! How a bass's notes are struck: how low they lie, how hard they are struck and
//! how far behind the kick or the grid each lands (LOFI-BIBLE §3).

use std::collections::BTreeMap;

use super::{OCTAVE, PartSwing, SIXTEENTHS_PER_BAR, Spread, Swing, VOICING_FLOOR};
use crate::dsp::NoiseStream;

/// How a style's bass is struck.
pub(crate) struct BassStyle {
    /// How far behind its kick, or where its swing puts it, each note lands, in
    /// seconds: about its tracks' median, its spread opinion.
    pub(crate) lag: Spread,
    /// The swing of a note with no kick under it.
    pub(crate) swing: PartSwing,
    /// The 16ths of a bar it strikes harder than the others.
    pub(crate) strong: &'static [usize],
}

/// The bass's lowest note, E1, a four-string's (its strings "tuned
/// E1–A1–D2–G2", <https://en.wikipedia.org/wiki/Bass_guitar>). The panel
/// heard a bass under it worst (LOFI-BIBLE R7).
pub const BASS_LOW: u8 = 28;

/// A chord that reached into the bass window would muddy both.
const _: () = assert!(BASS_LOW + OCTAVE <= VOICING_FLOOR);

/// The velocity of a note on one of its style's strong 16ths (opinion).
pub(super) const STRONG_VELOCITY: Spread = Spread::between(0.55, 0.75);

/// How far under a strong 16th's another note's velocity is (opinion).
const WEAK_SOFTER: f32 = 0.2;
pub(super) const WEAK_VELOCITY: Spread = Spread {
    base: STRONG_VELOCITY.base - WEAK_SOFTER,
    ..STRONG_VELOCITY
};

impl BassStyle {
    /// The velocity of a note on the sixteenth `step`.
    pub(super) fn velocity(&self, step: usize) -> Spread {
        if self.strong.contains(&(step % SIXTEENTHS_PER_BAR)) {
            STRONG_VELOCITY
        } else {
            WEAK_VELOCITY
        }
    }

    /// When a note written on the sixteenth `step` sounds: the lag behind the
    /// one of `kicks` there, or without one behind the sixteenth as the part has
    /// it in a song that swings by `swing`.
    pub(super) fn onset(
        &self,
        rng: &mut NoiseStream,
        step: usize,
        kicks: &BTreeMap<usize, f32>,
        swing: Swing,
        beat_s: f32,
    ) -> f32 {
        let struck = kicks.get(&step).copied();
        let swung = || self.swing.within(swing).at(step, beat_s);
        (self.lag).after(struck.unwrap_or_else(swung), rng)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::SLEEP;

    #[test]
    fn a_bass_strikes_its_styles_sixteenths_harder() {
        let bass = BassStyle {
            strong: &[0, 8],
            ..SLEEP.playing.bass
        };
        for step in 0..2 * SIXTEENTHS_PER_BAR {
            let velocity = if step % 8 == 0 {
                STRONG_VELOCITY
            } else {
                WEAK_VELOCITY
            };
            assert_eq!(bass.velocity(step), velocity, "16th {step}");
        }
    }
}
