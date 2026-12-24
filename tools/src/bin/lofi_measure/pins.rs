//! The constants the source pins to a run's measurement, measured again: the
//! loudness spreads, the solo's safe level and the plate's sends, each printed
//! beside the value the source holds. A sound change moves them, each as its
//! own doc says.

use clap::ValueEnum as _;
use pixtuoid_lofi::Frame;
use pixtuoid_lofi::audition::{
    self, LUFS_SEEDS, Lane, STYLES, TIER_INTENSITIES, WHOLE_LANE_LUFS_SD, median, mono_lufs,
};
use pixtuoid_lofi_tools::batch::{Batch, Engine, SOLO_SAFE_LUFS, Tier, lane_gains, spelled};
use rayon::iter::{IntoParallelIterator as _, ParallelIterator as _};

use crate::frames_lufs;

/// Prints each pinned constant as the source holds it, from a run.
pub(crate) fn print() {
    spreads();
    solo();
    plate();
}

/// The whole-lane batch `--tier` and `--style` select.
fn batch(tier: Tier, style: &str) -> Batch {
    let (engine, tier) = (spelled(Engine::WholeLane), spelled(tier));
    Batch::from_flags(&["--engine", &engine, "--tier", &tier, "--style", style])
        .expect("a pinned row's flags parse")
}

/// `f` of each of [`LUFS_SEEDS`] in order, on every core.
fn over_seeds<T: Send>(f: impl Fn(u64) -> T + Send + Sync) -> Vec<T> {
    LUFS_SEEDS.into_par_iter().map(f).collect()
}

/// [`WHOLE_LANE_LUFS_SD`]'s rows, each measured over [`LUFS_SEEDS`] through
/// the whole engine at its tier and style.
fn spreads() {
    println!(
        "// WHOLE_LANE_LUFS_SD: each row's loudness sd over LUFS_SEEDS through the whole engine"
    );
    for &(intensity, daylight, held) in &WHOLE_LANE_LUFS_SD {
        let index = (TIER_INTENSITIES.iter())
            .position(|&i| i == intensity)
            .expect("a pinned row's intensity is a tier's");
        let (style, _) = (STYLES.into_iter())
            .find(|&(_, d)| d == daylight)
            .expect("a pinned row's daylight is a style's");
        let batch = batch(Tier::value_variants()[index], style);
        let lufs = over_seeds(|seed| mono_lufs(&batch.whole(seed, lane_gains).remove(0).mix()));
        println!(
            "(TIER_INTENSITIES[{index}], {daylight:.1}, {:.4}), // held {held:.4}",
            audition::lufs_sd(&lufs)
        );
    }
}

/// [`SOLO_SAFE_LUFS`]: the quietest of every solo take's safe level, both
/// styles and [`LUFS_SEEDS`], as `lofi_audition --solo` renders them.
fn solo() {
    let mut safest: Option<(f64, String)> = None;
    for (style, _) in STYLES {
        let batch = batch(Tier::default(), style);
        for lane in Lane::ALL {
            let safe = over_seeds(|seed| safe_lufs(&batch.take(seed, Some(lane))));
            for (seed, safe) in LUFS_SEEDS.zip(safe) {
                if safest.as_ref().is_none_or(|&(s, _)| safe < s) {
                    safest = Some((safe, format!("{style} {}, seed {seed}", lane.name())));
                }
            }
        }
    }
    let (safe, take) = safest.expect("a solo take");
    println!(
        "SOLO_SAFE_LUFS: {:.1}, // held {SOLO_SAFE_LUFS:.1}; the loudest safe solo reads {safe:.2} ({take})",
        (safe * 10.0).floor() / 10.0
    );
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
