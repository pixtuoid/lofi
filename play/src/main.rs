//! Plays lofi through the speakers until you stop it. It uses nothing of the
//! crate but its public API, so it is also the example to start from when
//! your own program is to play some.

use std::sync::mpsc;
use std::time::Duration;
use std::{iter, process};

use anyhow::Context as _;
use clap::{Parser, ValueEnum};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};
use rodio::cpal::BufferSize;
use rodio::mixer::Mixer;
use rodio::{
    ChannelCount, CpalError, CpalErrorKind, DeviceSinkBuilder, DeviceSinkError, MixerDeviceSink,
    SampleRate, Source, nz,
};

/// Plays endless lofi through your speakers. Press Ctrl+C to stop it.
#[derive(Debug, Parser)]
struct Args {
    /// The kind of lofi
    #[arg(long, value_enum, default_value_t)]
    style: Style,
    /// How much goes on in it
    #[arg(long, value_enum, default_value_t)]
    mood: Mood,
    /// Play it darker, its melody and its drums softer, as on a rainy day
    #[arg(long)]
    rain: bool,
    /// Which songs, or in what order: the number the player printed, with the
    /// same choices and the same version, plays the same again [default: another
    /// number each time]
    #[arg(long, value_name = "NUMBER")]
    seed: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum Style {
    /// Hip-hop beats, for the day
    #[default]
    HipHop,
    /// Soft, for the night
    Sleepy,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum Mood {
    /// No drums: a melody over soft chords
    Calm,
    /// A gentle beat
    #[default]
    Easy,
    /// The beat up front
    Lively,
}

impl Args {
    /// The seed asked for, or one drawn afresh, a u32 so that it is short to
    /// copy.
    fn seed(&self) -> u64 {
        self.seed.unwrap_or_else(|| fastrand::u32(..).into())
    }

    /// The same choices as lofi knows them.
    fn controls(&self) -> Controls {
        let daylight = match self.style {
            Style::HipHop => 1.0,
            Style::Sleepy => 0.0,
        };
        let controls = Controls::default()
            .with_daylight(daylight)
            .with_rain(if self.rain { 1.0 } else { 0.0 });
        match self.mood {
            Mood::Calm => controls.with_intensity(0.0),
            Mood::Easy => controls,
            Mood::Lively => controls.with_intensity(1.0),
        }
    }

    /// What to tell the listener while `seed`'s songs play.
    fn playing(&self, seed: u64) -> String {
        let (style, mood) = (spelled(self.style), spelled(self.mood));
        let (weather, rain) = match self.rain {
            true => (", in the rain", " --rain"),
            false => ("", ""),
        };
        format!(
            "Playing {style} lofi, {mood}{weather}. Press Ctrl+C to stop.\n\n\
             To hear these songs again, on this version:\n  \
             {COMMAND} -- --style {style} --mood {mood}{rain} --seed {seed}\n\
             To see what else it plays:\n  \
             {COMMAND} -- --help"
        )
    }
}

/// The command that runs this player.
const COMMAND: &str = concat!("cargo run --release -p ", env!("CARGO_PKG_NAME"));

/// `choice` as the command line spells it.
fn spelled(choice: impl ValueEnum) -> String {
    let value = choice.to_possible_value().expect("no choice is hidden");
    value.get_name().to_owned()
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let speakers =
        open_speakers().context("couldn't open any speakers or headphones to play through")?;
    let seed = args.seed();
    println!("{}", args.playing(seed));
    let music = Performance::new(seed, args.controls());
    play(music, speakers.mixer(), speakers.config().channel_count());
    Ok(())
}

/// The speakers or headphones the computer plays through now, at the rate they
/// run at: opening them at lofi's changes it for every program on a Mac
/// (<https://github.com/RustAudio/cpal/blob/v0.18.2/src/host/coreaudio/macos/device.rs#L837-L849>).
fn open_speakers() -> Result<MixerDeviceSink, DeviceSinkError> {
    let speakers = || {
        DeviceSinkBuilder::from_default_device().map(|s| s.with_error_callback(on_speaker_error))
    };
    match speakers()?.open_stream() {
        // AirPods refuse the buffer rodio asks for, so with one of their own
        // size (https://github.com/RustAudio/rodio/issues/949)
        Err(DeviceSinkError::BuildError(error))
            if error.kind() == CpalErrorKind::UnsupportedConfig =>
        {
            speakers()?
                .with_buffer_size(BufferSize::Default)
                .open_stream()
        }
        opened => opened,
    }
}

/// Ends the player when its speakers stop, unplugged for one, and says so.
fn on_speaker_error(error: CpalError) {
    use CpalErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
    // the music plays on after these
    // (https://docs.rs/cpal/0.18.2/cpal/enum.ErrorKind.html)
    if matches!(error.kind(), DeviceChanged | RealtimeDenied | Xrun) {
        return;
    }
    let error = anyhow::Error::new(error)
        .context("the speakers stopped; run it again to play through the ones you have now");
    eprintln!("Error: {error:?}");
    process::exit(1);
}

/// lofi's sample rate, as rodio takes one.
const RATE: SampleRate = SampleRate::new(SAMPLE_RATE).expect("a rate above 0");

/// How many seconds of music wait for their turn, so that a busy computer
/// leaves no gap in it (opinion).
const AHEAD: usize = 3;

/// Plays `music` through `out`, which has `channels`, for as long as `out`
/// takes it.
fn play(mut music: Performance, out: &Mixer, channels: ChannelCount) {
    let mut next_second = || next_second(&mut music, channels);
    // `render` may allocate, so it runs here, ahead of time, and not on the
    // thread that feeds the speakers; `send` waits while the queue is full
    let (queue, turn) = mpsc::sync_channel(AHEAD);
    // `add` can take the first samples there and then, before the loop sends
    // any (https://github.com/RustAudio/rodio/blob/v0.23.0/src/conversions/sample_rate.rs#L62-L69)
    out.add(Unbroken(iter::once(next_second()).chain(turn).flatten()));
    while queue.send(next_second()).is_ok() {}
}

/// The next second of `music` for an output of `channels`, each frame's left
/// sample before its right.
fn next_second(music: &mut Performance, channels: ChannelCount) -> Vec<f32> {
    let mut frames = vec![Frame::default(); SAMPLE_RATE as usize];
    music.render(&mut frames);
    if channels == nz!(1) {
        // both sides, since one channel gets the left sample alone
        // (https://github.com/RustAudio/rodio/blob/v0.23.0/src/conversions/channels.rs#L59-L83)
        for [left, right] in &mut frames {
            *left = left.midpoint(*right);
        }
    }
    frames.into_flattened()
}

/// lofi's samples as one sound without an end. rodio starts its conversion to
/// the speakers' rate afresh with each span of a sound
/// (<https://github.com/RustAudio/rodio/blob/v0.23.0/src/source/uniform.rs#L77-L85>),
/// so a sound for each second would break between them.
struct Unbroken<I>(I);

impl<I: Iterator<Item = f32>> Iterator for Unbroken<I> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.0.next()
    }
}

impl<I: Iterator<Item = f32>> Source for Unbroken<I> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        nz!(2)
    }

    fn sample_rate(&self) -> SampleRate {
        RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::{env, thread};

    use rodio::conversions::SampleRateConverter;

    use super::*;

    fn args(flags: &[&str]) -> Args {
        Args::parse_from([&["pixtuoid-lofi-play"], flags].concat())
    }

    #[test]
    fn each_run_that_names_no_seed_takes_another() {
        let args = args(&[]);
        assert_ne!(args.seed(), args.seed());
    }

    #[test]
    fn each_choice_is_the_control_it_names() {
        let default = Controls::default();
        assert_eq!(args(&[]).controls(), default);
        assert!(args(&["--style", "sleepy"]).controls().daylight < Controls::DUSK);
        assert!(args(&["--style", "hip-hop"]).controls().daylight >= Controls::DUSK);
        assert_eq!(args(&["--mood", "calm"]).controls().intensity, 0.0);
        assert!(args(&["--mood", "lively"]).controls().intensity > default.intensity);
        assert_eq!(args(&["--rain"]).controls(), default.with_rain(1.0));
    }

    #[test]
    fn it_says_how_to_stop_it_and_how_to_hear_the_same_songs_again() {
        for flags in [&[][..], &["--style", "sleepy", "--mood", "calm", "--rain"]] {
            let plays = args(flags);
            let said = plays.playing(7);
            assert!(said.contains("Ctrl+C"), "{said}");
            let again = (said.lines())
                .find_map(|line| line.trim().strip_prefix(COMMAND)?.strip_prefix(" -- "))
                .expect("a command to run");
            let again = args(&Vec::from_iter(again.split(' ')));
            assert_eq!(again.controls(), plays.controls());
            assert_eq!(again.seed, Some(7));
        }
    }

    /// Runs itself again for each error, as a process of its own, since one that
    /// ends the player ends the process.
    #[test]
    fn it_ends_when_the_speakers_stop_and_plays_on_through_a_hiccup() {
        use CpalErrorKind::{
            DeviceChanged, DeviceNotAvailable, RealtimeDenied, StreamInvalidated, Xrun,
        };
        const GIVEN: &str = "THE_SPEAKERS_GIVE";
        let kinds = [
            (DeviceChanged, true),
            (RealtimeDenied, true),
            (Xrun, true),
            (DeviceNotAvailable, false),
            (StreamInvalidated, false),
        ];
        if let Ok(given) = env::var(GIVEN) {
            let (kind, _) = (kinds.into_iter())
                .find(|(kind, _)| format!("{kind:?}") == given)
                .expect("one of the kinds");
            return on_speaker_error(kind.into());
        }
        for (kind, plays_on) in kinds {
            let ran = Command::new(env::current_exe().expect("this test's binary"))
                .args(["--exact", "--nocapture"])
                .arg("tests::it_ends_when_the_speakers_stop_and_plays_on_through_a_hiccup")
                .env(GIVEN, format!("{kind:?}"))
                .output()
                .expect("it runs again");
            assert_eq!(ran.status.success(), plays_on, "{kind:?}");
            let said = String::from_utf8_lossy(&ran.stderr);
            assert_eq!(said.contains("run it again"), !plays_on, "{kind:?}: {said}");
        }
    }

    /// rodio's mixer stands in for the speakers, whose stream reads one too.
    #[test]
    fn the_speakers_get_the_music_whole_at_any_rate_and_from_one_channel() {
        let music = || Performance::new(7, Controls::default());
        // past the seconds that wait, so the queue has filled and drained
        let mut frames = vec![Frame::default(); (AHEAD + 3) * SAMPLE_RATE as usize];
        music().render(&mut frames);
        assert!(frames.iter().any(|&f| f != [0.0; 2]), "nothing but silence");
        let both = frames.as_flattened().to_vec();
        let folded = Vec::from_iter(frames.iter().map(|[left, right]| left.midpoint(*right)));
        for (channels, rate, whole) in [
            (nz!(2), RATE, &both),
            (nz!(2), nz!(48_000), &both),
            (nz!(1), nz!(48_000), &folded),
        ] {
            let (mixer, mut speakers) = rodio::mixer::mixer(channels, rate);
            let player = thread::spawn(move || play(music(), &mixer, channels));
            // a mixer gives nothing until it has a sound
            let heard: Vec<f32> = (iter::repeat_with(|| speakers.next()).flatten())
                .take(whole.len())
                .collect();
            drop(speakers);
            player.join().expect("it stops when the speakers do");
            let once = SampleRateConverter::new(whole.iter().copied(), RATE, rate, channels);
            let once: Vec<f32> = once.take(whole.len()).collect();
            assert!(heard == once, "{channels} channels at {rate} Hz");
        }
    }
}
