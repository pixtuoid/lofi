#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

pub mod dsp;

#[doc(hidden)]
pub mod audition;
mod compose;
mod perform;
#[cfg(test)]
mod score;
// only its tests read them until a style plays them
#[cfg(test)]
mod songs;
mod stream;
mod style;
mod synth;

pub use perform::{Controls, Frame, Performance};
