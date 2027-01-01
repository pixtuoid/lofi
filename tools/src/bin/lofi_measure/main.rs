//! The listening loop's numbers: what a sound change moves in a pixtuoid
//! tier's mix and in each of its lanes. They locate a change; `ab_judge.py`
//! judges it.
//! It measures a `Performance`'s song, its lanes as the stems its mix sums.

mod pins;

use std::collections::BTreeMap;
use std::ffi::OsString;

use clap::error::ErrorKind;
use clap::{CommandFactory as _, Parser};
use pixtuoid_lofi::audition::{Lane, Stems, fold, frames_lufs, mono_lufs};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi_tools::batch::{self, Batch, Take};
use pixtuoid_lofi_tools::spectrum::{Spectrum, Transform};

const SR: f64 = SAMPLE_RATE as f64;

/// The share bands' inner edges in Hz; the first is the sub band's.
const BAND_EDGES_HZ: [f64; 8] = [62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 6500.0];

/// The LTAS slope's span in Hz, fitted over the power density of its
/// fractional octave bands.
const LTAS_SPAN_HZ: [f64; 2] = [250.0, 4000.0];
const LTAS_BANDS_PER_OCTAVE: f64 = 3.0;

/// Prints each take's numbers, its lanes' and its mix's. A take plays one song.
#[derive(Debug, Parser)]
#[command(name = env!("CARGO_BIN_NAME"))]
struct Args {
    #[command(flatten)]
    batch: Batch,
    /// Print every constant the source pins to a measurement, measured again
    #[arg(long, exclusive = true)]
    pins: bool,
}

impl Args {
    /// What `line`, a command line, asks to read.
    fn read<T: Into<OsString> + Clone>(
        line: impl IntoIterator<Item = T>,
    ) -> Result<Self, clap::Error> {
        let args = Self::try_parse_from(line)?;
        if let Some(take) = args.batch.takes().iter().find(|take| take.songs() > 1) {
            return Err(Self::command().error(
                ErrorKind::ArgumentConflict,
                format!(
                    "lofi_measure reads a take's one song, so it takes no run of {} songs",
                    take.songs()
                ),
            ));
        }
        Ok(args)
    }
}

fn main() {
    let args = Args::read(std::env::args_os()).unwrap_or_else(|e| e.exit());
    if args.pins {
        pins::print();
    } else {
        measure(&args.batch);
    }
}

/// Prints each of `batch`'s takes.
fn measure(batch: &Batch) {
    let bands = bands();
    let cells = |cell: &dyn Fn(f64, f64) -> String| -> Vec<String> {
        bands.iter().map(|&(lo, hi)| cell(lo, hi)).collect()
    };
    let pct = |share: f64| format!("{:.2}%", 100.0 * share);
    let mut loudness = Vec::new();
    for take in batch.takes() {
        let song = take.queue().next(take.controls());
        let score = song.score();
        let (frames, stems) = take.stems();
        let lufs = frames_lufs(&frames);
        let mix = fold(&frames);
        println!(
            "{} {}: {} at {:.1} bpm; lead {}, comp {}; song {:.1} s: {}",
            take.group_name(),
            take.name(),
            score.style().name(),
            score.bpm(),
            score.lead_instrument_name(),
            batch::comp_names(&score),
            song.frames() as f64 / SR,
            song.form()
        );
        let header = cells(&|lo, hi| band_label((lo, hi)));
        print_row("lane", "LUFS", &header, "centroid");
        println!("  stems in shares of the mix's power, which they sum to");
        let transform = Transform::of(&mix);
        let spectrum = Spectrum::cross(&transform, &transform);
        for (name, stem) in rows(&stems) {
            let stem_transform = Transform::of(stem);
            let own = Spectrum::cross(&stem_transform, &stem_transform);
            let shares = shares_of(&Spectrum::cross(&stem_transform, &transform), &spectrum);
            print_row(
                name,
                &format!("{:.1}", mono_lufs(stem)),
                &shares.into_iter().map(pct).collect::<Vec<_>>(),
                &format!("{:.0}", own.centroid()),
            );
        }
        print_row(
            "mix",
            &format!("{lufs:.1}"),
            &cells(&|lo, hi| pct(spectrum.share(lo, hi))),
            &format!("{:.0}", spectrum.centroid()),
        );
        let slope = ltas_slope(&spectrum);
        println!(
            "  {} mix: LTAS density slope {}-{} Hz {slope:.1} dB/oct",
            take.mix_name(),
            LTAS_SPAN_HZ[0],
            LTAS_SPAN_HZ[1],
        );
        loudness.push((take, lufs));
    }
    for line in lufs_sd_lines(&loudness) {
        println!("{line}");
    }
}

/// How much `lufs` vary: their sample standard deviation, in LU.
fn lufs_sd(lufs: &[f64]) -> f64 {
    let n = lufs.len() as f64;
    let mean = lufs.iter().sum::<f64>() / n;
    (lufs.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
}

/// How much each mix's takes vary in loudness, a line a mix, from `takes`, each
/// with its gated loudness. One take's sample sd divides by zero, so its mix
/// has no line.
fn lufs_sd_lines(takes: &[(Take, f64)]) -> Vec<String> {
    let mut mixes: BTreeMap<_, Vec<f64>> = BTreeMap::new();
    for (take, lufs) in takes {
        (mixes.entry((take.group_name(), take.mix_name())))
            .or_default()
            .push(*lufs);
    }
    (mixes.into_iter())
        .filter(|(_, lufs)| lufs.len() > 1)
        .map(|((group, mix), lufs)| {
            format!(
                "{group} {mix} mix, {} takes: gated loudness sd {:.4} LU",
                lufs.len(),
                lufs_sd(&lufs)
            )
        })
        .collect()
}

/// Each stem a take's mix sums, by name: its lanes', then the plate's.
fn rows(stems: &Stems) -> impl Iterator<Item = (&'static str, &[f32])> {
    let lanes = stems.lanes().iter().map(Vec::as_slice);
    (Lane::NAMES.into_iter().zip(lanes)).chain([("plate", stems.plate())])
}

/// One row of the table: a cell per band between its LUFS and centroid.
fn print_row(name: &str, lufs: &str, bands: &[String], centroid: &str) {
    let bands: String = bands.iter().map(|cell| format!(" {cell:>7}")).collect();
    println!("  {name:<8} {lufs:>6}{bands} {centroid:>8}");
}

/// A stem's part of `mix`'s power in each band, its `cross` with the mix, as
/// a fraction of the mix's whole power.
fn shares_of(cross: &Spectrum, mix: &Spectrum) -> Vec<f64> {
    let total = mix.power(0.0, f64::INFINITY);
    bands()
        .into_iter()
        .map(|(lo, hi)| cross.power(lo, hi) / total)
        .collect()
}

/// The share bands, `[lo, hi)` Hz, from DC to Nyquist across [`BAND_EDGES_HZ`].
fn bands() -> Vec<(f64, f64)> {
    std::iter::once(0.0)
        .chain(BAND_EDGES_HZ)
        .zip(
            BAND_EDGES_HZ
                .into_iter()
                .chain(std::iter::once(f64::INFINITY)),
        )
        .collect()
}

fn band_label((lo, hi): (f64, f64)) -> String {
    let hz = |f: f64| {
        if f < 1000.0 {
            format!("{f}")
        } else {
            format!("{}k", f / 1000.0)
        }
    };
    if lo == 0.0 {
        format!("<{}", hz(hi))
    } else if hi.is_infinite() {
        format!(">{}", hz(lo))
    } else {
        format!("{}-{}", hz(lo), hz(hi))
    }
}

/// The least-squares slope, in dB per octave, of `spectrum`'s power DENSITY (per bin,
/// not per band, which would add 10·log10(2) dB/oct) over the fractional
/// octave bands across [`LTAS_SPAN_HZ`].
fn ltas_slope(spectrum: &Spectrum) -> f64 {
    let [lo, hi] = LTAS_SPAN_HZ;
    let width = 2f64.powf(1.0 / LTAS_BANDS_PER_OCTAVE);
    let count = (LTAS_BANDS_PER_OCTAVE * (hi / lo).log2()).round() as i32;
    let points: Vec<(f64, f64)> = (0..count)
        .map(|b| {
            let f0 = lo * width.powi(b);
            let f1 = f0 * width;
            let (sum, bins) = spectrum
                .bins()
                .filter(|&(f, _)| f >= f0 && f < f1)
                .fold((0.0, 0usize), |(s, c), (_, p)| (s + p, c + 1));
            ((f0 * f1).sqrt().log2(), 10.0 * (sum / bins as f64).log10())
        })
        .collect();
    let mean =
        |pick: fn(&(f64, f64)) -> f64| points.iter().map(pick).sum::<f64>() / points.len() as f64;
    let (mx, my) = (mean(|p| p.0), mean(|p| p.1));
    let sxy: f64 = points.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
    let sxx: f64 = points.iter().map(|(x, _)| (x - mx) * (x - mx)).sum();
    sxy / sxx
}

#[cfg(test)]
mod tests {
    use pixtuoid_lofi::dsp::NoiseStream;
    use pixtuoid_lofi::{Frame, audition};

    use super::*;

    /// Three readings two units apart spread by exactly two when their squares
    /// are divided by n − 1, as a sample's are. By n they would read √(8/3).
    #[test]
    fn lufs_vary_by_their_sample_standard_deviation() {
        assert_eq!(lufs_sd(&[-22.0, -24.0, -26.0]), 2.0);
    }

    #[test]
    fn a_mixs_loudness_sd_is_over_all_its_takes_and_one_take_has_none() {
        let take = |flags: &[&str]| {
            read(flags)
                .expect("the flags parse")
                .batch
                .takes()
                .remove(0)
        };
        let moderate = || take(&["--style", "sleep"]);
        let busy = || take(&["--style", "sleep", "--tier", "busy"]);
        let rain = take(&["--sweep", "rain"]);
        let hiphop = || take(&["--style", "hiphop"]);
        let takes = [
            (moderate(), -14.0),
            (busy(), -20.0),
            (hiphop(), -10.0),
            (moderate(), -16.0),
            (rain, -14.0),
            (moderate(), -18.0),
            (busy(), -20.0),
            (hiphop(), -10.0),
        ];
        assert_eq!(
            lufs_sd_lines(&takes),
            [
                "hiphop moderate mix, 2 takes: gated loudness sd 0.0000 LU",
                "sleep busy mix, 2 takes: gated loudness sd 0.0000 LU",
                "sleep moderate mix, 3 takes: gated loudness sd 2.0000 LU",
            ]
        );
    }

    fn read(flags: &[&str]) -> Result<Args, clap::Error> {
        Args::read([&["lofi_measure"], flags].concat())
    }

    #[test]
    fn a_take_of_more_than_one_song_is_refused() {
        assert!(read(&["--sweep", "rain"]).is_ok());
        assert!(read(&["--sweep", "dusk"]).is_err());
        assert!(read(&["--songs", "2"]).is_err());
    }

    #[test]
    fn the_pins_are_read_alone() {
        assert!(read(&["--pins"]).is_ok());
        assert!(read(&["--pins", "--tier", "busy"]).is_err());
    }

    #[test]
    fn the_studys_tempo_prior_is_the_middle_of_lofi_bibles_sweet_spot() {
        let bible =
            include_str!("../../../../.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md");
        let study = include_str!("../../../../.claude/skills/procedural-lofi/study/analyze.py");
        let (lo, hi) = (74.0, 80.0);
        for (file, text, says) in [
            ("LOFI-BIBLE.md", bible, format!("sweet spot, {lo}–{hi},")),
            (
                "analyze.py",
                study,
                format!("PRIOR_BPM = {:?}", f64::midpoint(lo, hi)),
            ),
        ] {
            assert!(text.contains(&says), "{file} no longer reads {says:?}");
        }
    }

    #[test]
    fn takes_render_inside_lofi_bibles_loudness_target() {
        let bible =
            include_str!("../../../../.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md");
        let row = (bible.lines())
            .find_map(|line| line.strip_prefix("- **Loudness**: **"))
            .expect("LOFI-BIBLE.md has a loudness row");
        let target = row
            .split(" LUFS")
            .next()
            .unwrap_or_default()
            .replace('−', "-");
        let [lo, hi] = [0, 1].map(|i| {
            (target.split(" to ").nth(i))
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or_else(|| panic!("LOFI-BIBLE.md's loudness row reads {target:?}"))
        });
        assert!(
            (lo..=hi).contains(&audition::TARGET_LUFS),
            "{} LUFS outside {lo}..={hi}",
            audition::TARGET_LUFS
        );
    }

    #[test]
    fn the_studys_slope_is_fitted_over_the_bands_a_takes_is() {
        let study = include_str!("../../../../.claude/skills/procedural-lofi/study/timbre.py");
        let [lo, hi] = LTAS_SPAN_HZ;
        for says in [
            format!("SLOPE_HZ = ({lo:?}, {hi:?})"),
            format!("SLOPE_BANDS_PER_OCTAVE = {LTAS_BANDS_PER_OCTAVE}"),
        ] {
            assert!(
                study.lines().any(|line| line == says),
                "timbre.py no longer reads {says:?}"
            );
        }
    }

    #[test]
    fn the_bass_window_is_lofi_bibles_r7() {
        let bible =
            include_str!("../../../../.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md");
        let low = audition::BASS_LOW;
        let high = low + audition::OCTAVE - 1;
        let row = format!("bass root **{low}–{high}**");
        assert!(
            bible.contains(&row),
            "LOFI-BIBLE.md no longer reads {row:?}"
        );
    }

    #[test]
    fn the_bands_split_the_top_at_4_and_6_5_khz() {
        let labels: Vec<String> = bands().into_iter().map(band_label).collect();
        let want = [
            "<62", "62-125", "125-250", "250-500", "500-1k", "1k-2k", "2k-4k", "4k-6.5k", ">6.5k",
        ];
        assert_eq!(labels, want);
    }

    #[test]
    fn a_takes_stem_rows_sum_to_its_mix_row() {
        // f32's rounding, of each stem and of the frame it sums to
        let rounding = 8.0 * f64::from(f32::EPSILON);
        let take = &read(&[]).expect("no flag parses").batch.takes()[0];
        let mut frames = vec![Frame::default(); 10 * SAMPLE_RATE as usize];
        let mut stems = Stems::default();
        stems.render(
            &mut audition::performance(take.queue(), take.controls()),
            &mut frames,
        );
        let mix = Transform::of(&fold(&frames));
        let spectrum = Spectrum::cross(&mix, &mix);
        let shares: Vec<Vec<f64>> = rows(&stems)
            .map(|(_, stem)| shares_of(&Spectrum::cross(&Transform::of(stem), &mix), &spectrum))
            .collect();
        for (k, (lo, hi)) in bands().into_iter().enumerate() {
            let sum: f64 = shares.iter().map(|row| row[k]).sum();
            let want = spectrum.share(lo, hi);
            assert!(
                (sum - want).abs() < rounding,
                "{}: the stems sum to {sum}, the mix {want}",
                band_label((lo, hi))
            );
        }
    }

    #[test]
    fn white_noise_has_a_flat_ltas_density() {
        let mut rng = NoiseStream::new(1);
        let noise: Vec<f32> = (0..1 << 20).map(|_| rng.unit() - 0.5).collect();
        let slope = ltas_slope(&Spectrum::of(&noise));
        assert!(slope.abs() < 0.5, "{slope}");
    }

    /// Noise of one slope reads the same over most bands, so the tests beside this
    /// one can pass on the wrong ones.
    #[test]
    fn a_tone_in_the_spans_top_band_tilts_the_slope() {
        let step = std::f64::consts::TAU * 0.95 * LTAS_SPAN_HZ[1] / SR;
        let mut rng = NoiseStream::new(1);
        let noise: Vec<f32> = (0..1 << 20)
            .map(|i| rng.unit() - 0.5 + (step * f64::from(i)).sin() as f32)
            .collect();
        let slope = ltas_slope(&Spectrum::of(&noise));
        assert!(slope > 1.0, "{slope}");
    }

    #[test]
    fn brown_noise_falls_6_db_per_octave() {
        let mut rng = NoiseStream::new(1);
        let mut walk = 0.0f64;
        let brown: Vec<f32> = (0..1 << 20)
            .map(|_| {
                walk += f64::from(rng.unit() - 0.5);
                walk as f32
            })
            .collect();
        let slope = ltas_slope(&Spectrum::of(&brown));
        assert!((slope - (-6.0)).abs() < 0.5, "{slope}");
    }
}
