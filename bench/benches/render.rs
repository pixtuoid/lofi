//! What `Performance::render` costs, for CodSpeed to compare a PR with main:
//! the opening of a song of each style on each of [`SEEDS`], at full
//! intensity, so every lane plays. `lofi_bench` holds the gates on real time.

use std::hint::black_box;
use std::ops::Range;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use pixtuoid_lofi::audition::{Lane, STYLES, Stems};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};

/// Several, since a seed picks its songs' instruments (opinion).
const SEEDS: Range<u64> = 0..3;

/// How much of a song a run plays, in seconds: long enough that every lane
/// comes in on one of [`SEEDS`], which [`every_lane_plays`] holds, and short
/// because CodSpeed runs a benchmark six times over and counts the last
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
                assert!(
                    seed != SEEDS.start || every_lane_plays(controls),
                    "{style}: a lane no opening plays goes unmeasured"
                );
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

/// Whether each lane sounds in the opening on one of [`SEEDS`] at least.
fn every_lane_plays(controls: Controls) -> bool {
    let openings = SEEDS.map(|seed| {
        let (mut music, mut stems) = (Performance::new(seed, controls), Stems::default());
        let mut buf = silence();
        for _ in 0..CHUNKS {
            stems.render(&mut music, &mut buf);
        }
        stems
    });
    let openings: Vec<Stems> = openings.collect();
    (0..Lane::ALL.len())
        .all(|lane| (openings.iter()).any(|stems| stems.lanes()[lane].iter().any(|&v| v != 0.0)))
}

fn silence() -> Vec<Frame> {
    vec![Frame::default(); CHUNK]
}

criterion_group! {
    name = benches;
    // criterion's fewest samples, since one renders [`OPENING_S`]
    config = Criterion::default().sample_size(10);
    targets = render
}
criterion_main!(benches);
