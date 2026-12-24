//! Building blocks for sound effects: filters, shaped noise, and measures of
//! a sound.
//!
//! Playing the music takes only [`SAMPLE_RATE`] from here. The rest is for a
//! program that makes sounds of its own beside it, as pixtuoid makes its
//! office's. The filters take a whole sound at once, never a stream, so make
//! a sound before it is due, not while it plays.
//!
//! Every buffer here is one channel: give a stereo sound one side at a time.
// dependency-free on purpose: a consumer's wasm ships this module, and an FFT
// crate is a download every visitor pays

pub(crate) mod biquad;
pub(crate) mod onepole;

/// Samples a second on each channel, in every buffer this crate makes or
/// measures.
pub const SAMPLE_RATE: u32 = 44_100;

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
pub(crate) fn flush(v: f64) -> f64 {
    if v.abs() < FLUSH_FLOOR { 0.0 } else { v }
}

/// `db` decibels as an amplitude gain.
pub(crate) fn gain_of_db(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// A noise burst, then `silence_secs` of zeros for a feedback state to decay
/// over.
#[cfg(test)]
pub(crate) fn burst_then_silence(silence_secs: u32) -> Vec<f64> {
    let mut rng = NoiseStream::new(7);
    let mut buf: Vec<f64> = (0..10_000).map(|_| f64::from(rng.norm())).collect();
    buf.resize(buf.len() + (silence_secs * SAMPLE_RATE) as usize, 0.0);
    buf
}

/// Panics unless a fresh `make()` driven by `process` gives bit-identical
/// output over one call and over chunkings from a sample at a time to more
/// than a lane chain's block, over a burst then `tail_secs` of silence.
#[cfg(test)]
pub(crate) fn assert_chunk_invariant<P>(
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

/// Goertzel's power at `hz`
/// (<https://en.wikipedia.org/wiki/Goertzel_algorithm#Power-spectrum_terms>).
#[cfg(test)]
pub(crate) fn power<T: Copy + Into<f64>>(buf: &[T], sr: u32, hz: f64) -> f64 {
    let c = 2.0 * (std::f64::consts::TAU * hz / f64::from(sr)).cos();
    let (s1, s2) = (buf.iter()).fold((0.0, 0.0), |(s1, s2), &x| (x.into() + c * s1 - s2, s1));
    s1 * s1 + s2 * s2 - c * s1 * s2
}

/// `buf` under a Hann window, whose side lobes fall from -31.5 dB at about
/// 18 dB an octave
/// (<https://ccrma.stanford.edu/~jos/sasp/Hann_Hanning_Raised_Cosine.html>):
/// a rectangular one's leak a loud partial or band into a quiet one.
#[cfg(test)]
pub(crate) fn hann<T: Copy + Into<f64>>(buf: &[T]) -> Vec<f64> {
    let step = std::f64::consts::TAU / buf.len() as f64;
    (buf.iter().enumerate())
        .map(|(i, &x)| x.into() * (0.5 - 0.5 * (step * i as f64).cos()))
        .collect()
}

/// ⌊2⁶⁴/φ⌋, φ the golden ratio: splitmix64's increment.
const GOLDEN_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX64_M1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX64_M2: u64 = 0x94d0_49bb_1331_11eb;

/// The splitmix64 finalizer.
pub(crate) fn splitmix64(z: u64) -> u64 {
    let z = (z ^ (z >> 30)).wrapping_mul(SPLITMIX64_M1);
    let z = (z ^ (z >> 27)).wrapping_mul(SPLITMIX64_M2);
    z ^ (z >> 31)
}

/// Draw `n` of the splitmix64 stream seeded at `seed`, counting from 1.
pub(crate) fn splitmix_draw(seed: u64, n: u64) -> u64 {
    splitmix64(seed.wrapping_add(n.wrapping_mul(GOLDEN_GAMMA)))
}

/// A splitmix64 draw as a uniform one in [0, 1).
pub(crate) fn unit_of(draw: u64) -> f32 {
    (draw >> 40) as f32 / (1u64 << 24) as f32
}

/// Random numbers from a seed: a sound made from the same seed comes out the
/// same every time.
///
/// It has no `Clone`: a clone would replay the same draws, and the order of
/// the draws is the sound.
#[derive(Debug)]
pub struct NoiseStream {
    seed: u64,
    counter: u64,
}

impl NoiseStream {
    /// A stream seeded at `seed`; equal seeds draw equal sequences.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self { seed, counter: 0 }
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.counter = self.counter.wrapping_add(1);
        splitmix_draw(self.seed, self.counter)
    }

    /// A stream seeded by this one's next draw, so what it draws moves no
    /// sibling fork's draws.
    pub(crate) fn fork(&mut self) -> Self {
        Self::new(self.next_u64())
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        unit_of(self.next_u64())
    }

    /// Approximately standard-normal (Irwin–Hall n=4, unit variance).
    pub fn norm(&mut self) -> f32 {
        (self.unit() + self.unit() + self.unit() + self.unit() - 2.0) * 1.732_051
    }
}

/// The gain that keeps [`NoiseStream::norm`]'s draws, one a sample, as loud in
/// each hertz at `sr` as at [`SAMPLE_RATE`], where every noise level was set:
/// white noise's power spectral density "is a constant"
/// (<https://ccrma.stanford.edu/~jos/sasp/White_Noise_I.html>), so a draw's
/// variance spreads evenly up to the rate's Nyquist.
pub(crate) fn white_noise_gain(sr: u32) -> f32 {
    (sr as f32 / SAMPLE_RATE as f32).sqrt()
}

/// The float an [`fft`] runs in: `f32` on the render path, `f64` where a tool
/// sums millions of bins.
pub(crate) trait Real:
    Copy
    + std::ops::Add<Output = Self>
    + std::ops::Sub<Output = Self>
    + std::ops::Mul<Output = Self>
    + std::ops::Neg<Output = Self>
{
    const ONE: Self;

    /// `x`, rounded to this float.
    fn of(x: f64) -> Self;
}

impl Real for f32 {
    const ONE: Self = 1.0;

    fn of(x: f64) -> Self {
        x as f32
    }
}

impl Real for f64 {
    const ONE: Self = 1.0;

    fn of(x: f64) -> Self {
        x
    }
}

/// `e^(−2πik/n)` for `k` in `0..n/2` as `(cos, sin)` rows, built per transform
/// pair and dropped: a kept table for the longest beds pins megabytes.
pub(crate) type Twiddles<T = f32> = Vec<(T, T)>;

/// [`Twiddles`] for `n`, in f64: a recurrence across a stage drifts by its
/// length.
pub(crate) fn twiddles<T: Real>(n: usize) -> Twiddles<T> {
    (0..n / 2)
        .map(|k| {
            let a = -2.0 * std::f64::consts::PI * k as f64 / n as f64;
            (T::of(a.cos()), T::of(a.sin()))
        })
        .collect()
}

/// In-place iterative radix-2 FFT (Cooley–Tukey), unscaled. `re`/`im` len
/// must be a power of two no longer than the table: `tw` is [`twiddles`] for
/// a power of two at least `re.len()`.
pub(crate) fn fft<T: Real>(re: &mut [T], im: &mut [T], tw: &[(T, T)], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n && 2 * tw.len() >= n);
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let sign = if inverse { -T::ONE } else { T::ONE };
    let mut len = 2;
    // Two radix-2 stages per pass where two remain (radix-2²): half the passes
    // over a buffer that outgrows the cache, and the second stage's odd
    // twiddles are the even ones turned a quarter.
    while 2 * len <= n {
        let h = len / 2;
        let (step1, step2) = (2 * tw.len() / len, tw.len() / len);
        for (re, im) in re
            .chunks_exact_mut(2 * len)
            .zip(im.chunks_exact_mut(2 * len))
        {
            for k in 0..h {
                let (w1r, w1i) = tw[k * step1];
                let (w2r, w2i) = tw[k * step2];
                let (w1i, w2i) = (sign * w1i, sign * w2i);
                let [i0, i1, i2, i3] = [k, k + h, k + 2 * h, k + 3 * h];
                let (t1r, t1i) = (re[i1] * w1r - im[i1] * w1i, re[i1] * w1i + im[i1] * w1r);
                let (t3r, t3i) = (re[i3] * w1r - im[i3] * w1i, re[i3] * w1i + im[i3] * w1r);
                let (y0r, y0i) = (re[i0] + t1r, im[i0] + t1i);
                let (y1r, y1i) = (re[i0] - t1r, im[i0] - t1i);
                let (y2r, y2i) = (re[i2] + t3r, im[i2] + t3i);
                let (y3r, y3i) = (re[i2] - t3r, im[i2] - t3i);
                let (u2r, u2i) = (y2r * w2r - y2i * w2i, y2r * w2i + y2i * w2r);
                // w2 · e^(∓iπ/2): the twiddle `h` further along the stage
                let (u3r, u3i) = {
                    let (ar, ai) = (y3r * w2r - y3i * w2i, y3r * w2i + y3i * w2r);
                    (sign * ai, -sign * ar)
                };
                (re[i0], im[i0]) = (y0r + u2r, y0i + u2i);
                (re[i2], im[i2]) = (y0r - u2r, y0i - u2i);
                (re[i1], im[i1]) = (y1r + u3r, y1i + u3i);
                (re[i3], im[i3]) = (y1r - u3r, y1i - u3i);
            }
        }
        len <<= 2;
    }
    if len <= n {
        let half = len / 2;
        let step = 2 * tw.len() / len;
        for (re, im) in re.chunks_exact_mut(len).zip(im.chunks_exact_mut(len)) {
            let (ur, vr) = re.split_at_mut(half);
            let (ui, vi) = im.split_at_mut(half);
            let w = tw.iter().step_by(step);
            for ((((ur, ui), vr), vi), &(wr, wi)) in ur.iter_mut().zip(ui).zip(vr).zip(vi).zip(w) {
                let wi = sign * wi;
                let (tr, ti) = (*vr * wr - *vi * wi, *vr * wi + *vi * wr);
                (*vr, *vi) = (*ur - tr, *ui - ti);
                (*ur, *ui) = (*ur + tr, *ui + ti);
            }
        }
    }
}

/// Bins `0..=n/2` of the spectrum of `buf` zero-padded to `n`, `tw` being
/// [`twiddles`]`(n)`, through one `n/2`-point complex FFT of its even and odd
/// samples (a real signal's spectrum is conjugate-symmetric, so the upper half
/// is redundant).
fn spectrum(buf: &[f32], tw: &[(f32, f32)]) -> (Vec<f32>, Vec<f32>) {
    let m = tw.len();
    let (mut zr, mut zi) = (vec![0.0f32; m], vec![0.0f32; m]);
    for (k, pair) in buf.chunks(2).enumerate() {
        zr[k] = pair[0];
        zi[k] = pair.get(1).copied().unwrap_or(0.0);
    }
    fft(&mut zr, &mut zi, tw, false);
    let (mut xr, mut xi) = (vec![0.0f32; m + 1], vec![0.0f32; m + 1]);
    for k in 0..=m {
        let (ar, ai) = (zr[k % m], zi[k % m]);
        let (br, bi) = (zr[(m - k) % m], -zi[(m - k) % m]);
        // the even samples' spectrum, and the odd samples'
        let (er, ei) = (f32::midpoint(ar, br), f32::midpoint(ai, bi));
        let (or, oi) = ((ai - bi) * 0.5, (br - ar) * 0.5);
        let (wr, wi) = tw.get(k).copied().unwrap_or((-1.0, 0.0));
        xr[k] = er + wr * or - wi * oi;
        xi[k] = ei + wr * oi + wi * or;
    }
    (xr, xi)
}

/// The `n`-sample real signal whose bins `0..=n/2` are `xr`/`xi`, `tw` being
/// [`twiddles`]`(n)`: [`spectrum`] inverted, scaled back to its input.
fn signal(xr: &[f32], xi: &[f32], tw: &[(f32, f32)]) -> Vec<f32> {
    let m = tw.len();
    let (mut zr, mut zi) = (vec![0.0f32; m], vec![0.0f32; m]);
    for k in 0..m {
        let (ar, ai) = (xr[k], xi[k]);
        let (br, bi) = (xr[m - k], -xi[m - k]);
        let (er, ei) = (f32::midpoint(ar, br), f32::midpoint(ai, bi));
        let (dr, di) = ((ar - br) * 0.5, (ai - bi) * 0.5);
        let (wr, wi) = tw[k];
        let (or, oi) = (dr * wr + di * wi, di * wr - dr * wi);
        (zr[k], zi[k]) = (er - oi, ei + or);
    }
    fft(&mut zr, &mut zi, tw, true);
    let scale = 1.0 / m as f32;
    zr.iter()
        .zip(&zi)
        .flat_map(|(&e, &o)| [e * scale, o * scale])
        .collect()
}

/// `buf`'s half spectrum at the next power of two, with the twiddles it was
/// taken with (half that length) for the [`signal`] back, and the bin width
/// at `sr`.
fn forward_spectrum(buf: &[f32], sr: u32) -> (Vec<f32>, Vec<f32>, Twiddles, f32) {
    let n = buf.len().next_power_of_two().max(2);
    let tw = twiddles(n);
    let (re, im) = spectrum(buf, &tw);
    (re, im, tw, sr as f32 / n as f32)
}

/// The frequency of FFT bin `k` in an `n`-point spectrum, bins above `n/2`
/// folded back to `n − k`. [`spectrum`]'s bins stop at `n/2`, so only
/// [`shaped_noise_loop`]'s gains reach past it, where the fold mirrors the
/// band under Nyquist for its smoothing to read.
fn bin_freq(k: usize, n: usize, hz_per_bin: f32) -> f32 {
    (if k <= n / 2 { k } else { n - k }) as f32 * hz_per_bin
}

/// `buf` with only its frequencies from `lo_hz` to `hi_hz` left, cut off
/// sharply at both.
///
/// Both ends are kept, where a [`Band`]'s `hi_hz` is outside it. The result is
/// as long as `buf`. A loop whose length is a power of two still loops without
/// a click; any other length is padded with silence to filter it, so its ends
/// may no longer meet.
///
/// # Panics
///
/// If `lo_hz` is over `hi_hz`, or either is NaN.
#[must_use]
pub fn bandpass(buf: &[f32], lo_hz: f32, hi_hz: f32) -> Vec<f32> {
    bandpass_at(buf, lo_hz, hi_hz, SAMPLE_RATE)
}

/// [`bandpass`] of a buffer sampled at `sr`.
pub(crate) fn bandpass_at(buf: &[f32], lo_hz: f32, hi_hz: f32, sr: u32) -> Vec<f32> {
    assert!(
        lo_hz <= hi_hz,
        "a band-pass keeps the band from lo_hz up to hi_hz"
    );
    shaped_at(buf, sr, |f| if f < lo_hz || f > hi_hz { 0.0 } else { 1.0 })
}

/// `buf` through the Butterworth band-pass of `order`, its magnitude at each
/// bin applied as [`shaped_at`] does: the low-pass prototype whose gain² is
/// `1 / (1 + (ω/ωc)^(2n))` (<https://en.wikipedia.org/wiki/Butterworth_filter>),
/// moved to the band by `ω/ωc → Q(ω/ω0 - ω0/ω)` with `Q = ω0/Δω`
/// (<https://en.wikipedia.org/wiki/Prototype_filter>). It centers on the
/// geometric mean of `lo_hz` and `hi_hz`, which are its -3 dB edges at every
/// order, and falls 6 dB an octave an order past them, where a brickwall
/// cuts.
pub(crate) fn soft_bandpass_at(
    buf: &[f32],
    lo_hz: f32,
    hi_hz: f32,
    order: u8,
    sr: u32,
) -> Vec<f32> {
    let center = (lo_hz * hi_hz).sqrt();
    let q = center / (hi_hz - lo_hz);
    shaped_at(buf, sr, |f| {
        let off = q * (f / center - center / f);
        (1.0 + off.powi(2 * i32::from(order))).sqrt().recip()
    })
}

/// `buf` with each bin of its spectrum scaled by `gain` at the bin's
/// frequency at `sr`: zero-phase, and padded as [`bandpass`] says. A bin
/// of zero gain is set to zero, not scaled, since a bin whose sum
/// overflowed, times zero, is NaN.
fn shaped_at(buf: &[f32], sr: u32, gain: impl Fn(f32) -> f32) -> Vec<f32> {
    let (mut re, mut im, tw, hz_per_bin) = forward_spectrum(buf, sr);
    let n = 2 * tw.len();
    for (k, (r, i)) in re.iter_mut().zip(&mut im).enumerate() {
        let g = gain(bin_freq(k, n, hz_per_bin));
        if g == 0.0 {
            (*r, *i) = (0.0, 0.0);
        } else {
            *r *= g;
            *i *= g;
        }
    }
    let mut out = signal(&re, &im, &tw);
    out.truncate(buf.len());
    out
}

/// `buf` with only its frequencies up to `cutoff_hz` left: a [`bandpass`] from
/// 0 Hz.
///
/// # Panics
///
/// If `cutoff_hz` is negative or NaN.
#[must_use]
pub fn lowpass(buf: &[f32], cutoff_hz: f32) -> Vec<f32> {
    bandpass(buf, 0.0, cutoff_hz)
}

/// One band of a spectral envelope, from `lo_hz` up to `hi_hz`, and its share
/// of the power, weighed against the other bands'.
///
/// In a [`shaped_noise_loop`], 0.2 and 0.1 play two thirds and one third of the
/// power. Shares that sum to 1 play about as [`band_energy_share`] measures
/// them, and that loop says how nearly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    lo_hz: f32,
    hi_hz: f32,
    share: f32,
}

impl Band {
    /// The band from `lo_hz` up to `hi_hz`, whose `share` of the power is
    /// weighed against the other bands'.
    ///
    /// # Panics
    ///
    /// If `lo_hz` is negative or not under `hi_hz`, or `share` is outside
    /// `[0, 1]`, NaN included; in a `const`, when it compiles.
    #[must_use]
    pub const fn new(lo_hz: f32, hi_hz: f32, share: f32) -> Self {
        assert!(
            0.0 <= lo_hz && lo_hz < hi_hz,
            "a band runs up from a frequency of at least 0"
        );
        assert!(
            0.0 <= share && share <= 1.0,
            "a band's share is from 0 to 1"
        );
        Self {
            lo_hz,
            hi_hz,
            share,
        }
    }

    /// Where the band starts, in Hz.
    #[must_use]
    pub const fn lo_hz(self) -> f32 {
        self.lo_hz
    }

    /// Where the band ends, in Hz, outside it.
    #[must_use]
    pub const fn hi_hz(self) -> f32 {
        self.hi_hz
    }

    /// The band's share of the power, weighed against the other bands'.
    #[must_use]
    pub const fn share(self) -> f32 {
        self.share
    }
}

/// The span a [`shaped_noise_loop`]'s envelope is smoothed over, so the stairs
/// between bands don't ring: the 201 bins pixtuoid's rain was ratified with,
/// at its loop of 2^19 samples, in Hz, so a loop of 8192 or more smooths as
/// much. One of 4096 smooths about twice as much, and a shorter one not at all.
const EDGE_SMOOTHING_HZ: f32 = 201.0 * SAMPLE_RATE as f32 / (1 << 19) as f32;

/// A loop of noise, `n_pow2` samples long, with its power spread over `bands`
/// by their shares.
///
/// It repeats without a click, and its loudest sample is at 1.0. The loop's
/// frequencies lie `SAMPLE_RATE / n_pow2` Hz apart, up to half of
/// `SAMPLE_RATE`, each as loud as the noise drew it. So a band only a few of
/// them wide can play well over its share or well under it, and one that none
/// falls in plays nothing. A loop left with no band to play is all zeros. Where
/// two bands overlap, the later one holds, and the earlier loses the share it
/// had there.
///
/// In a loop of 4096 samples or more the steps between bands are smoothed, which
/// takes power from a narrow band: one that no other touches needs to be about
/// 100 Hz wide to play nearly its whole share.
///
/// ```
/// use pixtuoid_lofi::dsp::{Band, NoiseStream, band_energy_share, shaped_noise_loop};
///
/// let bands = [Band::new(100.0, 1000.0, 0.7), Band::new(1000.0, 8000.0, 0.3)];
/// let wash = shaped_noise_loop(1 << 16, &bands, &mut NoiseStream::new(7));
/// for band in bands {
///     let share = band_energy_share(&wash, band.lo_hz(), band.hi_hz());
///     assert!((share - band.share()).abs() < 0.05);
/// }
/// ```
///
/// # Panics
///
/// If `n_pow2` is not a power of two of at least 2.
#[must_use]
pub fn shaped_noise_loop(n_pow2: usize, bands: &[Band], rng: &mut NoiseStream) -> Vec<f32> {
    assert!(
        n_pow2 >= 2 && n_pow2.is_power_of_two(),
        "a noise loop is a power-of-two block of at least 2 samples"
    );
    let noise: Vec<f32> = (0..n_pow2).map(|_| rng.norm()).collect();
    let tw = twiddles(n_pow2);
    let (mut re, mut im) = spectrum(&noise, &tw);
    let hz_per_bin = SAMPLE_RATE as f32 / n_pow2 as f32;
    // per-bin amplitude gain: sqrt(band power share / band bin count)
    let mut gain = vec![0.0f32; n_pow2];
    for band in bands {
        // the bins it has: none lies past half the rate, however far it reaches
        let hi_hz = band.hi_hz.min(SAMPLE_RATE as f32 / 2.0);
        let bins = ((hi_hz - band.lo_hz) / hz_per_bin).max(1.0);
        let g = (band.share / bins).sqrt();
        for (k, gk) in gain.iter_mut().enumerate() {
            let f = bin_freq(k, n_pow2, hz_per_bin);
            if f >= band.lo_hz && f < band.hi_hz {
                *gk = g;
            }
        }
    }
    let smoothed = moving_average(&gain, (EDGE_SMOOTHING_HZ / hz_per_bin).round() as usize);
    for ((r, i), s) in re.iter_mut().zip(&mut im).zip(&smoothed) {
        *r *= s;
        *i *= s;
    }
    let mut out = signal(&re, &im, &tw);
    let peak = out.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
    if peak > 0.0 {
        out.iter_mut().for_each(|v| *v /= peak);
    }
    out
}

/// `x` averaged over `window / 2` neighbours on each side, fewer at its ends.
fn moving_average(x: &[f32], window: usize) -> Vec<f32> {
    let half = window / 2;
    let n = x.len();
    let mut out = vec![0.0f32; n];
    let mut acc = 0.0f32;
    let mut count = 0usize;
    let mut lo = 0usize;
    let mut hi = 0usize; // exclusive
    for (i, o) in out.iter_mut().enumerate() {
        let want_lo = i.saturating_sub(half);
        let want_hi = (i + half + 1).min(n);
        while hi < want_hi {
            acc += x[hi];
            count += 1;
            hi += 1;
        }
        while lo < want_lo {
            acc -= x[lo];
            count -= 1;
            lo += 1;
        }
        *o = acc / count as f32;
    }
    out
}

/// How bright `buf` is, in Hz: the average of its frequencies, each weighted by
/// its power (the spectral centroid), or 0 for silence.
///
/// It reads the frequencies [`band_energy_share`] does.
#[must_use]
pub fn centroid_hz(buf: &[f32]) -> f32 {
    mean_by_power(buf, f64::from)
}

/// How much of `buf`'s power lies from `lo_hz` up to `hi_hz`, `hi_hz` outside
/// it: a fraction of the whole, or 0 for silence.
///
/// The whole is every frequency from 0 Hz to half of [`SAMPLE_RATE`], of `buf`
/// padded with silence to the next power of two.
#[must_use]
pub fn band_energy_share(buf: &[f32], lo_hz: f32, hi_hz: f32) -> f32 {
    mean_by_power(buf, |hz| f64::from(hz >= lo_hz && hz < hi_hz))
}

/// The average of `value` over `buf`'s frequencies, each weighted by its power,
/// or 0 for silence.
fn mean_by_power(buf: &[f32], value: impl Fn(f32) -> f64) -> f32 {
    let (re, im, tw, hz_per_bin) = forward_spectrum(buf, SAMPLE_RATE);
    let nyquist = tw.len();
    let (mut sum, mut total) = (0.0, 0.0);
    for k in 0..=nyquist {
        // each bin between the ends also stands for its negative frequency, of
        // the same power, which `spectrum` leaves out
        let stands_for = if k == 0 || k == nyquist { 1.0 } else { 2.0 };
        let power = stands_for * (f64::from(re[k]).powi(2) + f64::from(im[k]).powi(2));
        sum += value(k as f32 * hz_per_bin) * power;
        total += power;
    }
    if total == 0.0 {
        0.0
    } else {
        (sum / total) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bands pixtuoid's rain plays
    /// (crates/pixtuoid-scene/src/audio/foley.rs at a63f178).
    const RAIN: [Band; 9] = [
        Band::new(20.0, 60.0, 0.015),
        Band::new(60.0, 125.0, 0.035),
        Band::new(125.0, 250.0, 0.069),
        Band::new(250.0, 500.0, 0.143),
        Band::new(500.0, 1000.0, 0.244),
        Band::new(1000.0, 2000.0, 0.253),
        Band::new(2000.0, 4000.0, 0.102),
        Band::new(4000.0, 8000.0, 0.089),
        Band::new(8000.0, 16000.0, 0.04),
    ];

    #[test]
    #[should_panic(expected = "a noise loop is a power-of-two block of at least 2 samples")]
    fn a_one_sample_noise_loop_is_refused_at_the_guard() {
        let _ = shaped_noise_loop(1, &[Band::new(100.0, 200.0, 1.0)], &mut NoiseStream::new(1));
    }

    #[test]
    #[should_panic(expected = "a band runs up from a frequency of at least 0")]
    fn a_band_that_ends_where_it_starts_is_refused() {
        let _ = Band::new(200.0, 200.0, 0.5);
    }

    #[test]
    #[should_panic(expected = "a band's share is from 0 to 1")]
    fn a_band_s_share_in_percent_is_refused() {
        let _ = Band::new(100.0, 200.0, 25.0);
    }

    #[test]
    #[should_panic(expected = "a band-pass keeps the band from lo_hz up to hi_hz")]
    fn an_inverted_band_pass_is_refused() {
        let _ = bandpass(&[0.0; 64], 800.0, 300.0);
    }

    #[test]
    #[should_panic(expected = "a band-pass keeps the band from lo_hz up to hi_hz")]
    fn a_band_pass_from_nan_is_refused() {
        let _ = bandpass(&[0.0; 64], f32::NAN, 100.0);
    }

    #[test]
    #[should_panic(expected = "a band-pass keeps the band from lo_hz up to hi_hz")]
    fn a_negative_low_pass_is_refused() {
        let _ = lowpass(&[0.0; 64], -1.0);
    }

    #[test]
    #[should_panic(expected = "a band runs up from a frequency of at least 0")]
    fn a_band_from_under_0_hz_is_refused() {
        let _ = Band::new(-1.0, 100.0, 0.5);
    }

    #[test]
    #[should_panic(expected = "a band's share is from 0 to 1")]
    fn a_band_with_a_nan_share_is_refused() {
        let _ = Band::new(10.0, 100.0, f32::NAN);
    }

    #[test]
    #[should_panic(expected = "a band's share is from 0 to 1")]
    fn a_band_with_a_negative_share_is_refused() {
        let _ = Band::new(100.0, 200.0, -0.1);
    }

    /// The shares a loop of each length plays on average over seeds: one
    /// loop's share of a band of few bins is as random as their noise.
    #[test]
    fn shaped_noise_plays_its_envelope_on_average_at_every_loop_length() {
        const SEEDS: u64 = 32;
        // above the mean's spread across these seeds, and under the bias
        // smoothing in bins left at the shortest loop (opinion)
        const TOLERANCE: f32 = 0.02;
        for n in [1 << 12, 1 << 14, 1 << 16] {
            let loops: Vec<_> = (0..SEEDS)
                .map(|seed| shaped_noise_loop(n, &RAIN, &mut NoiseStream::new(seed)))
                .collect();
            for band in RAIN {
                let mean = loops
                    .iter()
                    .map(|buf| band_energy_share(buf, band.lo_hz(), band.hi_hz()))
                    .sum::<f32>()
                    / SEEDS as f32;
                assert!(
                    (mean - band.share()).abs() < TOLERANCE,
                    "{n} samples, {band:?}: {mean}"
                );
            }
        }
    }

    #[test]
    fn a_constant_s_power_is_all_at_0_hz() {
        let dc = [0.5; 1024];
        assert_eq!(band_energy_share(&dc, 0.0, 1.0), 1.0);
        assert_eq!(centroid_hz(&dc), 0.0);
    }

    #[test]
    fn fft_round_trips() {
        let mut rng = NoiseStream::new(1);
        let orig: Vec<f32> = (0..256).map(|_| rng.norm()).collect();
        let tw = twiddles(256);
        let (re, im) = spectrum(&orig, &tw);
        for (a, b) in orig.iter().zip(&signal(&re, &im, &tw)) {
            assert!((a - b).abs() < 1e-4, "{a} vs {b}");
        }
    }

    /// Every power of two, odd and even exponents alike (the radix-2² passes
    /// end on a lone radix-2 stage only for the odd ones), against the DFT's
    /// own sum.
    #[test]
    fn the_spectrum_is_the_direct_dft_at_every_length() {
        for n in (1..=10).map(|e| 1usize << e) {
            let mut rng = NoiseStream::new(n as u64);
            let x: Vec<f32> = (0..n).map(|_| rng.norm()).collect();
            let tw = twiddles(n);
            let (re, im) = spectrum(&x, &tw);
            for k in 0..=n / 2 {
                let (mut dr, mut di) = (0.0f64, 0.0f64);
                for (t, &v) in x.iter().enumerate() {
                    let a = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                    dr += f64::from(v) * a.cos();
                    di += f64::from(v) * a.sin();
                }
                let tol = 1e-3 * (n as f64).sqrt();
                assert!(
                    (f64::from(re[k]) - dr).abs() < tol && (f64::from(im[k]) - di).abs() < tol,
                    "n {n} bin {k}: ({}, {}) vs ({dr}, {di})",
                    re[k],
                    im[k]
                );
            }
            let back = signal(&re, &im, &tw);
            assert!(
                x.iter().zip(&back).all(|(a, b)| (a - b).abs() < 1e-4),
                "n {n} round trip"
            );
        }
    }

    #[test]
    fn bandpass_keeps_in_band_and_kills_out_of_band() {
        let t: Vec<f32> = (0..8192)
            .map(|i| (2.0 * std::f32::consts::PI * 500.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect();
        let kept = bandpass(&t, 300.0, 800.0);
        let killed = bandpass(&t, 2000.0, 4000.0);
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        assert!(rms(&kept) > 0.5, "in-band tone survives");
        assert!(rms(&killed) < 0.01, "out-of-band tone dies");
        // a bin's own frequency at 48 kHz, so none leaks into the band below,
        // which holds where that bin falls at `SAMPLE_RATE`
        let (sr, n) = (48_000, 8192);
        let hz = 85.0 * sr as f32 / n as f32;
        let t: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / sr as f32).sin())
            .collect();
        let kept = bandpass_at(&t, hz - 20.0, hz + 20.0, sr);
        let killed = bandpass_at(&t, hz - 200.0, hz - 20.0, sr);
        assert!(rms(&kept) > 0.5, "in-band tone survives at {sr}");
        assert!(rms(&killed) < 0.01, "out-of-band tone dies at {sr}");
        // each edge is kept, as `bandpass` says: the tone sits on its bin, so
        // an edge on it keeps it whole or drops it whole
        for (lo, hi) in [(hz - 20.0, hz), (hz, hz + 20.0)] {
            let edge = bandpass_at(&t, lo, hi, sr);
            assert!(
                rms(&edge) > 0.5,
                "a tone on the band's edge survives, {lo}-{hi} Hz"
            );
        }
    }

    /// A bin the band drops is gone, even one whose sum overflowed, which
    /// zero gain would turn to NaN: this buffer overflows its DC and its
    /// Nyquist bins alone, both out of the band.
    #[test]
    fn a_band_pass_drops_a_bin_that_overflowed() {
        let out = bandpass(&[0.45 * f32::MAX; 4], 1_000.0, 20_000.0);
        assert!(out.iter().all(|v| v.is_finite()), "{out:?}");
    }

    #[test]
    fn a_soft_band_pass_halves_its_edges_and_falls_6_db_an_octave_an_order() {
        // each tone sits on a bin of the block, a whole number of cycles in
        // it, so it passes at the band's gain at its own frequency alone
        let n: usize = 1 << 16;
        let power = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
        for sr in [SAMPLE_RATE, 48_000] {
            let bin = |k: usize| k as f32 * sr as f32 / n as f32;
            let (lo, hi) = (bin(512), bin(2048));
            for order in [1, 2, 4, 8] {
                let gain = |k: usize| {
                    let tone: Vec<f32> = (0..n)
                        .map(|i| (std::f32::consts::TAU * ((k * i) % n) as f32 / n as f32).sin())
                        .collect();
                    power(&soft_bandpass_at(&tone, lo, hi, order, sr)) / power(&tone)
                };
                for (k, want) in [(1024, 1.0), (512, 0.5), (2048, 0.5)] {
                    let got = gain(k);
                    assert!(
                        (got - want).abs() < 1e-3,
                        "order {order}, {} Hz at {sr}: {got} of its power, not {want}",
                        bin(k)
                    );
                }
                // the octave from 2 to 4 times the band's top, which order 8
                // still holds over f32's rounding: there the fall is within a
                // tenth of its asymptote's
                let fall_db = 10.0 * (gain(8_192) / gain(4_096)).log10();
                let want_db = -6.0 * f32::from(order);
                assert!(
                    (fall_db - want_db).abs() < 0.1 * want_db.abs(),
                    "order {order} at {sr}: {fall_db} dB an octave, not {want_db}"
                );
            }
        }
    }

    /// [`moving_average`]'s mean, inside the buffer and over the shorter span
    /// at its ends.
    #[test]
    fn a_moving_average_is_the_mean_of_its_span() {
        let x = [0.0, 0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 0.0, 0.0];
        let want = [0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0];
        assert_eq!(moving_average(&x, 4), want);
        let x = [4.0, 0.0, 0.0, 0.0, 2.0];
        let want = [4.0 / 3.0, 1.0, 6.0 / 5.0, 0.5, 2.0 / 3.0];
        assert_eq!(moving_average(&x, 4), want);
    }

    /// The gain [`shaped_noise_loop`] gave each bin up to Nyquist, over the
    /// loudest's: the loop's spectrum over its noise's, both drawn from one
    /// seed, since the loop draws its noise first.
    fn envelope(n: usize, bands: &[Band]) -> Vec<f32> {
        let tw = twiddles(n);
        let mut rng = NoiseStream::new(7);
        let noise: Vec<f32> = (0..n).map(|_| rng.norm()).collect();
        let (nr, ni) = spectrum(&noise, &tw);
        let shaped = shaped_noise_loop(n, bands, &mut NoiseStream::new(7));
        let (lr, li) = spectrum(&shaped, &tw);
        let gains: Vec<f32> = (0..nr.len())
            .map(|k| lr[k].hypot(li[k]) / nr[k].hypot(ni[k]))
            .collect();
        let top = gains.iter().fold(0.0f32, |a, &g| a.max(g));
        gains.iter().map(|g| g / top).collect()
    }

    /// A band up to Nyquist keeps its level there: the smoothing reads the
    /// gains past Nyquist, which [`bin_freq`]'s fold mirrors from the band,
    /// not silence.
    #[test]
    fn a_band_up_to_nyquist_holds_its_level_there() {
        let n = 1 << 16;
        let nyquist = SAMPLE_RATE as f32 / 2.0;
        let gains = envelope(n, &[Band::new(8_000.0, nyquist, 1.0)]);
        let hz_per_bin = SAMPLE_RATE as f32 / n as f32;
        let near = ((nyquist - EDGE_SMOOTHING_HZ / 2.0) / hz_per_bin).ceil() as usize;
        for (k, &gain) in gains.iter().enumerate().skip(near) {
            assert!(
                gain > 0.9,
                "bin {k}, at or under Nyquist, at {gain} of the band's gain"
            );
        }
    }

    /// A band's top edge is outside it, as [`Band::hi_hz`] says: at a loop
    /// whose bins are wider than [`EDGE_SMOOTHING_HZ`], which so smooths
    /// nothing, a band up to Nyquist leaves Nyquist's own bin silent.
    #[test]
    fn a_bands_top_edge_is_outside_it() {
        let n = 1024;
        let nyquist = SAMPLE_RATE as f32 / 2.0;
        let gains = envelope(n, &[Band::new(8_000.0, nyquist, 1.0)]);
        assert!(gains[n / 2 - 1] > 0.99, "the bin under the edge plays");
        assert!(
            gains[n / 2] < 1e-3,
            "Nyquist's bin plays at {}",
            gains[n / 2]
        );
    }

    /// Each band's share spreads over its bins, as [`shaped_noise_loop`]'s
    /// per-bin gain says, and a band narrower than a bin puts its whole share
    /// on the one bin it holds.
    #[test]
    fn a_bands_share_spreads_over_its_bins_and_at_least_one() {
        let n = 1024;
        let hz_per_bin = SAMPLE_RATE as f32 / n as f32;
        let at = 24;
        let narrow = Band::new(at as f32 * hz_per_bin, at as f32 * hz_per_bin + 1.0, 0.5);
        let wide = Band::new(5_000.0, 15_000.0, 0.5);
        let gains = envelope(n, &[narrow, wide]);
        let mid = (f32::midpoint(wide.lo_hz(), wide.hi_hz()) / hz_per_bin) as usize;
        let ratio = (gains[at] / gains[mid]).powi(2);
        let want = (wide.hi_hz() - wide.lo_hz()) / hz_per_bin;
        assert!(
            (ratio / want - 1.0).abs() < 1e-3,
            "the narrow band's bin carries {ratio} of a wide band's bin's power, not {want}"
        );
    }

    #[test]
    fn silence_stays_silence_however_short_and_reads_0() {
        for silence in [&[][..], &[0.0], &[0.0; 100]] {
            assert_eq!(bandpass(silence, 100.0, 1000.0), silence);
            assert_eq!(centroid_hz(silence), 0.0, "{silence:?}");
            assert_eq!(band_energy_share(silence, 0.0, 1000.0), 0.0, "{silence:?}");
        }
    }

    #[test]
    fn a_band_may_start_at_0_hz_and_a_band_pass_keep_one_frequency() {
        let offset = [0.25; 64];
        assert_eq!(lowpass(&offset, 0.0), offset);
        let rumble = Band::new(0.0, 100.0, 1.0);
        let wash = shaped_noise_loop(1 << 12, &[rumble], &mut NoiseStream::new(7));
        assert!(band_energy_share(&wash, 0.0, 200.0) > 0.9);
    }

    #[test]
    fn a_loop_whose_bands_hold_none_of_its_frequencies_is_silent() {
        let between = Band::new(100.0, 100.5, 1.0);
        for bands in [&[][..], &[between]] {
            let wash = shaped_noise_loop(1 << 10, bands, &mut NoiseStream::new(7));
            assert_eq!(wash, [0.0; 1 << 10], "{bands:?}");
        }
    }

    #[test]
    fn shares_weigh_bands_against_each_other_and_the_later_of_two_holds() {
        let play = |bands: &[Band]| shaped_noise_loop(1 << 12, bands, &mut NoiseStream::new(7));
        let of = |low_share, high_share| {
            [
                Band::new(500.0, 2000.0, low_share),
                Band::new(2000.0, 8000.0, high_share),
            ]
        };
        // powers of four, whose square root scales a gain exactly, down to a loop
        // so quiet before its peak is set to 1.0 that a floor under the peak shows
        for scale in [0.25, 0.5f32.powi(80)] {
            assert_eq!(play(&of(scale, scale / 2.0)), play(&of(1.0, 0.5)));
        }
        let low_share = band_energy_share(&play(&of(0.2, 0.1)), 500.0, 2000.0);
        assert!((low_share - 2.0 / 3.0).abs() < 0.05, "{low_share}");
        let [low, high] = of(0.5, 0.5);
        // louder at each of its frequencies than either band after it
        let under = Band::new(1000.0, 3000.0, 1.0);
        assert_eq!(play(&[under, low, high]), play(&[low, high]));
    }

    #[test]
    fn a_band_that_reaches_past_the_loops_highest_frequency_plays_its_whole_share() {
        let nyquist = SAMPLE_RATE as f32 / 2.0;
        for hi_hz in [nyquist, 2.0 * nyquist, f32::INFINITY] {
            let bands = [Band::new(100.0, 8000.0, 0.5), Band::new(8000.0, hi_hz, 0.5)];
            let wash = shaped_noise_loop(1 << 12, &bands, &mut NoiseStream::new(7));
            let share = band_energy_share(&wash, 8000.0, hi_hz);
            assert!((share - 0.5).abs() < 0.05, "{share} up to {hi_hz} Hz");
        }
    }

    /// An offset, a tone and an alternation at Nyquist, of known powers.
    #[test]
    fn the_measures_weigh_both_ends_of_the_spectrum_like_the_rest_however_quiet() {
        const N: usize = 64;
        let nyquist = SAMPLE_RATE as f32 / 2.0;
        let tone_hz = 8.0 * SAMPLE_RATE as f32 / N as f32;
        for level in [1.0, 1e-9, 1e-25] {
            let buf: Vec<f32> = (0..N)
                .map(|i| {
                    let tone = (std::f32::consts::TAU * 8.0 * i as f32 / N as f32).sin();
                    let alternation = if i % 2 == 0 { 0.5 } else { -0.5 };
                    level * (0.5 + tone + alternation)
                })
                .collect();
            let shares = [(0.0, 1.0), (1.0, nyquist), (nyquist, 2.0 * nyquist)]
                .map(|(lo, hi)| band_energy_share(&buf, lo, hi));
            for (got, want) in shares.into_iter().zip([0.25, 0.5, 0.25]) {
                assert!((got - want).abs() < 1e-4, "{shares:?} at {level}");
            }
            let (got, want) = (centroid_hz(&buf), 0.5 * tone_hz + 0.25 * nyquist);
            assert!(
                (got / want - 1.0).abs() < 1e-4,
                "{got} Hz at {level}, not {want}"
            );
        }
    }

    /// The octave edges a fingerprint reads power shares between, in Hz.
    const OCTAVE_EDGES_HZ: [f32; 10] = [
        0.0,
        125.0,
        250.0,
        500.0,
        1000.0,
        2000.0,
        4000.0,
        8000.0,
        16000.0,
        SAMPLE_RATE as f32 / 2.0,
    ];

    /// `buf`'s fingerprint: its RMS in dB, its peak, its centroid and its
    /// power's share in each octave.
    fn fingerprint(buf: &[f32]) -> Vec<f32> {
        let power = buf.iter().map(|&v| f64::from(v * v)).sum::<f64>() / buf.len() as f64;
        let peak = buf.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        let shares = (OCTAVE_EDGES_HZ.windows(2)).map(|w| band_energy_share(buf, w[0], w[1]));
        [(10.0 * power.log10()) as f32, peak, centroid_hz(buf)]
            .into_iter()
            .chain(shares)
            .collect()
    }

    #[test]
    fn the_public_filters_keep_their_fingerprints() {
        // over a platform's last-bit `sin`, and under any change pixtuoid's
        // foley, tuned on these outputs, could hear (opinion)
        const TOLERANCE: f32 = 1e-4;
        // a keystroke's length, not a power of two, so the padding shows
        let mut rng = NoiseStream::new(11);
        let noise: Vec<f32> = (0..2646).map(|_| rng.norm()).collect();
        // at the length pixtuoid's rain loops at
        let mut drops = NoiseStream::new(5);
        let wash = shaped_noise_loop(1 << 19, &RAIN, &mut drops);
        // RMS, peak and centroid, then a share per octave
        type Fingerprint = [f32; 3 + OCTAVE_EDGES_HZ.len() - 1];
        let cases: [(&str, Vec<f32>, usize, Fingerprint); 3] = [
            (
                "bandpass",
                bandpass(&noise, 900.0, 3000.0),
                noise.len(),
                [
                    -10.244952,
                    1.0600876,
                    1877.1096,
                    0.00017438791,
                    0.00019315863,
                    0.00044841648,
                    0.061360233,
                    0.49539474,
                    0.44221815,
                    0.0001449379,
                    4.7950787e-5,
                    1.8008672e-5,
                ],
            ),
            (
                "lowpass",
                lowpass(&noise, 4000.0),
                noise.len(),
                [
                    -7.590567,
                    1.2667441,
                    1843.8379,
                    0.028528094,
                    0.046783768,
                    0.057282757,
                    0.15392494,
                    0.27082458,
                    0.4414416,
                    0.0012055231,
                    8.196513e-6,
                    5.2780734e-7,
                ],
            ),
            (
                "shaped_noise_loop",
                wash,
                1 << 19,
                [
                    -13.252275,
                    1.0,
                    1975.7383,
                    0.050717503,
                    0.06665233,
                    0.14755078,
                    0.24297257,
                    0.2585963,
                    0.10297062,
                    0.09013539,
                    0.04040117,
                    3.3380925e-6,
                ],
            ),
        ];
        let mut off = Vec::new();
        for (name, buf, len, want) in cases {
            let got = fingerprint(&buf);
            let strays = (got.iter().zip(want)).any(|(g, w)| (g - w).abs() > TOLERANCE * w.abs());
            if buf.len() != len || strays {
                off.push(format!("{name}: {} samples, {got:?}", buf.len()));
            }
        }
        // the draws it took, which every later draw of pixtuoid's stream follows
        let next = drops.unit();
        if next != 0.172_583_52 {
            off.push(format!("shaped_noise_loop's stream draws {next} next"));
        }
        assert!(off.is_empty(), "off their fingerprints: {off:#?}");
    }
}
