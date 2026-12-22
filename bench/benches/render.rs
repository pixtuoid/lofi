//! What `Performance::render` costs, for CodSpeed to set a PR's against
//! main's: a song of each style and the seam into the next, on each of
//! [`SEEDS`], at full intensity, so every lane plays. `lofi_bench` holds the
//! gates on real time.

use std::hint::black_box;
use std::ops::Range;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use pixtuoid_lofi::audition;
use pixtuoid_lofi::{Controls, Frame, Performance};

/// Several, since a seed picks its songs' instruments (opinion).
const SEEDS: Range<u64> = 0..3;

/// The frames a player asks for at once (opinion).
const CHUNK: usize = 1024;

/// How far past the first song a run plays, in chunks: the seam, where both
/// songs sound (opinion).
const PAST_THE_SEAM: usize = 256;

fn render(c: &mut Criterion) {
    let day = Controls::default().with_intensity(1.0);
    let mut group = c.benchmark_group("render");
    for (style, controls) in [("hiphop", day), ("sleep", day.with_daylight(0.0))] {
        for seed in SEEDS {
            let chunks = audition::song_len(seed, 0, controls) / CHUNK + PAST_THE_SEAM;
            group.bench_function(format!("{style}/{seed}"), |b| {
                b.iter_batched_ref(
                    || {
                        (
                            Performance::new(seed, controls),
                            vec![Frame::default(); CHUNK],
                        )
                    },
                    |(music, buf)| {
                        for _ in 0..chunks {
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

criterion_group! {
    name = benches;
    // each iteration renders minutes, so criterion's fewest samples
    config = Criterion::default().sample_size(10);
    targets = render
}
criterion_main!(benches);
