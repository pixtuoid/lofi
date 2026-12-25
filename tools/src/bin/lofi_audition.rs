//! Renders takes to wav: what `ab_judge.py` scores a sound change on, and what
//! a listener hears one by. A take is a written song, or the first `--songs`
//! songs of a seed's run, at one of pixtuoid's tiers or under a named `--sweep`
//! of control calls, as a `Performance` plays them; with `--song`, a song its
//! writer's file holds; with `--solo`, one lane of that, dry and centred.

use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, ensure};
use clap::Parser;
use clap::builder::TypedValueParser as _;
use hound::{SampleFormat, WavSpec, WavWriter};
use pixtuoid_lofi::Frame;
use pixtuoid_lofi::audition::{Lane, TARGET_LUFS, channels, gain_of_db, gated_lufs};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi_tools::batch::{self, Batch, Take};
use rayon::iter::{IntoParallelRefIterator as _, ParallelIterator as _};

/// What `lane`'s solo take aims at instead of [`TARGET_LUFS`], at which a
/// lane alone can peak past full scale. The crackle's loudest pops stand so far
/// over the rest that at its level an instrument would play too soft to judge.
/// Both levels are opinion.
fn solo_target_lufs(lane: Lane) -> f64 {
    match lane {
        Lane::Pad | Lane::Sparkle | Lane::Comp | Lane::Drums | Lane::Bass => -18.0,
        Lane::Texture => -44.0,
    }
}

/// The gains a take's levelling tries at most, each moving fewer blocks
/// across the gate than the last (opinion).
const LEVEL_PASSES: usize = 4;

/// How near its target a levelled take lands, in LU (opinion).
const LEVEL_TOLERANCE_LU: f64 = 0.01;

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    fs::create_dir_all(&args.out)?;
    let takes = args.takes()?;
    let names = distinct(takes.iter().map(|t| t.file_name(args.solo)).collect())?;
    let files = match args.shuffle {
        Some(_) => shuffled_names(takes.len()),
        None => names.clone(),
    };
    let mut order: Vec<_> = files.iter().zip(names.iter().zip(&takes)).collect();
    // rendered in file-name order, so the files' times don't give the takes away
    order.sort_by_key(|&(file, _)| file);
    args.each(&order, |&(file, (_, take))| {
        let (frames, short_db) = args.render(take);
        if let Some(short_db) = short_db {
            let target = args.target_lufs();
            eprintln!(
                "  {file} plays {short_db:.1} dB under its {target} LUFS: its peak is at full scale"
            );
        }
        write_wav(&args.out.join(file), &frames)
    })?;
    if let Some(key) = &args.shuffle {
        let mut w = BufWriter::new(File::create(key)?);
        for (file, (name, _)) in &order {
            writeln!(w, "{file} {name}")?;
        }
        w.flush()?;
        println!("\nblind-audition:");
    } else {
        for &(file, (_, take)) in &order {
            println!("  {}", args.out.join(file).display());
            for line in listed(take) {
                println!("    {line}");
            }
        }
        println!("\nblind-audition (--shuffle KEYFILE hides which is which):");
    }
    for (file, ..) in &order {
        println!("  afplay {}", args.out.join(file).display());
    }
    Ok(())
}

/// `take`'s songs, a line each: when it starts in the take, to the second, its
/// name, and what it plays on.
fn listed(take: &Take) -> Vec<String> {
    let (mut queue, mut start) = (take.queue(), 0);
    (take.timeline().songs.into_iter())
        .map(|(controls, len)| {
            let at = start / SAMPLE_RATE as usize;
            start += len;
            let song = queue.next(controls);
            let score = song.score();
            format!(
                "{:2}:{:02}  {:24}  {:>3.0} bpm  lead={:7}  comp={}",
                at / 60,
                at % 60,
                song.name().unwrap_or(take.name()),
                score.bpm(),
                score.lead_instrument_name(),
                batch::comp_names(&score),
            )
        })
        .collect()
}

/// Renders takes to wav files: each a written song, or the first songs of a
/// seed's run.
#[derive(Debug, Parser)]
#[command(name = env!("CARGO_BIN_NAME"))]
struct Args {
    #[command(flatten)]
    batch: Batch,
    /// Play the song written in this file alone
    #[arg(
        long = "song",
        value_name = "FILE",
        conflicts_with_all = ["style", "seeds", "start", "sweep", "named"]
    )]
    written: Vec<PathBuf>,
    /// Where the takes go
    #[arg(long, value_name = "DIR", default_value = "audio-demos")]
    out: PathBuf,
    /// Play this lane alone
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
    /// The takes asked for, each written song's named for its file.
    fn takes(&self) -> anyhow::Result<Vec<Take>> {
        if self.written.is_empty() {
            return Ok(self.batch.takes());
        }
        let take = |file: &PathBuf| {
            let text = fs::read_to_string(file).with_context(|| file.display().to_string())?;
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            self.batch.written(&name, &text)
        };
        self.written.iter().map(take).collect()
    }

    /// `take`, or its solo lane, [`levelled`] to its target loudness.
    fn render(&self, take: &Take) -> (Vec<Frame>, Option<f64>) {
        let frames = match self.solo {
            Some(lane) => batch::solo(&take.stems().lanes()[lane as usize]),
            None => take.faded(),
        };
        levelled(frames, self.target_lufs())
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

    /// The gated loudness every take of the run aims at.
    fn target_lufs(&self) -> f64 {
        match self.solo {
            Some(lane) => solo_target_lufs(lane),
            None => TARGET_LUFS,
        }
    }
}

/// `names`, or an error if two takes share one, since the second would
/// overwrite the first's file.
fn distinct(names: Vec<String>) -> anyhow::Result<Vec<String>> {
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort_unstable();
    for pair in sorted.windows(2) {
        ensure!(pair[0] != pair[1], "two takes would both write {}", pair[0]);
    }
    Ok(names)
}

/// `take` turned to `target` LUFS, or only as far as full scale: a normalizer
/// weighs a track's headroom against its target
/// (<https://support.spotify.com/us/artists/article/loudness-normalization/>),
/// and a clipped take would be a different take. Also returns how many dB under
/// `target` that leaves it, if it does, or none for a silent take, which no gain
/// lifts.
fn levelled(mut take: Vec<Frame>, target: f64) -> (Vec<Frame>, Option<f64>) {
    let peak = take.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak == 0.0 {
        return (take, None);
    }
    let [left, right] = channels(&take);
    let lufs_at = |gain: f64| {
        let scaled =
            |channel: &[f32]| -> Vec<f32> { channel.iter().map(|v| v * gain as f32).collect() };
        gated_lufs(&[&scaled(&left), &scaled(&right)], SAMPLE_RATE)
    };
    // the absolute gate counts a block by its level, so a gain moves which
    // blocks count and one pass can land off target
    let mut to_target = gain_of_db(target - gated_lufs(&[&left, &right], SAMPLE_RATE));
    for _ in 1..LEVEL_PASSES {
        let lufs = lufs_at(to_target);
        if (target - lufs).abs() <= LEVEL_TOLERANCE_LU {
            break;
        }
        to_target *= gain_of_db(target - lufs);
    }
    let gain = (to_target as f32).min(peak.recip());
    for v in take.iter_mut().flatten() {
        *v *= gain;
    }
    let peak_at_target = to_target * f64::from(peak);
    let short_db = (peak_at_target > 1.0).then(|| 20.0 * peak_at_target.log10());
    (take, short_db)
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
    use pixtuoid_lofi::audition::{self, Queue, STYLES};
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
        Args::try_parse_from([&["lofi_audition"], flags].concat())
    }

    fn parsed(flags: &[&str]) -> Args {
        read(flags).expect("the arguments parse")
    }

    /// The first take `flags` name, as it is written.
    fn rendered(flags: &[&str]) -> Vec<Frame> {
        let args = parsed(flags);
        args.render(&args.batch.takes()[0]).0
    }

    #[test]
    fn a_songs_file_names_its_take_and_no_flag_that_picks_a_song_goes_with_it() {
        const SONG: [&str; 2] = [
            "--song",
            concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/two-bars.txt"),
        ];
        let takes = parsed(&SONG).takes().expect("the song reads");
        let names: Vec<String> = takes.iter().map(|take| take.file_name(None)).collect();
        assert_eq!(names, ["gen_hiphop_moderate_hiphop_two-bars.wav"]);
        let missing = parsed(&["--song", "no-song.txt"]).takes();
        assert_eq!(missing.expect_err("no file").to_string(), "no-song.txt");

        for flag in [
            ["--style", "hiphop"],
            ["--seeds", "2"],
            ["--start", "2"],
            ["--sweep", "rain"],
            ["--batch", "judge"],
        ] {
            let flags = [SONG, flag].concat();
            assert!(read(&flags).is_err(), "{flags:?} parsed");
        }
    }

    /// Whoever tires of a song a player played names it off this list, by the
    /// time it was heard at.
    #[test]
    fn a_runs_list_names_each_song_at_its_start() {
        let take = &parsed(&["--seeds", "1", "--songs", "3"]).batch.takes()[0];
        let (mut queue, mut start) = (Queue::from(0), 0);
        let mut want = Vec::new();
        for _ in 0..3 {
            let secs = start / SAMPLE_RATE as usize;
            let song = queue.next(take.controls());
            let name = song.name().expect("a listed song");
            want.push(format!("{:2}:{:02}  {name} ", secs / 60, secs % 60));
            start += song.frames();
        }
        let lines = listed(take);
        assert_eq!(lines.len(), want.len());
        for (line, want) in lines.iter().zip(&want) {
            assert!(line.starts_with(want), "{line:?} isn't {want:?}");
        }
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
        let (reached, short_db) = levelled(tone.clone(), TARGET_LUFS);
        assert!(
            (lufs(&reached) - TARGET_LUFS).abs() < 0.1,
            "{}",
            lufs(&reached)
        );
        assert_eq!(short_db, None);
        let mut spiked = tone;
        spiked[second] = [0.5; 2];
        let (held, short_db) = levelled(spiked, TARGET_LUFS);
        assert!((0.999..=1.001).contains(&peak(&held)), "{}", peak(&held));
        let short = TARGET_LUFS - lufs(&held);
        assert!(
            short > 1.0 && short_db.is_some_and(|db| (short - db).abs() < 0.1),
            "{short} dB short, said to be {short_db:?}"
        );
    }

    /// A written song may leave the lane soloed out.
    #[test]
    fn a_silent_take_stays_silent() {
        let silent = vec![[0.0; 2]; SAMPLE_RATE as usize];
        assert_eq!(levelled(silent.clone(), TARGET_LUFS), (silent, None));
    }

    #[test]
    fn a_take_is_written_at_the_target_loudness() {
        let written: Vec<Frame> = (rendered(&["--style", "sleep", "--start", "1"]).iter())
            .map(|frame| frame.map(|x| f32::from(pcm(x)) / f32::from(i16::MAX)))
            .collect();
        let [left, right] = channels(&written);
        let lufs = gated_lufs(&[&left, &right], SAMPLE_RATE);
        assert!((lufs - TARGET_LUFS).abs() <= 0.1, "{lufs:.3} LUFS");
    }

    #[test]
    fn a_take_is_written_from_silence_to_silence() {
        let take = rendered(&["--start", "2"]);
        let edges = [take[0], take[take.len() - 1]].map(|frame| frame.map(pcm));
        assert_eq!(edges, [[0; 2]; 2], "the first and the last frame");
    }

    #[test]
    fn every_sweeps_take_ends_with_its_last_song() {
        for &sweep in Sweep::value_variants() {
            let takes = parsed(&["--sweep", &spelled(sweep), "--seeds", "16"])
                .batch
                .takes();
            for takes in takes.chunk_by(|a, b| a.mix_name() == b.mix_name()) {
                // the shortest take, since a render costs its frames
                let take = (takes.iter())
                    .min_by_key(|take| {
                        let songs = take.timeline().songs;
                        songs.into_iter().map(|(_, len)| len).sum::<usize>()
                    })
                    .expect("takes to pick from");
                assert!(take_len(take).is_some(), "{sweep:?} ends mid-song");
            }
        }
    }

    #[test]
    fn the_intensity_sweep_plays_its_calls() {
        let start = |flags: &[&str]| parsed(flags).batch.takes()[0].controls();
        assert_eq!(
            start(&["--sweep", "intensity"]),
            start(&["--tier", "empty"])
        );
        let swept = rendered(&["--sweep", "intensity"]);
        assert!(
            swept != rendered(&["--tier", "empty"]),
            "the sweep played no call"
        );
    }

    #[test]
    fn songs_writes_that_many_songs() {
        let two = ["--songs", "2", "--start", "3"];
        let want = take_len(&parsed(&two).batch.takes()[0]);
        assert_eq!(Some(rendered(&two).len()), want);
    }

    /// How long `take` lasts, if it ends as its last song plays alone, past the
    /// first phrase the song before rings into: song lengths the timeline got
    /// wrong would end it mid-song, or in the next.
    fn take_len(take: &Take) -> Option<usize> {
        let (mut queue, played, timeline) = (take.queue(), take.perform(), take.timeline());
        let (&(controls, _), before) = timeline.songs.split_last()?;
        let mut starts = 0;
        for &(controls, len) in before {
            queue.next(controls);
            starts += len;
        }
        let calls: Vec<(usize, Controls)> = (timeline.calls.iter())
            .filter(|&&(at, _)| at >= starts)
            .map(|&(at, controls)| (at - starts, controls))
            .collect();
        let alone = audition::song(queue.clone(), controls, &calls);
        let rung = if before.is_empty() {
            0
        } else {
            let last = queue.next(controls).score();
            audition::samples_at(last.phrase_secs(), SAMPLE_RATE)
        };
        (played.len() >= alone.len()
            && played[played.len() - alone.len() + rung..] == alone[rung..])
            .then_some(played.len())
    }

    #[test]
    fn a_solo_takes_no_mix_of_its_own() {
        let solo = ["--solo", "pad"];
        assert_eq!(parsed(&solo).solo, Some(Lane::Pad));
        for mix in [
            ["--tier", "busy"],
            ["--sweep", "twilight"],
            ["--batch", "judge"],
        ] {
            assert!(read(&[solo, mix].concat()).is_err(), "{mix:?}");
        }
    }

    #[test]
    fn a_run_whose_takes_share_a_file_name_is_refused() {
        let named = |names: [&str; 2]| distinct(names.map(str::to_owned).into());
        assert!(named(["gen_a_b_c_000.wav"; 2]).is_err());
        assert!(named(["gen_a_b_c_000.wav", "gen_a_b_c_001.wav"]).is_ok());
    }

    #[test]
    fn a_solo_is_written_as_its_lane_at_its_target() {
        let stems = parsed(&[]).batch.takes()[0].stems();
        let texture = batch::solo(&stems.lanes()[Lane::Texture as usize]);
        let (want, _) = levelled(texture, solo_target_lufs(Lane::Texture));
        assert!(rendered(&["--solo", "texture"]) == want);
    }

    /// The first take's solos all reach [`solo_target_lufs`] before full scale:
    /// one stopped short would compare at another level.
    #[test]
    fn every_lanes_solo_levels_to_its_target() {
        for (style, _) in STYLES {
            let stems = parsed(&["--style", style]).batch.takes()[0].stems();
            let lanes = Lane::ALL.into_iter().zip(stems.lanes());
            // a written song may leave a lane out
            for (lane, stem) in lanes.filter(|(_, stem)| stem.iter().any(|&x| x != 0.0)) {
                let target = solo_target_lufs(lane);
                let [left, right] = channels(&levelled(batch::solo(stem), target).0);
                let lufs = gated_lufs(&[&left, &right], SAMPLE_RATE);
                assert!(
                    (lufs - target).abs() <= 0.1,
                    "{style} {lane:?}: {lufs:.3} LUFS, for {target}"
                );
            }
        }
    }
}
