//! The constants the source pins to a run's measurement, measured again: the
//! plate's sends and each style's level, each printed beside the value the
//! source holds. A sound change moves them.

use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition;

pub(crate) fn print() {
    sends();
    levels();
}

/// The level that puts each style's rooms, on average, as loud as the first
/// style's.
fn levels() {
    let rooms = |daylight| {
        audition::TIER_INTENSITIES.map(|intensity| {
            let controls = Controls::default()
                .with_daylight(daylight)
                .with_intensity(intensity);
            audition::style_lufs(controls)
        })
    };
    let [(first, daylight), rest @ ..] = audition::STYLES;
    let first_rooms = rooms(daylight);
    println!(
        "// each style's level, from how far its rooms stand from {first}'s {first_rooms:.2?} LUFS"
    );
    for (style, daylight) in rest {
        let held = audition::held_level(daylight);
        let mut off = rooms(daylight);
        for (room, first) in off.iter_mut().zip(first_rooms) {
            *room -= first;
        }
        let mean = off.iter().sum::<f64>() / off.len() as f64;
        println!(
            "level_db: {:.1}, // {style}: held {held:.1}, its rooms stand {off:+.2?} LU from {first}'s",
            held - mean
        );
    }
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
