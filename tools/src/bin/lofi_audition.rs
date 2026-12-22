//! The generator's STATISTICAL gate: render N random-seed takes to wav so
//! `ab_judge.py` judges the COMPOSER, not one take. A take is the first
//! `--songs` songs of a seed's run at one of pixtuoid's tiers, or under a named
//! `--sweep` of control calls, through either engine (`batch::Engine`): a
//! stream take carries its songs' side, the lanes', room's and plate's, on
//! its two channels, a whole-lane one is dry and centred.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};

use anyhow::ensure;
use clap::builder::TypedValueParser as _;
use clap::error::ErrorKind;
use clap::{CommandFactory as _, Parser};
use hound::{SampleFormat, WavSpec, WavWriter};
use pixtuoid_lofi::Frame;
use pixtuoid_lofi::audition::{Lane, TARGET_LUFS, channels, gated_lufs};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi_tools::batch::{self, Batch, Engine, SOLO_SAFE_LUFS};
use rayon::iter::{IntoParallelRefIterator as _, ParallelIterator as _};

/// What a solo take renders at instead of [`TARGET_LUFS`], at which a lane
/// alone peaks past full scale.
const SOLO_TARGET_LUFS: f64 = SOLO_SAFE_LUFS - SOLO_MARGIN_DB;

/// Room for a seed past [`SOLO_SAFE_LUFS`]'s sweep to peak higher (opinion).
const SOLO_MARGIN_DB: f64 = 1.0;

/// The gains a take's levelling tries at most, each moving fewer blocks
/// across the gate than the last (opinion).
const LEVEL_PASSES: usize = 4;

/// How near its target a levelled take lands, in LU (opinion).
const LEVEL_TOLERANCE_LU: f64 = 0.01;

fn main() -> anyhow::Result<()> {
    let args = Args::read(std::env::args_os()).unwrap_or_else(|e| e.exit());
    fs::create_dir_all(&args.out)?;
    let takes = args.takes()?;
    let files = match args.shuffle {
        Some(_) => shuffled_names(takes.len()),
        None => takes.iter().map(|take| take.name.clone()).collect(),
    };
    let mut order: Vec<(&String, &Take)> = files.iter().zip(&takes).collect();
    // rendered in file-name order, so the files' times don't give the seeds away
    order.sort_by_key(|&(file, _)| file);
    args.each(&order, |&(file, take)| {
        write_wav(&args.out.join(file), &args.render(&take.run, take.seed))
    })?;
    if let Some(key) = &args.shuffle {
        let mut w = BufWriter::new(File::create(key)?);
        for (file, take) in &order {
            writeln!(w, "{file} {}", take.name)?;
        }
        w.flush()?;
        println!("\nblind-audition:");
    } else {
        for &(file, take) in &order {
            let (seed, score) = (take.seed, take.run.score(take.seed));
            println!(
                "  seed {seed:3}  {:>3.0} bpm  lead={:7}  comp={:13}  {}",
                score.bpm(),
                score.lead_instrument_name(),
                batch::comp_names(&score),
                args.out.join(file).display()
            );
        }
        println!("\nblind-audition (--shuffle KEYFILE hides the seeds):");
    }
    for (file, ..) in &order {
        println!("  afplay {}", args.out.join(file).display());
    }
    Ok(())
}

/// One take a run renders: its seed in one of the run's batches, and its
/// file name.
struct Take {
    run: Batch,
    seed: u64,
    name: String,
}

/// Renders takes to wav files: each the first songs of a seed's run.
#[derive(Debug, Parser)]
#[command(name = env!("CARGO_BIN_NAME"))]
struct Args {
    #[command(flatten)]
    batch: Batch,
    /// Where the takes go
    #[arg(long, value_name = "DIR", default_value = "audio-demos")]
    out: PathBuf,
    /// Play this lane alone, under `--engine whole`
    #[arg(
        long,
        value_name = "LANE",
        value_parser = batch::index_in(Lane::NAMES).map(|i| Lane::ALL[i]),
        conflicts_with_all = ["tier", "sweep", "named"]
    )]
    solo: Option<Lane>,
    /// Name the takes in a random order, and write which is which here
    #[arg(long, value_name = "KEYFILE")]
    shuffle: Option<PathBuf>,
}

impl Args {
    /// What `line`, a command line, asks to render.
    fn read<T: Into<OsString> + Clone>(
        line: impl IntoIterator<Item = T>,
    ) -> Result<Self, clap::Error> {
        let args = Self::try_parse_from(line)?;
        if args.solo.is_some() && args.batch.engine != Engine::WholeLane {
            return Err(Self::command().error(
                ErrorKind::ArgumentConflict,
                "--solo renders one lane whole, so it takes --engine whole",
            ));
        }
        Ok(args)
    }

    /// Every take of every run, named for its group, its mix, the style its
    /// first song plays, whose corpus the judge reads it against, and its
    /// seed. No engine changes a name, so `ab_listen.py` pairs a whole-lane
    /// batch with a stream batch.
    fn takes(&self) -> anyhow::Result<Vec<Take>> {
        let runs = self.batch.runs();
        let takes = runs.iter().flat_map(|run| {
            let mix = match self.solo {
                Some(lane) => lane.name().to_owned(),
                None => run.mix_name(),
            };
            let group = run.group_name();
            (run.seeds()).map(move |seed| Take {
                run: *run,
                seed,
                name: format!(
                    "gen_{group}_{mix}_{}_{seed:03}.wav",
                    run.score(seed).style_name()
                ),
            })
        });
        distinct(takes.collect())
    }

    /// `seed`'s take in `run` at its target loudness, as near as its peak lets
    /// it.
    fn render(&self, run: &Batch, seed: u64) -> Vec<Frame> {
        levelled(run.take(seed, self.solo), self.target_lufs())
    }

    /// `write` of each take in `order`, on every core; under `--shuffle` one
    /// after another, since threads finish a take when its render does, which
    /// would sort the files by what they hold.
    fn each<T: Sync>(
        &self,
        order: &[T],
        write: impl Fn(&T) -> anyhow::Result<()> + Send + Sync,
    ) -> anyhow::Result<()> {
        match self.shuffle {
            Some(_) => order.iter().try_for_each(write),
            None => order.par_iter().try_for_each(write),
        }
    }

    /// The gated loudness every take of the run renders at.
    fn target_lufs(&self) -> f64 {
        match self.solo {
            Some(_) => SOLO_TARGET_LUFS,
            None => TARGET_LUFS,
        }
    }
}

/// `takes`, or an error if two share a name, since the second would overwrite
/// the first's file.
fn distinct(takes: Vec<Take>) -> anyhow::Result<Vec<Take>> {
    let mut names: Vec<&str> = takes.iter().map(|take| take.name.as_str()).collect();
    names.sort_unstable();
    for pair in names.windows(2) {
        ensure!(pair[0] != pair[1], "two takes would both write {}", pair[0]);
    }
    Ok(takes)
}

/// `take` turned to `target` LUFS, or only as far as full scale: a normalizer
/// weighs a track's headroom against its target
/// (<https://support.spotify.com/us/artists/article/loudness-normalization/>),
/// and a clipped take would be a different take.
fn levelled(mut take: Vec<Frame>, target: f64) -> Vec<Frame> {
    let [left, right] = channels(&take);
    let lufs_at = |gain: f64| {
        let scaled =
            |channel: &[f32]| -> Vec<f32> { channel.iter().map(|v| v * gain as f32).collect() };
        gated_lufs(&[&scaled(&left), &scaled(&right)], SAMPLE_RATE)
    };
    // the absolute gate counts a block by its level, so a gain moves which
    // blocks count and one pass can land off target
    let mut to_target = 10f64.powf((target - gated_lufs(&[&left, &right], SAMPLE_RATE)) / 20.0);
    for _ in 1..LEVEL_PASSES {
        let lufs = lufs_at(to_target);
        if (target - lufs).abs() <= LEVEL_TOLERANCE_LU {
            break;
        }
        to_target *= 10f64.powf((target - lufs) / 20.0);
    }
    let peak = take.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    let gain = (to_target as f32).min(peak.recip());
    for v in take.iter_mut().flatten() {
        *v *= gain;
    }
    take
}

/// `count` opaque file names in a random order.
fn shuffled_names(count: usize) -> Vec<String> {
    let mut names: Vec<String> = (0..count).map(|i| format!("take_{i:02}.wav")).collect();
    fastrand::shuffle(&mut names);
    names
}

/// `x` as the 16-bit sample the file holds, which the loudness test reads too.
fn pcm(x: f32) -> i16 {
    (x * f32::from(i16::MAX)) as i16
}

/// The file a take is written as.
const WAV: WavSpec = WavSpec {
    channels: 2,
    sample_rate: SAMPLE_RATE,
    bits_per_sample: 16,
    sample_format: SampleFormat::Int,
};

/// The length in bytes of a [`WAV`] of `frames`, if a u32 can count it.
fn wav_len(frames: usize) -> Option<u32> {
    let header = WAV.into_header_for_infinite_file().len();
    let samples = frames * usize::from(WAV.channels * WAV.bits_per_sample / 8);
    u32::try_from(header + samples).ok()
}

/// Writes `take` as a [`WAV`]; an error if it is longer than one can count.
fn write_wav(path: &Path, take: &[Frame]) -> anyhow::Result<()> {
    // hound 3.5.1 counts the bytes in a u32, which wraps in a release build
    // (https://github.com/ruuda/hound/blob/v3.5.1/src/write.rs#L435)
    ensure!(
        wav_len(take.len()).is_some(),
        "a take of {} frames is too long for a wav",
        take.len()
    );
    let mut writer = WavWriter::create(path, WAV)?;
    for &x in take.iter().flatten() {
        writer.write_sample(pcm(x))?;
    }
    Ok(writer.finalize()?)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::thread;

    use clap::ValueEnum as _;
    use hound::WavReader;
    use pixtuoid_lofi::Controls;
    use pixtuoid_lofi::audition::{self, STYLES};
    use pixtuoid_lofi_tools::batch::{Sweep, spelled};

    use super::*;

    #[test]
    fn a_wav_holds_the_takes_samples_left_then_right() {
        let path = std::env::temp_dir().join(format!("lofi-wav-{}.wav", std::process::id()));
        write_wav(&path, &[[0.5, -0.5], [0.0, 1.0], [-1.0, 0.25]]).expect("the take writes");
        let len = fs::metadata(&path).expect("the take is there").len();
        assert_eq!(Some(len), wav_len(3).map(u64::from));
        let mut wav = WavReader::open(&path).expect("the take reads back");
        assert_eq!(wav.spec(), WAV);
        let samples: Vec<i16> = (wav.samples())
            .collect::<Result<_, _>>()
            .expect("the samples read back");
        assert_eq!(samples, [16383, -16383, 0, 32767, -32767, 8191]);
        fs::remove_file(&path).expect("the take is removed");
    }

    #[test]
    fn a_wav_is_no_longer_than_a_u32_counts() {
        let header = wav_len(0).expect("a header alone fits");
        let longest = (u32::MAX - header) as usize / size_of::<[i16; 2]>();
        assert!(wav_len(longest).is_some());
        assert_eq!(wav_len(longest + 1), None);
    }

    #[test]
    fn shuffled_names_are_each_take_once_and_not_kept_in_order() {
        let names = shuffled_names(64);
        assert!(!names.is_sorted(), "64 names in order: {names:?}");
        let mut sorted = names;
        sorted.sort();
        let in_order = Vec::from_iter((0..64).map(|i| format!("take_{i:02}.wav")));
        assert_eq!(sorted, in_order);
    }

    fn read(flags: &[&str]) -> Result<Args, clap::Error> {
        Args::read([&["lofi_audition"], flags].concat())
    }

    fn parsed(flags: &[&str]) -> Args {
        read(flags).expect("the arguments parse")
    }

    /// `seed`'s take in the run's one batch.
    fn rendered(args: &[&str], seed: u64) -> Vec<Frame> {
        let args = parsed(args);
        args.render(&args.batch, seed)
    }

    #[test]
    fn a_take_keeps_its_name_under_either_engine() {
        let [whole, stream] = ["whole", "stream"].map(|engine| {
            parsed(&["--engine", engine, "--style", "sleep", "--tier", "empty"])
                .takes()
                .expect("the takes' names are distinct")
        });
        let names = |takes: Vec<Take>| {
            takes
                .into_iter()
                .map(|t| (t.seed, t.name))
                .collect::<Vec<_>>()
        };
        let (whole, stream) = (names(whole), names(stream));
        assert_eq!(whole, stream);
        // the shape `ab_listen.py`'s NAME pairs
        assert_eq!(whole[0], (0, "gen_sleep_empty_sleep_000.wav".to_owned()));
    }

    #[test]
    fn a_shuffled_run_renders_one_take_after_another() {
        let threads = Mutex::new(Vec::new());
        (parsed(&["--shuffle", "key.txt"]).each(&[(); 64], |()| {
            let here = thread::current().id();
            threads.lock().expect("no test thread panics").push(here);
            Ok(())
        }))
        .expect("no take fails");
        // not the takes' order, which rayon's threads often keep too
        let here = thread::current().id();
        assert_eq!(*threads.lock().expect("no test thread panics"), [here; 64]);
    }

    #[test]
    fn the_judge_batch_names_each_take_once_by_its_group_mix_style_and_seed() {
        let takes = parsed(&["--batch", "judge"])
            .takes()
            .expect("the takes' names are distinct");
        // `ab_judge.py` groups a take by its name's first word, reads it
        // against its style's corpus, and pairs it by the whole name
        let mut named: Vec<[String; 3]> = (takes.iter())
            .map(|take| {
                let [group, mix, style, seed] = (take.name.strip_prefix("gen_"))
                    .and_then(|n| n.strip_suffix(".wav"))
                    .map(|n| n.splitn(4, '_').collect::<Vec<_>>())
                    .and_then(|parts| parts.try_into().ok())
                    .expect("gen_GROUP_MIX_STYLE_SEED.wav");
                assert_eq!(seed, format!("{:03}", take.seed), "{}", take.name);
                [group, mix, style].map(str::to_owned)
            })
            .collect();
        named.sort();
        named.dedup();
        let want = [
            ["hiphop", "busy", "hiphop"],
            ["hiphop", "empty", "hiphop"],
            ["hiphop", "moderate", "hiphop"],
            ["rain", "moderate", "hiphop"],
            ["sleep", "busy", "sleep"],
            ["sleep", "empty", "sleep"],
            ["sleep", "moderate", "sleep"],
            ["twilight", "quarter", "sleep"],
            ["twilight", "threequarters", "hiphop"],
        ];
        assert_eq!(named, want.map(|name| name.map(str::to_owned)));
    }

    /// One peak over the target's reach costs that take a little level, not
    /// the batch: a refused take would leave the judge nothing to score.
    #[test]
    fn a_take_levels_to_its_target_or_to_full_scale() {
        let lufs = |take: &[Frame]| {
            let [left, right] = channels(take);
            gated_lufs(&[&left, &right], SAMPLE_RATE)
        };
        let peak = |take: &[Frame]| take.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
        let second = usize::try_from(SAMPLE_RATE).expect("a rate fits");
        let tone: Vec<Frame> = (0..4 * second)
            .map(|i| [0.01 * (i as f32 * 0.05).sin(); 2])
            .collect();
        let reached = levelled(tone.clone(), TARGET_LUFS);
        assert!(
            (lufs(&reached) - TARGET_LUFS).abs() < 0.1,
            "{}",
            lufs(&reached)
        );
        let mut spiked = tone;
        spiked[second] = [0.5; 2];
        let held = levelled(spiked, TARGET_LUFS);
        assert!((0.999..=1.001).contains(&peak(&held)), "{}", peak(&held));
        assert!(lufs(&held) < TARGET_LUFS - 1.0, "{}", lufs(&held));
    }

    #[test]
    fn both_engines_write_a_take_as_long_and_at_the_target_loudness() {
        let seed = 1;
        let [whole, stream] = ["whole", "stream"].map(|engine| {
            let take = rendered(&["--engine", engine], seed);
            let written: Vec<Frame> = (take.iter())
                .map(|frame| frame.map(|x| f32::from(pcm(x)) / f32::from(i16::MAX)))
                .collect();
            let [left, right] = channels(&written);
            let lufs = gated_lufs(&[&left, &right], SAMPLE_RATE);
            assert!(
                (lufs - TARGET_LUFS).abs() <= 0.1,
                "{engine} writes {lufs:.3} LUFS"
            );
            written.len()
        });
        assert_eq!(whole, stream, "the engines' takes last apart");
    }

    #[test]
    fn both_engines_write_a_take_from_silence_to_silence() {
        for engine in ["whole", "stream"] {
            let take = rendered(&["--engine", engine], 2);
            let edges = [take[0], take[take.len() - 1]].map(|frame| frame.map(pcm));
            assert_eq!(edges, [[0; 2]; 2], "{engine}'s first and last frames");
        }
    }

    #[test]
    fn every_sweep_renders_alike_twice_and_as_long_under_either_engine() {
        for &sweep in Sweep::value_variants() {
            let named = spelled(sweep);
            let runs = parsed(&["--sweep", &named, "--seeds", "1"]).batch.runs();
            let lens: Vec<usize> = (runs.iter())
                .map(|run| take_len(run, 0).unwrap_or_else(|| panic!("{sweep:?} ends mid-song")))
                .collect();
            for engine in ["whole", "stream"] {
                let args = parsed(&["--engine", engine, "--sweep", &named, "--seeds", "1"]);
                for (run, &len) in args.batch.runs().iter().zip(&lens) {
                    let take = args.render(run, 0);
                    let again = args.render(run, 0);
                    assert!(take == again, "{sweep:?} under {engine} renders apart");
                    assert_eq!(take.len(), len, "{sweep:?} under {engine}");
                }
            }
        }
    }

    #[test]
    fn the_intensity_sweeps_calls_reach_either_engine() {
        let start = |args: &[&str]| parsed(args).batch.controls();
        assert_eq!(
            start(&["--sweep", "intensity"]),
            start(&["--tier", "empty"])
        );
        for engine in ["whole", "stream"] {
            // the second song's first bar latches the busy call under any latch
            let swept = rendered(
                &["--engine", engine, "--sweep", "intensity", "--songs", "2"],
                0,
            );
            let held = rendered(&["--engine", engine, "--tier", "empty", "--songs", "2"], 0);
            assert!(swept != held, "{engine} played no call");
        }
    }

    #[test]
    fn songs_writes_that_many_songs_under_either_engine() {
        let want = take_len(&parsed(&["--songs", "2"]).batch, 3);
        for engine in ["whole", "stream"] {
            let take = rendered(&["--engine", engine, "--songs", "2"], 3);
            assert_eq!(Some(take.len()), want, "{engine}");
        }
    }

    /// How long `run`'s take of `seed` lasts, if it ends as its last song plays
    /// alone, past the first phrase the song before rings into: song lengths the
    /// timeline got wrong would end it mid-song, or in the next.
    fn take_len(run: &Batch, seed: u64) -> Option<usize> {
        let (take, timeline) = (run.perform(seed), run.timeline(seed));
        let k = timeline.songs.len() - 1;
        let starts: usize = timeline.songs[..k].iter().map(|&(_, len)| len).sum();
        let calls: Vec<(usize, Controls)> = (timeline.calls.iter())
            .filter(|&&(at, _)| at >= starts)
            .map(|&(at, controls)| (at - starts, controls))
            .collect();
        let alone = audition::song(seed, k as u64, timeline.songs[k].0, &calls);
        let rung = if k == 0 {
            0
        } else {
            audition::samples_at(
                audition::song_score(seed, k as u64, timeline.songs[k].0).phrase_secs(),
                SAMPLE_RATE,
            )
        };
        (take.len() >= alone.len() && take[take.len() - alone.len() + rung..] == alone[rung..])
            .then_some(take.len())
    }

    #[test]
    fn a_solo_takes_the_whole_engine_and_no_mix_of_its_own() {
        let whole = ["--engine", "whole", "--solo", "pad"];
        assert_eq!(parsed(&whole).solo, Some(Lane::Pad));
        assert!(read(&["--solo", "pad"]).is_err());
        for mix in [
            ["--tier", "busy"],
            ["--sweep", "twilight"],
            ["--batch", "judge"],
        ] {
            assert!(read(&[&whole[..], &mix].concat()).is_err(), "{mix:?}");
        }
    }

    #[test]
    fn a_run_whose_takes_share_a_file_name_is_refused() {
        let take = |seed, name: &str| Take {
            run: parsed(&[]).batch,
            seed,
            name: name.to_owned(),
        };
        let named = |names: [&str; 2]| distinct(vec![take(0, names[0]), take(1, names[1])]);
        assert!(named(["gen_a_b_c_000.wav"; 2]).is_err());
        assert!(named(["gen_a_b_c_000.wav", "gen_a_b_c_001.wav"]).is_ok());
    }

    /// [`SOLO_TARGET_LUFS`] sits under every lane's peak: a solo stopped short
    /// of it would compare at another level.
    #[test]
    fn every_lane_writes_a_solo_take_at_the_solo_target() {
        for (style, _) in STYLES {
            for lane in Lane::NAMES {
                let take = rendered(&["--engine", "whole", "--style", style, "--solo", lane], 0);
                let [left, right] = channels(&take);
                let lufs = gated_lufs(&[&left, &right], SAMPLE_RATE);
                assert!(
                    (lufs - SOLO_TARGET_LUFS).abs() <= 0.1,
                    "{style} {lane}: {lufs:.3} LUFS"
                );
            }
        }
    }
}
