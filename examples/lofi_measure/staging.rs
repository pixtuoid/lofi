//! The stream's staging beside what it stands in for: each lane's whole-lane
//! render over [`STAGING_SEEDS`], read for the gains its peak normalizations
//! applied and for its gated loudness. `lanes.rs`'s whole-lane level test holds
//! the loudness's medians.

use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, Lane, STAGING_SEEDS, gated_lufs};
use pixtuoid_lofi::dsp::SAMPLE_RATE;

use crate::batch::STYLES;
use crate::corpus::spread;

pub(crate) fn median(values: Vec<f64>) -> f64 {
    let [_, _, median, _, _] = spread(values);
    median
}

/// Prints each style's staging, each lane's beside the medians of its
/// whole-lane normalizations and how far the stream's level sits from theirs,
/// and the whole-lane loudness rows, as the source holds them. Each
/// seed's first song renders each lane on its own fork of that seed's noise,
/// as a whole-lane take does.
pub(crate) fn print() {
    let mut rows = Vec::new();
    println!(
        "// staging, then medians over STAGING_SEEDS of each lane's whole-lane normalizations"
    );
    for (name, daylight) in STYLES {
        // the style's record, its static
        let record = name.to_uppercase();
        println!("// {record}.staging");
        let controls = Controls::default().with_daylight(daylight);
        let mut lufs_row = Vec::new();
        let first = audition::song_score(STAGING_SEEDS.start, 0, controls);
        for lane in Lane::ALL {
            let (mut ins, mut outs, mut lufs) = (Vec::new(), Vec::new(), Vec::new());
            for seed in STAGING_SEEDS {
                let score = audition::song_score(seed, 0, controls);
                let mut noise = audition::lane_noise(seed);
                let (buf, [gain_in, gain_out]) =
                    audition::staged_lane(&score, lane, &mut noise[lane as usize]);
                ins.push(f64::from(gain_in));
                outs.push(f64::from(gain_out));
                lufs.push(gated_lufs(&[&buf], SAMPLE_RATE));
            }
            eprintln!("staged {name} {}", lane.name());
            let [gain_in, gain_out] = audition::staging(&first, lane);
            // a lane its style writes nothing in normalizes silence: no gain
            // to fit, and a loudness the table holds as such
            if lufs.iter().all(|&l| l == f64::NEG_INFINITY) {
                println!("[{gain_in:.4}, {gain_out:.4}], // {}: silent", lane.name());
                lufs_row.push("f64::NEG_INFINITY".to_owned());
                continue;
            }
            let (median_in, median_out) = (median(ins), median(outs));
            let off_db = 20.0 * (gain_in * gain_out / (median_in * median_out)).log10();
            println!(
                "[{gain_in:.4}, {gain_out:.4}], // {}: medians [{median_in:.4}, \
                 {median_out:.4}], {off_db:+.2} dB from them",
                lane.name()
            );
            lufs_row.push(format!("{:.2}", median(lufs)));
        }
        rows.push(format!("(&{record}, [{}]),", lufs_row.join(", ")));
    }
    println!("// whole-lane rows: medians over STAGING_SEEDS of each lane's gated loudness");
    for row in rows {
        println!("{row}");
    }
}
