//! Plays lofi through the speakers until you stop it. It uses nothing of the
//! crate but its public API, so it is also the example to start from when
//! your own program is to play some.

use std::iter;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Context as _;
use clap::{Parser, ValueEnum};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};
use rodio::mixer::Mixer;
use rodio::{ChannelCount, DeviceSinkBuilder, SampleRate, Source, nz};

/// Plays endless lofi through your speakers. Press Ctrl+C to stop it.
#[derive(Debug, Parser)]
struct Args {
    /// The kind of lofi
    #[arg(long, value_enum, default_value_t)]
    style: Style,
    /// How much goes on in it
    #[arg(long, value_enum, default_value_t)]
    mood: Mood,
    /// Play it darker and softer, as on a rainy day
    #[arg(long)]
    rain: bool,
    /// Which songs: a number the player printed plays that run again
    /// [default: new songs each time]
    #[arg(long, value_name = "NUMBER")]
    seed: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum Style {
    /// Hip-hop beats, for the day
    #[default]
    HipHop,
    /// Slow and soft, for the night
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
             To hear these songs again:\n  \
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
    // at the rate they run at, since opening them at lofi's changes it for
    // every program on a Mac
    // (https://github.com/RustAudio/cpal/blob/v0.18.2/src/host/coreaudio/macos/device.rs#L837-L849)
    let speakers = DeviceSinkBuilder::open_default_sink()
        .context("found no speakers or headphones to play through")?;
    let seed = match args.seed {
        Some(seed) => seed,
        None => SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
    };
    println!("{}", args.playing(seed));
    play(Performance::new(seed, args.controls()), speakers.mixer());
    Ok(())
}

/// lofi's sample rate, as rodio takes one.
const RATE: SampleRate = SampleRate::new(SAMPLE_RATE).expect("a rate above 0");

/// How many seconds of music wait for their turn, so that a busy computer
/// leaves no gap in it (opinion).
const AHEAD: usize = 3;

/// Plays `music` through `out` for as long as `out` takes it.
fn play(mut music: Performance, out: &Mixer) {
    // `render` may allocate, so it runs here, ahead of time, and not on the
    // thread that feeds the speakers; `send` waits while the queue is full
    let (queue, turn) = mpsc::sync_channel(AHEAD);
    // `add` takes the first samples there and then, before the loop sends any
    let first = next_second(&mut music);
    out.add(Unbroken(iter::once(first).chain(turn).flatten()));
    while queue.send(next_second(&mut music)).is_ok() {}
}

/// The next second of `music`, each frame's left sample before its right.
fn next_second(music: &mut Performance) -> Vec<f32> {
    let mut frames = vec![Frame::default(); SAMPLE_RATE as usize];
    music.render(&mut frames);
    frames.into_flattened()
}

/// lofi's samples as one sound without an end. As a sound for each second,
/// rodio would convert each to the speakers' rate by itself and leave a break
/// between them.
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
    use std::thread;

    use rodio::conversions::SampleRateConverter;

    use super::*;

    fn args(flags: &[&str]) -> Args {
        Args::parse_from([&["pixtuoid-lofi-play"], flags].concat())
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

    /// rodio's mixer stands in for the speakers, whose stream reads one too.
    #[test]
    fn the_speakers_get_the_music_whole_at_any_rate() {
        let music = || Performance::new(7, Controls::default());
        // past the seconds that wait, so the queue has filled and drained
        let mut whole = vec![Frame::default(); (AHEAD + 3) * SAMPLE_RATE as usize];
        music().render(&mut whole);
        let whole = whole.into_flattened();
        assert!(whole.iter().any(|&x| x != 0.0), "nothing but silence");
        for rate in [RATE, nz!(48_000)] {
            let (mixer, mut speakers) = rodio::mixer::mixer(nz!(2), rate);
            let player = thread::spawn(move || play(music(), &mixer));
            // a mixer gives nothing until it has a sound
            let heard: Vec<f32> = (iter::repeat_with(|| speakers.next()).flatten())
                .take(whole.len())
                .collect();
            drop(speakers);
            player.join().expect("it stops when the speakers do");
            let once = SampleRateConverter::new(whole.iter().copied(), RATE, rate, nz!(2));
            let once: Vec<f32> = once.take(whole.len()).collect();
            assert!(heard == once, "a break in it at {rate} Hz");
        }
    }
}
