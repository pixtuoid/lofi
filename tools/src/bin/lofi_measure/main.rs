//! The listening loop's numbers: what a sound change moves in a pixtuoid
//! tier's mix and in each of its lanes, and where the mix's spectrum sits in
//! the reference corpus. They locate a change; `ab_judge.py` judges it.
//! It measures a `Performance`'s song, its lanes as the stems its mix sums.

mod corpus;
mod pins;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context as _, ensure};
use clap::error::ErrorKind;
use clap::{CommandFactory as _, Parser};
use pixtuoid_lofi::Frame;
use pixtuoid_lofi::audition::{
    self, Lane, STYLES, Score, Stems, channels, fold, gated_lufs, mono_lufs,
};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi_tools::batch::{self, Batch, Take};

use corpus::{BAND_EDGES_HZ, CORPUS, LTAS_BANDS_PER_OCTAVE, LTAS_SPAN_HZ, percentile, spread};

const SR: f64 = SAMPLE_RATE as f64;

/// `LOFI-BIBLE.md`'s MEASURED tempo of each of [`STYLES`], printed as a guard
/// rail beside the take's.
const BPM_RAILS: [[f64; 2]; STYLES.len()] = [[62.0, 85.0], [56.0, 76.0]];

/// Prints each take's numbers, its lanes' and its mix's, beside the reference
/// corpus's. A take plays one song.
#[derive(Debug, Parser)]
#[command(name = env!("CARGO_BIN_NAME"))]
struct Args {
    #[command(flatten)]
    batch: Batch,
    /// Read every track of a style's corpus as a take is read, through ffmpeg's
    /// decoder, and print the `CORPUS` and `MEASURED_ON` they give
    #[arg(long, value_name = "REFS/STYLE", exclusive = true)]
    corpus: Option<PathBuf>,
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

fn main() -> anyhow::Result<()> {
    let args = Args::read(std::env::args_os()).unwrap_or_else(|e| e.exit());
    if let Some(dir) = &args.corpus {
        return read_corpus(dir);
    }
    if args.pins {
        pins::print();
    } else {
        measure(&args.batch);
    }
    Ok(())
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
        let started = Instant::now();
        let frames = take.perform();
        let took = started.elapsed();
        let lufs = frames_lufs(&frames);
        let mix = fold(&frames);
        // rendered again, so the render's time is the shipped one's
        let stems = take.stems();
        // none for a written song, whose score spans it whole
        let loop_len = Some(audition::samples_at(score.loop_secs(), SAMPLE_RATE))
            .filter(|&len| len < mix.len());
        println!(
            "{} {}: {}; lead {}, comp {}; {}song {:.1} s: {}",
            take.group_name(),
            take.name(),
            rail(f64::from(score.bpm()), bpm_rail(&score), " bpm"),
            score.lead_instrument_name(),
            batch::comp_names(&score),
            loop_len.map_or(String::new(), |len| format!(
                "loop {:.2} s; ",
                len as f64 / SR
            )),
            song.frames() as f64 / SR,
            song.form()
        );
        let header = cells(&|lo, hi| band_label((lo, hi)));
        print_row("lane", "LUFS", &header, "centroid", "ms");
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
                "-",
            );
        }
        print_row(
            "mix",
            &format!("{lufs:.1}"),
            &cells(&|lo, hi| pct(spectrum.share(lo, hi))),
            &format!("{:.0}", spectrum.centroid()),
            &format!("{:.0}", took.as_secs_f64() * 1e3),
        );
        let spreads = bands.iter().zip(CORPUS.shares_pct);
        print_row(
            "corpus",
            "",
            &(spreads
                .map(|(&(lo, hi), spread)| percentile(100.0 * spectrum.share(lo, hi), spread)))
            .collect::<Vec<_>>(),
            &percentile(spectrum.centroid(), CORPUS.centroid_hz),
            "",
        );
        let slope = spectrum.ltas_slope();
        let repeats = loop_len.map(|len| {
            let alike = loop_autocorrelation(&mix, len);
            format!("; autocorrelation at the loop {alike:.4}")
        });
        println!(
            "  {} mix: LTAS density slope {}-{} Hz {slope:.1} dB/oct ({} of the corpus){}; rendered at {:.4} of real time",
            take.mix_name(),
            LTAS_SPAN_HZ[0],
            LTAS_SPAN_HZ[1],
            percentile(slope, CORPUS.ltas_db_per_oct),
            repeats.unwrap_or_default(),
            took.as_secs_f64() / (mix.len() as f64 / SR)
        );
        loudness.push((take, lufs));
    }
    for line in lufs_sd_lines(&loudness) {
        println!("{line}");
    }
}

/// Frames' gated loudness, on their two channels.
fn frames_lufs(frames: &[Frame]) -> f64 {
    let [left, right] = channels(frames);
    gated_lufs(&[&left, &right], SAMPLE_RATE)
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

/// The skill's reader of a corpus, which prints a pinned one's tracks and
/// refuses any other: the pins are its own.
const CORPUS_READER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../.claude/skills/procedural-lofi/judge/corpus.py"
);

/// How many decimals a printed share keeps: the top band's percentiles are
/// thousandths of a percent apart, and a spread must rise.
const SHARE_DECIMALS: usize = 3;

/// Reads every track of the corpus `dir` as a take's mix is read, and prints
/// the [`CORPUS`] and `MEASURED_ON` they give, for `corpus.rs`.
fn read_corpus(dir: &Path) -> anyhow::Result<()> {
    let listed = Command::new("python3")
        .args(["-I", CORPUS_READER])
        .arg(dir)
        .output()
        .context("couldn't run python3, which lists a corpus's tracks")?;
    ensure!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let files: Vec<PathBuf> = String::from_utf8(listed.stdout)?
        .lines()
        .map(PathBuf::from)
        .collect();
    let mut shares = vec![Vec::new(); bands().len()];
    let (mut centroids, mut slopes) = (Vec::new(), Vec::new());
    for (i, file) in files.iter().enumerate() {
        let frames = decode(file).with_context(|| format!("couldn't read reference {i}"))?;
        let spectrum = Spectrum::of(&fold(&frames));
        for (share, (lo, hi)) in shares.iter_mut().zip(bands()) {
            share.push(100.0 * spectrum.share(lo, hi));
        }
        centroids.push(spectrum.centroid());
        slopes.push(spectrum.ltas_slope());
        // by index, as corpus.py's refusals are
        eprintln!("read reference {i}");
    }
    let row = |values: Vec<f64>, digits: usize| {
        let cells: Vec<String> = spread(values)
            .iter()
            .map(|v| format!("{v:.digits$}"))
            .collect();
        format!("[{}]", cells.join(", "))
    };
    println!("// {} tracks", files.len());
    println!("pub(crate) const CORPUS: Corpus = Corpus {{\n    shares_pct: [");
    for share in shares {
        println!("        {},", row(share, SHARE_DECIMALS));
    }
    println!("    ],\n    centroid_hz: {},", row(centroids, 1));
    println!("    ltas_db_per_oct: {},\n}};", row(slopes, 2));
    println!(
        "pub(crate) const MEASURED_ON: Axes = Axes {{\n    band_edges_hz: {BAND_EDGES_HZ:?},\n    ltas_span_hz: {LTAS_SPAN_HZ:?},\n    ltas_bands_per_octave: {LTAS_BANDS_PER_OCTAVE:?},\n    sample_rate: {SAMPLE_RATE},\n}};"
    );
    Ok(())
}

/// `path` decoded by ffmpeg to stereo f32 at [`SAMPLE_RATE`], piped rather
/// than written, so no audio lands on disk.
fn decode(path: &Path) -> anyhow::Result<Vec<Frame>> {
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-f",
            "f32le",
            "-ac",
            "2",
            "-ar",
            &SAMPLE_RATE.to_string(),
            "-",
        ])
        .output()
        .context("couldn't run ffmpeg, which decodes a corpus's tracks")?;
    // a corpus's names are private, and ffmpeg's own message holds the file's
    // (<https://github.com/FFmpeg/FFmpeg/blob/n8.0/fftools/ffmpeg_opt.c#L1370>)
    ensure!(
        out.status.success(),
        "ffmpeg can't decode it: {}",
        out.status
    );
    let samples: Vec<f32> = (out.stdout.as_chunks::<4>().0.iter())
        .map(|&bytes| f32::from_le_bytes(bytes))
        .collect();
    Ok(samples.as_chunks::<2>().0.to_vec())
}

/// Each stem a take's mix sums, by name: its lanes', then the plate's.
fn rows(stems: &Stems) -> impl Iterator<Item = (&'static str, &[f32])> {
    let lanes = stems.lanes().iter().map(Vec::as_slice);
    (Lane::NAMES.into_iter().zip(lanes)).chain([("plate", stems.plate())])
}

/// One row of the table: a cell per band between its LUFS and centroid.
fn print_row(name: &str, lufs: &str, bands: &[String], centroid: &str, ms: &str) {
    let bands: String = bands.iter().map(|cell| format!(" {cell:>7}")).collect();
    println!("  {name:<8} {lufs:>6}{bands} {centroid:>8} {ms:>6}");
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

/// The [`BPM_RAILS`] of the style `score` is written in.
fn bpm_rail(score: &Score) -> [f64; 2] {
    let style = (STYLES.iter()).position(|&(name, _)| name == score.style_name());
    BPM_RAILS[style.expect("a score's style is one of STYLES")]
}

/// `value` beside its guard rail and which side of it the value sits on.
fn rail(value: f64, [lo, hi]: [f64; 2], unit: &str) -> String {
    let side = if value < lo {
        "under"
    } else if value > hi {
        "over"
    } else {
        "inside"
    };
    format!("{value:.1}{unit} ({side} the MEASURED {lo}-{hi}{unit})")
}

/// How alike the soak is to itself a loop later, 1 when every loop repeats.
fn loop_autocorrelation(mix: &[f32], loop_len: usize) -> f64 {
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (&a, &b) in mix.iter().zip(&mix[loop_len..]) {
        let (a, b) = (f64::from(a), f64::from(b));
        ab += a * b;
        aa += a * a;
        bb += b * b;
    }
    ab / (aa * bb).sqrt()
}

/// A buffer's DFT, zero-padded to a power of two.
struct Transform {
    re: Vec<f64>,
    im: Vec<f64>,
}

impl Transform {
    fn of(buf: &[f32]) -> Self {
        let (re, im) = audition::transform(buf);
        Self { re, im }
    }
}

/// A power spectrum: bins `0..=n/2` of an `n`-point [`Transform`].
struct Spectrum {
    power: Vec<f64>,
    hz_per_bin: f64,
}

impl Spectrum {
    fn of(buf: &[f32]) -> Self {
        let transform = Transform::of(buf);
        Self::cross(&transform, &transform)
    }

    /// `a`'s cross-power with `b`, Re(A·B̄) per bin: `a`'s power when `b` is
    /// `a`, and over parts that sum to `b`, summing to `b`'s power where the
    /// parts' own powers would miss the terms between them.
    ///
    /// # Panics
    ///
    /// If `a` and `b` are of different lengths, whose bins differ.
    fn cross(a: &Transform, b: &Transform) -> Self {
        let n = a.re.len();
        assert_eq!(n, b.re.len(), "transforms of different lengths");
        let power = (0..=n / 2)
            .map(|k| a.re[k] * b.re[k] + a.im[k] * b.im[k])
            .collect();
        Self {
            power,
            hz_per_bin: SR / n as f64,
        }
    }

    /// `(Hz, power)` per bin, DC left out: it carries no pitch.
    fn bins(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        (1..self.power.len()).map(|k| (k as f64 * self.hz_per_bin, self.power[k]))
    }

    /// The power in `[lo, hi)` Hz.
    fn power(&self, lo: f64, hi: f64) -> f64 {
        (self.bins())
            .filter(|&(f, _)| f >= lo && f < hi)
            .map(|(_, p)| p)
            .sum()
    }

    /// The fraction of the power in `[lo, hi)` Hz.
    fn share(&self, lo: f64, hi: f64) -> f64 {
        self.power(lo, hi) / self.power(0.0, f64::INFINITY)
    }

    fn centroid(&self) -> f64 {
        let (mut num, mut den) = (0.0, 0.0);
        for (f, p) in self.bins() {
            num += f * p;
            den += p;
        }
        num / den
    }

    /// The least-squares slope, in dB per octave, of power DENSITY (per bin,
    /// not per band, which would add 10·log10(2) dB/oct) over the fractional
    /// octave bands across [`LTAS_SPAN_HZ`].
    fn ltas_slope(&self) -> f64 {
        let [lo, hi] = LTAS_SPAN_HZ;
        let width = 2f64.powf(1.0 / LTAS_BANDS_PER_OCTAVE);
        let count = (LTAS_BANDS_PER_OCTAVE * (hi / lo).log2()).round() as i32;
        let points: Vec<(f64, f64)> = (0..count)
            .map(|b| {
                let f0 = lo * width.powi(b);
                let f1 = f0 * width;
                let (sum, bins) = self
                    .bins()
                    .filter(|&(f, _)| f >= f0 && f < f1)
                    .fold((0.0, 0usize), |(s, c), (_, p)| (s + p, c + 1));
                ((f0 * f1).sqrt().log2(), 10.0 * (sum / bins as f64).log10())
            })
            .collect();
        let mean = |pick: fn(&(f64, f64)) -> f64| {
            points.iter().map(pick).sum::<f64>() / points.len() as f64
        };
        let (mx, my) = (mean(|p| p.0), mean(|p| p.1));
        let sxy: f64 = points.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
        let sxx: f64 = points.iter().map(|(x, _)| (x - mx) * (x - mx)).sum();
        sxy / sxx
    }
}

#[cfg(test)]
mod tests {
    use pixtuoid_lofi::Frame;
    use pixtuoid_lofi::dsp::NoiseStream;

    use super::*;

    fn sine(hz: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f64::consts::TAU * hz * i as f64 / SR).sin() as f32)
            .collect()
    }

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
    fn the_corpus_and_the_pins_are_each_read_alone() {
        assert!(read(&["--corpus", "refs"]).is_ok());
        assert!(read(&["--pins"]).is_ok());
        for flags in [
            &["--corpus", "refs", "--tier", "busy"][..],
            &["--pins", "--tier", "busy"],
            &["--pins", "--corpus", "refs"],
        ] {
            assert!(read(flags).is_err(), "{flags:?} parsed");
        }
    }

    #[test]
    fn each_styles_rail_and_draws_are_lofi_bibles_tempo_row() {
        let bible =
            include_str!("../../../../.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md");
        for ((style, daylight), [lo, hi]) in STYLES.into_iter().zip(BPM_RAILS) {
            let controls = pixtuoid_lofi::Controls::default().with_daylight(daylight);
            // enough drafts to draw each end's rounded tempo, a half of one of
            // the BPM its style's `bpm` spans
            let drafts = (0..512).map(|seed| {
                let text = audition::draft(seed, controls, None);
                let song = audition::WrittenSong::read(&text).expect("a draft reads");
                audition::Queue::from(audition::Run::Written(song.into(), 0))
                    .next(controls)
                    .score()
            });
            let (mut slowest, mut fastest) = (f64::INFINITY, 0.0f64);
            for score in drafts {
                assert_eq!(bpm_rail(&score), [lo, hi], "{style}");
                slowest = slowest.min(f64::from(score.bpm()));
                fastest = fastest.max(f64::from(score.bpm()));
            }
            let rail = format!("BPM, {style}: {lo}–{hi} (MEASURED");
            assert!(
                bible.contains(&rail),
                "LOFI-BIBLE.md no longer reads {rail:?}"
            );
            let draws = format!("{style} draws {slowest}–{fastest}");
            assert!(
                bible.contains(&draws),
                "{style} draws {slowest}–{fastest} BPM: if you meant that, make LOFI-BIBLE.md's BPM row read {draws:?}"
            );
        }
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
    fn a_corpus_of_no_style_is_refused() {
        let e = read_corpus(Path::new("no-style")).expect_err("a corpus of no style is refused");
        assert!(e.to_string().contains("refusing the corpus"), "{e:#}");
    }

    #[test]
    fn the_corpus_read_is_the_one_its_readers_pin() {
        let reader = include_str!("../../../../.claude/skills/procedural-lofi/judge/corpus.py");
        let pin = format!("\"hiphop\": \"{}\"", corpus::MANIFEST_SHA256);
        assert!(
            reader.contains(&pin),
            "corpus.py pins another hiphop corpus than CORPUS was read from: \
             read it again with `lofi_measure --corpus REFS/hiphop`, then set MANIFEST_SHA256 to that pin"
        );
    }

    #[test]
    fn the_corpus_was_read_on_the_axes_a_take_is_read_on() {
        use corpus::MEASURED_ON;
        assert_eq!(MEASURED_ON.band_edges_hz, BAND_EDGES_HZ);
        assert_eq!(MEASURED_ON.ltas_span_hz, LTAS_SPAN_HZ);
        assert_eq!(MEASURED_ON.ltas_bands_per_octave, LTAS_BANDS_PER_OCTAVE);
        assert_eq!(MEASURED_ON.sample_rate, SAMPLE_RATE);
    }

    #[test]
    fn a_spread_is_numpys_linear_percentile() {
        // numpy.percentile([1, 2, 3, 4], [10, 25, 50, 75, 90])
        let got = spread(vec![4.0, 1.0, 3.0, 2.0]);
        for (g, w) in got.iter().zip([1.3, 1.75, 2.5, 3.25, 3.7]) {
            assert!((g - w).abs() < 1e-12, "{got:?}");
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
    fn every_corpus_spread_rises() {
        let spreads =
            (CORPUS.shares_pct.iter()).chain([&CORPUS.centroid_hz, &CORPUS.ltas_db_per_oct]);
        for spread in spreads {
            assert!(spread.is_sorted_by(|a, b| a < b), "{spread:?}");
        }
    }

    #[test]
    fn a_reading_falls_between_the_percentiles_around_it() {
        let spread = [1.0, 2.0, 3.0, 4.0, 5.0];
        for (value, want) in [
            (0.5, "<p10"),
            (1.0, "p10-25"),
            (2.5, "p25-50"),
            (5.0, "p75-90"),
            (5.5, ">p90"),
        ] {
            assert_eq!(percentile(value, spread), want, "{value}");
        }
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
    fn a_tone_lands_in_its_band_at_its_frequency() {
        let s = Spectrum::of(&sine(100.0, 1 << 16));
        assert!(s.share(62.0, 125.0) > 0.99, "{}", s.share(62.0, 125.0));
        assert!((s.centroid() - 100.0).abs() < 1.0, "{}", s.centroid());
    }

    #[test]
    fn white_noise_has_a_flat_ltas_density() {
        let mut rng = NoiseStream::new(1);
        let noise: Vec<f32> = (0..1 << 20).map(|_| rng.unit() - 0.5).collect();
        let slope = Spectrum::of(&noise).ltas_slope();
        assert!(slope.abs() < 0.5, "{slope}");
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
        let slope = Spectrum::of(&brown).ltas_slope();
        assert!((slope - (-6.0)).abs() < 0.5, "{slope}");
    }
}
