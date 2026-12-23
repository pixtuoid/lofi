//! The lanes' stereo width. A widened lane's mono sum is its mid, and its
//! side that sum through a decorrelator at the lane's width, the kit's wider
//! the higher it sounds, `L = M + S`, `R = M − S`: mid/side pseudo-stereo, as
//! Orban's and Gerzon's networks are ("Pseudo-stereo Techniques", Csound
//! Journal 14, <https://csoundjournal.com/issue14/PseudoStereo.html>). The
//! fold `(L + R) / 2` is the centred lane exactly, which their all-pass pairs
//! give up, so the judge's mono fold and every level read off it hold. An
//! all-pass side at one width makes the pair power-complementary too,
//! `|1 + wA|² + |1 − wA|²` flat, where an amplitude-complementary pair alone,
//! at its widest,
//! is "perceived as severely corrupted and colored" (Zotter & Frank, "Efficient Phantom
//! Source Widening", Archives of Acoustics 38(1), 2013, §2,
//! <https://acoustics.ippt.pan.pl/index.php/aa/article/download/4/pdf_1/10>).
//! Each song owns one widener, built empty, which rings out with its tails,
//! as its plate does, and whose side its shifter turns.

use super::allpass::Allpass;
use super::plate::INPUT_DIFFUSERS;
use crate::compose::Lane;
use crate::dsp::gain_of_db;
use crate::dsp::onepole::OnePole;

/// How far a melodic lane's side reads under its mid: the references'
/// piano and guitar stems' median, as the PR that set it measured them on
/// Logic Pro's stem split, their width as much in the 30 ms after an onset
/// as in the tail. Opinion: the pad and the lead, which the split gives no
/// stem of their own, play as wide.
const MELODIC_SIDE_DB: f64 = -6.85;

/// The kit's side is its mid through a one-pole high-pass at `KIT_SIDE_HZ`,
/// at this gain, which leaves it 42 dB under its mid at 63 Hz and 7 at 12 kHz:
/// fitted together to the medians, octave by octave, of the hiphop and sleep
/// playlists' drum stems (LOFI-BIBLE.md §4, Stereo), narrow at the low end and
/// wide at the top. One filter for the whole kit, since it plays through one
/// tape.
const KIT_SIDE_DB: f64 = -3.7;
const KIT_SIDE_HZ: f32 = 4000.0;

/// How far the bass's side reads under its mid: the median of six hiphop
/// references' bass stems, as the PR that set it measured them on Logic Pro's
/// stem split.
const BASS_SIDE_DB: f64 = -39.72;

/// `lane`'s side as a gain on its mid, the kit's on its mid high-passed, or
/// `None` for the crackle, which plays centred.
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

/// A song's widener: the high-pass its kit's side plays through, and its
/// decorrelator, the plate's four input diffusers, whose purpose
/// "is to decorrelate the incoming signal quickly" (Dattorro, §1.3.1),
/// shortened in proportion to [`MEAN_DELAY_S`], an all-pass's mean group
/// delay being its length.
#[derive(Debug)]
pub(crate) struct Widener {
    kit: OnePole,
    lattices: [Allpass; 4],
}

impl Widener {
    pub(crate) fn new(sr: u32) -> Self {
        let total: f64 = INPUT_DIFFUSERS.iter().sum();
        let frames = |len: f64| (len / total * MEAN_DELAY_S * f64::from(sr)).round() as usize;
        Self {
            kit: OnePole::new(KIT_SIDE_HZ, sr),
            lattices: INPUT_DIFFUSERS.map(|len| Allpass::new(frames(len), 0.0)),
        }
    }

    /// Adds `lane`'s frames `buf` at its width into `spread`, the widened
    /// lanes' sum.
    pub(crate) fn spread(&mut self, lane: Lane, buf: &[f64], spread: &mut [f64]) {
        let Some(width) = width(lane) else { return };
        for (s, &x) in spread.iter_mut().zip(buf) {
            let x = match lane {
                Lane::Drums => self.kit.highpass(x),
                _ => x,
            };
            *s += width * x;
        }
    }

    /// Adds the side of `spread`, the widened lanes' sum, each at its width,
    /// into `side`.
    pub(crate) fn process(&mut self, spread: &[f64], side: &mut [f64]) {
        for (s, &x) in side.iter_mut().zip(spread) {
            *s += (self.lattices.iter_mut()).fold(x, |x, lattice| lattice.step(x, DIFFUSION, 0.0));
        }
    }

    /// Whether its filter and every lattice hold only zeros, so silence in
    /// plays silence out.
    pub(crate) fn at_rest(&self) -> bool {
        self.kit.at_rest() && self.lattices.iter().all(|lattice| lattice.line.at_rest())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{SAMPLE_RATE, fft, power, twiddles};
    use crate::dsp::{assert_chunk_invariant, burst_then_silence};

    /// The widener's side to a unit impulse, over `frames`.
    fn impulse_response(frames: usize) -> Vec<f64> {
        let mut impulse = vec![0.0; frames];
        impulse[0] = 1.0;
        let mut side = vec![0.0; frames];
        Widener::new(SAMPLE_RATE).process(&impulse, &mut side);
        side
    }

    /// `widener`'s side of the kit's next frames, `kit`.
    fn kit_side(widener: &mut Widener, kit: &[f64]) -> Vec<f64> {
        let (mut spread, mut side) = (vec![0.0; kit.len()], vec![0.0; kit.len()]);
        widener.spread(Lane::Drums, kit, &mut spread);
        widener.process(&spread, &mut side);
        side
    }

    #[test]
    fn the_decorrelator_keeps_its_inputs_spectrum() {
        // so a lane at one width keeps L and R's summed power flat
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
        assert!(off < 1e-9, "the decorrelator's gain strays {off} from 1");
    }

    /// Every lane but the kit spreads its mid whole, at its width, and the
    /// crackle none of it.
    #[test]
    fn every_lane_but_the_kit_spreads_its_mid_at_its_width() {
        let mid = [1.0, -0.5, 0.25];
        for lane in Lane::ALL.into_iter().filter(|lane| *lane != Lane::Drums) {
            let mut spread = [0.0; 3];
            Widener::new(SAMPLE_RATE).spread(lane, &mid, &mut spread);
            let width = width(lane).unwrap_or(0.0);
            assert_eq!(spread, mid.map(|x| width * x), "{lane:?}");
        }
    }

    /// The kit is as wide in every octave as the playlists' tracks' are, by
    /// the quartiles the PR that set its side measured in each.
    #[test]
    fn the_kit_is_as_wide_as_the_tracks_kits_in_every_octave() {
        const QUARTILES_DB: [(f64, f64, f64); 9] = [
            (63.0, -44.2, -34.8),
            (125.0, -43.5, -33.1),
            (250.0, -34.8, -24.0),
            (500.0, -26.6, -16.0),
            (1000.0, -23.2, -11.8),
            (2000.0, -19.7, -9.5),
            (4000.0, -14.6, -6.2),
            (8000.0, -11.4, -3.9),
            (12_000.0, -9.8, -2.7),
        ];
        // a second rate, so a side that reads `SAMPLE_RATE` misses it
        for sr in [SAMPLE_RATE, 96_000] {
            let mut click = vec![0.0; sr as usize];
            click[0] = 1.0;
            let side = kit_side(&mut Widener::new(sr), &click);
            for (octave, lo, hi) in QUARTILES_DB {
                // over the click's, which is 1 at every frequency
                let db = 10.0 * power(&side, sr, octave).log10();
                assert!(
                    (lo..=hi).contains(&db),
                    "at {sr} Hz the kit's side reads {db:.1} dB re its mid at {octave} Hz"
                );
            }
        }
    }

    #[test]
    fn the_widener_plays_the_same_however_it_is_chunked() {
        assert_chunk_invariant(
            1,
            || Widener::new(SAMPLE_RATE),
            |widener, buf| {
                let side = kit_side(widener, buf);
                buf.copy_from_slice(&side);
            },
        );
    }

    #[test]
    fn the_widener_rests_once_its_lanes_fall_silent() {
        let mut widener = Widener::new(SAMPLE_RATE);
        kit_side(&mut widener, &burst_then_silence(0));
        assert!(
            !widener.at_rest(),
            "a widener that rests at once proves nothing"
        );
        kit_side(&mut widener, &vec![0.0; SAMPLE_RATE as usize]);
        assert!(widener.at_rest(), "a second of silence left it ringing");
    }
}
