//! The streaming engine's parts: each keeps its state across calls, so
//! [`Performance::render`](crate::Performance::render) plays the same frames
//! however it is chunked.

pub(crate) mod biquad;
pub(crate) mod delay;
pub(crate) mod hiss;
pub(crate) mod lanes;
pub(crate) mod master;
pub(crate) mod onepole;
pub(crate) mod plate;
pub(crate) mod rain;
pub(crate) mod ramp;
pub(crate) mod schedule;

use crate::compose::Lane;

/// The most frames one step plays; any size plays the same frames.
pub(crate) const BLOCK: usize = 1024;

/// The lanes a song plays, one sum each.
pub(crate) const LANES: usize = Lane::ALL.len();

/// `db` decibels as an amplitude gain.
fn gain_of_db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// Below this a feedback state is silence: "a number whose absolute value is
/// below 10⁻²⁰ can be considered as 0" ([de Soras][denormal], §3).
///
/// [denormal]: https://ldesoras.fr/doc/articles/denormal-en.pdf
const FLUSH_FLOOR: f64 = 1e-20;

/// `v`, or 0 below [`FLUSH_FLOOR`]. In silence a feedback state can otherwise
/// stick at a subnormal, slow on a general-purpose CPU, because
/// round-to-nearest can return a tiny product unchanged, as it does in a
/// one-pole that feeds back by more than half: "Output stays denormalized until
/// input stops being 0" ([de Soras][denormal], §2.1). Per sample, so no
/// chunking moves it; in code, because `forbid(unsafe_code)` keeps SSE's DAZ
/// flag (§3.1.1) out of reach.
///
/// [denormal]: https://ldesoras.fr/doc/articles/denormal-en.pdf
fn flush(v: f64) -> f64 {
    if v.abs() < FLUSH_FLOOR { 0.0 } else { v }
}

/// A noise burst, then `silence_secs` of zeros for a feedback state to decay
/// over.
#[cfg(test)]
fn burst_then_silence(silence_secs: u32) -> Vec<f64> {
    let mut rng = crate::dsp::NoiseStream::new(7);
    let mut buf: Vec<f64> = (0..10_000).map(|_| f64::from(rng.norm())).collect();
    buf.resize(
        buf.len() + (silence_secs * crate::dsp::SAMPLE_RATE) as usize,
        0.0,
    );
    buf
}

/// Panics unless a fresh `make()` driven by `process` gives bit-identical
/// output over one call and over every chunking the render path can see,
/// over a burst then `tail_secs` of silence.
#[cfg(test)]
fn assert_chunk_invariant<P>(
    tail_secs: u32,
    make: impl Fn() -> P,
    mut process: impl FnMut(&mut P, &mut [f64]),
) {
    // the silence decays every state past the flush floor, so a flush
    // placed per call rather than per sample shows
    let input = burst_then_silence(tail_secs);
    let mut whole = input.clone();
    process(&mut make(), &mut whole);
    for chunk in [1, 127, 4096] {
        let mut p = make();
        let mut got = input.clone();
        for c in got.chunks_mut(chunk) {
            process(&mut p, c);
        }
        let first_diff = whole
            .iter()
            .zip(&got)
            .position(|(w, g)| w.to_bits() != g.to_bits());
        assert_eq!(first_diff, None, "chunks of {chunk}");
    }
}
