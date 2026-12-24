//! The constants the source pins to a run's measurement, measured again: the
//! solos' safe levels and the plate's sends, each printed beside the value the
//! source holds. A sound change moves them.

use std::ops::Range;

use pixtuoid_lofi::Frame;
use pixtuoid_lofi::audition::{self, Lane, STYLES, median};
use pixtuoid_lofi_tools::batch::{Batch, solo_safe_lufs};
use rayon::iter::{IntoParallelIterator as _, ParallelIterator as _};

use crate::frames_lufs;

/// Prints each pinned constant as the source holds it, from a run.
pub(crate) fn print() {
    solo();
    plate();
}

/// The seeds [`solo_safe_lufs`] is read over, each seed's first song.
const SOLO_SEEDS: Range<u64> = 0..24;

/// [`solo_safe_lufs`]: the quietest of each lane's solo takes' safe levels, both
/// styles and [`SOLO_SEEDS`], as `lofi_audition --solo` renders them.
fn solo() {
    let mut safest = [const { (f64::INFINITY, String::new()) }; Lane::ALL.len()];
    for (style, _) in STYLES {
        let batch = Batch::from_flags(&["--style", style]).expect("a solo's flags parse");
        let safe: Vec<_> = (SOLO_SEEDS.into_par_iter())
            .map(|seed| batch.solos(seed).map(|take| safe_lufs(&take)))
            .collect();
        for (seed, lanes) in SOLO_SEEDS.zip(safe) {
            for (least, safe) in safest.iter_mut().zip(lanes) {
                if safe < least.0 {
                    *least = (safe, format!("{style}, seed {seed}"));
                }
            }
        }
    }
    println!("// solo_safe_lufs, the instruments' the lowest of theirs");
    for (lane, (safe, take)) in Lane::ALL.into_iter().zip(safest) {
        println!(
            "Lane::{lane:?} => {:.1}, // held {:.1}; its loudest safe solo reads {safe:.2} ({take})",
            (safe * 10.0).floor() / 10.0,
            solo_safe_lufs(lane)
        );
    }
}

/// The gated level at which `take` peaks at full scale, read there: a gain
/// moves which blocks the gate counts.
fn safe_lufs(take: &[Frame]) -> f64 {
    let peak = take.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    let full: Vec<Frame> = take.iter().map(|frame| frame.map(|v| v / peak)).collect();
    frames_lufs(&full)
}

/// The plate's sends: the send that puts each wet lane's return as far
/// under its dry lane on the fold as `plate.rs` asks, from the median of its
/// returns at unity.
fn plate() {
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

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use pixtuoid_lofi::dsp::SAMPLE_RATE;

    use super::*;

    /// A take reads one safe level however quietly it was rendered: here the
    /// loudness gate drops its soft end from the quiet one alone.
    #[test]
    fn a_takes_safe_level_is_read_at_full_scale() {
        let second = SAMPLE_RATE as usize;
        // a cosine, which peaks at its first sample
        let full: Vec<Frame> = (0..5 * second)
            .map(|i| (i, (TAU * 1000.0 * i as f64 / second as f64).cos() as f32))
            .map(|(i, v)| [if i < second { v } else { 0.3 * v }; 2])
            .collect();
        for gain in [1.0, 5e-4] {
            let take: Vec<Frame> = full.iter().map(|frame| frame.map(|v| gain * v)).collect();
            let off = safe_lufs(&take) - frames_lufs(&full);
            assert!(off.abs() < 1e-3, "{off:+.2} dB off at a gain of {gain}");
        }
    }
}
