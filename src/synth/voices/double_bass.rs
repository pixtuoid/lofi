//! The double bass, plucked.

use super::plucked::Plucked;
use super::{Aftersound, Strike};

/// Its body, its falls, its rise and its front are fitted to the notes, F3 the
/// highest, of a jazz playlist's bass stems (LOFI-BIBLE's Bass names it), and
/// its level has written basslines sound as loud on it as on the electric bass
/// (the PR that added it holds both measures). The rest is opinion.
pub(super) const DOUBLE_BASS: Plucked = Plucked {
    pluck_at: None,
    body: &[
        (38.0, -13.7),
        (48.0, -11.2),
        (60.0, -2.8),
        (75.0, 0.0),
        (95.0, -9.0),
        (120.0, -4.1),
        (155.0, -5.9),
        (210.0, -11.4),
        (300.0, -18.2),
        (450.0, -26.4),
        (700.0, -34.1),
        (1100.0, -40.9),
        (1700.0, -47.6),
    ],
    fall_db_s: &[
        (42.0, -4.1),
        (57.0, -8.5),
        (75.0, -10.1),
        (110.0, -15.0),
        (300.0, -17.4),
        (550.0, -23.4),
    ],
    aftersound: Aftersound {
        db: -24.0,
        fall_share: 0.2,
        cents: 5.0,
    },
    rise_periods: 0.35,
    front: (0.5, 20.0),
    mute_s: 0.07,
    soft_db_oct: 9.0,
    knock: None,
    finger: Strike {
        seed: 0x4442_4153,
        len_s: 0.06,
        band: (180.0, 1400.0),
        decay: 60.0,
        level: 0.05,
    },
    level: 1.0,
};

/// A plucked double bass note.
pub(super) fn note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    DOUBLE_BASS.note(midi, dur_s, vel, sr)
}
