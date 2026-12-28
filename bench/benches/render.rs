//! What `Performance::render` costs, for CodSpeed to compare a PR with main:
//! the openings of a few songs of each style, at full intensity, so every lane
//! its style plays sounds, on every instrument it has.
//! `lofi_bench` holds the gates on real time.
#![expect(
    missing_docs,
    reason = "`criterion_group!` makes a public fn and gives it no doc"
)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use pixtuoid_lofi::audition::{Lane, Run, Score, Stems, Style};
use pixtuoid_lofi::audition::{Queue, performance, written_songs};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame};

/// The songs played of each of [`Style::ALL`], picked so that their openings leave
/// nothing [`unheard`]. By name, since a song that joined the library could take
/// the place of the one a seed plays, and CodSpeed would compare two songs.
const SONGS: [&[&str]; Style::ALL.len()] = [
    &[
        "got-here-first",
        "lamp-between-rooms",
        "same-page-again",
        "slack-ferry-rope",
    ],
    &[
        "bucket-finds-water",
        "chin-on-windowsill",
        "feather-takes-ages",
    ],
    &["door-left-ajar", "held-then-spilled", "say-it-slower"],
    &["ink-still-wet", "orange-in-midair"],
    &["over-the-puddle", "second-meaning", "the-middle-stair"],
];

/// How much of a song a run plays, in seconds: short, because CodSpeed runs a
/// benchmark six times over and counts the last
/// (`WARMUP_RUNS`, codspeed-rust v6.1.0 crates/codspeed/src/codspeed.rs:7).
/// The 20 is opinion.
const OPENING_S: usize = 20;

/// The frames each `render` call fills. The output is the same however it is
/// chunked, so the size is opinion.
const CHUNK: usize = 1024;

const CHUNKS: usize = OPENING_S * SAMPLE_RATE as usize / CHUNK;

fn render(c: &mut Criterion) {
    let mut group = c.benchmark_group("render");
    let controls = Controls::default().with_intensity(1.0);
    for (&style, names) in Style::ALL.iter().zip(SONGS) {
        let runs = runs(style, names);
        let style = style.name();
        for (i, (name, run)) in runs.iter().enumerate() {
            group.bench_function(format!("{style}/{name}"), |b| {
                // once a style, in its first benchmark, since code outside the
                // benchmarks runs again in each one's process
                // (https://codspeed.io/docs/features/process-isolation)
                if i == 0 {
                    let unheard = unheard(&runs, controls);
                    assert!(unheard.is_empty(), "{style} goes unmeasured on {unheard:?}");
                }
                b.iter_batched_ref(
                    || (performance(run.clone(), controls), silence()),
                    |(music, buf)| {
                        for _ in 0..CHUNKS {
                            music.render(buf);
                            black_box(&*buf);
                        }
                    },
                    BatchSize::PerIteration,
                );
            });
        }
    }
    group.finish();
}

/// The runs that play the songs of `style` called `names`, by name.
fn runs(style: &'static Style, names: &[&'static str]) -> Vec<(&'static str, Run)> {
    let songs = written_songs(style);
    let called = |&name: &&'static str| {
        let song = songs.iter().find(|&&(listed, _)| listed == name);
        song.unwrap_or_else(|| panic!("no song is called {name}"))
            .clone()
    };
    names.iter().map(called).collect()
}

/// What the style plays and no opening of `runs` sounds: a lane, or an
/// instrument its lane can play.
fn unheard(runs: &[(&'static str, Run)], controls: Controls) -> Vec<String> {
    let opening = |(_, run): &(&'static str, Run)| {
        let (mut music, mut stems) = (performance(run.clone(), controls), Stems::default());
        let mut buf = silence();
        for _ in 0..CHUNKS {
            stems.render(&mut music, &mut buf);
        }
        (Queue::from(run.clone()).next(controls).score(), stems)
    };
    let openings: Vec<(Score, Stems)> = runs.iter().map(opening).collect();
    // the scores of the openings `lane` sounds in
    let heard = |lane: Lane| -> Vec<&Score> {
        (openings.iter())
            .filter(|(_, stems)| stems.lanes()[lane as usize].iter().any(|&v| v != 0.0))
            .map(|(score, _)| score)
            .collect()
    };
    let (score, _) = &openings[0];
    // a style's songs may leave a lane out of every one
    let plays = |lane| {
        (written_songs(score.style()).into_iter())
            .any(|(_, run)| Queue::from(run).next(controls).score().plays(lane))
    };
    let lanes = (Lane::ALL.into_iter())
        .filter(|&lane| heard(lane).is_empty() && plays(lane))
        .map(|lane| format!("{lane:?}"));
    let missing = |lane, instrument: fn(&Score) -> &'static str, playable: Vec<&'static str>| {
        let played: Vec<&str> = heard(lane).into_iter().map(instrument).collect();
        (playable.into_iter())
            .filter(move |name| !played.contains(name))
            .map(move |name| format!("{lane:?} on {name}"))
    };
    lanes
        .chain(missing(
            Lane::Sparkle,
            Score::lead_instrument_name,
            score.playable_leads(),
        ))
        .chain(missing(
            Lane::Comp,
            Score::comp_instrument_name,
            score.playable_comps(),
        ))
        .collect()
}

fn silence() -> Vec<Frame> {
    vec![Frame::default(); CHUNK]
}

criterion_group!(benches, render);
criterion_main!(benches);
