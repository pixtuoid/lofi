//! How a hand strikes: what a strum does to the notes it is given.

use super::Note;

/// The share of a strum's period between one string and the next: "2.2% of
/// the total period" (<https://patents.google.com/patent/US7420114B1/en>),
/// its period a down and an up stroke, here a beat.
pub(super) const STRING_GAP: f32 = 0.022;

/// An upstroke's velocity under a downstroke's: the strum's downstrokes fall
/// on the beat (opinion).
const UPSTROKE_SOFTER: f32 = 0.8;

/// Which way a strum crosses the strings: down them, low to high, or up, high
/// to low: "An upstrum generally produces a descending arpeggiated chord"
/// (<https://patents.google.com/patent/US7420114B1/en>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Down,
    Up,
}

/// `strings`, low to high, strummed `way` from `at`, their holds yet to be set.
pub(super) fn strum(at: f32, strings: &[u8], way: Way, vel: f32, beat_s: f32) -> Vec<Note> {
    let string = |(k, &midi): (usize, &u8), vel| Note {
        at: at + k as f32 * STRING_GAP * beat_s,
        midi,
        vel,
        dur: 0.0,
    };
    match way {
        Way::Down => (strings.iter().enumerate())
            .map(|s| string(s, vel))
            .collect(),
        Way::Up => (strings.iter().rev().enumerate())
            .map(|s| string(s, vel * UPSTROKE_SOFTER))
            .collect(),
    }
}
