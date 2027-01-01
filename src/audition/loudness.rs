//! Gated loudness, as Annex 1 of
//! [ITU-R BS.1770-6](https://www.itu.int/dms_pubrec/itu-r/rec/bs/R-REC-BS.1770-6-202612-I!!PDF-E.pdf)
//! measures it.

use std::f64::consts::PI;

use crate::Frame;
use crate::dsp::biquad::Cascade;
use crate::dsp::{SAMPLE_RATE, gain_of_db};

/// The gating block's duration, `T_g`, in seconds.
const BLOCK_S: f64 = 0.4;
/// The gating blocks' overlap, as a fraction of `T_g`.
const OVERLAP: f64 = 0.75;
/// The absolute gate `Γ_a`, LKFS.
const ABSOLUTE_GATE: f64 = -70.0;
/// The relative gate, LU against the absolutely gated loudness.
const RELATIVE_GATE: f64 = -10.0;
/// Equation (2)'s offset, which cancels the K-filter's gain at 997 Hz.
const OFFSET: f64 = -0.691;

/// The K-weighting pre-filter at `sr` Hz, shelf then high-pass, each as
/// [`Cascade::new`] takes a section. The standard tabulates it at 48 and 96 kHz,
/// not at ours; these are libebur128's analog parameters through its bilinear
/// transform
/// (<https://github.com/jiixyj/libebur128/blob/67b33abe1558160ed76ada1322329b0e9e058b02/ebur128/ebur128.c#L251-L283>),
/// which reproduce the 48 kHz tables.
fn k_filter(sr: f64) -> [[f64; 6]; 2] {
    const SHELF_HZ: f64 = 1681.974450955533;
    const SHELF_GAIN_DB: f64 = 3.999843853973347;
    const SHELF_Q: f64 = 0.7071752369554196;
    const SHELF_VB_EXPONENT: f64 = 0.4996667741545416;
    const HIGHPASS_HZ: f64 = 38.13547087602444;
    const HIGHPASS_Q: f64 = 0.5003270373238773;

    let k = (PI * SHELF_HZ / sr).tan();
    let vh = gain_of_db(SHELF_GAIN_DB);
    let vb = vh.powf(SHELF_VB_EXPONENT);
    let shelf = [
        vh + vb * k / SHELF_Q + k * k,
        2.0 * (k * k - vh),
        vh - vb * k / SHELF_Q + k * k,
        1.0 + k / SHELF_Q + k * k,
        2.0 * (k * k - 1.0),
        1.0 - k / SHELF_Q + k * k,
    ];
    let k = (PI * HIGHPASS_HZ / sr).tan();
    let a0 = 1.0 + k / HIGHPASS_Q + k * k;
    let highpass = [
        // Table 2's numerator is `1 -2 1` once `a0` is divided out
        a0,
        -2.0 * a0,
        a0,
        a0,
        2.0 * (k * k - 1.0),
        1.0 - k / HIGHPASS_Q + k * k,
    ];
    [shelf, highpass]
}

/// A mono signal's gated loudness, heard from both speakers.
pub(crate) fn mono_lufs(mono: &[f32]) -> f64 {
    gated_lufs(&[mono, mono])
}

/// Stereo `frames`' gated loudness.
pub fn frames_lufs(frames: &[Frame]) -> f64 {
    let [left, right] = channels(frames);
    gated_lufs(&[&left, &right])
}

/// Stereo `frames` as the one mono a spectrum and the judge read:
/// (L + R) / 2, as `hearing.py`'s `mono` folds a take, so a centred frame
/// reads its left channel exactly.
pub fn fold(frames: &[Frame]) -> Vec<f32> {
    frames
        .iter()
        .map(|&[left, right]| f32::midpoint(left, right))
        .collect()
}

/// Stereo `frames` as their left and right channels.
fn channels(frames: &[Frame]) -> [Vec<f32>; 2] {
    [0, 1].map(|side| frames.iter().map(|frame| frame[side]).collect())
}

/// The gated loudness of `channels`, played together at [`SAMPLE_RATE`], in
/// LKFS: each channel's K-weighted mean square summed in every block, with
/// Table 3's weight of 1 for a left, right or centre channel. −∞ when no
/// block passes the absolute gate. A mono lane heard from both speakers is
/// `&[lane, lane]`.
///
/// # Panics
///
/// If the channels differ in length.
fn gated_lufs(channels: &[&[f32]]) -> f64 {
    let z = block_powers(channels);
    // equation (5) over the blocks louder than `gate`
    let gated = |gate: f64| {
        let (sum, count) = z
            .iter()
            .filter(|&&zj| loudness(zj) > gate)
            .fold((0.0, 0usize), |(s, c), &zj| (s + zj, c + 1));
        loudness(sum / count.max(1) as f64)
    };
    let relative = gated(ABSOLUTE_GATE) + RELATIVE_GATE;
    gated(relative.max(ABSOLUTE_GATE))
}

/// The loudness of each gating block of `mono`, played at [`SAMPLE_RATE`] and
/// heard from both speakers: its momentary loudness, whose window
/// (<https://tech.ebu.ch/docs/tech/tech3341.pdf>, §2.2) the block is.
#[cfg(test)]
pub(crate) fn momentary_lufs(mono: &[f32]) -> Vec<f64> {
    let z = block_powers(&[mono, mono]);
    z.into_iter().map(loudness).collect()
}

/// The maximum of `mono`'s [`momentary_lufs`].
#[cfg(test)]
pub(crate) fn loudest_lufs(mono: &[f32]) -> f64 {
    (momentary_lufs(mono).into_iter()).fold(f64::NEG_INFINITY, f64::max)
}

/// Equation (2) of one block's power.
fn loudness(z: f64) -> f64 {
    OFFSET + 10.0 * z.log10()
}

/// The power of each gating block of `channels`, summed over them. A block
/// their end cuts short isn't used.
fn block_powers(channels: &[&[f32]]) -> Vec<f64> {
    assert!(
        channels.windows(2).all(|w| w[0].len() == w[1].len()),
        "channels of different lengths"
    );
    let sr = f64::from(SAMPLE_RATE);
    let block = (BLOCK_S * sr).round() as usize;
    let step = (BLOCK_S * (1.0 - OVERLAP) * sr).round() as usize;
    let mut z: Vec<f64> = Vec::new();
    for channel in channels {
        let mut y: Vec<f64> = channel.iter().map(|&v| f64::from(v)).collect();
        Cascade::new(k_filter(sr)).process(&mut y);
        let powers = y.windows(block).step_by(step);
        z.resize(powers.len(), 0.0);
        // equation (3)
        for (zj, yj) in z.iter_mut().zip(powers) {
            *zj += yj.iter().map(|v| v * v).sum::<f64>() / block as f64;
        }
    }
    z
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fold_is_the_mean_of_both_channels_and_a_centred_frame_exactly() {
        let centred = [[0.3f32, 0.3], [-0.71, -0.71], [1e-30, 1e-30]];
        let got = fold(&centred);
        assert!(
            got.iter()
                .zip(&centred)
                .all(|(g, [l, _])| g.to_bits() == l.to_bits())
        );
        assert_eq!(fold(&[[1.0, 0.0], [0.25, -0.75]]), [0.5, -0.25]);
    }

    /// What a full-scale 997 Hz sine reads, so a sine's amplitude sets its loudness.
    const FULL_SCALE_LKFS: f64 = -3.01;

    fn amplitude_for(lkfs: f64) -> f64 {
        gain_of_db(lkfs - FULL_SCALE_LKFS)
    }

    fn sine_997_hz(n: usize, amplitude: impl Fn(usize) -> f64) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(SAMPLE_RATE);
                (amplitude(i) * (std::f64::consts::TAU * 997.0 * t).sin()) as f32
            })
            .collect()
    }

    #[test]
    fn a_full_scale_997_hz_sine_reads_minus_3_01_lkfs() {
        let l = gated_lufs(&[&sine_997_hz(SAMPLE_RATE as usize * 10, |_| 1.0)]);
        assert!((l - FULL_SCALE_LKFS).abs() <= 0.005, "{l}");
    }

    #[test]
    fn two_channels_sum_their_power_as_the_standard_weighs_them() {
        let sine = sine_997_hz(SAMPLE_RATE as usize * 10, |_| 0.5);
        let silence = vec![0.0; sine.len()];
        let one = gated_lufs(&[&sine]);
        let both = gated_lufs(&[&sine, &sine]);
        // twice the power, so 3.01 dB; a silent channel adds none
        assert!(
            (both - one - 10.0 * 2f64.log10()).abs() < 1e-9,
            "{one} vs {both}"
        );
        let left = gated_lufs(&[&sine, &silence]);
        assert!((left - one).abs() < 1e-9, "{one} vs {left}");
    }

    #[test]
    fn a_frames_channels_are_its_left_and_right() {
        let [left, right] = channels(&[[0.5, -0.25], [1.0, 0.0]]);
        assert_eq!((left, right), (vec![0.5, 1.0], vec![-0.25, 0.0]));
    }

    #[test]
    fn at_48_khz_the_k_filter_is_the_standards_table() {
        // BS.1770-6 Tables 1 and 2, as [b0, b1, b2, a0, a1, a2]
        let tables = [
            [
                1.53512485958697,
                -2.69169618940638,
                1.19839281085285,
                1.0,
                -1.69065929318241,
                0.73248077421585,
            ],
            [1.0, -2.0, 1.0, 1.0, -1.99004745483398, 0.99007225036621],
        ];
        for (got, want) in k_filter(48_000.0).iter().zip(tables) {
            for (g, w) in got.iter().zip(want) {
                assert!((g / got[3] - w).abs() < 1e-12, "{got:?} vs {want:?}");
            }
        }
    }

    #[test]
    fn a_quiet_half_falls_under_the_relative_gate() {
        let n = SAMPLE_RATE as usize * 10;
        let l = gated_lufs(&[&sine_997_hz(n, |i| if i < n / 2 { 1.0 } else { 0.1 })]);
        // ungated, the half 20 dB down would pull it to about −6
        assert!((l - FULL_SCALE_LKFS).abs() < 0.5, "{l}");
    }

    #[test]
    fn blocks_under_the_absolute_gate_stay_out_of_the_relative_gate() {
        let s = SAMPLE_RATE as usize;
        let level = |i: usize| match i / s {
            0..4 => -20.0,
            4..8 => -38.0,
            _ => -80.0,
        };
        let l = gated_lufs(&[&sine_997_hz(40 * s, |i| amplitude_for(level(i)))]);
        // the −80 blocks would sink the relative gate under the −38 ones, which
        // would then pull the reading to about −23
        assert!((l - (-20.0)).abs() < 0.5, "{l}");
    }

    #[test]
    fn a_burst_as_long_as_a_block_reads_whole_from_any_step_to_the_last() {
        let step = SAMPLE_RATE as usize / 10;
        let (block, n) = (4 * step, 10 * step);
        for start in (0..=n - block).step_by(step) {
            let burst = start..start + block;
            let sine = sine_997_hz(n, |i| f64::from(u8::from(burst.contains(&i))));
            // from both speakers, so 3.01 dB over one
            let l = loudest_lufs(&sine);
            assert!(l.abs() < 0.05, "from {start}: {l}");
        }
    }

    #[test]
    fn what_ends_inside_a_block_is_not_read() {
        let steps = 100;
        let step = SAMPLE_RATE as usize / 10;
        // loud, and a frame short of one more whole block
        let loud = steps * step..(steps + 1) * step - 1;
        let sine = sine_997_hz(loud.end, |i| if loud.contains(&i) { 1.0 } else { 0.1 });
        assert_eq!(gated_lufs(&[&sine]), gated_lufs(&[&sine[..loud.start]]));
        assert_eq!(gated_lufs(&[&sine[..3 * step]]), f64::NEG_INFINITY);
    }
}
