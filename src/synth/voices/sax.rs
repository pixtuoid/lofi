//! The tenor saxophone, blown. Its player starts a note under its pitch,
//! brightens it as they blow harder and warms a held one with vibrato.

use super::curve::{Curve, read};
use super::note_noise;
use crate::dsp::{gain_of_db, soft_bandpass_at, white_noise_gain};
use crate::synth::{env_ar, midi_freq, samples_at};

/// A steady note's partials by frequency, in dB, at [`FIT_VEL`]: fitted to a
/// tenor's notes from C3 to C5, as GeneralUser GS plays them
/// (<https://github.com/mrbumpy409/GeneralUser-GS>).
const TONE: Curve = &[
    (120.0, -0.7),
    (170.0, 0.0),
    (240.0, -3.2),
    (340.0, -7.0),
    (480.0, -8.6),
    (680.0, -10.4),
    (960.0, -12.1),
    (1350.0, -9.2),
    (1900.0, -7.0),
    (2700.0, -9.8),
    (3800.0, -18.9),
    (5400.0, -27.6),
];
/// The velocity [`TONE`] is fitted at (opinion).
const FIT_VEL: f32 = 0.7;
/// The highest partial a note sounds over its fundamental (opinion).
const TOP_HZ: f32 = 6000.0;
/// How many dB a partial gains an octave over the fundamental for each dB the
/// breath gains (opinion).
const FOLLOW: f32 = 0.35;

/// How fast the breath fills the note, how long before the note's end it starts
/// to stop, and how far it swells to the note's middle (opinion).
const ATTACK_S: f32 = 0.014;
pub(super) const RELEASE_S: f32 = 0.07;
const SWELL_DB: f32 = 1.2;

/// How far under its pitch a note starts, in cents, and how fast it reaches it
/// (opinion).
const SCOOP_CENTS: f32 = 45.0;
const SCOOP_DECAY: f32 = 26.0;

/// The vibrato: its rate and its depth in pitch and in level to either side,
/// fitted as [`TONE`] is, and when in a note it starts and is whole (opinion).
const VIBRATO_HZ: f32 = 4.6;
const VIBRATO_CENTS: f32 = 18.0;
const VIBRATO_DB: f32 = 1.2;
const VIBRATO_FROM_S: f32 = 0.25;
const VIBRATO_WHOLE_S: f32 = 0.7;

/// The breath's noise: its band and its level under a note, fitted as [`TONE`]
/// is, and how many times that level more the tongue lets out at the note's
/// start, and how fast that fades (opinion).
const BREATH_SEED: u64 = 0x5341_5820;
const BREATH_BAND: (f32, f32) = (900.0, 4200.0);
const BREATH_LEVEL: f32 = 0.035;
const TONGUE: f32 = 2.5;
const TONGUE_DECAY: f32 = 28.0;

/// Its level, set as [`PLUCK_LEVEL`](super::PLUCK_LEVEL) is, over jazz's and bossa
/// nova's songs (the PR that added it holds the measure). A lead's lane brighter
/// than theirs lets more of it through.
const LEVEL: f32 = 0.62;

/// A tenor saxophone note: its partials over one phase that the scoop and the
/// vibrato bend, each brighter as the breath is stronger, and the breath's own
/// noise.
pub(super) fn note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f0 = midi_freq(f32::from(midi));
    let gain = |db: f32| gain_of_db(f64::from(db)) as f32;
    let partials: Vec<(f32, f32, f32)> = (1u16..)
        .map(f32::from)
        .take_while(|&k| k == 1.0 || k * f0 < TOP_HZ)
        .map(|k| (k, gain(read(TONE, k * f0)), FOLLOW * k.log2()))
        .collect();
    let power: f32 = partials.iter().map(|&(_, level, _)| level * level).sum();
    let white = white_noise_gain(sr);
    let mut draws = note_noise(BREATH_SEED, midi, vel);
    let raw: Vec<f32> = (0..n).map(|_| draws.norm() * white).collect();
    let hiss = soft_bandpass_at(&raw, BREATH_BAND.0, BREATH_BAND.1, 1, sr);
    let stop = env_ar(n, 0.0, RELEASE_S, sr);
    let tau = std::f32::consts::TAU;
    let mut phase = 0.0f32;
    (hiss.into_iter().enumerate())
        .map(|(i, hiss)| {
            let t = i as f32 / sr as f32;
            let warm = ((t - VIBRATO_FROM_S) / (VIBRATO_WHOLE_S - VIBRATO_FROM_S)).clamp(0.0, 1.0);
            let wave = (tau * VIBRATO_HZ * t).sin() * warm;
            let cents = wave * VIBRATO_CENTS - SCOOP_CENTS * (-t * SCOOP_DECAY).exp();
            phase = (phase + f0 * 2f32.powf(cents / 1200.0) / sr as f32).fract();
            let swell = SWELL_DB * (std::f32::consts::PI * t / dur_s).sin();
            let blown = (1.0 - (-t / ATTACK_S).exp()) * stop(i);
            // over the breath the tone is fitted at
            let breath = blown * vel / FIT_VEL * gain(swell + wave * VIBRATO_DB);
            let reed: f32 = (partials.iter())
                .map(|&(k, level, follow)| level * breath.powf(follow) * (tau * k * phase).sin())
                .sum();
            let tongue = 1.0 + TONGUE * (-t * TONGUE_DECAY).exp();
            (reed / power.sqrt() + hiss * BREATH_LEVEL * tongue) * FIT_VEL * breath * LEVEL
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BURST_NEAR_DB, WINDOW_S, mean_square_db, partial_db, peak_cents};
    use super::*;
    use crate::dsp::{SAMPLE_RATE, hann, power};
    use crate::synth::AUDIBLE_STEP_DB;

    const C4: u8 = 60;
    /// How long a note is held: long past its vibrato's start.
    const HELD_S: f32 = 3.0;
    /// A window after the scoop and before the vibrato.
    const STEADY_S: f32 = 0.18;

    /// Where the vibrato's `nth` half cycle peaks, up for an even one.
    fn crest_s(nth: u8) -> f32 {
        (f32::from(nth) + 0.5) / (2.0 * VIBRATO_HZ)
    }

    fn held(vel: f32) -> Vec<f32> {
        note(C4, HELD_S, vel, SAMPLE_RATE)
    }

    fn c4_hz() -> f64 {
        midi_freq(f32::from(C4)).into()
    }

    /// `note`'s pitch over the [`WINDOW_S`] around `at_s`, in cents off C4.
    fn cents_at(note: &[f32], at_s: f32) -> f64 {
        let from = samples_at(at_s - WINDOW_S / 2.0, SAMPLE_RATE);
        let window = &note[from..from + samples_at(WINDOW_S, SAMPLE_RATE)];
        peak_cents(window, c4_hz(), (-60.0, 60.0))
    }

    /// How many dB a note `dur_s` long has swelled `at_s` into it.
    fn swelled_db(at_s: f32, dur_s: f32) -> f64 {
        f64::from(SWELL_DB * (std::f32::consts::PI * at_s / dur_s).sin())
    }

    /// A note rises over its attack to one level, wherever it sits, and a softer
    /// breath's is as much lower: one that starts whole clicks, and a tone's own
    /// power is louder on a low note.
    #[test]
    fn a_note_rises_to_its_set_level() {
        for midi in [48, 72] {
            let hz = midi_freq(f32::from(midi));
            // the two periods of `note` around an instant
            let around = |note: &[f32], at_s: f32| {
                let [from, to] = [at_s - hz.recip(), at_s + hz.recip()]
                    .map(|at_s| samples_at(at_s, SAMPLE_RATE));
                note[from..to].to_vec()
            };
            // the fundamental's, since the higher partials follow the breath more
            let first = |note: &[f32], at_s| {
                10.0 * power(&around(note, at_s), SAMPLE_RATE, hz.into()).log10()
            };
            let near = |name, got: f64, want: f64| {
                assert!(
                    (got - want).abs() < AUDIBLE_STEP_DB,
                    "MIDI {midi}'s {name}: {got:.1} dB, set to {want:.1}"
                );
            };
            let [hard, soft] =
                [FIT_VEL, FIT_VEL / 2.0].map(|vel| note(midi, HELD_S, vel, SAMPLE_RATE));
            near(
                "level",
                mean_square_db(&around(&hard, STEADY_S)),
                10.0 * (f64::from(FIT_VEL * LEVEL).powi(2) / 2.0).log10()
                    + swelled_db(STEADY_S, HELD_S),
            );
            near(
                "rise",
                first(&hard, ATTACK_S) - first(&hard, STEADY_S),
                20.0 * (1.0 - (-1.0f64).exp()).log10() - swelled_db(STEADY_S, HELD_S),
            );
            near(
                "softer level",
                first(&soft, STEADY_S) - first(&hard, STEADY_S),
                20.0 * 0.5f64.log10(),
            );
        }
    }

    /// A partial stands over the fundamental as the tone sets it, and the higher
    /// it is the more of a softer breath's loss it takes.
    #[test]
    fn a_notes_partials_stand_as_its_tone_and_its_breath_set_them() {
        for vel in [FIT_VEL, FIT_VEL / 2.0] {
            let note = held(vel);
            let breath = 20.0 * (vel / FIT_VEL).log10();
            for k in 2u8..=8 {
                let hz = c4_hz() * f64::from(k);
                let got = partial_db(&note, hz, STEADY_S) - partial_db(&note, c4_hz(), STEADY_S);
                let want = read(TONE, hz as f32) - read(TONE, c4_hz() as f32)
                    + FOLLOW * breath * f32::from(k).log2();
                assert!(
                    (got - f64::from(want)).abs() < AUDIBLE_STEP_DB,
                    "the {k}th at {vel}: {got:.1} dB, set to {want:.1}"
                );
            }
        }
    }

    /// A note starts under its pitch and reaches it before its vibrato starts.
    #[test]
    fn a_note_scoops_up_to_its_pitch() {
        /// Under the least a listener tells two notes in a row apart by
        /// (opinion).
        const SETTLED_CENTS: f64 = 2.0;
        let note = held(FIT_VEL);
        let start = cents_at(&note, WINDOW_S / 2.0);
        // the scoop has left most of its depth by the window's end
        let set = -f64::from(SCOOP_CENTS);
        assert!(
            start > set && start < set / 4.0,
            "starts {start:.1} cents off"
        );
        let steady = cents_at(&note, STEADY_S);
        assert!(
            steady.abs() < SETTLED_CENTS,
            "settles {steady:.1} cents off"
        );
    }

    /// Once its vibrato is whole, a held note sways in pitch and in level as it is
    /// set to, and it swells to its middle.
    #[test]
    fn a_held_note_sways_and_swells_as_it_is_set() {
        // of what is set, over what the window and the breath's noise move a
        // reading by (opinion)
        const NEAR: f64 = 0.2;
        // the half cycle that peaks before the note's middle, where it has
        // swelled the most
        const MIDDLE: u8 = 12;
        let note = held(FIT_VEL);
        let level = |at_s: f32| partial_db(&note, c4_hz(), at_s - WINDOW_S / 2.0);
        let whole = (0u8..)
            .step_by(2)
            .find(|&nth| crest_s(nth) > VIBRATO_WHOLE_S)
            .unwrap();
        let set = 2.0 * f64::from(VIBRATO_CENTS);
        for nth in [whole, MIDDLE] {
            let cents = cents_at(&note, crest_s(nth)) - cents_at(&note, crest_s(nth + 1));
            assert!(
                (cents - set).abs() < NEAR * set,
                "{cents:.1} cents {:.2} s in, set to {set:.1}",
                crest_s(nth)
            );
        }
        let [up, down] = [MIDDLE, MIDDLE + 1].map(crest_s);
        let sway = level(up) - level(down);
        let set = 2.0 * f64::from(VIBRATO_DB);
        assert!(
            (sway - set).abs() < NEAR * set,
            "{sway:.2} dB, set to {set:.2}"
        );
        let swell = f64::midpoint(level(up), level(down)) - level(STEADY_S);
        let set = f64::from(SWELL_DB) - swelled_db(STEADY_S, HELD_S);
        assert!(
            (swell - set).abs() < NEAR * set,
            "{swell:.2} dB, set to {set:.2}"
        );
    }

    /// The breath sounds between a note's partials at its set level, at a rate
    /// over the ratified one too, falls away over its band, and the tongue lets
    /// more of it out as the note starts.
    #[test]
    fn a_notes_breath_sounds_as_it_is_set_and_the_tongue_lets_more_out() {
        const DUR_S: f32 = 0.4;
        /// How many notes a level is read over, since one's strays by its draws.
        const NOTES_READ: u8 = 60;
        // half of what the band's filter takes at `over_band`, since hiss with no
        // band falls by none (opinion)
        const SKIRT_DB: f64 = 6.0;
        // the least the tongue adds over the first window, whose hann favors its
        // middle, as its fall has half gone (opinion)
        const TONGUE_DB: f64 = 3.0;
        // halfway between partials in the breath's band, and over it where no
        // partial sounds
        let in_band = [6.5, 7.5, 8.5, 9.5].map(|k| c4_hz() * k);
        let over_band = in_band.map(|hz| hz + 2.0 * f64::from(TOP_HZ));
        for sr in [SAMPLE_RATE, 2 * SAMPLE_RATE] {
            let n = samples_at(WINDOW_S, sr);
            let breath_db = |at_s: f32, at_hz: [f64; 4]| -> f64 {
                let mut sum = 0.0;
                for draw in 0..NOTES_READ {
                    let vel = FIT_VEL + f32::from(draw) * 1e-4;
                    let note = note(C4, DUR_S, vel, sr);
                    let from = samples_at(at_s, sr);
                    let window = hann(&note[from..from + n]);
                    sum += at_hz.iter().map(|&hz| power(&window, sr, hz)).sum::<f64>();
                }
                10.0 * (sum / f64::from(NOTES_READ) / at_hz.len() as f64).log10()
            };
            // unit white noise's power at one frequency through the window
            let white: f64 = hann(&vec![1.0f32; n]).iter().map(|w| w * w).sum();
            let level = BREATH_LEVEL * FIT_VEL * LEVEL * white_noise_gain(sr);
            let want = 10.0 * (f64::from(level).powi(2) * white).log10()
                + swelled_db(STEADY_S + WINDOW_S / 2.0, DUR_S);
            let steady = breath_db(STEADY_S, in_band);
            assert!(
                (steady - want).abs() < BURST_NEAR_DB,
                "{steady:.1} dB at {sr} Hz, set to {want:.1}"
            );
            let over = breath_db(STEADY_S, over_band) - steady;
            assert!(over < -SKIRT_DB, "{over:.1} dB over its band at {sr} Hz");
            let tongue = breath_db(0.0, in_band) - steady;
            assert!(
                tongue > TONGUE_DB,
                "the tongue adds {tongue:.1} dB at {sr} Hz"
            );
        }
    }
}
