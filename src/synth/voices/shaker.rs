//! The shaker: beads in a gourd, one shake a hit.

use super::{choke, noise_in};
use crate::dsp::NoiseStream;
use crate::synth::samples_at;

/// Where the gourd rings, -3 dB at its ends: where the high ticks of the bossa
/// references that carry a shaker sound (the PR that set it holds the measure).
const GOURD_BAND: (f32, f32) = (3000.0, 7500.0);
/// The hand's throw: the beads cross the gourd for `THROW_S`, and what they
/// hold then falls, most of it at `REST_FALL` a second and `ROLL` of it, as the
/// last beads roll, at `ROLL_FALL`. By the owner's ear: it rises slower and is
/// gone sooner than the same ticks and a recorded shaker (the PR that set it
/// holds all three).
const THROW_S: f32 = 0.02;
const REST_FALL: f32 = 60.0;
const ROLL: f32 = 0.15;
const ROLL_FALL: f32 = 18.0;
/// How long a shake sounds for: past it the beads hold under -30 dB.
const SHAKE_S: f32 = 0.16;
/// Its level: through hiphop's drum lane, a closed hat's.
const LEVEL: f32 = 0.065;

/// One shake. A gourd's beads collide too often to be heard one by one, 22 050
/// times a second in STK's cabasa, 512 beads drawn against 1024 a sample
/// (`Shakers.cpp` and `Shakers.h` at
/// <https://github.com/thestk/stk/tree/6aacd357d76250bb7da2b1ddf675651828784bbc>),
/// so they are noise at the level of what the beads hold.
pub(super) fn hit(rng: &mut NoiseStream, sr: u32) -> Vec<f32> {
    let gourd = noise_in(GOURD_BAND, 1, samples_at(SHAKE_S, sr), rng, sr);
    let mut shake: Vec<f32> = (gourd.iter().enumerate())
        .map(|(i, x)| {
            let t = i as f32 / sr as f32;
            let held = if t < THROW_S {
                0.5 - 0.5 * (std::f32::consts::PI * t / THROW_S).cos()
            } else {
                let since = t - THROW_S;
                (1.0 - ROLL) * (-since * REST_FALL).exp() + ROLL * (-since * ROLL_FALL).exp()
            };
            x * held * LEVEL
        })
        .collect();
    choke(&mut shake, sr);
    shake
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BURST_NEAR_DB, STRUCK, band_db, burst_db};
    use super::*;
    use crate::dsp::SAMPLE_RATE;

    /// The beads gather as the hand throws them, most of them fall, and the last
    /// roll on: a shake that lost one of the three is a hat or a hiss.
    #[test]
    fn a_shake_gathers_falls_and_rolls() {
        const HALF_S: f32 = 0.002;
        let level = |at_s: f32| {
            let mut noise = NoiseStream::new(1);
            let from = samples_at(at_s - HALF_S, SAMPLE_RATE);
            burst_db(2.0 * HALF_S, |_| {
                hit(&mut noise, SAMPLE_RATE).split_off(from)
            })[0]
        };
        let whole = level(THROW_S);
        let gathering = level(THROW_S / 4.0) - whole;
        assert!(
            gathering < -10.0,
            "{gathering:.1} dB a quarter into the throw"
        );
        for at in [0.05, 0.14] {
            let since = at - THROW_S;
            let held =
                (1.0 - ROLL) * (-since * REST_FALL).exp() + ROLL * (-since * ROLL_FALL).exp();
            let (got, want) = (level(at) - whole, 20.0 * f64::from(held.log10()));
            assert!(
                (got - want).abs() < BURST_NEAR_DB,
                "{got:.1} dB {at} s in, set to {want:.1}"
            );
        }
    }

    /// The gourd rings over its band and not far under it.
    #[test]
    fn a_shake_sounds_in_its_gourds_band() {
        let mut noise = NoiseStream::new(1);
        let shakes: Vec<f32> = (0..STRUCK)
            .flat_map(|_| hit(&mut noise, SAMPLE_RATE))
            .collect();
        let (lo, hi) = GOURD_BAND;
        let under = band_db(&shakes, (lo / 8.0, lo / 4.0)) - band_db(&shakes, (lo, hi));
        assert!(under < -15.0, "{under:.1} dB two octaves under its band");
    }
}
