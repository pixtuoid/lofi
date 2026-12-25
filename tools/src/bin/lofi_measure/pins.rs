//! The constants the source pins to a run's measurement, measured again: the
//! plate's sends and each style's levels, each printed beside the value the
//! source holds. A sound change moves them.

use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, ROOM_LUFS, STYLES, TIER_INTENSITIES};

pub(crate) fn print() {
    sends();
    levels();
}

/// The plate's sends: the send that puts each wet lane's return as far
/// under its dry lane on the fold as `plate.rs` asks, from what its return
/// reads at unity.
fn sends() {
    println!("// the plate's sends, each from its return at unity");
    for (lane, gap) in audition::returns_under() {
        let (held, under) = audition::plate_wet(lane).expect("a wet lane sends");
        println!(
            "{}_SEND_DB: {:.1}, // held {held:.1}; at unity its return reads {gap:.2} LU under its dry lane, for {under}",
            lane.name().to_uppercase(),
            gap - under,
        );
    }
}

/// The levels that play each style's median song at [`ROOM_LUFS`] in each room.
fn levels() {
    println!("// each style's levels, from how loud it plays the rooms");
    for (style, daylight) in STYLES {
        let style_controls = Controls::default().with_daylight(daylight);
        let held = audition::held_levels(style_controls);
        let rooms = TIER_INTENSITIES
            .map(|intensity| audition::style_lufs(style_controls.with_intensity(intensity)));
        let level: [f64; 3] = std::array::from_fn(|room| held[room] + ROOM_LUFS - rooms[room]);
        println!(
            "level_db: {level:.1?}, // {style}: held {held:.1?}; its rooms read {rooms:.2?} LUFS, for {ROOM_LUFS}"
        );
    }
}
