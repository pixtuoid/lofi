//! The lanes' stereo width. A widened lane's mono sum is its mid, and its
//! side that sum through a decorrelator at the lane's width, `L = M + S`,
//! `R = M − S`: mid/side pseudo-stereo, as Orban's and Gerzon's networks
//! are ("Pseudo-stereo Techniques", Csound Journal 14,
//! <https://csoundjournal.com/issue14/PseudoStereo.html>). The fold
//! `(L + R) / 2` is the centred lane exactly, which their all-pass pairs
//! give up, so the judge's mono fold and every level read off it hold. An
//! all-pass side makes the pair power-complementary too, `|1 + wA|² + |1 −
//! wA|²` flat, where an amplitude-complementary pair alone, at its widest,
//! is "perceived as severely corrupted and colored" (Zotter & Frank, "Efficient Phantom
//! Source Widening", Archives of Acoustics 38(1), 2013, §2,
//! <https://acoustics.ippt.pan.pl/index.php/aa/article/download/4/pdf_1/10>).
//! Each song owns one widener, built empty, which rings out with its tails,
//! as its plate does, and whose side its shifter turns.

use super::allpass::Allpass;
use super::plate::INPUT_DIFFUSERS;
use crate::compose::Lane;
use crate::dsp::gain_of_db;

/// How far a melodic lane's side reads under its mid: the references'
/// piano and guitar stems' median, as the PR that set it measured them on
/// Logic Pro's stem split, their width as much in the 30 ms after an onset
/// as in the tail. Opinion: the pad and the lead, which the split gives no
/// stem of their own, play as wide.
const MELODIC_SIDE_DB: f64 = -6.85;

/// How far the drums' side reads under their mid: the median of six hiphop
/// references' whole kits, kick, snare, hats, cymbals, toms and the rest
/// summed, as the PR that set it measured them on Logic Pro's drum split.
/// Their kick alone reads narrower than their kit and their snare wider, so
/// one width for the lane plays our kick a little wide and our snare a
/// little narrow.
const KIT_SIDE_DB: f64 = -29.45;

/// How far the bass's side reads under its mid: the same six references'
/// bass stems' median.
const BASS_SIDE_DB: f64 = -39.72;

/// `lane`'s side as a gain on its mid, or `None` for the texture, whose room
/// plays a side of its own.
pub(crate) fn width(lane: Lane) -> Option<f64> {
    let db = match lane {
        Lane::Pad | Lane::Sparkle | Lane::Comp => MELODIC_SIDE_DB,
        Lane::Drums => KIT_SIDE_DB,
        Lane::Bass => BASS_SIDE_DB,
        Lane::Texture => return None,
    };
    Some(gain_of_db(db))
}

/// How long the side trails its mid, on average over frequency: the median
/// across Table 1's bands of the inter-channel delay its listeners heard as
/// wide as incoherent noise, past which a delay "will only contribute to
/// smearing, but not to perceived width" (Fagerström et al., "Perceptual
/// Decorrelator Based on Resonators", DAFx25, §3,
/// <https://dafx25.dii.univpm.it/wp-content/uploads/2025/09/DAFx25_paper_80.pdf>).
/// The plate's input diffusers at their own lengths average 30 ms, which
/// left the side's first 30 ms after an onset several dB under its tail.
const MEAN_DELAY_S: f64 = 0.0088;

/// The lattices' coefficient: "Optimum diffusion for the all-pass filter
/// lies somewhere in a region closer to |0.5| than to the extreme values"
/// (Dattorro, "Effect Design Part 1", §1.3.1), and their product is the share
/// of the mid the side plays at once, which leans the image toward one side.
const DIFFUSION: f64 = 0.5;

/// A song's decorrelator: the plate's four input diffusers, whose purpose
/// "is to decorrelate the incoming signal quickly" (Dattorro, §1.3.1),
/// shortened in proportion to [`MEAN_DELAY_S`], an all-pass's mean group
/// delay being its length.
#[derive(Debug)]
pub(crate) struct Widener {
    lattices: [Allpass; 4],
}

impl Widener {
    pub(crate) fn new(sr: u32) -> Self {
        let total: f64 = INPUT_DIFFUSERS.iter().sum();
        let frames = |len: f64| (len / total * MEAN_DELAY_S * f64::from(sr)).round() as usize;
        Self {
            lattices: INPUT_DIFFUSERS.map(|len| Allpass::new(frames(len), 0.0)),
        }
    }

    /// Adds the side of `spread`, the widened lanes' sum, each at its width,
    /// into `side`.
    pub(crate) fn process(&mut self, spread: &[f64], side: &mut [f64]) {
        for (s, &x) in side.iter_mut().zip(spread) {
            *s += (self.lattices.iter_mut()).fold(x, |x, lattice| lattice.step(x, DIFFUSION, 0.0));
        }
    }

    /// Whether every lattice holds only zeros, so silence in plays silence
    /// out.
    pub(crate) fn at_rest(&self) -> bool {
        self.lattices.iter().all(|lattice| lattice.line.at_rest())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{SAMPLE_RATE, fft, twiddles};
    use crate::dsp::{assert_chunk_invariant, burst_then_silence};

    /// The widener's side to a unit impulse, over `frames`.
    fn impulse_response(frames: usize) -> Vec<f64> {
        let mut impulse = vec![0.0; frames];
        impulse[0] = 1.0;
        let mut side = vec![0.0; frames];
        Widener::new(SAMPLE_RATE).process(&impulse, &mut side);
        side
    }

    #[test]
    fn the_side_keeps_its_mids_spectrum() {
        // so each widened lane's side reads under its mid by its width in
        // every band, and L and R's powers sum to the same in every band
        let n = 1 << 16;
        let (mut re, mut im) = (impulse_response(n), vec![0.0; n]);
        assert!(
            re[n / 2..].iter().all(|&x| x == 0.0),
            "the side still rings at the window's end, which colours its spectrum"
        );
        fft(&mut re, &mut im, &twiddles(n), false);
        let off = (0..=n / 2)
            .map(|k| (re[k].hypot(im[k]) - 1.0).abs())
            .fold(0.0, f64::max);
        assert!(off < 1e-9, "the side's gain strays {off} from its mid's");
    }

    #[test]
    fn the_widener_plays_the_same_however_it_is_chunked() {
        assert_chunk_invariant(
            1,
            || Widener::new(SAMPLE_RATE),
            |widener, buf| {
                let mut side = vec![0.0; buf.len()];
                widener.process(buf, &mut side);
                buf.copy_from_slice(&side);
            },
        );
    }

    #[test]
    fn the_widener_rests_once_its_lanes_fall_silent() {
        let mut widener = Widener::new(SAMPLE_RATE);
        let burst = burst_then_silence(0);
        let mut side = vec![0.0; burst.len()];
        widener.process(&burst, &mut side);
        assert!(
            !widener.at_rest(),
            "a widener that rests at once proves nothing"
        );
        let silence = vec![0.0; SAMPLE_RATE as usize];
        widener.process(&silence, &mut vec![0.0; silence.len()]);
        assert!(widener.at_rest(), "a second of silence left it ringing");
    }
}
