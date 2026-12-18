//! The generator's STATISTICAL gate: render N random-seed takes to wav so
//! `ab_judge.py` judges the COMPOSER, not one take. A take is the first
//! `--songs` songs of a seed's run at one of pixtuoid's tiers, or under a named
//! `--sweep` of control calls, through either engine (`batch::Engine`): a
//! stream take carries the plate on its two sides, a whole-lane one is dry and
//! centred.
//!
//! Usage:
//!   cargo run --release --example lofi_audition -- \
//!     [--engine whole|stream] [--style hiphop|sleep] [--seeds N] [--start S] [--out DIR] \
//!     [--tier empty|moderate|busy | --solo pad|sparkle|keys|drums|texture|bass] \
//!     [--sweep intensity|dusk|twilight|rain] [--songs N] [--batch judge|card] [--shuffle KEYFILE]
//!   `--solo` renders a lane whole, so it takes `--engine whole`. `--batch`
//!   renders what `ab_judge.py` scores (`judge`) or `study/score.sh` reads
//!   (`card`) in place of the style, tier and seeds.

#[path = "common/batch.rs"]
mod batch;

use std::fs::File;
use std::hash::{BuildHasher as _, RandomState};
use std::io::{self, BufWriter, Write as _};
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use pixtuoid_lofi::Frame;
use pixtuoid_lofi::audition::Lane;
use pixtuoid_lofi::dsp::{NoiseStream, SAMPLE_RATE};

use batch::{Batch, Engine, SOLO_SAFE_LUFS, parse_choice, usage_error, valid_flags};
use pixtuoid_lofi::audition::{TARGET_LUFS, channels, gated_lufs};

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

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lofi_audition: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let args = Args::parse(std::env::args().skip(1))?;
    std::fs::create_dir_all(&args.out)?;
    let takes = args.takes()?;
    let files = match args.key {
        Some(_) => shuffled_names(takes.len()),
        None => takes.iter().map(|take| take.name.clone()).collect(),
    };
    let mut order: Vec<(&String, &Take)> = files.iter().zip(&takes).collect();
    // rendered in file-name order, so the files' times don't give the seeds away
    order.sort_by_key(|&(file, _)| file);
    on_threads(args.threads(), &order, |&(file, take)| {
        write_wav(&args.out.join(file), &args.render(&take.run, take.seed))
    })?;
    if args.key.is_none() {
        for &(file, take) in &order {
            let (seed, score) = (take.seed, take.run.score(take.seed));
            println!(
                "  seed {seed:3}  {:>3.0} bpm  lead={:5}  {}",
                score.bpm(),
                score.lead_voice_name(),
                args.out.join(file).display()
            );
        }
    }
    match &args.key {
        Some(key) => {
            let mut w = BufWriter::new(File::create(key)?);
            for (file, take) in &order {
                writeln!(w, "{file} {}", take.name)?;
            }
            w.flush()?;
            println!("\nblind-audition:");
        }
        None => println!("\nblind-audition (--shuffle KEYFILE hides the seeds):"),
    }
    for (file, ..) in &order {
        println!("  afplay {}", args.out.join(file).display());
    }
    Ok(())
}

/// `each` over `items`, each once, on `threads`, which takes can share since
/// none reads another. The first thread's error is the run's.
fn on_threads<T: Sync>(
    threads: NonZero<usize>,
    items: &[T],
    each: impl Fn(&T) -> io::Result<()> + Sync,
) -> io::Result<()> {
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.get())
            .map(|_| {
                scope.spawn(|| {
                    while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                        each(item)?;
                    }
                    Ok(())
                })
            })
            .collect();
        (workers.into_iter()).try_for_each(|worker| {
            worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    })
}

/// One take a run renders: its seed in one of the run's batches, and its
/// file name.
struct Take {
    run: Batch,
    seed: u64,
    name: String,
}

/// The flags lofi_audition takes beyond the batch's.
const OWN_FLAGS: [&str; 3] = ["--out", "--solo", "--shuffle"];

/// What a run renders, and where.
struct Args {
    batch: Batch,
    out: PathBuf,
    /// The lane `--solo` plays alone.
    solo: Option<Lane>,
    key: Option<PathBuf>,
}

impl Args {
    fn parse(mut args: impl Iterator<Item = String>) -> io::Result<Self> {
        let mut parsed = Self {
            batch: Batch::default(),
            out: PathBuf::from("audio-demos"),
            solo: None,
            key: None,
        };
        while let Some(a) = args.next() {
            if parsed.batch.parse_flag(&a, &mut args)? {
                continue;
            }
            match a.as_str() {
                "--out" => match args.next() {
                    Some(v) => parsed.out = PathBuf::from(v),
                    None => return Err(usage_error("--out needs a directory".into())),
                },
                "--solo" => {
                    parsed.solo =
                        Some(Lane::ALL[parse_choice(args.next(), "--solo", &Lane::NAMES)?]);
                }
                "--shuffle" => match args.next() {
                    Some(v) => parsed.key = Some(PathBuf::from(v)),
                    None => return Err(usage_error("--shuffle needs a key file".into())),
                },
                other => {
                    return Err(usage_error(format!(
                        "unknown argument {other:?}; valid: {}",
                        valid_flags(&OWN_FLAGS)
                    )));
                }
            }
        }
        if parsed.solo.is_some() {
            if parsed.batch.tier.is_some()
                || parsed.batch.sweep.is_some()
                || parsed.batch.named.is_some()
            {
                return Err(usage_error(
                    "--solo plays one lane, so it takes no --tier, --sweep or --batch".into(),
                ));
            }
            if parsed.batch.engine != Engine::WholeLane {
                return Err(usage_error(
                    "--solo renders one lane whole, so it takes --engine whole".into(),
                ));
            }
        }
        Ok(parsed)
    }

    /// Every take of every run, named for its group, its mix, the style its
    /// first song plays, whose corpus the judge reads it against, and its
    /// seed. No engine changes a name, so `ab_listen.py` pairs a whole-lane
    /// batch with a stream batch.
    fn takes(&self) -> io::Result<Vec<Take>> {
        let runs = self.batch.runs();
        let takes = runs.iter().flat_map(|run| {
            let mix = match self.solo {
                Some(lane) => lane.name(),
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

    /// One thread under `--shuffle`, since threads finish a take when its
    /// render does, which would sort the files by what they hold; every core
    /// otherwise.
    fn threads(&self) -> NonZero<usize> {
        match self.key {
            Some(_) => NonZero::<usize>::MIN,
            None => thread::available_parallelism().unwrap_or(NonZero::<usize>::MIN),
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
fn distinct(takes: Vec<Take>) -> io::Result<Vec<Take>> {
    let mut names: Vec<&str> = takes.iter().map(|take| take.name.as_str()).collect();
    names.sort_unstable();
    match names.windows(2).find(|pair| pair[0] == pair[1]) {
        Some(pair) => Err(usage_error(format!(
            "two takes would both write {}",
            pair[0]
        ))),
        None => Ok(takes),
    }
}

/// `take` turned to `target` LUFS, or only as far as full scale: a normalizer
/// weighs a track's headroom against its target
/// (<https://support.spotify.com/us/artists/article/loudness-normalization/>),
/// and a clipped take would be a different take.
fn levelled(mut take: Vec<Frame>, target: f64) -> Vec<Frame> {
    let [left, right] = channels(&take);
    // a lane its style writes nothing in, which no gain brings to a level:
    // the infinite one would write NaN
    if gated_lufs(&[&left, &right], SAMPLE_RATE) == f64::NEG_INFINITY {
        return take;
    }
    let lufs_at = |gain: f64| {
        let scaled = |side: &[f32]| side.iter().map(|v| v * gain as f32).collect::<Vec<_>>();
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

/// `count` opaque file names in a random order, seeded from a [`RandomState`],
/// which is "initialized with random keys"
/// (<https://doc.rust-lang.org/std/hash/struct.RandomState.html#method.new>).
fn shuffled_names(count: usize) -> Vec<String> {
    shuffle_names(
        count,
        &mut NoiseStream::new(RandomState::new().hash_one(count)),
    )
}

/// `count` opaque file names in the order `rng` shuffles them into.
fn shuffle_names(count: usize, rng: &mut NoiseStream) -> Vec<String> {
    let mut order: Vec<usize> = (0..count).collect();
    for i in (1..count).rev() {
        let j = ((rng.unit() * (i + 1) as f32) as usize).min(i);
        order.swap(i, j);
    }
    order.iter().map(|i| format!("take_{i:02}.wav")).collect()
}

/// `x` as the 16-bit sample the file holds, which the loudness test reads too.
fn pcm(x: f32) -> i16 {
    (x * f32::from(i16::MAX)) as i16
}

/// A take's channels and each sample's bits, as `write_wav` writes them.
const CHANNELS: u16 = 2;
const BITS: u16 = 16;
/// The fmt chunk's size and its format code for PCM, "0x0001
/// WAVE_FORMAT_PCM" (<https://www.mmsp.ece.mcgill.ca/Documents/AudioFormats/WAVE/WAVE.html>).
const FMT_SIZE: u32 = 16;
const WAVE_FORMAT_PCM: u16 = 1;
/// The header's bytes after the RIFF size: "WAVE", the fmt chunk and the data
/// chunk's header.
const HEADER_AFTER_SIZE: u32 = 4 + 8 + FMT_SIZE + 8;

/// The data chunk's size for a take of `frames`, or `None` past what the
/// header's RIFF size can count.
fn data_len(frames: usize) -> Option<u32> {
    (u32::try_from(frames).ok())
        .and_then(|n| n.checked_mul(u32::from(CHANNELS * BITS / 8)))
        .filter(|n| n.checked_add(HEADER_AFTER_SIZE).is_some())
}

/// 16-bit stereo RIFF/WAVE; an error if `take` holds more data than a RIFF
/// size can count.
fn write_wav(path: &Path, take: &[Frame]) -> io::Result<()> {
    let frame = CHANNELS * BITS / 8;
    let data_len = data_len(take.len()).ok_or_else(|| {
        usage_error(format!(
            "a take of {} frames is too long for a wav",
            take.len()
        ))
    })?;
    let mut w = BufWriter::new(File::create(path)?);
    w.write_all(b"RIFF")?;
    w.write_all(&(HEADER_AFTER_SIZE + data_len).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&FMT_SIZE.to_le_bytes())?;
    w.write_all(&WAVE_FORMAT_PCM.to_le_bytes())?;
    w.write_all(&CHANNELS.to_le_bytes())?;
    w.write_all(&SAMPLE_RATE.to_le_bytes())?;
    w.write_all(&(SAMPLE_RATE * u32::from(frame)).to_le_bytes())?;
    w.write_all(&frame.to_le_bytes())?;
    w.write_all(&BITS.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())?;
    for s in take.iter().flatten() {
        w.write_all(&pcm(*s).to_le_bytes())?;
    }
    w.flush()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use batch::{STYLES, Sweep};
    use pixtuoid_lofi::{Controls, audition};

    #[test]
    fn the_usage_names_every_flag() {
        let usage: String = (include_str!("lofi_audition.rs").lines())
            .take_while(|line| line.starts_with("//!"))
            .collect();
        for flag in valid_flags(&OWN_FLAGS).split(' ') {
            assert!(
                usage.contains(&format!("[{flag}")) || usage.contains(&format!("| {flag}")),
                "the usage leaves out {flag}"
            );
        }
    }

    #[test]
    fn a_wav_counts_every_take_its_riff_size_can_and_no_longer_one() {
        let frame = u32::from(CHANNELS * BITS / 8);
        let longest = ((u32::MAX - HEADER_AFTER_SIZE) / frame) as usize;
        assert_eq!(data_len(0), Some(0));
        assert_eq!(data_len(longest), Some(longest as u32 * frame));
        assert_eq!(data_len(longest + 1), None);
        // past what the multiply and the conversion count, each alone
        assert_eq!(data_len((u32::MAX / frame) as usize + 1), None);
        #[cfg(target_pointer_width = "64")]
        assert_eq!(data_len(u32::MAX as usize + 1), None);
    }

    #[test]
    fn a_wav_header_counts_every_byte_after_it() {
        let path = std::env::temp_dir().join(format!("lofi-wav-{}.wav", std::process::id()));
        write_wav(&path, &[[0.5, -0.5], [0.0, 1.0], [-1.0, 0.25]]).expect("the take writes");
        let raw = std::fs::read(&path).expect("the take reads back");
        std::fs::remove_file(&path).expect("the take is removed");
        let u32_at = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().expect("4 bytes"));
        // RIFF's size is the file's after its first 8 bytes, and data's its samples'
        assert_eq!(u32_at(4) as usize, raw.len() - 8);
        assert_eq!(u32_at(40) as usize, 3 * 2 * 2);
        assert_eq!(&raw[36..40], b"data");
    }

    fn parsed(args: &[&str]) -> Args {
        Args::parse(args.iter().map(|&a| a.to_owned())).expect("the arguments parse")
    }

    /// `seed`'s take in the run's one batch.
    fn rendered(args: &[&str], seed: u64) -> Vec<Frame> {
        let args = parsed(args);
        args.render(&args.batch, seed)
    }

    #[test]
    fn shuffled_names_are_each_take_once_and_not_kept_in_order() {
        for count in [1, 2, 7, 12] {
            let want: Vec<String> = (0..count).map(|i| format!("take_{i:02}.wav")).collect();
            let mut moved = false;
            for seed in 0..16 {
                let mut names = shuffle_names(count, &mut NoiseStream::new(seed));
                moved |= names != want;
                names.sort();
                assert_eq!(names, want, "{count} names, seed {seed}");
            }
            // one name has only one order
            assert!(
                count == 1 || moved,
                "{count} names stayed in order for every seed"
            );
        }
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
    fn every_take_is_rendered_once() {
        let takes: Vec<usize> = (0..64).collect();
        let runs: Vec<AtomicUsize> = takes.iter().map(|_| AtomicUsize::new(0)).collect();
        let threads = NonZero::new(4).expect("four is not zero");
        on_threads(threads, &takes, |&take| {
            runs[take].fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .expect("no take fails");
        assert!(runs.iter().all(|run| run.load(Ordering::Relaxed) == 1));
    }

    #[test]
    fn a_shuffled_run_renders_one_take_at_a_time_in_order() {
        let shuffled = parsed(&["--shuffle", "key.txt"]);
        assert_eq!(shuffled.threads(), NonZero::<usize>::MIN);
        let seen = Mutex::new(Vec::new());
        let takes = [0, 1, 2, 3];
        on_threads(shuffled.threads(), &takes, |&take| {
            seen.lock().expect("no test thread panics").push(take);
            Ok(())
        })
        .expect("no take fails");
        assert_eq!(*seen.lock().expect("no test thread panics"), takes);
    }

    #[test]
    fn a_take_that_fails_fails_the_run() {
        let failed = on_threads(NonZero::<usize>::MIN, &[0, 1, 2], |&take| match take {
            1 => Err(io::Error::other("it clips")),
            _ => Ok(()),
        });
        assert_eq!(failed.expect_err("take 1 fails").to_string(), "it clips");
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
        assert!(
            Args::parse(
                ["--batch", "judge", "--solo", "pad"]
                    .map(str::to_owned)
                    .into_iter()
            )
            .is_err()
        );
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
        for sweep in Sweep::ALL {
            let runs = parsed(&["--sweep", sweep.name(), "--seeds", "1"])
                .batch
                .runs();
            let lens: Vec<usize> = (runs.iter())
                .map(|run| take_len(run, 0).unwrap_or_else(|| panic!("{sweep:?} ends mid-song")))
                .collect();
            for engine in ["whole", "stream"] {
                let args = parsed(&["--engine", engine, "--sweep", sweep.name(), "--seeds", "1"]);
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
    fn a_solo_takes_no_sweep() {
        let solo = ["--engine", "whole", "--solo", "pad", "--sweep", "twilight"];
        assert!(Args::parse(solo.map(str::to_owned).into_iter()).is_err());
    }

    #[test]
    fn a_run_whose_takes_share_a_file_name_is_refused() {
        let take = |seed, name: &str| Take {
            run: Batch::default(),
            seed,
            name: name.to_owned(),
        };
        let named = |names: [&str; 2]| distinct(vec![take(0, names[0]), take(1, names[1])]);
        assert!(named(["gen_a_b_c_000.wav"; 2]).is_err());
        assert!(named(["gen_a_b_c_000.wav", "gen_a_b_c_001.wav"]).is_ok());
    }

    /// [`SOLO_TARGET_LUFS`] sits under every lane's peak: a solo stopped short
    /// of it would compare at another level. A style that plays no kit
    /// writes its drums silent.
    #[test]
    fn every_lane_writes_a_solo_take_at_the_solo_target() {
        for (style, daylight) in STYLES {
            let score = audition::song_score(0, 0, Controls::default().with_daylight(daylight));
            let kitless = audition::unbeaten(&score) == score;
            for lane in Lane::ALL {
                let args = ["--engine", "whole", "--style", style, "--solo", lane.name()];
                let take = rendered(&args, 0);
                if kitless && lane == Lane::Drums {
                    assert!(take.iter().flatten().all(|&v| v == 0.0), "{style} drums");
                    continue;
                }
                let [left, right] = channels(&take);
                let lufs = gated_lufs(&[&left, &right], SAMPLE_RATE);
                assert!(
                    (lufs - SOLO_TARGET_LUFS).abs() <= 0.1,
                    "{style} {}: {lufs:.3} LUFS",
                    lane.name()
                );
            }
        }
    }
}
