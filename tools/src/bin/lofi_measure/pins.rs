//! The constants the source pins to a run's measurement, measured again: the
//! plate's sends, each printed beside the value the source holds. A sound
//! change moves them.

use pixtuoid_lofi::audition::{self, median};

/// The plate's sends: the send that puts each wet lane's return as far
/// under its dry lane on the fold as `plate.rs` asks, from the median of its
/// returns at unity.
pub(crate) fn print() {
    println!("// the plate's sends, each from its return at unity");
    for (lane, gaps) in audition::returns_under() {
        let (held, under) = audition::plate_wet(lane).expect("a wet lane sends");
        let gap = median(gaps);
        println!(
            "{}_SEND_DB: {:.1}, // held {held:.1}; at unity its return reads {gap:.2} LU under its dry lane, for {under}",
            lane.name().to_uppercase(),
            gap - under,
        );
    }
}
