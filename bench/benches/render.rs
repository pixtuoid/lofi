//! What `Performance::render` costs, for CodSpeed to set a PR's against
//! main's: the opening of a song of each style on each of [`SEEDS`], at full
//! intensity, so every lane plays. `lofi_bench` holds the gates on real time.

use std::hint::black_box;
use std::ops::Range;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use pixtuoid_lofi::audition::Stems;
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};

/// Several, since a seed picks its songs' instruments (opinion).
const SEEDS: Range<u64> = 0..3;

/// How much of a song a run plays, in seconds: long enough that every lane
/// has come in, which [`every_lane_plays`] holds. The simulation takes many
/// times as long as the render, so not the whole song (opinion).
const OPENING_S: usize = 60;

/// The frames a player asks for at once (opinion).
const CHUNK: usize = 1024;

const CHUNKS: usize = OPENING_S * SAMPLE_RATE as usize / CHUNK;

fn render(c: &mut Criterion) {
    let day = Controls::default().with_intensity(1.0);
    let mut group = c.benchmark_group("render");
    for (style, controls) in [("hiphop", day), ("sleep", day.with_daylight(0.0))] {
        for seed in SEEDS {
            let name = format!("{style}/{seed}");
            assert!(
                every_lane_plays(seed, controls),
                "{name}: a lane the opening never plays goes unmeasured"
            );
            group.bench_function(name, |b| {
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

fn every_lane_plays(seed: u64, controls: Controls) -> bool {
    let (mut music, mut stems) = (Performance::new(seed, controls), Stems::default());
    let mut buf = silence();
    for _ in 0..CHUNKS {
        stems.render(&mut music, &mut buf);
    }
    (stems.lanes().iter()).all(|lane| lane.iter().any(|&v| v != 0.0))
}

fn silence() -> Vec<Frame> {
    vec![Frame::default(); CHUNK]
}

criterion_group! {
    name = benches;
    // each iteration renders a minute, so criterion's fewest samples
    config = Criterion::default().sample_size(10);
    targets = render
}
criterion_main!(benches);
