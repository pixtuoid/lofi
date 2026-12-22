//! The streaming engine's parts: each keeps its state across calls, so
//! [`Performance::render`](crate::Performance::render) plays the same frames
//! however it is chunked.

pub(crate) mod allpass;
pub(crate) mod delay;
pub(crate) mod hiss;
pub(crate) mod lanes;
pub(crate) mod master;
pub(crate) mod onepole;
pub(crate) mod plate;
pub(crate) mod rain;
pub(crate) mod ramp;
pub(crate) mod schedule;
pub(crate) mod shifter;
pub(crate) mod widener;

use crate::compose::Lane;

/// The most frames one step plays; any size plays the same frames.
pub(crate) const BLOCK: usize = 1024;

/// The lanes a song plays, one sum each.
pub(crate) const LANES: usize = Lane::ALL.len();

/// `db` decibels as an amplitude gain.
fn gain_of_db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// The phase in radians, within one cycle, of a sine at `hz` `n` frames into a
/// song at `sr`: counted in f64 and reduced to a cycle, since `n` passes
/// f32's exact integers within minutes at a high rate.
fn phase(hz: f64, n: u64, sr: u32) -> f64 {
    std::f64::consts::TAU * (hz * n as f64 / f64::from(sr)).fract()
}
