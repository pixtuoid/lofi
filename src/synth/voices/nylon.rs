//! The nylon-string guitar, plucked by the fingers.

use super::plucked::Plucked;
use super::{Aftersound, Strike};

/// Its pluck's place, its body and its falls are fitted to the harmonics of
/// a nylon guitar's notes from E2 to E5, at one velocity, as GeneralUser GS
/// plays them (<https://github.com/mrbumpy409/GeneralUser-GS>). Its level has
/// the comps written for it sound between the electric piano's and the electric
/// guitar's, over hiphop's written songs (the PR that set it holds the
/// measure). The rest is opinion.
pub(super) const NYLON: Plucked = Plucked {
    pluck_at: Some(0.24),
    body: &[
        (80.0, -14.0),
        (105.0, -9.1),
        (140.0, -2.7),
        (190.0, 0.0),
        (260.0, 0.0),
        (360.0, -0.4),
        (500.0, -2.5),
        (700.0, -9.0),
        (1000.0, -9.0),
        (1500.0, -5.0),
        (2300.0, -3.2),
        (3500.0, -6.5),
        (5500.0, -13.1),
        (8500.0, -22.2),
    ],
    fall_db_s: &[
        (102.0, -8.0),
        (245.0, -11.0),
        (560.0, -13.0),
        (840.0, -18.0),
        (1230.0, -21.0),
        (1800.0, -33.0),
        (2650.0, -43.0),
        (3800.0, -69.0),
        (5400.0, -94.0),
        (7600.0, -124.0),
    ],
    aftersound: Aftersound {
        db: -18.5,
        fall_share: 0.2,
        cents: 2.0,
    },
    rise_periods: 0.25,
    front: (0.6, 25.0),
    mute_s: 0.05,
    soft_db_oct: 7.0,
    knock: Some((105.0, -18.0, -43.4)),
    finger: Strike {
        seed: 0x4E59_4C4E,
        len_s: 0.03,
        band: (300.0, 7000.0),
        decay: 140.0,
        level: 0.06,
    },
    level: 0.5,
};

/// A plucked nylon-string note.
pub(super) fn note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    NYLON.note(midi, dur_s, vel, sr)
}
