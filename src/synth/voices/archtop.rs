//! The archtop, a hollow-bodied electric guitar plucked by the thumb, as its neck
//! pickup hears it.

use super::plucked::Plucked;
use super::{Aftersound, Strike};

/// Its pluck's place, its body up to 2700 Hz and its falls up to 622 Hz are
/// fitted to the notes of the guitars that lead sleep's playlist (the PR that
/// added it holds the fit). Its level is a lead's
/// (`a_styles_leads_sound_a_line_as_loud`). The rest is opinion.
pub(super) const ARCHTOP: Plucked = Plucked {
    pluck_at: Some(0.3),
    body: &[
        (110.0, -12.6),
        (160.0, -6.6),
        (230.0, -1.2),
        (330.0, 0.0),
        (470.0, -2.5),
        (660.0, -7.5),
        (940.0, -8.5),
        (1300.0, -7.0),
        (1900.0, -11.0),
        (2700.0, -17.0),
        (3800.0, -25.0),
        (5400.0, -36.0),
    ],
    fall_db_s: &[
        (175.0, -6.0),
        (622.0, -7.0),
        (1300.0, -12.0),
        (2700.0, -28.0),
        (5400.0, -70.0),
    ],
    aftersound: Aftersound {
        db: -20.0,
        fall_share: 0.4,
        cents: 1.5,
    },
    rise_periods: 4.0,
    front: (0.15, 8.0),
    mute_s: 0.06,
    soft_db_oct: 7.0,
    knock: Some((120.0, -34.0, -60.0)),
    finger: Strike {
        seed: 0x4152_4348,
        len_s: 0.02,
        band: (200.0, 1500.0),
        decay: 200.0,
        level: 0.044_943_82,
    },
    level: 0.445,
};

/// A note plucked on it.
pub(super) fn note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    ARCHTOP.note(midi, dur_s, vel, sr)
}
