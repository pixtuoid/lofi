//! The constants the source pins to a run's measurement, measured again: the
//! plate's sends and each style's levels, each printed beside the value the
//! source holds. A sound change moves them.

use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, Lane, ROOM_LUFS, Style, TIER_INTENSITIES};

pub(crate) fn print() {
    sends();
    levels();
}

/// The plate's sends, shared by every style: midway between the furthest two of
/// the styles' own, so the style worst served is as near its depth as one send
/// lets it be. A style's own puts its return as far under its dry lane on the
/// fold as `plate.rs` asks, from what it reads at unity.
fn sends() {
    println!("// the plate's sends, from each style's returns at unity");
    let returns: Vec<_> = (Style::ALL.iter())
        .map(|&style| (style.name(), audition::returns_under(style)))
        .collect();
    for lane in Lane::ALL {
        let Some((held, under)) = audition::plate_wet(lane) else {
            continue;
        };
        let own: Vec<(&str, f64)> = (returns.iter())
            .filter_map(|(style, returns)| {
                let &(_, gap) = returns.iter().find(|&&(read, _)| read == lane)?;
                Some((*style, gap - under))
            })
            .collect();
        let least = own.iter().map(|&(_, send)| send).fold(f64::MAX, f64::min);
        let most = own.iter().map(|&(_, send)| send).fold(f64::MIN, f64::max);
        println!(
            "{}_SEND_DB: {:.1}, // held {held:.1}; for a return {under} LU under, each style's own: {own:.1?}",
            lane.name().to_uppercase(),
            f64::midpoint(least, most)
        );
    }
}

/// The levels that play each style's median song at [`ROOM_LUFS`] in each room.
fn levels() {
    println!("// each style's levels, from how loud it plays the rooms");
    for &style in Style::ALL {
        let held = audition::held_levels(style);
        let rooms = TIER_INTENSITIES.map(|intensity| {
            audition::style_lufs(style, Controls::default().with_intensity(intensity))
        });
        let level: [f64; 3] = std::array::from_fn(|room| held[room] + ROOM_LUFS - rooms[room]);
        println!(
            "level_db: {level:.1?}, // {}: held {held:.1?}; its rooms read {rooms:.2?} LUFS, for {ROOM_LUFS}",
            style.name()
        );
    }
}
