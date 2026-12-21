//! A song's side, frequency-shifted against its mid. A time-invariant side
//! plays each frequency at a fixed phase on its mid, so a song held in one
//! key, its partials on the same few frequencies all through, leans the
//! bands they sit in toward one channel for the whole take: the widener's
//! side and the plate's alone each leaned some past every reference's lean,
//! as the PR that added this measured. Shifted by [`SHIFT_HZ`], each
//! partial's phase on its mid turns full circle once a turn, so its lean
//! averages to none over whole turns whatever its frequency, and its width
//! on every frame stays: a time-varying decorrelation, as Kendall's dynamic
//! all-pass filters are, with "a constantly varying phase response"
//! (Cabrera, "Pseudo-stereo Techniques", Csound Journal 14,
//! <https://csoundjournal.com/issue14/PseudoStereo.html>), though it turns
//! every partial alike where theirs wander at random.
//! Each song owns one shifter, built empty, which rings out with its tails,
//! as its plate does.

use std::f64::consts::TAU;

use crate::dsp::flush;

/// How fast the side turns against its mid. Opinion: slow enough that a
/// held partial is heard to drift across the image, not as a tremolo, a turn
/// spanning about three bars; fast enough that a two-minute take turns it
/// twelve times.
const SHIFT_HZ: f64 = 0.1;

/// Niemitalo's pair of all-pass chains "whose phase difference is
/// approximately 90 degrees", "90 (+- 0.7) degrees" ("Hilbert transform",
/// <https://yehar.com/blog/hilbert>): each section's `a`, the first chain
/// played a frame late. The pair holds that from 20 Hz up at 44.1 kHz, from
/// 44 Hz at 96 kHz; below, the side's power swells and dips twice a turn,
/// and its lean still averages to none.
const PAIR: [[f64; 4]; 2] = [
    [0.6923878, 0.9360654322959, 0.9882295226860, 0.9987488452737],
    [
        0.4021921162426,
        0.8561710882420,
        0.9722909545651,
        0.9952884791278,
    ],
];

/// One of the pair's sections, `(a² − z⁻²) / (1 − a² z⁻²)`, as its
/// one-multiplication recurrence `y = a²(x + y[n−2]) − x[n−2]`.
#[derive(Debug, Clone, Copy)]
struct Section {
    a2: f64,
    /// The last two inputs and outputs, newest first.
    x: [f64; 2],
    y: [f64; 2],
}

impl Section {
    fn new(a: f64) -> Self {
        Self {
            a2: a * a,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn step(&mut self, x: f64) -> f64 {
        let y = flush(self.a2 * (x + self.y[1]) - self.x[1]);
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }

    fn at_rest(&self) -> bool {
        self.x.iter().chain(&self.y).all(|&v| v == 0.0)
    }
}

/// A song's side shifter: its side through [`PAIR`] is an analytic signal,
/// the second chain its real part and the first its imaginary, as Niemitalo's
/// Equation 4 pairs them; that signal turned by [`SHIFT_HZ`], its real part
/// taken, is the side shifted up.
#[derive(Debug)]
pub(crate) struct Shifter {
    pair: [[Section; 4]; 2],
    /// The first chain's last output, which it plays a frame late.
    late: f64,
    sr: u32,
    /// Frames played: the turn's clock, which starts with the song.
    frame: u64,
}

impl Shifter {
    pub(crate) fn new(sr: u32) -> Self {
        Self {
            pair: PAIR.map(|chain| chain.map(Section::new)),
            late: 0.0,
            sr,
            frame: 0,
        }
    }

    /// `side`, shifted in place.
    pub(crate) fn process(&mut self, side: &mut [f64]) {
        for x in side {
            let input = *x;
            let [imag, real] = (self.pair.each_mut())
                .map(|chain| chain.iter_mut().fold(input, |x, section| section.step(x)));
            let imag = std::mem::replace(&mut self.late, imag);
            let (sin, cos) =
                (TAU * (SHIFT_HZ * self.frame as f64 / f64::from(self.sr)).fract()).sin_cos();
            *x = real * cos - imag * sin;
            self.frame += 1;
        }
    }

    /// Whether every section holds only zeros, so silence in plays silence
    /// out.
    pub(crate) fn at_rest(&self) -> bool {
        self.late == 0.0 && self.pair.iter().flatten().all(Section::at_rest)
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    use super::*;
    use crate::dsp::SAMPLE_RATE;
    use crate::dsp::{assert_chunk_invariant, burst_then_silence};

    /// The frames one turn takes.
    fn turn_len() -> usize {
        (f64::from(SAMPLE_RATE) / SHIFT_HZ).round() as usize
    }

    /// `hz` at `phase`, on frame `k`.
    fn tone(hz: f64, phase: f64, k: usize) -> f64 {
        (TAU * hz * k as f64 / f64::from(SAMPLE_RATE) + phase).sin()
    }

    #[test]
    fn a_held_tones_side_leans_neither_channel_over_a_turn() {
        // a time-invariant side plays a tone at one phase on its mid, which at
        // 0 leans it a full 9.5 dB left at this width
        let (width, hz, n) = (0.5, 440.0, turn_len());
        for phase in [0.0, FRAC_PI_2, PI] {
            let mut side: Vec<f64> = (0..n).map(|k| width * tone(hz, phase, k)).collect();
            Shifter::new(SAMPLE_RATE).process(&mut side);
            let (left, right) = (side.iter().enumerate()).fold((0.0, 0.0), |(l, r), (k, s)| {
                let mid = tone(hz, 0.0, k);
                (l + (mid + s).powi(2), r + (mid - s).powi(2))
            });
            let lean = 10.0 * (left / right).log10();
            assert!(
                lean.abs() < 0.05,
                "a side at phase {phase:.2} leans the tone {lean:.3} dB over a turn"
            );
        }
    }

    #[test]
    fn the_side_keeps_its_width_as_it_turns() {
        // off the pair's 90°, the turned side swells and dips twice a turn
        let window = SAMPLE_RATE as usize / 2;
        for hz in [50.0, 1000.0, 15_000.0] {
            let mut side: Vec<f64> = (0..turn_len() / 2).map(|k| tone(hz, 0.0, k)).collect();
            Shifter::new(SAMPLE_RATE).process(&mut side);
            // past the pair's settling, each half second a whole number of
            // the tone's periods, so its power is the tone's half
            for got in side[window..].chunks_exact(window) {
                let power = got.iter().map(|x| x * x).sum::<f64>() / window as f64;
                let db = 10.0 * (power / 0.5).log10();
                assert!(
                    db.abs() < 0.1,
                    "{hz} Hz: a half second plays {db:.3} dB off"
                );
            }
        }
    }

    #[test]
    fn the_shifter_plays_the_same_however_it_is_chunked() {
        assert_chunk_invariant(1, || Shifter::new(SAMPLE_RATE), Shifter::process);
    }

    #[test]
    fn the_shifter_rests_once_its_side_falls_silent() {
        let mut shifter = Shifter::new(SAMPLE_RATE);
        shifter.process(&mut burst_then_silence(0));
        assert!(
            !shifter.at_rest(),
            "a shifter that rests at once proves nothing"
        );
        shifter.process(&mut vec![0.0; SAMPLE_RATE as usize]);
        assert!(shifter.at_rest(), "a second of silence left it ringing");
    }
}
