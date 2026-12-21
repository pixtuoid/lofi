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
