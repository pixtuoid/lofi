//! What `Performance::render` costs, for CodSpeed to compare a PR with main:
//! the opening of a song of each style on each of [`SEEDS`], at full
//! intensity, so every lane plays, on every instrument its style draws from.
//! `lofi_bench` holds the gates on real time.
#![expect(
    missing_docs,
    reason = "`criterion_group!` makes a public fn and gives it no doc"
)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use pixtuoid_lofi::audition::{Lane, STYLES, Score, Stems, song_score};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};

/// The three of the first 64 seeds whose openings leave nothing [`unheard`]
/// and play their kits and basses longest: most songs open without either.
const SEEDS: [u64; 3] = [18, 21, 27];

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
    for (style, daylight) in STYLES {
        let controls = (Controls::default().with_intensity(1.0)).with_daylight(daylight);
        for seed in SEEDS {
            group.bench_function(format!("{style}/{seed}"), |b| {
                // once a style, in its first benchmark, since code outside the
                // benchmarks runs again in each one's process
                // (https://codspeed.io/docs/features/process-isolation)
                if seed == SEEDS[0] {
                    let unheard = unheard(controls);
                    assert!(unheard.is_empty(), "{style} goes unmeasured on {unheard:?}");
                }
                b.iter_batched_ref(
                    || (Performance::new(seed, controls), silence()),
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

/// What sounds in none of the openings: a lane, or an instrument its lane
/// could have drawn.
fn unheard(controls: Controls) -> Vec<String> {
    let openings = SEEDS.map(|seed| {
        let (mut music, mut stems) = (Performance::new(seed, controls), Stems::default());
        let mut buf = silence();
        for _ in 0..CHUNKS {
            stems.render(&mut music, &mut buf);
        }
        (song_score(seed, 0, controls), stems)
    });
    // the scores of the openings `lane` sounds in
    let heard = |lane: Lane| -> Vec<&Score> {
        (openings.iter())
            .filter(|(_, stems)| stems.lanes()[lane as usize].iter().any(|&v| v != 0.0))
            .map(|(score, _)| score)
            .collect()
    };
    let lanes = (Lane::ALL.into_iter())
        .filter(|&lane| heard(lane).is_empty())
        .map(|lane| format!("{lane:?}"));
    let missing = |lane, drawn: fn(&Score) -> &'static str, pool: Vec<&'static str>| {
        let drawn: Vec<&str> = heard(lane).into_iter().map(drawn).collect();
        (pool.into_iter())
            .filter(move |name| !drawn.contains(name))
            .map(move |name| format!("{lane:?} on {name}"))
    };
    let (score, _) = &openings[0];
    lanes
        .chain(missing(
            Lane::Sparkle,
            Score::lead_instrument_name,
            score.lead_pool_names(),
        ))
        .chain(missing(
            Lane::Comp,
            Score::comp_instrument_name,
            score.comp_pool_names(),
        ))
        .collect()
}

fn silence() -> Vec<Frame> {
    vec![Frame::default(); CHUNK]
}

criterion_group!(benches, render);
criterion_main!(benches);
