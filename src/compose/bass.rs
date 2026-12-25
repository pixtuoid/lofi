//! How a bass's notes are struck: how low they lie, how hard they are struck and
//! how far behind the kick or the grid each lands (LOFI-BIBLE §3).

use std::collections::BTreeMap;

use super::{OCTAVE, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR, Spread, VOICING_FLOOR};
use crate::dsp::NoiseStream;

/// The bass's lowest note, E1, a four-string's (its strings "tuned
/// E1–A1–D2–G2", <https://en.wikipedia.org/wiki/Bass_guitar>). The panel
/// heard a bass under it worst (LOFI-BIBLE R7).
pub const BASS_LOW: u8 = 28;

/// A chord that reached into the bass window would muddy both.
const _: () = assert!(BASS_LOW + OCTAVE <= VOICING_FLOOR);

/// A downbeat's note's velocity (opinion).
pub(super) const DOWNBEAT_VELOCITY: Spread = Spread::between(0.55, 0.75);

/// How far under a downbeat's a later note's velocity is (opinion).
const LATER_SOFTER: f32 = 0.2;
pub(super) const LATER_VELOCITY: Spread = Spread {
    base: DOWNBEAT_VELOCITY.base - LATER_SOFTER,
    ..DOWNBEAT_VELOCITY
};

/// The velocity of a note on the sixteenth `step`.
pub(super) fn velocity(step: usize) -> Spread {
    if step.is_multiple_of(SIXTEENTHS_PER_BAR) {
        DOWNBEAT_VELOCITY
    } else {
        LATER_VELOCITY
    }
}

/// When a bass note written on the sixteenth `step` sounds: `lag` behind the one
/// of `kicks` there, or behind the grid, which without a kick stays straight,
/// however the kicks swing (LOFI-BIBLE §3).
pub(super) fn onset(
    lag: Spread,
    rng: &mut NoiseStream,
    step: usize,
    kicks: &BTreeMap<usize, f32>,
    beat_s: f32,
) -> f32 {
    let on_grid = step as f32 * (SIXTEENTH_BEATS * beat_s);
    lag.after(kicks.get(&step).copied().unwrap_or(on_grid), rng)
}
