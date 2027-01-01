//! The note and hit voices.

mod archtop;
mod clap;
mod curve;
mod double_bass;
mod nylon;
mod plucked;
mod sax;
mod shaker;

use super::{NoteVoice, env_ar, midi_freq, samples_at};
use crate::compose::{DrumKind, Instrument, Kit};
use crate::dsp::biquad::butter_lowpass;
use crate::dsp::{
    NoiseStream, SAMPLE_RATE, bandpass_at, gain_of_db, soft_bandpass_at, white_noise_gain,
};

/// How fast an electric piano's fundamental falls at [`EP_REF_MIDI`], in nepers a
/// second: a Rhodes' tine takes 1.419 s to fall to 1/e, the median of the five
/// notes from B3 to E♭4 in Shear and Wright's Table 1
/// (<https://vhosts.eecs.umich.edu/nime2012/Proceedings/papers/284_Final_Manuscript.pdf>).
/// The pickup makes its harmonics by bending the tine's one swing, so to lowest
/// order the nth goes as the swing's nth power, and falls n times as fast.
const EP_RATE: f32 = 1.0 / 1.419;
/// The middle of those five notes.
const EP_REF_MIDI: f32 = 61.0;
/// It falls faster up the keys, as this power of the note's frequency: fitted to
/// a recorded Rhodes' softest strikes from D3 to A5
/// (<https://github.com/sfzinstruments/jlearman.jRhodes3d>).
const EP_PITCH_POW: f32 = 0.7;
/// The 3rd harmonic's weight, which is opinion.
const EP_H3_LEVEL: f32 = 0.12;
/// The electric piano's level: at the median song each of its parts sounded as
/// loud, within a dB, as when its notes fell faster, the loudness the guitar's
/// and the piano's levels were set against (the PR that set `EP_RATE`).
const EP_LEVEL: f32 = 0.53;
/// The velocity-keyed 2nd harmonic: its weight at rest and what velocity
/// squared adds.
const EP_VEL_H2_BASE: f32 = 0.18;
const EP_VEL_H2_GAIN: f32 = 0.45;

/// One soft electric-piano note, its 2nd harmonic keyed to the velocity: the
/// Rhodes' "bell vs bark".
pub(super) fn ep_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let h2 = EP_VEL_H2_BASE + EP_VEL_H2_GAIN * vel * vel;
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    let rate = EP_RATE * (f / midi_freq(EP_REF_MIDI)).powf(EP_PITCH_POW);
    let damper = env_ar(n, 0.0, DAMPER_S, sr);
    (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let sig = (tau * f * t).sin() * (-t * rate).exp()
                + h2 * (tau * 2.0 * f * t).sin() * (-t * 2.0 * rate).exp()
                + EP_H3_LEVEL * (tau * 3.0 * f * t).sin() * (-t * 3.0 * rate).exp();
            sig * damper(i) * vel * EP_LEVEL
        })
        .collect()
}

/// One mode of a drum's body: at `db` re its loudest, whose `db` is 0, falling
/// at `rate` a second. A hit rings it as a [`Partial`], at its [`Body`]'s tune,
/// level and pace.
#[derive(Clone, Copy)]
struct Mode {
    hz: f32,
    db: f32,
    rate: f32,
}

impl Mode {
    const fn new(hz: f32, db: f32, rate: f32) -> Self {
        Self { hz, db, rate }
    }
}

/// A drum's body: its modes `tune` times as high, at `level`, each falling
/// `pace` times as fast, so they keep their pitches' and their rates' ratios.
struct Body {
    modes: &'static [Mode],
    tune: f32,
    level: f32,
    pace: f32,
}

/// A struck drum, "a sinusoidal model with some kind of noise model", the
/// noise "pseudo-random numbers passed through a filter"
/// (<https://ccrma.stanford.edu/~jos/sasp/Spectral_Modeling_Synthesis.html>):
/// its body over its noise, for `len_s`, long enough that all but an open
/// hat has fallen 35 dB where it ends (opinion).
///
/// A hit, its body's ring and its noise's fall alike, rises as
/// `1 - e^(-t / attack_s)`: a hit struck in an instant peaks in its first
/// cycle.
struct Drum {
    len_s: f32,
    attack_s: f32,
    body: Option<Body>,
    noise: Noise,
}

/// A drum's noise: white noise through [`soft_bandpass_at`] of `order`,
/// -3 dB at `lo_hz` and `hi_hz`, falling at `decay` a second from `level`.
#[derive(Clone, Copy)]
struct Noise {
    lo_hz: f32,
    hi_hz: f32,
    order: u8,
    level: f32,
    decay: f32,
}

/// `n` samples of steady white noise from `rng` through [`soft_bandpass_at`] of
/// `order` over `band`.
fn noise_in(band: (f32, f32), order: u8, n: usize, rng: &mut NoiseStream, sr: u32) -> Vec<f32> {
    let white = white_noise_gain(sr);
    let raw: Vec<f32> = (0..n).map(|_| rng.norm() * white).collect();
    soft_bandpass_at(&raw, band.0, band.1, order, sr)
}

/// How long a hit's end fades for, on a raised cosine: an open hat is cut
/// while it still sounds, as a foot closes it, and the fade ends it without
/// a click.
const CHOKE_S: f32 = 0.02;

impl Drum {
    /// One hit, its noise fresh from `rng`, its falls and its length `fall`
    /// times as long and its noise's band `band` times as high as the drum's
    /// own.
    fn hit(&self, rng: &mut NoiseStream, fall: f32, band: f32, sr: u32) -> Vec<f32> {
        let n = samples_at(self.len_s * fall, sr);
        let Noise {
            lo_hz,
            hi_hz,
            order,
            level,
            decay,
        } = self.noise;
        let noise = noise_in((lo_hz * band, hi_hz * band), order, n, rng, sr);
        let tau = std::f32::consts::TAU;
        let attack_rate = self.attack_s.recip();
        let partials: Vec<Partial> = (self.body.iter())
            .flat_map(|body| {
                (body.modes.iter()).map(|m| Partial {
                    amp: gain_of_db(f64::from(m.db)) as f32 * body.level,
                    w: tau * m.hz * body.tune,
                    rate: m.rate * body.pace / fall,
                })
            })
            .collect();
        let mut buf: Vec<f32> = (noise.iter().enumerate())
            .map(|(i, noise)| {
                let t = i as f32 / sr as f32;
                let body: f32 = partials.iter().map(|p| p.at(t)).sum();
                let rise = 1.0 - (-t * attack_rate).exp();
                (body + noise * level * (-t * decay / fall).exp()) * rise
            })
            .collect();
        choke(&mut buf, sr);
        buf
    }
}

/// Fades `hit`'s last [`CHOKE_S`] out on a raised cosine.
fn choke(hit: &mut [f32], sr: u32) {
    let n = hit.len();
    let len = samples_at(CHOKE_S, sr).min(n);
    for (i, slot) in hit.iter_mut().enumerate().skip(n - len) {
        let left = (n - i) as f32 / len as f32;
        *slot *= 0.5 - 0.5 * (std::f32::consts::PI * left).cos();
    }
}

/// A [`Mode`] at its hit's tune, level and pace, as the second-order section a
/// modal model gives each mode, in which "each second-order filter
/// implements one ringing partial overtone in response to an excitation"
/// (<https://ccrma.stanford.edu/~jos/pasp/Modal_Representation.html>): the
/// band-pass `s / ((s + rate)² + w²)`, whose impulse response
/// `e^(-rate·t)·(cos wt - (rate/w)·sin wt)` it rings at `amp`.
struct Partial {
    amp: f32,
    w: f32,
    rate: f32,
}

impl Partial {
    fn at(&self, t: f32) -> f32 {
        let (sin, cos) = (self.w * t).sin_cos();
        self.amp * (-self.rate * t).exp() * (cos - self.rate / self.w * sin)
    }
}

/// The kick, a TR-909's: a sine whose pitch "has an instant Attack and slow
/// Decay", and on its front noise that "passes through a low-pass filter"
/// (<https://www.soundonsound.com/techniques/practical-bass-drum-synthesis>).
/// Its pitch starts `KICK_SWEEP_HZ` over `KICK_FLOOR_HZ`, where LOFI-BIBLE.md
/// §3 measures the playlist's kicks' power, and falls to it at
/// `KICK_SWEEP_RATE`; its level holds for `KICK_HOLD_S`, then falls at
/// `KICK_DECAY_RATE`, for `KICK_S`. The sweep, the hold and the fall are
/// fitted so the kick sits where the playlist's kicks do as Logic Pro's split
/// reads six of its tracks: their knock at 120-250 Hz, the level they hold
/// before they fall (the PR that set them holds the fit). LOFI-BIBLE.md §3
/// holds why it stays a sub and its click.
const KICK_S: f32 = 0.2;
const KICK_FLOOR_HZ: f32 = 50.0;
const KICK_SWEEP_HZ: f32 = 150.0;
const KICK_SWEEP_RATE: f32 = 50.0;
const KICK_HOLD_S: f32 = 0.06;
const KICK_DECAY_RATE: f32 = 40.0;
/// The click on a kick's front: its length, its level over the body, how fast
/// it falls, and its low-pass, a Butterworth whose corner and order leave the
/// kick as little over 4 kHz as the playlist's kicks hold (the PR that set
/// them holds the fit).
const KICK_CLICK_S: f32 = 0.006;
const KICK_CLICK_LEVEL: f32 = 0.5;
const KICK_CLICK_RATE: f32 = 300.0;
const KICK_CLICK_HZ: f32 = 3000.0;
const KICK_CLICK_ORDER: usize = 8;

/// A kick, its hold, its level's fall and its length `fall` times as long.
fn kick(rng: &mut NoiseStream, fall: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(KICK_S * fall, sr);
    let tau = std::f32::consts::TAU;
    let white = white_noise_gain(sr);
    let click_n = samples_at(KICK_CLICK_S, sr);
    let mut click: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let burst = if i < click_n {
                rng.norm() * white * KICK_CLICK_LEVEL * (-t * KICK_CLICK_RATE).exp()
            } else {
                0.0
            };
            f64::from(burst)
        })
        .collect();
    butter_lowpass(KICK_CLICK_HZ, KICK_CLICK_ORDER, sr).process(&mut click);
    let mut phase = 0.0f32;
    let mut buf: Vec<f32> = (click.into_iter().enumerate())
        .map(|(i, click)| {
            let t = i as f32 / sr as f32;
            let f = KICK_SWEEP_HZ * (-t * KICK_SWEEP_RATE).exp() + KICK_FLOOR_HZ;
            phase += tau * f / sr as f32;
            let past_hold = (t - KICK_HOLD_S * fall).max(0.0);
            phase.sin() * (-past_hold * KICK_DECAY_RATE / fall).exp() + click as f32
        })
        .collect();
    choke(&mut buf, sr);
    buf
}

/// The snare. The recorded kit's (LOFI-BIBLE.md's Drums names it) gives its
/// modes, the six strongest spectral peaks under 1.2 kHz over the recorded hits'
/// first 300 ms, each with the rate its level fell at there, and its attack,
/// fitted to those hits' time to their peak, as the commit that set it measures.
///
/// The hiphop playlist's snares give the rest: the tune is where their shells
/// ring; the pace is the fall they read before the drums were read again on
/// 2026-12-23 (LOFI-BIBLE.md's Drums); the wires are noise whose skirt reaches
/// over 4 kHz as theirs does. Tune and wires are fitted to six of the
/// playlist's tracks as Logic Pro's split reads them (the PR that set them
/// holds the fit), and the body's level and the wires', scaled as one, to the
/// share of a kit's power the playlist's snares hold there, as that PR measures.
const SNARE: Drum = Drum {
    len_s: 0.2,
    attack_s: 0.003,
    body: Some(Body {
        modes: &[
            Mode::new(193.0, -10.0, 10.0),
            Mode::new(222.0, 0.0, 15.0),
            Mode::new(305.0, -7.0, 10.0),
            Mode::new(383.0, 0.0, 14.0),
            Mode::new(488.0, -5.0, 8.0),
            Mode::new(557.0, -6.0, 11.0),
        ],
        tune: 1.35,
        level: 0.36,
        pace: 4.0,
    }),
    noise: Noise {
        lo_hz: 650.0,
        hi_hz: 2200.0,
        order: 3,
        level: 3.0,
        decay: 62.0,
    },
};

/// A closed hat: noise whose band, skirts and fall are fitted to six of the
/// hiphop playlist's tracks' hats as Logic Pro's split reads them (the PR that
/// set them holds the fit). Its level and the open hat's, scaled as one, give
/// the two together about the share of the kit's power the playlist's hats hold
/// there, as the PR that set the levels measures. Its attack is fitted to the
/// recorded kit's hats' first millisecond, as the commit that set it measures.
const HAT: Drum = Drum {
    len_s: 0.15,
    attack_s: 0.0005,
    body: None,
    noise: Noise {
        lo_hz: 2200.0,
        hi_hz: 6000.0,
        order: 2,
        level: 0.1,
        decay: 68.0,
    },
};
/// An open hat: a closed one, left to ring until a foot chokes it, at a level
/// of its own, since a level shared with the closed hat would hold only one
/// of their energies.
const OPEN_HAT: Drum = Drum {
    len_s: 0.35,
    noise: Noise {
        level: 0.126,
        decay: 9.0,
        ..HAT.noise
    },
    ..HAT
};

/// The cross-stick a bossa's clave is played on: the stick laid on the head,
/// its shaft struck on the rim, a click "similar to a set of claves"
/// (<https://en.wikipedia.org/wiki/Rimshot>). Noise carries it from start to
/// end, as it does recorded ones, whose sound damped tones alone can't make; the
/// three tones are the shell's knock, which falls faster than the noise. Its
/// numbers are fitted to three recorded cross-sticks' levels by third octave and
/// time, the "side stick" of GeneralUser GS's kits
/// (<https://github.com/mrbumpy409/GeneralUser-GS>; the PR that set them holds
/// both measures), but its level: through hiphop's drum lane, the snare's.
const CROSS_STICK: Drum = Drum {
    len_s: 0.18,
    attack_s: 0.0004,
    body: Some(Body {
        modes: &[
            Mode::new(270.0, 0.0, 65.0),
            Mode::new(410.0, 0.0, 135.0),
            Mode::new(880.0, -2.0, 42.0),
        ],
        tune: 1.0,
        level: 0.48,
        pace: 1.0,
    }),
    noise: Noise {
        lo_hz: 100.0,
        hi_hz: 5000.0,
        order: 3,
        level: 0.8,
        decay: 34.0,
    },
};

/// The plucked string's 2nd harmonic: its weight at rest and what velocity adds.
const PLUCK_H2_BASE: f32 = 0.30;
const PLUCK_H2_VEL: f32 = 0.30;
/// The MIDI note whose decay is the string's base decay, and how much a
/// semitone off it scales that decay.
const PLUCK_REF_MIDI: f32 = 72.0;
const PLUCK_PITCH_K: f32 = 0.02;
/// The per-note decay jitter's floor, its span and the velocity multiplier
/// that spreads velocities across it.
const PLUCK_BREATH_BASE: f32 = 0.85;
const PLUCK_BREATH_SPAN: f32 = 0.30;
const PLUCK_BREATH_MIX: f32 = 137.5;
/// The string's base decay rate, before pitch and breath.
const PLUCK_DECAY: f32 = 3.4;
/// The attack's length.
const PLUCK_ATTACK_S: f32 = 0.004;
/// The 2nd partial's fall relative to the fundamental's.
const PLUCK_H2_DECAY_K: f32 = 1.76;
/// The 3rd partial: its weight, its ratio to the note (slightly sharp of a
/// harmonic) and its fall relative to the fundamental's.
const PLUCK_H3_LEVEL: f32 = 0.18;
const PLUCK_H3_RATIO: f32 = 3.004;
const PLUCK_H3_DECAY_K: f32 = 2.94;
/// The 4th partial: its weight, its inharmonic ratio and its fixed fall rate.
const PLUCK_H4_LEVEL: f32 = 0.07;
const PLUCK_H4_RATIO: f32 = 4.21;
const PLUCK_H4_RATE: f32 = 22.0;
/// The pick's noise click.
const PLUCK_PICK: Strike = Strike {
    seed: 0,
    len_s: 0.006,
    band: (2000.0, 5000.0),
    decay: 700.0,
    level: 0.10,
};
/// How long before its note's end the hand starts to stop the string, which
/// it has stopped by then (opinion).
const PLUCK_MUTE_S: f32 = 0.05;
/// The pluck's level: a song's lead sounds as loud on it as on the electric
/// piano, at its style's median song (the PR that set it).
const PLUCK_LEVEL: f32 = 0.66;

/// The least [`fall_k`] scales a fall, so a low note still dies away.
const FALL_K_MIN: f32 = 0.2;

/// How many times its voice's base decay `midi`'s is: `k` more a semitone over
/// `ref_midi`, whose is the base.
fn fall_k(midi: u8, ref_midi: f32, k: f32) -> f32 {
    (1.0 + (f32::from(midi) - ref_midi) * k).max(FALL_K_MIN)
}

/// The lead's pluck, [`Instrument::Pluck`].
fn pluck_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    let h2 = PLUCK_H2_BASE + PLUCK_H2_VEL * vel;
    // decay follows pitch (higher strings die faster) and breathes per note; the
    // velocity BITS are the jitter source, not an rng, so identical inputs still
    // render identical buffers (the purity contract)
    let pitch_k = fall_k(midi, PLUCK_REF_MIDI, PLUCK_PITCH_K);
    let breath = PLUCK_BREATH_BASE + PLUCK_BREATH_SPAN * (vel * PLUCK_BREATH_MIX).fract();
    let d = PLUCK_DECAY * pitch_k * breath;
    let mute = env_ar(n, 0.0, PLUCK_MUTE_S, sr);
    let mut buf: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let attack = (t / PLUCK_ATTACK_S).min(1.0);
            let sig = (tau * f * t).sin() * (-t * d).exp()
                + h2 * (tau * 2.0 * f * t).sin() * (-t * d * PLUCK_H2_DECAY_K).exp()
                + PLUCK_H3_LEVEL
                    * (tau * PLUCK_H3_RATIO * f * t).sin()
                    * (-t * d * PLUCK_H3_DECAY_K).exp()
                + PLUCK_H4_LEVEL
                    * (tau * PLUCK_H4_RATIO * f * t).sin()
                    * (-t * PLUCK_H4_RATE).exp();
            sig * attack * mute(i) * vel
        })
        .collect();
    strike(&mut buf, PLUCK_PICK, midi, vel, sr);
    buf.iter_mut().for_each(|v| *v *= PLUCK_LEVEL);
    buf
}

/// What the guitar's string loses a second: at DC, which a note's fundamental
/// loses a little more of the higher it sits, and at the geometric centre of
/// [`GUITAR_HIGH_BAND`]. Fitted so the keys' part on the
/// guitar lost, over 80-800 Hz and over that band from 50 to 600 ms after each
/// onset, what the hiphop references' guitar stems do (the PR that added the
/// guitar holds the fit).
const GUITAR_LOW_DB_S: f32 = -5.3;
const GUITAR_HIGH_DB_S: f32 = -60.0;
const GUITAR_HIGH_BAND: (f32, f32) = (2000.0, 6000.0);
/// Where the pick strikes, as a share of the string from the bridge: about
/// where a picking hand rests (opinion).
const GUITAR_PICK_AT: f32 = 0.15;
/// How long before its note's end the hand starts to stop the string, which
/// it has stopped by then (opinion).
const GUITAR_MUTE_S: f32 = 0.05;
/// The least fraction of a sample the tuning allpass delays: at no delay it is
/// a pole-zero cancellation, which round-off breaks, so its delays lie wholly
/// above zero, as "Δ ∈ [0.1, 1.1]" does
/// (<https://ccrma.stanford.edu/~jos/pasp/First_Order_Allpass_Interpolation.html>).
const TUNING_MIN_FRAC: f32 = 0.1;
/// The amp and cabinet: a Butterworth low-pass of `GUITAR_CAB_ORDER` (opinion)
/// at `GUITAR_CAB_HZ`, its corner set so the keys' part on the guitar had its
/// spectral centroid within the references' guitar stems' spread (the PR that
/// added the guitar holds the fit).
const GUITAR_CAB_HZ: f32 = 550.0;
const GUITAR_CAB_ORDER: usize = 2;
/// The guitar's level: its part, as first written, sounded as loud as the
/// keys' over a style's songs (the PR that wrote that part).
const GUITAR_LEVEL: f32 = 2.25;
/// The pick's [`note_noise`] seed, the guitar's own.
const GUITAR_PICK_SEED: u64 = 0x4755_4954;

/// A guitar note: the extended Karplus-Strong string
/// (<https://ccrma.stanford.edu/~jos/pasp/Extended_Karplus_Strong_Algorithm.html>)
/// with four of its blocks, the dynamic-level low-pass and the pick-position
/// comb on one period of the pick, and a one-pole damping filter and the
/// first-order tuning allpass in its loop. Its pick-direction low-pass and
/// stiffness allpass are left out, and a body, a second polarization and
/// sympathetic strings with them: without them the string and its cabinet
/// are fitted to the references' guitar stems' falls and centroid
/// ([`GUITAR_LOW_DB_S`], [`GUITAR_CAB_HZ`]).
fn guitar_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let mute = env_ar(n, 0.0, GUITAR_MUTE_S, sr);
    let mut note: Vec<f64> = (guitar_string(midi, n, vel, sr).into_iter().enumerate())
        .map(|(i, y)| f64::from(y * mute(i) * vel * GUITAR_LEVEL))
        .collect();
    butter_lowpass(GUITAR_CAB_HZ, GUITAR_CAB_ORDER, sr).process(&mut note);
    note.into_iter().map(|v| v as f32).collect()
}

/// `n` samples of the string the note `(midi, vel)` plucks, before the hand
/// stops it and the cabinet colours it.
fn guitar_string(midi: u8, n: usize, vel: f32, sr: u32) -> Vec<f32> {
    let f0 = midi_freq(f32::from(midi));
    let srf = sr as f32;
    let (gain, pole) = guitar_loss(f0, srf);
    let w0 = std::f32::consts::TAU * f0 / srf;
    let loss_delay = (pole * w0.sin()).atan2(1.0 - pole * w0.cos()) / w0;
    let period = srf / f0 - loss_delay;
    let len = (period - TUNING_MIN_FRAC).floor() as usize;
    let frac = period - len as f32;
    let eta = (1.0 - frac) / (1.0 + frac);
    let mut held = guitar_pick(midi, vel, len, sr);
    let mut line = held.split_off(len);
    let (mut lossy, mut ap_in, mut ap_out) = (0.0f32, 0.0f32, 0.0f32);
    let mut pass = |x: f32| {
        lossy = gain * (1.0 - pole) * x + pole * lossy;
        let tuned = eta * lossy + ap_in - eta * ap_out;
        (ap_in, ap_out) = (lossy, tuned);
        tuned
    };
    // the loop's filters first run over the pick's `len` samples before the
    // note, as if the string had held it already: from rest, or over the
    // line's samples, which repeat a whole number of samples apart where the
    // pick repeats at its pitch, they would open the note off by an amount
    // the rate sets
    for &x in &held {
        pass(x);
    }
    (0..n)
        .map(|i| {
            let y = pass(line[i % len]);
            line[i % len] = y;
            y
        })
        .collect()
}

/// The string's damping filter, `g(1 - a) / (1 - a z⁻¹)`, as `(g, a)`: `g` loses
/// [`GUITAR_LOW_DB_S`] a second at DC, and `a` the rest of
/// [`GUITAR_HIGH_DB_S`] at the high band's centre, a loss a second being the
/// loss a period times the periods a second
/// (<https://ccrma.stanford.edu/realsimple/phys_mod_overview/Loop_Filter_Estimation.html>).
/// Held at DC, not at the fundamental, the loop never gains: on a high enough
/// note the one-pole loses more at the fundamental than the string is set to,
/// and a `g` making up the difference would exceed one.
fn guitar_loss(f0: f32, sr: f32) -> (f32, f32) {
    let per_period = |db_s: f32| db_s / f0;
    let gain = gain_of_db(f64::from(per_period(GUITAR_LOW_DB_S))) as f32;
    // the high band's power share of DC's, a period: (1-a)² over
    // 1 - 2a cos ω + a², solved for a
    let share = 10f32.powf(per_period(GUITAR_HIGH_DB_S - GUITAR_LOW_DB_S) / 10.0);
    let (lo, hi) = GUITAR_HIGH_BAND;
    let cos = (std::f32::consts::TAU * (lo * hi).sqrt() / sr).cos();
    let b = 1.0 - share * cos;
    let pole = (b - (b * b - (1.0 - share).powi(2)).sqrt()) / (1.0 - share);
    (gain, pole)
}

/// The note `(midi, vel)`'s pick at `sr`, at samples `-len..len`: the `len`
/// before the string starts, then its first `len`. Each harmonic
/// under the Nyquist, the ratified rate's or `sr`'s whichever is lower,
/// sounds at its [`guitar_pick_level`] in a phase the note's [`note_noise`]
/// draws. Drawn a harmonic at a time, not a sample at a time, the pick is the
/// same sound at every rate from the ratified one up, and its level hangs on
/// no draw.
fn guitar_pick(midi: u8, vel: f32, len: usize, sr: u32) -> Vec<f32> {
    let f0 = f64::from(midi_freq(f32::from(midi)));
    let nyquist = f64::from(SAMPLE_RATE.min(sr)) / 2.0;
    let mut prng = note_noise(GUITAR_PICK_SEED, midi, vel);
    let mut pick = vec![0.0f64; 2 * len];
    for k in (1u32..).take_while(|&k| f64::from(k) * f0 < nyquist) {
        let phase = std::f64::consts::TAU * f64::from(prng.unit());
        let w = std::f64::consts::TAU * f64::from(k) * f0 / f64::from(sr);
        let level = f64::from(guitar_pick_level(f0 as f32, k, vel));
        // cos(a + w) = 2 cos(w) cos(a) - cos(a - w): one multiply a sample
        let first = phase - len as f64 * w;
        let (twice_cos, mut now, mut before) = (2.0 * w.cos(), first.cos(), (first - w).cos());
        for sample in &mut pick {
            *sample += level * now;
            (now, before) = (twice_cos * now - before, now);
        }
    }
    pick.into_iter().map(|v| v as f32).collect()
}

/// The pick's amplitude at the `k`th harmonic of `f0`: the RMS amplitude, its
/// power on average, of a harmonic of one period of unit white noise at the
/// ratified rate, `2√(f0/SAMPLE_RATE)` (white noise's power spectral density
/// "is a constant", <https://ccrma.stanford.edu/~jos/sasp/White_Noise_I.html>,
/// so a period's power spreads evenly over its harmonics), through two of the
/// EKS's blocks
/// (<https://ccrma.stanford.edu/~jos/pasp/Extended_Karplus_Strong_Algorithm.html>):
/// the dynamic-level low-pass, [`guitar_dynamic_level_lowpass`], at the velocity; and
/// the pick-position comb, twice [`pick_comb`], at [`GUITAR_PICK_AT`].
fn guitar_pick_level(f0: f32, k: u32, vel: f32) -> f32 {
    let comb = 2.0 * pick_comb(k as f32, GUITAR_PICK_AT);
    2.0 * (f0 / SAMPLE_RATE as f32).sqrt() * guitar_dynamic_level_lowpass(k, vel) * comb
}

/// What a pluck `at` a share of a string's length from its bridge leaves of
/// its `k`th harmonic: the EKS's pick-position comb
/// (<https://ccrma.stanford.edu/~jos/pasp/Extended_Karplus_Strong_Algorithm.html>)
/// at its exact delay `βN`, which the EKS rounds to a whole sample,
/// `|1 - e^(-j2πkβ)| / 2` for `β` `at`, zero at each harmonic with `kβ` whole.
fn pick_comb(k: f32, at: f32) -> f32 {
    (std::f32::consts::PI * k * at).sin().abs()
}

/// Jaffe and Smith's dynamic-level low-pass at the `k`th harmonic of a pluck
/// at velocity `vel`, which it takes as their `L`, set "to achieve a desired
/// dynamic level at the Nyquist limit": a one-pole whose cut-off is the
/// fundamental, its pole "set such that the gain is the same for all
/// fundamental frequencies", its output "linearly panned with its input",
/// `L·L₀(L)·x + (1 - L)·y` for `L₀(L) = L^(1/3)`
/// (<https://ccrma.stanford.edu/realsimple/faust_strings/Dynamic_Level_Lowpass_Filter.html>);
/// here its analog prototype's magnitude response at the harmonic,
/// `|L·L₀(L) + (1 - L)/(1 + jk)|`, which a pick drawn a harmonic at a time
/// takes with no digital filter. So a softer pluck darkens alike at every
/// pitch, and a full one passes the pick as it is.
fn guitar_dynamic_level_lowpass(k: u32, vel: f32) -> f32 {
    let dry = vel * vel.cbrt();
    let k = k as f32;
    // (1 - L)/(1 + jk) = (1 - L)(1 - jk)/(1 + k²)
    let wet = (1.0 - vel) / (1.0 + k * k);
    (dry + wet).hypot(wet * k)
}

/// The noise the note `(midi, vel)` draws, seeded by the note XOR `seed`, so
/// identical notes draw identical noise and two voices' seeds draw theirs
/// apart.
fn note_noise(seed: u64, midi: u8, vel: f32) -> NoiseStream {
    NoiseStream::new(seed ^ (u64::from(midi) << 32) ^ u64::from(vel.to_bits()))
}

/// A struck note's noise: `len_s` of white noise in `band`, falling at
/// `decay` per second from `level`, from the note's [`note_noise`] with
/// `seed`.
#[derive(Clone, Copy)]
struct Strike {
    seed: u64,
    len_s: f32,
    band: (f32, f32),
    decay: f32,
    level: f32,
}

/// Adds `strike`'s noise for the note `(midi, vel)` to the head of `buf`.
fn strike(buf: &mut [f32], strike: Strike, midi: u8, vel: f32, sr: u32) {
    let pn = samples_at(strike.len_s, sr);
    let mut prng = note_noise(strike.seed, midi, vel);
    let white = white_noise_gain(sr);
    let raw: Vec<f32> = (0..pn).map(|_| prng.norm() * white).collect();
    let noise = bandpass_at(&raw, strike.band.0, strike.band.1, sr);
    for (i, &v) in noise.iter().enumerate() {
        if let Some(slot) = buf.get_mut(i) {
            *slot += v * (-(i as f32 / sr as f32) * strike.decay).exp() * strike.level * vel;
        }
    }
}

/// The piano's strings' stiffness, their inharmonicity coefficient `B` in a
/// partial's `f_n = n f₀ √(1 + Bn²)`: the worked example of
/// <https://en.wikipedia.org/wiki/Piano_acoustics#Inharmonicity_coefficient_and_quantitative_explanation_of_the_Railsback_curve>,
/// one value across the register, where a real piano's rises away from its
/// middle (opinion: the comp plays near the middle).
const PIANO_B: f32 = 5e-4;
/// Where the hammer strikes, as a share of the string from its end: "in the
/// bass is a little less than 1/8", and nearer the end up the keys
/// (<https://www.speech.kth.se/music/5_lectures/conklin/whereshould.html>),
/// one value for every key (opinion: the comp plays near the middle).
const PIANO_STRIKE_AT: f32 = 0.125;
/// The hammer's felt as a spring, its force `Q₀xᵖ` at a compression `x`:
/// `p = 3.7 + 0.015n` on key `n`
/// (<https://ccrma.stanford.edu/~jos/pasp/Nonlinear_Spring_Model.html>), at
/// middle C, key 40 (<https://en.wikipedia.org/wiki/Piano_key_frequencies>),
/// for every key (opinion: the comp plays near the middle).
const PIANO_FELT_P: f32 = 4.3;
/// The corner of the hammer's filter at full velocity, fitted to the levels
/// of the 2nd to 4th partials in the hiphop references' piano stems' lone
/// notes, at those notes' pitches and the middle of the comp's velocities: a
/// corner in hertz, whatever the key, darkens a higher note as theirs darken
/// (the PR that added the piano holds the fit).
const PIANO_HAMMER_HZ: f32 = 570.0;
/// The quietest partial a note sounds, as its hammer's gain re its
/// fundamental's: a partial forty dB down is lost under the lane's other
/// notes (opinion).
const PIANO_FLOOR: f32 = 0.01;
/// What a partial's prompt sound loses a second, the string's
/// "frequency-independent" loss "R₀"
/// (<https://ccrma.stanford.edu/~jos/pasp/Piano_String_Wave_Equation.html>),
/// fitted with [`PIANO_HAMMER_HZ`] so the comp's piano takes' bands fall as
/// the stems' do. Its loss that "increases with frequency", "R₂", is left
/// out: fitted beside this one, it sped no partial a comp note sounds over
/// [`PIANO_FLOOR`] by as much as a listener tells apart (opinion: the bound
/// the voices' falls tests hold; the PR that added the piano holds the fit).
const PIANO_FALL_DB_S: f32 = -12.5;
/// Its strings' aftersound (each value opinion).
const PIANO_AFTERSOUND: Aftersound = Aftersound {
    db: -12.0,
    fall_share: 0.25,
    cents: 2.0,
};
/// How long before its note's end a key's damper falls on the piano's strings
/// or the electric piano's tine, which it has stopped by then (opinion).
const DAMPER_S: f32 = 0.1;
/// The piano's level: its part, as first written, sounded as loud as the keys'
/// on the EP (the PR that added the piano).
const PIANO_LEVEL: f32 = 0.84;

/// A piano note, as the force its strings put on their bridge: their
/// partials as modes, each a decaying sinusoid
/// (<https://ccrma.stanford.edu/~jos/pasp/Modal_Representation.html>) that
/// starts at zero, as the force of a string struck at rest does, and the
/// damper at the note's end. Its soundboard is left out, and with it, likely,
/// some of the 1-2 kHz the stems it is fitted to hold over it (opinion; the
/// PR that added the piano holds the measure).
pub(super) fn piano_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let strings: Vec<Phasor> = piano_partials(midi, vel)
        .flat_map(|(hz, level)| {
            let db_s = PIANO_FALL_DB_S;
            Phasor { hz, db_s, level }.in_two_stages(PIANO_AFTERSOUND)
        })
        .collect();
    let damper = env_ar(n, 0.0, DAMPER_S, sr);
    (ring(&strings, n, sr).into_iter().enumerate())
        .map(|(i, v)| v as f32 * damper(i) * vel * PIANO_LEVEL)
        .collect()
}

/// The note `(midi, vel)`'s partials, as `(hz, level)`, up to the last its
/// hammer leaves over [`PIANO_FLOOR`], far under the Nyquist frequency on any
/// key a comp plays: each stretched by the strings' stiffness ([`PIANO_B`]),
/// and at the level a blow at [`PIANO_STRIKE_AT`] gives it, `sin(nπβ)`: the
/// n-th mode's share of the velocity a narrow hammer imparts there to a
/// string at rest
/// (<https://ccrma.stanford.edu/~jos/pasp/Ideal_Struck_String.html>), whose
/// displacement is `1/n` of it and slopes `n` times as steeply at the bridge,
/// so the force there keeps no `n`. The hammer's filter takes its gain re the
/// fundamental's: it shapes the partials over a note whose level is its
/// velocity's, or a soft high note, its corner under its fundamental, would
/// fall silent.
fn piano_partials(midi: u8, vel: f32) -> impl Iterator<Item = (f32, f32)> {
    let f0 = midi_freq(f32::from(midi));
    let hammer = piano_hammer(vel);
    let fundamental = hammer(f0);
    (1u16..).map_while(move |k| {
        let k = f32::from(k);
        let hz = k * f0 * (1.0 + PIANO_B * k * k).sqrt();
        let gain = hammer(hz) / fundamental;
        (gain >= PIANO_FLOOR).then(|| {
            let strike = (k * std::f32::consts::PI * PIANO_STRIKE_AT).sin();
            (hz, strike * gain)
        })
    })
}

/// The hammer's filter for a blow at `vel`, as its gain at a frequency: a
/// low-pass, as the hammer-string interaction is "filtered in a
/// v_c-dependent way"
/// (<https://ccrma.stanford.edu/~jos/pasp/Commuted_Piano_Synthesis.html>).
/// Its corner opens with the blow's velocity `v` in proportion to how much
/// shorter the felt holds the string: a mass at `v` into the felt's spring
/// `Q₀xᵖ` stops at a compression `x ∝ v^(2/(p+1))`, where its energy is all
/// in the spring, and holds the string for about `x / v ∝ v^(-(p-1)/(p+1))`.
/// Past the corner it falls as `f^-(p+1)`: the felt's force rises from the
/// contact as `(vt)ᵖ`, and a pulse that starts as `tⁿ` rolls off as
/// `1/ωⁿ⁺¹`
/// (<https://ccrma.stanford.edu/~jos/sasp/Relation_Smoothness_Roll_Off_Rate.html>,
/// for whole `n`). A Butterworth's shape joins the two (opinion).
fn piano_hammer(vel: f32) -> impl Fn(f32) -> f32 {
    let p = PIANO_FELT_P;
    let corner = PIANO_HAMMER_HZ * vel.powf((p - 1.0) / (p + 1.0));
    move |hz| (1.0 + (hz / corner).powf(2.0 * (p + 1.0))).sqrt().recip()
}

/// The slower of the two modes a string's partial rings in, as the strings of a
/// unison couple (<https://ccrma.stanford.edu/~jos/pasp/Coupled_Strings.html>)
/// or as the bridge yields more to a string's vertical motion than to its
/// horizontal
/// (<https://ccrma.stanford.edu/~jos/pasp/Asymmetry_Horizontal_Vertical_Terminations.html>):
/// its level in dB re the prompt sound's, its fall as a share of the prompt's,
/// and its mistuning in cents, which beats against the prompt sound, and sounds
/// out of tune where it is wide (opinion).
#[derive(Clone, Copy)]
struct Aftersound {
    db: f32,
    fall_share: f32,
    cents: f32,
}

/// A sinusoid at `hz` that starts at zero and falls `db_s` a second from
/// `level`: one phasor, turned a sample at a time.
#[derive(Clone, Copy)]
struct Phasor {
    hz: f32,
    db_s: f32,
    level: f32,
}

impl Phasor {
    /// A string's partial whose prompt sound this is, with its `after`sound, as
    /// a fourth-order section builds "beating and two-stage-decay effects" into
    /// each (<https://ccrma.stanford.edu/~jos/pasp/Modal_Representation.html>).
    fn in_two_stages(self, after: Aftersound) -> [Phasor; 2] {
        let slower = Phasor {
            hz: self.hz * 2f32.powf(after.cents / 1200.0),
            db_s: self.db_s * after.fall_share,
            level: self.level * gain_of_db(f64::from(after.db)) as f32,
        };
        [self, slower]
    }
}

/// How many phasors [`ring`] turns side by side: the fastest of 1, 4, 8, 16 and
/// 32 on an Apple M-series core for the 130 of a low note on the nylon guitar
/// (the PR that set it holds the times).
const ABREAST: usize = 16;

/// `n` samples of `phasors` sounding together.
fn ring(phasors: &[Phasor], n: usize, sr: u32) -> Vec<f64> {
    let mut buf = vec![0.0f64; n];
    for abreast in phasors.chunks(ABREAST) {
        let [mut c, mut s, mut re, mut im] = [[0.0f64; ABREAST]; 4];
        for (i, phasor) in abreast.iter().enumerate() {
            let w = std::f64::consts::TAU * f64::from(phasor.hz) / f64::from(sr);
            let r = gain_of_db(f64::from(phasor.db_s) / f64::from(sr));
            (c[i], s[i], re[i]) = (r * w.cos(), r * w.sin(), f64::from(phasor.level));
        }
        for slot in &mut buf {
            for i in 0..ABREAST {
                *slot += im[i];
                (re[i], im[i]) = (re[i] * c[i] - im[i] * s[i], re[i] * s[i] + im[i] * c[i]);
            }
        }
    }
    buf
}

/// What plays a style's bass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BassVoice {
    Electric,
    Synth,
    Double,
}

impl BassVoice {
    pub(super) fn voice(self) -> NoteVoice {
        match self {
            Self::Electric => bass_note,
            Self::Synth => synth_bass_note,
            Self::Double => double_bass::note,
        }
    }
}

/// A [`harmonic_bass`]'s attack length, and the share of the note its release
/// takes: a sub held at full level up to the next note reads as mud.
const BASS_ATTACK_S: f32 = 0.03;
const BASS_RELEASE_SHARE: f32 = 0.5;
/// The electric bass's 2nd to 5th harmonics in dB under its fundamental, set so
/// its lane's long-term spectrum sounds them where six hiphop tracks' lines do,
/// as Logic Pro's split reads them (LOFI-BIBLE §3).
const BASS_HARMONICS_DB: [f32; 4] = [-12.7, -27.6, -38.8, -50.9];
/// The synth bass's 2nd to 8th, at the medians of house's playlist's 33 bass
/// lines, as the card's split reads them (the PR that set the voice holds the
/// measure).
const SYNTH_BASS_HARMONICS_DB: [f32; 7] = [-6.2, -12.4, -16.1, -21.2, -24.2, -30.5, -33.6];
/// A [`harmonic_bass`]'s partials' fall per second: a floor, and what each
/// hertz a partial sounds at adds.
const BASS_DECAY: f32 = 0.2;
const BASS_DECAY_PER_HZ: f32 = 0.005;

/// The electric bass, whose partials fall faster the higher they sound, since a
/// string's "damping typically increases with frequency"
/// (<https://ccrma.stanford.edu/~jos/pasp/Frequency_Dependent_Damping.html>).
fn bass_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    harmonic_bass(&BASS_HARMONICS_DB, midi, dur_s, vel, sr)
}

/// A synth's bass, brighter than the electric, its partials falling as that
/// one's do (opinion).
fn synth_bass_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    harmonic_bass(&SYNTH_BASS_HARMONICS_DB, midi, dur_s, vel, sr)
}

/// A bass of a fundamental and its harmonics from the 2nd up, at
/// `harmonics_db`, each falling faster the higher it sounds. Each partial
/// starts at zero, not at its peak as a [`Partial`] does, since at their peaks
/// the harmonics line up at the top of every period, raising the lane's crest
/// so far that it would peak past full scale as loud as it plays. Its soft
/// attack lets the kick keep the transient.
fn harmonic_bass(harmonics_db: &[f32], midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let env = env_ar(n, BASS_ATTACK_S, dur_s * BASS_RELEASE_SHARE, sr);
    let harmonics = harmonics_db
        .iter()
        .map(|&db| gain_of_db(f64::from(db)) as f32);
    let partials: Vec<(f32, f32, f32)> = (std::iter::once(1.0).chain(harmonics))
        .enumerate()
        .map(|(i, level)| {
            let hz = (i + 1) as f32 * f;
            (
                std::f32::consts::TAU * hz,
                level,
                BASS_DECAY + BASS_DECAY_PER_HZ * hz,
            )
        })
        .collect();
    (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let sig: f32 = partials
                .iter()
                .map(|&(w, level, decay)| level * (w * t).sin() * (-t * decay).exp())
                .sum();
            sig * env(i) * vel
        })
        .collect()
}

/// The kalimba's decay: the MIDI note whose decay is the base, how much a
/// semitone off it scales that, the per-note jitter's floor, span and velocity
/// multiplier, and the base decay rate.
const KALIMBA_REF_MIDI: f32 = 72.0;
const KALIMBA_PITCH_K: f32 = 0.025;
const KALIMBA_BREATH_BASE: f32 = 0.9;
const KALIMBA_BREATH_SPAN: f32 = 0.2;
const KALIMBA_BREATH_MIX: f32 = 91.7;
const KALIMBA_DECAY: f32 = 2.6;
/// The attack's length.
const KALIMBA_ATTACK_S: f32 = 0.002;
/// The 2nd partial: its weight, its ratio to the note (a measured kalimba's
/// is "about 5.3-5.9", [Chapman 2006][chapman]), and how its fall scales with,
/// and is offset from, the fundamental's.
///
/// [chapman]: https://jcaa.caa-aca.ca/index.php/jcaa/article/download/1805/1552/1942
const KALIMBA_H2_LEVEL: f32 = 0.20;
const KALIMBA_H2_RATIO: f32 = 5.9;
const KALIMBA_H2_DECAY_K: f32 = 5.0;
const KALIMBA_H2_DECAY_ADD: f32 = 14.0;
/// The 3rd partial: its weight, its ratio to the note (about 2.8 times the
/// 2nd's, as of an mbira's overtones, at about 5 and 14 times its note,
/// <https://doi.org/10.1121/1.2828063>) and its fixed fall rate.
const KALIMBA_H3_LEVEL: f32 = 0.08;
const KALIMBA_H3_RATIO: f32 = 16.5;
const KALIMBA_H3_RATE: f32 = 40.0;
/// The resonator body's thump.
const KALIMBA_THUMP: Strike = Strike {
    seed: 0x4B41_4C49,
    len_s: 0.010,
    band: (120.0, 700.0),
    decay: 350.0,
    level: 0.12,
};
/// How long before its note's end the thumb starts to stop the tine, which no
/// damper does: laid back on it "quickly", "it will stop sounding"
/// (<https://www.kalimbamagic.com/blog/item/tips-stopping-the-tines>). How long
/// it takes is opinion.
const KALIMBA_MUTE_S: f32 = 0.03;
/// The kalimba's level, set as [`PLUCK_LEVEL`] is.
const KALIMBA_LEVEL: f32 = 0.67;

/// The kalimba: a plucked tine, whose overtones "are inharmonic" and
/// "strongest in the attack and die out rather quickly"
/// (<https://en.wikipedia.org/wiki/Mbira>), over a resonator body's thump.
fn kalimba_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    // higher tines die faster; the vel BITS jitter decay per note, not an rng,
    // so identical inputs still render identical buffers (the purity contract)
    let pitch_k = fall_k(midi, KALIMBA_REF_MIDI, KALIMBA_PITCH_K);
    let breath = KALIMBA_BREATH_BASE + KALIMBA_BREATH_SPAN * (vel * KALIMBA_BREATH_MIX).fract();
    let d = KALIMBA_DECAY * pitch_k * breath;
    let mute = env_ar(n, 0.0, KALIMBA_MUTE_S, sr);
    let mut buf: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let attack = (t / KALIMBA_ATTACK_S).min(1.0);
            let sig = (tau * f * t).sin() * (-t * d).exp()
                + KALIMBA_H2_LEVEL
                    * (tau * KALIMBA_H2_RATIO * f * t).sin()
                    * (-t * (d * KALIMBA_H2_DECAY_K + KALIMBA_H2_DECAY_ADD)).exp()
                + KALIMBA_H3_LEVEL
                    * (tau * KALIMBA_H3_RATIO * f * t).sin()
                    * (-t * KALIMBA_H3_RATE).exp();
            sig * attack * mute(i) * vel
        })
        .collect();
    strike(&mut buf, KALIMBA_THUMP, midi, vel, sr);
    buf.iter_mut().for_each(|v| *v *= KALIMBA_LEVEL);
    buf
}

/// The vibraphone's decay: the MIDI note whose decay is the base, how much a
/// semitone off it scales that, and the base decay rate.
const VIBE_REF_MIDI: f32 = 69.0;
const VIBE_PITCH_K: f32 = 0.015;
const VIBE_DECAY: f32 = 1.3;
/// The fan's rate: its floor and the span the velocity bits spread it over,
/// and their multiplier.
const VIBE_TREM_BASE_HZ: f32 = 4.2;
const VIBE_TREM_SPAN_HZ: f32 = 0.8;
const VIBE_TREM_MIX: f32 = 53.1;
/// The fan's depth.
const VIBE_TREM_DEPTH: f32 = 0.175;
/// The attack's length.
const VIBE_ATTACK_S: f32 = 0.008;
/// The 2nd partial: its ratio to the note, its weight at rest and what
/// velocity adds, and how its fall scales with, and is offset from, the
/// fundamental's.
const VIBE_H2_RATIO: f32 = 4.0;
const VIBE_H2_BASE: f32 = 0.15;
const VIBE_H2_VEL: f32 = 0.20;
const VIBE_H2_DECAY_K: f32 = 3.0;
const VIBE_H2_DECAY_ADD: f32 = 2.0;
/// The 3rd partial: its weight, its ratio and its fixed fall rate.
const VIBE_H3_LEVEL: f32 = 0.06;
const VIBE_H3_RATIO: f32 = 9.8;
const VIBE_H3_RATE: f32 = 18.0;
/// The mallet's strike.
const VIBE_MALLET: Strike = Strike {
    seed: 0x5649_4245,
    len_s: 0.008,
    band: (600.0, 1800.0),
    decay: 500.0,
    level: 0.06,
};
/// How long before its note's end the damper bar's felt meets the bar, which it
/// has stopped by then: bars "do not stop ringing immediately when contacted by
/// the pad" (<https://en.wikipedia.org/wiki/Vibraphone>). How long it takes is
/// opinion, held short so that a 16th keeps its level.
const VIBE_DAMPER_S: f32 = 0.05;
/// The vibraphone's level, set as [`PLUCK_LEVEL`] is.
const VIBE_LEVEL: f32 = 0.67;

/// The vibraphone: a struck bar tuned to 1 : 4 : ~9.8 partials,
/// long ring, the rotating-fan tremolo baked in.
fn vibe_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    let pitch_k = fall_k(midi, VIBE_REF_MIDI, VIBE_PITCH_K);
    let d = VIBE_DECAY * pitch_k;
    // the vel BITS detune the fan rate per note (purity contract, as above)
    let trem_hz = VIBE_TREM_BASE_HZ + VIBE_TREM_SPAN_HZ * (vel * VIBE_TREM_MIX).fract();
    let damper = env_ar(n, 0.0, VIBE_DAMPER_S, sr);
    let mut buf: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let attack = (t / VIBE_ATTACK_S).min(1.0);
            let trem = 1.0 - VIBE_TREM_DEPTH * (1.0 - (tau * trem_hz * t).cos());
            let sig = (tau * f * t).sin() * (-t * d).exp()
                + (VIBE_H2_BASE + VIBE_H2_VEL * vel)
                    * (tau * VIBE_H2_RATIO * f * t).sin()
                    * (-t * (d * VIBE_H2_DECAY_K + VIBE_H2_DECAY_ADD)).exp()
                + VIBE_H3_LEVEL * (tau * VIBE_H3_RATIO * f * t).sin() * (-t * VIBE_H3_RATE).exp();
            sig * attack * trem * damper(i) * vel
        })
        .collect();
    strike(&mut buf, VIBE_MALLET, midi, vel, sr);
    buf.iter_mut().for_each(|v| *v *= VIBE_LEVEL);
    buf
}

/// A pad's chord voice: how long a chord rings past its hold, its notes'
/// attack, each note's later by a step, their release, and the 2nd and 3rd
/// harmonics' weights.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChordTone {
    pub(crate) ring_s: f32,
    pub(crate) attack_s: f32,
    pub(crate) attack_step_s: f32,
    pub(crate) release_s: f32,
    pub(crate) h2: f32,
    pub(crate) h3: f32,
}

/// One pad chord in `tone`, its `notes` held `dur_s` and their ring.
pub(super) fn chord(tone: ChordTone, notes: &[u8], dur_s: f32, sr: u32) -> Vec<f32> {
    let tau = std::f32::consts::TAU;
    let nd = samples_at(dur_s + tone.ring_s, sr);
    let mut sig = vec![0.0f32; nd];
    for (i, &m) in notes.iter().enumerate() {
        let f = midi_freq(f32::from(m));
        let env = env_ar(
            nd,
            tone.attack_s + tone.attack_step_s * i as f32,
            tone.release_s,
            sr,
        );
        for (j, slot) in sig.iter_mut().enumerate() {
            let t = j as f32 / sr as f32;
            let partials = (tau * f * t).sin()
                + tone.h2 * (tau * 2.0 * f * t).sin()
                + tone.h3 * (tau * 3.0 * f * t).sin();
            *slot += partials * env(j);
        }
    }
    sig
}

/// How long a hit of `kind` sounds before the time it is struck for.
pub(super) fn drum_lead_in_s(kind: DrumKind) -> f32 {
    match kind {
        DrumKind::Clap => clap::LEAD_IN_S,
        DrumKind::Kick
        | DrumKind::Snare
        | DrumKind::Hat
        | DrumKind::OpenHat
        | DrumKind::Shaker
        | DrumKind::CrossStick => 0.0,
    }
}

/// The longest [`drum_lead_in_s`] gives.
pub(crate) const LONGEST_DRUM_LEAD_IN_S: f32 = clap::LEAD_IN_S;

/// Every hit's NOISE is fresh each call, drawn from `rng`; `kit` is the
/// song's.
pub(super) fn drum_hit(rng: &mut NoiseStream, kind: DrumKind, kit: &Kit, sr: u32) -> Vec<f32> {
    match kind {
        DrumKind::Kick => kick(rng, kit.kick_fall, sr),
        DrumKind::Snare => SNARE.hit(rng, kit.snare_fall, kit.snare_band, sr),
        DrumKind::Hat => HAT.hit(rng, kit.hat_fall, kit.hat_band, sr),
        DrumKind::OpenHat => OPEN_HAT.hit(rng, kit.hat_fall, kit.hat_band, sr),
        DrumKind::Shaker => shaker::hit(rng, sr),
        DrumKind::Clap => clap::hit(rng, sr),
        DrumKind::CrossStick => CROSS_STICK.hit(rng, 1.0, 1.0, sr),
    }
}

/// The standard deviation of the pops' peaks, in dB, as the hiphop references'
/// ticks spread (LOFI-BIBLE.md §3, Texture).
const POP_PEAK_SD_DB: f64 = 8.5;

/// The span each pop draws its low-pass's corner over, evenly in octaves, so
/// no two pops sound alike: "in reality their timbre is constantly changing"
/// (Moliner & Välimäki, "Realistic Gramophone Noise Synthesis Using a Diffusion
/// Model", §2.2, <https://arxiv.org/pdf/2206.06259>). Its ends are opinion.
const POP_HZ: (f32, f32) = (1200.0, 5000.0);

/// The order of a pop's low-pass, a Butterworth (opinion).
const POP_ORDER: usize = 2;

/// How fast a pop falls, a second, as the hiphop references' ticks do
/// (LOFI-BIBLE.md §3, Texture).
const POP_DECAY: f64 = 800.0;

/// How long a pop runs, long enough to fall silent (opinion).
const POP_S: f32 = 0.007;

/// One vinyl-crackle pop at `sr`, its peak drawn about
/// [`pop_peak_db`](super::Sound::pop_peak_db). Its noise is a stream of its
/// own, so a pop draws as much from `rng` at every rate.
pub(crate) fn crackle_pop(rng: &mut NoiseStream, pop_peak_db: f64, sr: u32) -> Vec<f32> {
    let (lo, hi) = POP_HZ;
    let corner = lo * (hi / lo).powf(rng.unit());
    let level = gain_of_db(pop_peak_db + POP_PEAK_SD_DB * f64::from(rng.norm()));
    let mut noise = rng.fork();
    let mut pop: Vec<f64> = (0..samples_at(POP_S, sr))
        .map(|i| f64::from(noise.norm()) * (-POP_DECAY * i as f64 / f64::from(sr)).exp())
        .collect();
    butter_lowpass(corner, POP_ORDER, sr).process(&mut pop);
    let peak = pop.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    pop.iter().map(|v| (v * level / peak) as f32).collect()
}

impl Instrument {
    /// The voice fn that sounds the instrument's notes.
    pub(super) fn voice(self) -> NoteVoice {
        match self {
            Self::EpVel => ep_note,
            Self::Pluck => pluck_note,
            Self::Kalimba => kalimba_note,
            Self::Vibraphone => vibe_note,
            Self::Guitar => guitar_note,
            Self::Piano => piano_note,
            Self::Nylon => nylon::note,
            Self::Archtop => archtop::note,
            Self::Saxophone => sax::note,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ops::RangeInclusive;

    use super::*;
    use crate::compose::desk::register;
    use crate::compose::highest_hat_band;
    use crate::compose::song::WrittenPart;
    use crate::dsp::{band_energy_share, centroid_hz, hann, power};
    use crate::stream::lanes::ROLLOFF_HZ;
    use crate::style::{HIPHOP, Style};
    use crate::synth::{AUDIBLE_STEP_DB, onset};

    /// A guitar's low open string.
    pub(super) const E2: u8 = 40;

    /// The highest note the nylon is fitted to, E5.
    pub(super) const NYLON_HIGHEST: u8 = 76;

    /// The notes the voice tests sweep: from [`E2`] up to the highest a
    /// style's lead sings.
    fn sweep() -> RangeInclusive<u8> {
        let leads = Style::ALL.iter().map(|style| &style.playing.lead);
        E2..=(leads.map(|lead| lead.hi).max()).expect("a style sings a lead")
    }

    /// `buf`'s mean square, in dB.
    pub(super) fn mean_square_db(buf: &[f32]) -> f64 {
        10.0 * (buf.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / buf.len() as f64).log10()
    }

    /// How long a span a partial's level is read over.
    pub(super) const WINDOW_S: f32 = 0.05;

    /// `note`'s partial at `hz` over the [`WINDOW_S`] from `from_s`, in dB of
    /// a full-scale sine there: under [`hann`], so a louder partial's leakage
    /// stays under one sixty dB down.
    pub(super) fn partial_db(note: &[f32], hz: f64, from_s: f32) -> f64 {
        let w = &note[onset(from_s, SAMPLE_RATE)..onset(from_s + WINDOW_S, SAMPLE_RATE)];
        // half the sine's amplitude, through a window whose mean is a half
        let full_scale = w.len() as f64 / 4.0;
        10.0 * power(&hann(w), SAMPLE_RATE, hz).log10() - 20.0 * full_scale.log10()
    }

    /// What [`partial_db`] reads of a partial that starts at `level` and falls
    /// at `rate`.
    pub(super) fn want_partial_db(level: f32, rate: f32, from_s: f32) -> f64 {
        let fall: Vec<f64> = (onset(from_s, SAMPLE_RATE)..onset(from_s + WINDOW_S, SAMPLE_RATE))
            .map(|i| (-f64::from(rate) * i as f64 / f64::from(SAMPLE_RATE)).exp())
            .collect();
        let half = fall.len() as f64 / 2.0;
        20.0 * (f64::from(level) * hann(&fall).iter().sum::<f64>() / half).log10()
    }

    /// How fast `note`'s partial at `hz` falls over `span_s`, in dB a second:
    /// the least-squares slope of its [`partial_db`].
    pub(super) fn fall_db_s(note: &[f32], hz: f64, span_s: (f32, f32)) -> f64 {
        let points: Vec<(f64, f64)> = (0..)
            .map(|k| span_s.0 + k as f32 * WINDOW_S)
            .take_while(|&t| t + WINDOW_S <= span_s.1)
            .map(|t| (f64::from(t), partial_db(note, hz, t)))
            .collect();
        let n = points.len() as f64;
        let (mt, my) = (points.iter()).fold((0.0, 0.0), |(a, b), &(t, y)| (a + t / n, b + y / n));
        let (num, den) = points.iter().fold((0.0, 0.0), |(a, b), &(t, y)| {
            (a + (t - mt) * (y - my), b + (t - mt) * (t - mt))
        });
        num / den
    }

    /// Where `note` peaks, in cents off `hz`, over the span `(lo, hi)`: under
    /// [`hann`], so a louder partial's leakage doesn't pull the peak.
    pub(super) fn peak_cents(note: &[f32], hz: f64, (lo, hi): (f64, f64)) -> f64 {
        const STEP_CENTS: f64 = 0.05;
        let note = hann(note);
        let level = |cents: f64| power(&note, SAMPLE_RATE, hz * 2f64.powf(cents / 1200.0));
        (0..=((hi - lo) / STEP_CENTS) as u32)
            .map(|k| lo + f64::from(k) * STEP_CENTS)
            .max_by(|&a, &b| level(a).total_cmp(&level(b)))
            .unwrap()
    }

    /// How near a partial peaks to its set pitch, in cents (opinion), and how far
    /// off it a peak is looked for: one further off lands on the search's edge,
    /// which fails too.
    const NEAR_CENTS: f64 = 1.0;
    const SEARCH_CENTS: f64 = 4.0 * NEAR_CENTS;

    /// How far a note's fall may sit from its set rate unheard, as a share of
    /// it (opinion, for a tine and a bar too: how far a plucked string's decay
    /// may move unheard is what Järveläinen and Tolonen's listening tests
    /// measured, J. Audio Eng. Soc. 49(11), 2001, listed at
    /// <https://www.aalto.fi/en/department-of-signal-processing-and-acoustics/perception-of-musical-instrument-sounds>).
    pub(super) const FALL_HEARD: f64 = 0.25;

    /// How near a noise burst's energy, over the many [`burst_db`] draws, sits
    /// to its set one: over what its filter's edges and its draws move it
    /// (opinion).
    pub(super) const BURST_NEAR_DB: f64 = 2.0;

    /// The energy noise bursts hold in their first `span_s` and in their
    /// second, in dB, the mean of enough of them that their draws stray
    /// little.
    pub(super) fn burst_db(span_s: f32, mut burst: impl FnMut(usize) -> Vec<f32>) -> [f64; 2] {
        const BURSTS: usize = 200;
        let span = samples_at(span_s, SAMPLE_RATE);
        let mut energy = [0.0f64; 2];
        for i in 0..BURSTS {
            for (sum, part) in energy.iter_mut().zip(burst(i).chunks(span)) {
                *sum += part.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>();
            }
        }
        energy.map(|sum| 10.0 * (sum / BURSTS as f64).log10())
    }

    /// What [`burst_db`] reads of unit white noise in the band `(lo, hi)` that
    /// starts at `level` and falls at `rate`.
    pub(super) fn want_burst_db(
        level: f32,
        rate: f32,
        (lo, hi): (f32, f32),
        span_s: f32,
    ) -> [f64; 2] {
        let span = samples_at(span_s, SAMPLE_RATE);
        let share = f64::from(2.0 * (hi - lo)) / f64::from(SAMPLE_RATE);
        [0, span].map(|from| {
            let energy: f64 = (from..from + span)
                .map(|i| (-2.0 * f64::from(rate) * i as f64 / f64::from(SAMPLE_RATE)).exp())
                .sum();
            10.0 * (f64::from(level).powi(2) * share * energy).log10()
        })
    }

    /// The electric bass's upper partials fall faster than its fundamental, as
    /// a string's damping rises with frequency: its 2nd harmonic's share of the
    /// fundamental shrinks as the note rings, the envelope both share
    /// cancelling in the ratio. Flat damping leaves the share where it was, so
    /// the test asks it to fall by a fifth, far past rounding.
    #[test]
    fn a_bass_note_darkens_as_it_rings() {
        const A1: u8 = 33;
        const DUR_S: f32 = 4.0;
        const EARLY: (f32, f32) = (0.1, 0.35);
        const LATE: (f32, f32) = (1.5, 1.75);
        // the envelope is flat only between the attack and the release
        assert!(LATE.1 < DUR_S * (1.0 - BASS_RELEASE_SHARE));
        let f = midi_freq(f32::from(A1));
        let note = bass_note(A1, DUR_S, 0.8, SAMPLE_RATE);
        let share = |(lo, hi): (f32, f32)| {
            let w = &note[onset(lo, SAMPLE_RATE)..onset(hi, SAMPLE_RATE)];
            power(w, SAMPLE_RATE, 2.0 * f64::from(f)) / power(w, SAMPLE_RATE, f64::from(f))
        };
        let (early, late) = (share(EARLY), share(LATE));
        let fall = late / early;
        assert!(
            fall < 0.8,
            "2nd harmonic's share of the fundamental {early:.4} -> {late:.4} (x{fall:.4})"
        );
    }

    /// A bass rings its 2nd and 3rd harmonics near where its playlist's basses
    /// sound them, on either side, well clear of another bass's: for the
    /// electric (LOFI-BIBLE §3), the string plucked at a fifth of its length
    /// that it replaced; for the synth, the electric (the PR that set each voice
    /// holds both).
    #[test]
    fn a_bass_notes_2nd_and_3rd_sit_near_its_playlists() {
        const A1: u8 = 33;
        const RINGING: (f32, f32) = (0.1, 0.35);
        let f = f64::from(midi_freq(f32::from(A1)));
        // the 2nd's and the 3rd's dB under the fundamental, theirs and the
        // other bass's
        for (bass, theirs, others) in [
            (BassVoice::Electric, [-15.0, -30.0], [-8.0, -16.0]),
            (BassVoice::Synth, [-6.2, -12.4], [-15.0, -30.0]),
        ] {
            let note = bass.voice()(A1, 1.0, 0.8, SAMPLE_RATE);
            let w = &note[onset(RINGING.0, SAMPLE_RATE)..onset(RINGING.1, SAMPLE_RATE)];
            let db =
                |k: f64| 10.0 * (power(w, SAMPLE_RATE, k * f) / power(w, SAMPLE_RATE, f)).log10();
            for ((k, theirs), other) in [2.0, 3.0].into_iter().zip(theirs).zip(others) {
                let level = db(k);
                // closer to theirs than halfway to the other's (opinion)
                let within = f64::abs(other - theirs) / 2.0;
                assert!(
                    (level - theirs).abs() < within,
                    "{bass:?}: harmonic {k} at {level:.1} dB, theirs {theirs}"
                );
            }
        }
    }

    /// A guitar note, as the comp plays it, loses a second what its string is
    /// set to lose at a low note's fundamental, near DC, and at the partial
    /// nearest the high band's centre: the cabinet after the string is a fixed
    /// filter, which scales each partial and leaves its fall, and the hand
    /// mutes it after the span measured. A rate within [`FALL_HEARD`] of its
    /// target passes.
    #[test]
    fn a_guitar_string_falls_at_its_set_rates() {
        const D3: u8 = 50;
        const DUR_S: f32 = 1.5;
        const SPAN_S: (f32, f32) = (0.05, 0.6);
        let note = Instrument::Guitar.voice()(D3, DUR_S, 0.6, SAMPLE_RATE);
        let f = f64::from(midi_freq(f32::from(D3)));
        let (lo, hi) = GUITAR_HIGH_BAND;
        let centre = f64::from((lo * hi).sqrt());
        let high = (centre / f).round() * f;
        for (hz, want) in [(f, GUITAR_LOW_DB_S), (high, GUITAR_HIGH_DB_S)] {
            let got = fall_db_s(&note, hz, SPAN_S);
            assert!(
                (got / f64::from(want) - 1.0).abs() < FALL_HEARD,
                "{hz:.0} Hz: {got:.1} dB/s, set to {want} dB/s"
            );
        }
    }

    /// A note stops by its end on every instrument and bass a style plays, or it
    /// ends on a click.
    #[test]
    fn a_note_stops_by_its_end() {
        const NOTES: [u8; 3] = [48, 60, 72];
        // a 16th at 80 bpm: the shorter the note, the louder it still rings
        const DUR_S: f32 = 15.0 / 80.0;
        // the most of its peak a stopped note's last millisecond holds (opinion)
        const STOPPED: f32 = 0.05;
        let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let mut rings_on = Vec::new();
        for (name, voice, _) in every_voice() {
            for midi in NOTES {
                let note = voice(midi, DUR_S, 0.6, SAMPLE_RATE);
                let last_ms = &note[note.len() - samples_at(0.001, SAMPLE_RATE)..];
                let held = peak(last_ms) / peak(&note);
                if held >= STOPPED {
                    rings_on.push(format!("{name}, MIDI {midi}: {held:.3} of its peak"));
                }
            }
        }
        assert!(
            rings_on.is_empty(),
            "still sounding at its end: {rings_on:#?}"
        );
    }

    /// A voice by its name, and the notes the tests sweep on it.
    type Swept = (String, NoteVoice, RangeInclusive<u8>);

    /// `on`, over the notes it is fitted to, or [`sweep`]'s: the saxophone's go on
    /// to E5, which the high F♯ key of "many models" sounds
    /// (<https://en.wikipedia.org/wiki/Tenor_saxophone>).
    fn swept(on: Instrument) -> Swept {
        let notes = match on {
            Instrument::Nylon => E2..=NYLON_HIGHEST,
            Instrument::Saxophone => 48..=76,
            _ => sweep(),
        };
        (format!("{on:?}"), on.voice(), notes)
    }

    /// `bass`, over the desk's [`register`] in the style that takes it highest.
    fn swept_bass(bass: BassVoice) -> Swept {
        let notes = (Style::ALL.iter())
            .filter(|style| style.sound.bass_voice == bass)
            .filter_map(|style| register(WrittenPart::Bass, &style.playing))
            .max_by_key(|notes| *notes.end())
            .expect("a style plays it");
        (format!("{bass:?} bass"), bass.voice(), notes)
    }

    /// Every bass a style plays, each once.
    fn every_bass() -> impl Iterator<Item = Swept> {
        let mut every = Vec::new();
        for &style in Style::ALL {
            if !every.contains(&style.sound.bass_voice) {
                every.push(style.sound.bass_voice);
            }
        }
        every.into_iter().map(swept_bass)
    }

    /// Every instrument and every bass a style can play.
    fn every_voice() -> impl Iterator<Item = Swept> {
        (every_instrument().into_iter().map(swept)).chain(every_bass())
    }

    /// The plucked strings and the saxophone.
    fn plucked_and_blown() -> impl Iterator<Item = Swept> {
        use Instrument::{Archtop, Guitar, Nylon, Pluck, Saxophone};
        ([Pluck, Guitar, Nylon, Archtop, Saxophone]
            .into_iter()
            .map(swept))
        .chain([swept_bass(BassVoice::Double)])
    }

    /// A softer note sounds darker, wherever it sits: the player's touch takes
    /// more of its overtones the softer it is, and what it sounds through treats
    /// either note alike.
    #[test]
    fn a_softer_note_sounds_darker() {
        // the lowest overtones, which carry most of a note's brightness
        // (opinion)
        const OVERTONES: RangeInclusive<u32> = 2..=6;
        const SOFT: f32 = 0.3;
        const HARD: f32 = 0.9;
        const DUR_S: f32 = 0.5;
        for (name, voice, notes) in plucked_and_blown() {
            for midi in notes {
                let f0 = f64::from(midi_freq(f32::from(midi)));
                let overtones = |vel| {
                    let note = voice(midi, DUR_S, vel, SAMPLE_RATE);
                    let at = |k: u32| power(&note, SAMPLE_RATE, f64::from(k) * f0);
                    OVERTONES.map(at).sum::<f64>() / at(1)
                };
                let (soft, hard) = (overtones(SOFT), overtones(HARD));
                assert!(
                    soft < hard,
                    "{name}, MIDI {midi}: overtones {soft} of the fundamental at {SOFT}, {hard} \
                     at {HARD}"
                );
            }
        }
    }

    /// The string's damping filter loses its set rates at DC and at the high
    /// band's centre, wherever the note sits, and never gains: a pole in
    /// `[0, 1)` peaks at DC, where `g` is the whole gain.
    #[test]
    fn a_guitar_loop_loses_its_set_rates_at_any_pitch() {
        // the solve's own rounding in f32, far under any rate heard (opinion)
        const SOLVED: f64 = 1e-3;
        let sr = f64::from(SAMPLE_RATE);
        let (lo, hi) = GUITAR_HIGH_BAND;
        for midi in sweep() {
            let f0 = midi_freq(f32::from(midi));
            let (g, a) = guitar_loss(f0, sr as f32);
            assert!(
                g <= 1.0 && (0.0..1.0).contains(&a),
                "MIDI {midi}: gain {g}, pole {a}"
            );
            let (g, a) = (f64::from(g), f64::from(a));
            let db_s = |hz: f64| {
                let w = std::f64::consts::TAU * hz / sr;
                let gain = g * (1.0 - a) / (1.0 - 2.0 * a * w.cos() + a * a).sqrt();
                20.0 * gain.log10() * f64::from(f0)
            };
            for (hz, want) in [
                (0.0, GUITAR_LOW_DB_S),
                (f64::from((lo * hi).sqrt()), GUITAR_HIGH_DB_S),
            ] {
                let got = db_s(hz);
                assert!(
                    (got / f64::from(want) - 1.0).abs() < SOLVED,
                    "MIDI {midi}, {hz:.0} Hz: {got:.3} dB/s, set to {want}"
                );
            }
        }
    }

    /// A guitar's string sounds its note: the tuning takes the damping filter's
    /// delay and the allpass's fraction out of the loop, so its fundamental
    /// peaks within [`NEAR_CENTS`] of the note, which the allpass's own error at
    /// these pitches is far under.
    #[test]
    fn a_guitar_string_sounds_its_note() {
        const NOTES: [u8; 2] = [48, 72];
        const DUR_S: f32 = 1.0;
        for midi in NOTES {
            let string = guitar_string(midi, samples_at(DUR_S, SAMPLE_RATE), 0.6, SAMPLE_RATE);
            let f = f64::from(midi_freq(f32::from(midi)));
            let got = peak_cents(&string, f, (-SEARCH_CENTS, SEARCH_CENTS));
            assert!(got.abs() < NEAR_CENTS, "MIDI {midi}: {got:+.2} cents");
        }
    }

    /// A rate the periods of A3, A4 and A5 divide into whole samples, so a
    /// pick's two periods put a Goertzel bin on each of their harmonics.
    const WHOLE_PERIOD_RATE: u32 = 44_000;

    /// The pick of `(midi, vel)` at [`WHOLE_PERIOD_RATE`], harmonic by
    /// harmonic under its Nyquist: each one's number, whether it has a node
    /// at the pick (`kβ` whole), and its Goertzel magnitude.
    fn pick_harmonics(midi: u8, vel: f32) -> Vec<(u32, bool, f64)> {
        let rate = f64::from(WHOLE_PERIOD_RATE);
        let f0 = f64::from(midi_freq(f32::from(midi)));
        let len = (rate / f0) as usize;
        assert_eq!(
            len as f64 * f0,
            rate,
            "MIDI {midi}: a period of whole samples"
        );
        let pick = guitar_pick(midi, vel, len, WHOLE_PERIOD_RATE);
        (1u32..)
            .take_while(|&k| f64::from(k) * f0 < rate / 2.0)
            .map(|k| {
                let at = k as f32 * GUITAR_PICK_AT;
                let node = (at.round() - at).abs() < 1e-4;
                let magnitude = power(&pick, WHOLE_PERIOD_RATE, f64::from(k) * f0).sqrt();
                (k, node, magnitude)
            })
            .collect()
    }

    /// The pick silences each harmonic with a node where it strikes, and only
    /// those: its comb, `2|sin(πkβ)|`, is zero exactly where `kβ` is whole.
    #[test]
    fn a_guitar_pick_silences_the_harmonics_with_a_node_at_it() {
        // the comb's own rounding in f32, against the fundamental (opinion)
        const SILENT: f64 = 1e-5;
        let harmonics = pick_harmonics(69, 0.6);
        let fundamental = harmonics[0].2;
        for &(k, node, magnitude) in &harmonics {
            let level = magnitude / fundamental;
            assert_eq!(
                level < SILENT,
                node,
                "harmonic {k}: {level} of the fundamental"
            );
        }
        assert!(
            harmonics.iter().any(|&(_, node, _)| node),
            "no harmonic under the Nyquist has a node at the pick"
        );
    }

    /// [`guitar_dynamic_level_lowpass`] holds its source's law at every
    /// harmonic under the Nyquist, at velocities from 0 to 1.
    #[test]
    fn the_dynamic_level_lowpass_follows_the_sources_law() {
        // f32's rounding of the law, against its f64 form (opinion)
        const ROUNDING: f32 = 1e-6;
        let top = ((SAMPLE_RATE / 2) as f32 / midi_freq(f32::from(E2))) as u32;
        for vel in [0.0f64, 0.3, 0.6, 1.0] {
            for k in 1..=top {
                let k64 = f64::from(k);
                // (1 - L)/(1 + jk) = (1 - L)(1 - jk)/(1 + k²)
                let wet = (1.0 - vel) / (1.0 + k64 * k64);
                let want = (vel.powf(4.0 / 3.0) + wet).hypot(wet * k64) as f32;
                let got = guitar_dynamic_level_lowpass(k, vel as f32);
                assert!(
                    (got - want).abs() < ROUNDING,
                    "{vel}, harmonic {k}: {got}, not {want}"
                );
            }
        }
    }

    /// Harmonic by harmonic, a pluck's pick at any velocity is its full-level
    /// pick times the dynamic-level low-pass at the harmonic's number, so a
    /// softer pluck darkens alike at every pitch.
    #[test]
    fn a_guitar_pick_takes_the_dynamic_level_lowpass_at_each_harmonic() {
        // the pick's f32 rounding, far under [`AUDIBLE_STEP_DB`] (opinion)
        const ALIKE: f64 = 1e-4;
        for midi in [57, 69, 81] {
            let full = pick_harmonics(midi, 1.0);
            for vel in [0.3, 0.6] {
                let pluck = pick_harmonics(midi, vel);
                // a harmonic with a node at the pick sounds at neither
                for (&(k, node, soft), &(_, _, hard)) in pluck.iter().zip(&full) {
                    if node {
                        continue;
                    }
                    let got = soft / hard;
                    let want = f64::from(guitar_dynamic_level_lowpass(k, vel));
                    assert!(
                        (got / want - 1.0).abs() < ALIKE,
                        "MIDI {midi} at {vel}, harmonic {k}: {got} of the full pluck's, not {want}"
                    );
                }
            }
        }
    }

    /// A piano's strings are stiff, so its partials stretch sharp of the
    /// harmonics, as [`PIANO_B`] sets: its 6th peaks within [`NEAR_CENTS`] of
    /// there, and not at the harmonic.
    #[test]
    fn a_piano_partial_sounds_stretched_by_its_strings_stiffness() {
        const C3: u8 = 48;
        const PARTIAL: f64 = 6.0;
        let note = piano_note(C3, 1.0, 0.9, SAMPLE_RATE);
        let harmonic = PARTIAL * f64::from(midi_freq(f32::from(C3)));
        let b = f64::from(PIANO_B);
        let stretch = 1200.0 * (1.0 + b * PARTIAL * PARTIAL).sqrt().log2();
        assert!(
            stretch > NEAR_CENTS,
            "stretched {stretch:.2} cents, none to tell"
        );
        // from a stretch below the harmonic to one past the stretched partial,
        // so a peak at either lies inside the search
        let got = peak_cents(&note, harmonic, (-stretch, 2.0 * stretch));
        assert!(
            (got - stretch).abs() < NEAR_CENTS,
            "{got:+.2} cents re the harmonic, stretched to {stretch:+.2}"
        );
    }

    /// A blow excites each partial by the struck string's law, `sin(nπβ)`
    /// ([`piano_partials`]), which silences one with a node where the hammer
    /// strikes: past that law, only the hammer's filter darkens a note.
    #[test]
    fn a_piano_blow_excites_each_partial_by_the_struck_strings_law() {
        const C3: u8 = 48;
        const VEL: f32 = 0.9;
        // f32's rounding of the law, against its f64 form (opinion)
        const ROUNDING: f64 = 1e-6;
        let hammer = piano_hammer(VEL);
        let fundamental = hammer(midi_freq(f32::from(C3)));
        let mut node = false;
        for (k, (hz, level)) in (1u32..).zip(piano_partials(C3, VEL)) {
            let at = f64::from(k) * f64::from(PIANO_STRIKE_AT);
            let want = (std::f64::consts::PI * at).sin();
            let got = f64::from(level / (hammer(hz) / fundamental));
            assert!(
                (got - want).abs() < ROUNDING,
                "partial {k}: {got} of the blow, not {want}"
            );
            node |= want.abs() < ROUNDING;
        }
        assert!(node, "no partial the note sounds has a node at the hammer");
    }

    /// A piano note loses, a second, what each of its two stages is set to
    /// lose (<https://ccrma.stanford.edu/~jos/pasp/Coupled_Strings.html>),
    /// read at its fundamental: its prompt sound over its first half second,
    /// where the aftersound under it barely lifts the fall, and its aftersound
    /// once the prompt sound has fallen far under it. A rate within
    /// [`FALL_HEARD`] of its target passes; a note falling at one rate, as a
    /// lone mode does, or whose two stages the spans blend, fails.
    #[test]
    fn a_piano_note_falls_at_its_set_rates() {
        const C4: u8 = 60;
        const DUR_S: f32 = 8.0;
        const PROMPT_S: (f32, f32) = (0.05, 0.5);
        const AFTER_S: (f32, f32) = (5.0, 7.0);
        // the damper only acts at the note's end
        assert!(AFTER_S.1 < DUR_S - DAMPER_S);
        let note = piano_note(C4, DUR_S, 0.6, SAMPLE_RATE);
        let f = f64::from(midi_freq(f32::from(C4)));
        for (stage, span_s, want) in [
            ("prompt sound", PROMPT_S, PIANO_FALL_DB_S),
            (
                "aftersound",
                AFTER_S,
                PIANO_FALL_DB_S * PIANO_AFTERSOUND.fall_share,
            ),
        ] {
            let got = fall_db_s(&note, f, span_s);
            assert!(
                (got / f64::from(want) - 1.0).abs() < FALL_HEARD,
                "{stage}: {got:.1} dB/s, set to {want} dB/s"
            );
        }
    }

    /// A piano note's fundamental sounds at its velocity whatever its key and
    /// however hard its blow: the hammer's filter shapes the partials over
    /// it, and a soft high note whose corner falls under its fundamental
    /// doesn't vanish from its part.
    #[test]
    fn a_piano_fundamental_sounds_at_its_velocity_whatever_its_key() {
        const NOTES: [u8; 2] = [48, 79];
        const VELS: [f32; 2] = [0.4, 0.9];
        const DUR_S: f32 = 0.1;
        let level = |midi: u8, vel: f32| {
            let note = piano_note(midi, DUR_S, vel, SAMPLE_RATE);
            let f = f64::from(midi_freq(f32::from(midi)));
            partial_db(&note, f, 0.0) - 20.0 * f64::from(vel).log10()
        };
        let levels: Vec<(u8, f32, f64)> = (NOTES.iter())
            .flat_map(|&midi| VELS.map(|vel| (midi, vel, level(midi, vel))))
            .collect();
        let (lo, hi) = (levels.iter()).fold((f64::MAX, f64::MIN), |(lo, hi), l| {
            (lo.min(l.2), hi.max(l.2))
        });
        assert!(
            hi - lo < AUDIBLE_STEP_DB,
            "fundamental re velocity: {levels:.1?}"
        );
    }

    /// The hammer's filter is the one [`piano_hammer`]'s sources derive: a
    /// blow at `v` holds the string for `x / v`, `x ∝ v^(2/(p+1))`, so it
    /// darkens as a full blow would that much higher, and far past its corner
    /// each octave falls by `2^(p+1)`.
    #[test]
    fn a_piano_hammers_filter_follows_the_felts_law() {
        const SOFT: f32 = 0.4;
        // f32's rounding of the law (opinion)
        const ROUNDING: f32 = 1e-4;
        let p = PIANO_FELT_P;
        let (full, soft) = (piano_hammer(1.0), piano_hammer(SOFT));
        let contact = SOFT.powf(2.0 / (p + 1.0)) / SOFT;
        for octave in -1..=2 {
            let hz = PIANO_HAMMER_HZ * 2f32.powi(octave);
            let (got, want) = (soft(hz), full(hz * contact));
            assert!(
                (got / want - 1.0).abs() < ROUNDING,
                "{hz} Hz at {SOFT}: {got}, not {want}"
            );
        }
        let far = 8.0 * PIANO_HAMMER_HZ;
        let (got, want) = (full(far) / full(2.0 * far), 2f32.powf(p + 1.0));
        assert!(
            (got / want - 1.0).abs() < ROUNDING,
            "an octave falls by {got}, not {want}"
        );
    }

    /// A harder blow sounds brighter, whatever its level: the hammer's felt
    /// stiffens as it is pressed
    /// (<https://ccrma.stanford.edu/~jos/pasp/Nonlinear_Spring_Model.html>),
    /// so its filter opens with the blow's velocity
    /// (<https://ccrma.stanford.edu/~jos/pasp/Commuted_Piano_Synthesis.html>).
    /// The centroid's rise shows the filter opening, on notes it opens over:
    /// one whose fundamental the corner stays under at both blows, as C6's
    /// does, keeps its partials' ratios to its fundamental's near the filter's
    /// slope.
    #[test]
    fn a_harder_piano_blow_sounds_brighter() {
        const NOTES: [u8; 2] = [48, 60];
        const SOFT: f32 = 0.3;
        const HARD: f32 = 0.9;
        // far past the centroid's rounding (opinion)
        const BRIGHTER: f32 = 1.02;
        for midi in NOTES {
            let centroid = |vel| crate::dsp::centroid_hz(&piano_note(midi, 1.0, vel, SAMPLE_RATE));
            let (soft, hard) = (centroid(SOFT), centroid(HARD));
            assert!(
                hard > BRIGHTER * soft,
                "MIDI {midi}: {soft:.0} Hz at {SOFT}, {hard:.0} Hz at {HARD}"
            );
        }
    }

    /// Every instrument a style's lead or comp can play, each once, read off the
    /// style so an instrument it gains is held where it can sound.
    fn every_instrument() -> Vec<Instrument> {
        let mut every = Vec::new();
        for &style in Style::ALL {
            let leads = style.playing.lead.instruments.iter().copied();
            let comps = style.playing.comp.iter().map(|comp| comp.instrument);
            for instrument in leads.chain(comps) {
                if !every.contains(&instrument) {
                    every.push(instrument);
                }
            }
        }
        every
    }

    #[test]
    fn instruments_are_pure_finite_and_vibe_outrings_kalimba() {
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let tail_ratio = |b: &[f32]| {
            let q = b.len() / 4;
            rms(&b[b.len() - q..]) / rms(&b[..q]).max(1e-9)
        };
        for instrument in every_instrument() {
            let voice = instrument.voice();
            let buf = voice(72, 2.0, 0.5, SAMPLE_RATE);
            assert_eq!(
                buf.len(),
                samples_at(2.0, SAMPLE_RATE),
                "{instrument:?}: wrong note length"
            );
            assert!(
                buf.iter().all(|v| v.is_finite()),
                "{instrument:?}: non-finite"
            );
            // a written song may ask any instrument for any note
            for midi in [0, 127] {
                assert!(
                    voice(midi, 0.5, 0.5, SAMPLE_RATE)
                        .iter()
                        .all(|v| v.is_finite()),
                    "{instrument:?}: MIDI {midi} non-finite"
                );
            }
            assert!(rms(&buf) > 1e-4, "{instrument:?}: silent note");
            // purity contract: identical inputs render identical buffers
            assert_eq!(
                buf,
                voice(72, 2.0, 0.5, SAMPLE_RATE),
                "{instrument:?}: impure"
            );
        }
        let (kal, vib) = (
            Instrument::Kalimba.voice()(72, 2.0, 0.5, SAMPLE_RATE),
            Instrument::Vibraphone.voice()(72, 2.0, 0.5, SAMPLE_RATE),
        );
        // the tine dies fast, the bar rings — that ordering IS the two timbres
        assert!(
            tail_ratio(&vib) > 2.0 * tail_ratio(&kal),
            "vibe tail {} must ring well past the kalimba tail {}",
            tail_ratio(&vib),
            tail_ratio(&kal)
        );
    }

    /// A chord's notes each sound as loud whatever others it holds
    /// ([`Gains`](super::super::recipe::Gains)), so a triad plays under a
    /// chord with its 7th: evened, it read farther from hiphop's playlist
    /// (#238).
    #[test]
    fn a_triad_sounds_under_a_chord_with_its_7th() {
        let notes = [48, 52, 55, 59];
        for &style in Style::ALL {
            let [triad, seventh] = [&notes[..3], &notes[..]]
                .map(|notes| mean_square_db(&chord(style.sound.chord, notes, 2.0, SAMPLE_RATE)));
            let under = seventh - triad;
            assert!(under > AUDIBLE_STEP_DB, "{style:?}: {under:.2} dB");
        }
    }

    /// Every partial the EP, the pluck, the kalimba, the vibraphone and a pad's
    /// chord sum over the fundamental sounds at its set ratio, level and fall,
    /// both read against the fundamental's, whose attack and fan it shares: one
    /// off its pitch, or that never falls, leaves the note's peak and its level
    /// where they were.
    #[test]
    fn a_voices_partials_ring_as_they_are_set() {
        const VEL: f32 = 0.6;
        // past every voice's strike, then the span its fall is read in
        const STRUCK_S: f32 = 0.01;
        const FALLEN_S: (f32, f32) = (0.11, 0.8);
        let mut off = Vec::new();
        // `note`'s partials, each `(ratio, level, rate)`, over a fundamental
        // falling at `fall`
        let mut check =
            |name: &str, note: &[f32], midi: f32, fall, partials: &[(f32, f32, f32)]| {
                let f = f64::from(midi_freq(midi));
                for &(ratio, level, rate) in partials {
                    // its level reads the same a few cents off its pitch
                    let cents =
                        peak_cents(note, f64::from(ratio) * f, (-SEARCH_CENTS, SEARCH_CENTS));
                    if cents.abs() >= NEAR_CENTS {
                        off.push(format!("{name}'s {ratio}: {cents:+.1} cents off"));
                    }
                    // struck, then where in that span it nears 1/e and a wrong
                    // rate shows
                    for from in [STRUCK_S, rate.recip().clamp(FALLEN_S.0, FALLEN_S.1)] {
                        let want =
                            want_partial_db(level, rate, from) - want_partial_db(1.0, fall, from);
                        let got = partial_db(note, f64::from(ratio) * f, from)
                            - partial_db(note, f, from);
                        let near = (got - want).abs() < AUDIBLE_STEP_DB;
                        if !near {
                            off.push(format!(
                                "{name}'s {ratio}, {from:.2} s in: {got:.1} dB, set to {want:.1}"
                            ));
                        }
                    }
                }
            };
        // a note held past the span its fall is read in
        let play = |instrument: Instrument, midi: f32, vel| {
            instrument.voice()(midi as u8, 1.0, vel, SAMPLE_RATE)
        };
        // the velocity near `VEL` whose breath, jittered by `mix`, is its
        // span's middle
        let mid_breath = |mix: f32| ((VEL * mix).floor() + 0.5) / mix;

        const A4: f32 = 69.0;
        let h2 = EP_VEL_H2_BASE + EP_VEL_H2_GAIN * VEL * VEL;
        check(
            "the EP",
            &play(Instrument::EpVel, EP_REF_MIDI, VEL),
            EP_REF_MIDI,
            EP_RATE,
            &[(2.0, h2, 2.0 * EP_RATE), (3.0, EP_H3_LEVEL, 3.0 * EP_RATE)],
        );
        // up the keys its harmonics fall faster with it
        let (octave_up, fall) = (EP_REF_MIDI + 12.0, EP_RATE * EP_PITCH_POW.exp2());
        check(
            "the EP an octave up",
            &play(Instrument::EpVel, octave_up, VEL),
            octave_up,
            fall,
            &[(2.0, h2, 2.0 * fall), (3.0, EP_H3_LEVEL, 3.0 * fall)],
        );
        let vel = mid_breath(PLUCK_BREATH_MIX);
        let fall = PLUCK_DECAY * (PLUCK_BREATH_BASE + PLUCK_BREATH_SPAN / 2.0);
        let h2 = PLUCK_H2_BASE + PLUCK_H2_VEL * vel;
        check(
            "the pluck",
            &play(Instrument::Pluck, PLUCK_REF_MIDI, vel),
            PLUCK_REF_MIDI,
            fall,
            &[
                (2.0, h2, fall * PLUCK_H2_DECAY_K),
                (PLUCK_H3_RATIO, PLUCK_H3_LEVEL, fall * PLUCK_H3_DECAY_K),
                (PLUCK_H4_RATIO, PLUCK_H4_LEVEL, PLUCK_H4_RATE),
            ],
        );
        let vel = mid_breath(KALIMBA_BREATH_MIX);
        let fall = KALIMBA_DECAY * (KALIMBA_BREATH_BASE + KALIMBA_BREATH_SPAN / 2.0);
        let h2_rate = fall * KALIMBA_H2_DECAY_K + KALIMBA_H2_DECAY_ADD;
        check(
            "the kalimba",
            &play(Instrument::Kalimba, KALIMBA_REF_MIDI, vel),
            KALIMBA_REF_MIDI,
            fall,
            &[
                (KALIMBA_H2_RATIO, KALIMBA_H2_LEVEL, h2_rate),
                (KALIMBA_H3_RATIO, KALIMBA_H3_LEVEL, KALIMBA_H3_RATE),
            ],
        );
        let h2 = VIBE_H2_BASE + VIBE_H2_VEL * VEL;
        let h2_rate = VIBE_DECAY * VIBE_H2_DECAY_K + VIBE_H2_DECAY_ADD;
        check(
            "the vibraphone",
            &play(Instrument::Vibraphone, VIBE_REF_MIDI, VEL),
            VIBE_REF_MIDI,
            VIBE_DECAY,
            &[
                (VIBE_H2_RATIO, h2, h2_rate),
                (VIBE_H3_RATIO, VIBE_H3_LEVEL, VIBE_H3_RATE),
            ],
        );
        for &style in Style::ALL {
            let tone = style.sound.chord;
            check(
                &format!("{style:?}'s chord"),
                &chord(tone, &[A4 as u8; 4], 1.0, SAMPLE_RATE),
                A4,
                0.0,
                &[(2.0, tone.h2, 0.0), (3.0, tone.h3, 0.0)],
            );
        }
        assert!(off.is_empty(), "partials off as they are set: {off:#?}");
    }

    /// A written song may ask any instrument or bass for any note, and a wind's
    /// lasts as long as its breath.
    #[test]
    fn the_lowest_note_dies_away_on_every_bass_and_instrument_not_blown() {
        const HELD_S: f32 = 8.0;
        // before the longest release, the electric bass's
        let open = samples_at(HELD_S * (1.0 - BASS_RELEASE_SHARE), SAMPLE_RATE);
        let instruments = every_instrument().into_iter().filter(|on| !on.blown());
        for (name, voice, _) in instruments.map(swept).chain(every_bass()) {
            let note = voice(0, HELD_S, 0.8, SAMPLE_RATE);
            let second = SAMPLE_RATE as usize;
            let (first, last) = (&note[..second], &note[open - second..open]);
            assert!(mean_square_db(last) < mean_square_db(first), "{name}");
        }
    }

    /// A plucked or struck note's fundamental starts at its velocity times its
    /// voice's level and falls at its voice's set rate, within [`FALL_HEARD`]
    /// of it whatever breath its velocity draws, and faster by the set share an
    /// octave up.
    #[test]
    fn a_struck_note_starts_at_its_set_level_and_falls_at_its_set_rate() {
        const VELS: [f32; 3] = [0.3, 0.6, 0.9];
        const SPAN_S: (f32, f32) = (0.05, 1.5);
        // over how far a fan's ripple moves a slope, under an octave's share
        // (opinion)
        const SHARE_NEAR: f64 = 0.05;
        let mut off = Vec::new();
        for (instrument, midi, level, want_up, decay) in [
            (
                Instrument::Pluck,
                PLUCK_REF_MIDI,
                PLUCK_LEVEL,
                1.0 + 12.0 * PLUCK_PITCH_K,
                PLUCK_DECAY,
            ),
            (
                Instrument::Kalimba,
                KALIMBA_REF_MIDI,
                KALIMBA_LEVEL,
                1.0 + 12.0 * KALIMBA_PITCH_K,
                KALIMBA_DECAY,
            ),
            (
                Instrument::Vibraphone,
                VIBE_REF_MIDI,
                VIBE_LEVEL,
                1.0 + 12.0 * VIBE_PITCH_K,
                VIBE_DECAY,
            ),
            (
                Instrument::EpVel,
                EP_REF_MIDI,
                EP_LEVEL,
                2.0_f32.powf(EP_PITCH_POW),
                EP_RATE,
            ),
        ] {
            let want = want_partial_db(1.0, decay, 0.0) - want_partial_db(1.0, decay, 1.0);
            for vel in VELS {
                let read = |midi: f32, decay: f32| {
                    let f = f64::from(midi_freq(midi));
                    // held past the span, so a damper falls outside it
                    let note =
                        instrument.voice()(midi as u8, SPAN_S.1 + DAMPER_S, vel, SAMPLE_RATE);
                    let start =
                        partial_db(&note, f, 0.0) - want_partial_db(vel * level, decay, 0.0);
                    (start, -fall_db_s(&note, f, SPAN_S))
                };
                let ((start, fall), (start_up, fall_up)) =
                    (read(midi, decay), read(midi + 12.0, decay * want_up));
                let up = fall_up / fall;
                let near = start.abs() < AUDIBLE_STEP_DB
                    && start_up.abs() < AUDIBLE_STEP_DB
                    && (fall / want - 1.0).abs() < FALL_HEARD
                    && (up / f64::from(want_up) - 1.0).abs() < SHARE_NEAR;
                if !near {
                    off.push(format!(
                        "{instrument:?} at {vel}: {start:+.1} dB re its set level, {start_up:+.1} \
                         an octave up, falling {fall:.1} dB/s for {want:.1}, x{up:.2} an octave \
                         up for x{want_up:.2}"
                    ));
                }
            }
        }
        assert!(off.is_empty(), "{off:#?}");
    }

    /// The vibraphone's fan turns within its set rates at every velocity: one
    /// near a stop leaves a plain bar, one at an audible rate rings it.
    #[test]
    fn a_vibraphones_fan_turns_within_its_set_rates() {
        const DUR_S: f32 = 4.0;
        const READS_HZ: u32 = 50;
        const STEP_HZ: f64 = 0.1;
        let f = f64::from(midi_freq(VIBE_REF_MIDI));
        let set = f64::from(VIBE_TREM_BASE_HZ)..f64::from(VIBE_TREM_BASE_HZ + VIBE_TREM_SPAN_HZ);
        for vel in [0.3, 0.5, 0.6, 0.9] {
            let note = vibe_note(VIBE_REF_MIDI as u8, DUR_S, vel, SAMPLE_RATE);
            // the fundamental's level over its set fall, about its mean
            let mut ripple: Vec<f64> = (0..((DUR_S - WINDOW_S) * READS_HZ as f32) as u32)
                .map(|k| k as f32 / READS_HZ as f32)
                .map(|t| partial_db(&note, f, t) - want_partial_db(1.0, VIBE_DECAY, t))
                .collect();
            let mean = ripple.iter().sum::<f64>() / ripple.len() as f64;
            ripple.iter_mut().for_each(|db| *db -= mean);
            let ripple = hann(&ripple);
            let rate = (1..(f64::from(READS_HZ / 2) / STEP_HZ) as u32)
                .map(|k| f64::from(k) * STEP_HZ)
                .max_by(|&a, &b| {
                    power(&ripple, READS_HZ, a).total_cmp(&power(&ripple, READS_HZ, b))
                })
                .unwrap();
            assert!(
                rate > set.start - STEP_HZ && rate < set.end + STEP_HZ,
                "at {vel} the fan turns at {rate:.1} Hz, set to {set:?}"
            );
        }
    }

    /// A struck note's noise starts at its set level, times its velocity, and
    /// falls at its set decay: one that dies in a sample, or holds, leaves the
    /// note's level where it was.
    #[test]
    fn a_strike_sounds_at_its_set_level_and_falls_at_its_set_decay() {
        const VEL: f32 = 0.6;
        for (name, set) in [
            ("pick", PLUCK_PICK),
            ("thump", KALIMBA_THUMP),
            ("mallet", VIBE_MALLET),
            ("nylon's finger", nylon::NYLON.finger),
            ("archtop's finger", archtop::ARCHTOP.finger),
            ("double bass's finger", double_bass::DOUBLE_BASS.finger),
        ] {
            let half_s = set.len_s / 2.0;
            let got = burst_db(half_s, |i| {
                let mut buf = vec![0.0; samples_at(set.len_s, SAMPLE_RATE)];
                strike(&mut buf, set, i as u8, VEL, SAMPLE_RATE);
                buf
            });
            let want = want_burst_db(set.level * VEL, set.decay, set.band, half_s);
            assert!(
                (got.iter().zip(want)).all(|(got, want)| (got - want).abs() < BURST_NEAR_DB),
                "the {name} holds {got:.1?} dB over each {half_s} s, set to {want:.1?}"
            );
        }
    }

    /// A pad's chord fades in, each note's attack a step longer than the
    /// last's: a note with no attack enters on a click.
    #[test]
    fn a_pads_chord_fades_in_each_note_slower_than_the_last() {
        // no two of their first three harmonics sound within a window's reach
        const CHORD: [u8; 4] = [57, 62, 66, 71];
        for &style in Style::ALL {
            let tone = style.sound.chord;
            let sound = chord(tone, &CHORD, 1.0, SAMPLE_RATE);
            let halfway = tone.attack_s / 2.0;
            for (i, midi) in (0u8..).zip(CHORD) {
                let attack = tone.attack_s + tone.attack_step_s * f32::from(i);
                let want = 20.0 * f64::from(halfway / attack).log10();
                let f = f64::from(midi_freq(f32::from(midi)));
                let got = partial_db(&sound, f, halfway - WINDOW_S / 2.0);
                assert!(
                    (got - want).abs() < AUDIBLE_STEP_DB,
                    "{style:?}'s note {i}, {halfway} s in: {got:.1} dB, set to {want:.1}"
                );
            }
        }
    }

    /// A pad's chord rings past its bar by its tone's ring, its release falling
    /// over it, so the next one enters over it: one cut at its bar leaves a
    /// hole between chords.
    #[test]
    fn a_pads_chord_rings_past_its_bar() {
        const BAR_S: f32 = 3.0;
        for &style in Style::ALL {
            let tone = style.sound.chord;
            let sound = chord(tone, &[69; 4], BAR_S, SAMPLE_RATE);
            assert_eq!(sound.len(), samples_at(BAR_S + tone.ring_s, SAMPLE_RATE));
            let left = tone.ring_s / 2.0;
            let want = 20.0 * f64::from(4.0 * (left / tone.release_s).min(1.0)).log10();
            let f = f64::from(midi_freq(69.0));
            let got = partial_db(&sound, f, BAR_S + left - WINDOW_S / 2.0);
            assert!(
                (got - want).abs() < AUDIBLE_STEP_DB,
                "{style:?}'s chord, halfway through its ring: {got:.1} dB, set to {want:.1}"
            );
        }
    }

    /// Every voice that sounds a pitch, each instrument, each style's chord,
    /// each bass, the kick and the snare, peaks at a rate above the ratified
    /// one where it does at the ratified one, finite at both: one that kept
    /// counting `SAMPLE_RATE` would sound off its pitch.
    #[test]
    fn a_voice_at_48_khz_peaks_where_it_does_at_the_ratified_rate() {
        const RATE: u32 = 48_000;
        let peak_hz = |buf: &[f32], sr: u32, (lo, hi): (f64, f64)| {
            let bins = ((hi - lo) * 4.0) as usize;
            (0..=bins)
                .map(|k| lo + k as f64 / 4.0)
                .max_by(|&a, &b| power(buf, sr, a).total_cmp(&power(buf, sr, b)))
                .unwrap()
        };
        // each wide enough to hold the pitch a voice that kept counting
        // `SAMPLE_RATE` would sound at `RATE`
        let a4 = (400.0, 520.0);
        type Render = Box<dyn Fn(u32) -> Vec<f32>>;
        let mut voices: Vec<(String, Render, (f64, f64))> = Vec::new();
        let note = |voice: NoteVoice| -> Render { Box::new(move |sr| voice(69, 1.0, 0.8, sr)) };
        for (name, voice, _) in every_voice() {
            voices.push((name, note(voice), a4));
        }
        for &style in Style::ALL {
            let tone = style.sound.chord;
            let render = move |sr| chord(tone, &[69; 4], 1.0, sr);
            voices.push((format!("{style:?} chord"), Box::new(render), a4));
        }
        for (name, kind, band) in [
            ("kick", DrumKind::Kick, (30.0, 200.0)),
            ("snare", DrumKind::Snare, (280.0, 340.0)),
        ] {
            let hit = move |sr| drum_hit(&mut NoiseStream::new(3), kind, &Kit::UNIT, sr);
            voices.push((name.into(), Box::new(hit), band));
        }
        for (name, render, (lo, hi)) in voices {
            let [want, got] = [SAMPLE_RATE, RATE].map(|sr| {
                let buf = render(sr);
                // a NaN power would tie every bin, leaving the last the peak
                assert!(
                    buf.iter().all(|v| v.is_finite()),
                    "{name} at {sr} Hz: non-finite"
                );
                peak_hz(&buf, sr, (lo, hi))
            });
            // a peak on the band's edge is no pitch in it, which any rate
            // would pass
            assert!(want > lo && want < hi, "{name}: no pitch in {lo}-{hi} Hz");
            assert!(
                (got - want).abs() <= 1.0,
                "{name}: {got} Hz at {RATE} vs {want} Hz"
            );
        }
    }

    /// Every instrument plays each note as loud at a rate above the ratified one
    /// as at the ratified one.
    #[test]
    fn a_note_at_96_khz_is_as_loud_as_at_the_ratified_rate() {
        const RATE: u32 = 96_000;
        // just past what they stray by, the guitar's high notes the most; far
        // under `AUDIBLE_STEP_DB` (opinion)
        const STRAY_DB: f64 = 0.2;
        let mut off = Vec::new();
        for instrument in every_instrument() {
            let voice = instrument.voice();
            for midi in sweep() {
                let [ratified, at] =
                    [SAMPLE_RATE, RATE].map(|sr| mean_square_db(&voice(midi, 0.9, 0.6, sr)));
                // a NaN level would compare under any bound
                let stray = (at - ratified).abs();
                if !stray.is_finite() || stray > STRAY_DB {
                    off.push(format!(
                        "{instrument:?}, MIDI {midi}: {at:.2} vs {ratified:.2} dB"
                    ));
                }
            }
        }
        assert!(off.is_empty(), "notes play apart at {RATE} Hz: {off:#?}");
    }

    /// A note sounds as loud as its neighbours, a step a listener reads from
    /// neither: no draw decides a note's level, and no peak of what it sounds
    /// through lifts one, so a part never jumps note to note.
    #[test]
    fn a_note_sounds_as_loud_as_its_neighbours() {
        for (name, voice, notes) in every_voice() {
            let levels: Vec<f64> = (notes.clone())
                .map(|midi| mean_square_db(&voice(midi, 0.9, 0.6, SAMPLE_RATE)))
                .collect();
            for (midi, two) in notes.skip(1).zip(levels.windows(2)) {
                assert!(
                    (two[1] - two[0]).abs() < AUDIBLE_STEP_DB,
                    "{name}, MIDI {midi}: {:.2} dB, {:.2} a semitone under",
                    two[1],
                    two[0]
                );
            }
        }
    }

    /// Each of a kit's factors stretches the fall, or moves the noise's band,
    /// of the pieces it names and leaves every other piece's hit as it was: a
    /// factor wired to another piece sounds a kit its span wasn't drawn for.
    #[test]
    fn each_kit_factor_moves_only_its_pieces() {
        let hit = |kind, kit: &Kit| drum_hit(&mut NoiseStream::new(4), kind, kit, SAMPLE_RATE);
        // a measure moves with its factor, not in proportion to it, so a
        // factor of `by` need only take it past `rise` times the voice's own
        let (by, rise) = (1.5, 1.25);
        let moves_only = |kit: Kit, pieces: &[DrumKind], measure: fn(&[f32]) -> f32| {
            for kind in DrumKind::ALL {
                let (was, now) = (hit(kind, &Kit::UNIT), hit(kind, &kit));
                if pieces.contains(&kind) {
                    let (was, now) = (measure(&was), measure(&now));
                    assert!(now > rise * was, "{kit:?} {kind:?}: {was} to {now}");
                } else {
                    assert!(was == now, "{kit:?} moved {kind:?}");
                }
            }
        };
        let hats = [DrumKind::Hat, DrumKind::OpenHat];
        let unit = Kit::UNIT;
        let falls: [(Kit, &[DrumKind]); 3] = [
            (
                Kit {
                    kick_fall: by,
                    ..unit
                },
                &[DrumKind::Kick],
            ),
            (
                Kit {
                    snare_fall: by,
                    ..unit
                },
                &[DrumKind::Snare],
            ),
            (
                Kit {
                    hat_fall: by,
                    ..unit
                },
                &hats,
            ),
        ];
        // a fall is stretched whole: a hit left at its voice's own length cuts
        // the longer fall short
        let length = |hit: &[f32]| hit.len() as f32;
        for (kit, pieces) in falls {
            moves_only(kit, pieces, fall_s);
            moves_only(kit, pieces, length);
        }
        let centroid = |hit: &[f32]| crate::dsp::centroid_hz(hit);
        moves_only(
            Kit {
                snare_band: by,
                ..unit
            },
            &[DrumKind::Snare],
            centroid,
        );
        moves_only(
            Kit {
                hat_band: by,
                ..unit
            },
            &hats,
            centroid,
        );
    }

    /// A drum strikes fresh noise each hit: one the same every hit reads as a
    /// machine (opinion).
    #[test]
    fn a_drum_strikes_fresh_noise_each_hit() {
        let mut rng = NoiseStream::new(0);
        for kind in DrumKind::ALL {
            let first = drum_hit(&mut rng, kind, &Kit::UNIT, SAMPLE_RATE);
            assert_ne!(
                first,
                drum_hit(&mut rng, kind, &Kit::UNIT, SAMPLE_RATE),
                "{kind:?}"
            );
        }
    }

    /// How many hits a level is read over, since one's strays by its draws.
    pub(super) const STRUCK: usize = 64;

    /// Every hit is as loud at a rate above the ratified one as at the ratified
    /// one: noise set by the sample rather than by the second would be quieter
    /// in its band there.
    #[test]
    fn a_hit_at_96_khz_is_as_loud_as_at_the_ratified_rate() {
        const RATE: u32 = 96_000;
        for kind in DrumKind::ALL {
            let [ratified, at] = [SAMPLE_RATE, RATE].map(|sr| {
                let mut noise = NoiseStream::new(1);
                let struck = (0..STRUCK).flat_map(|_| drum_hit(&mut noise, kind, &Kit::UNIT, sr));
                mean_square_db(&struck.collect::<Vec<f32>>())
            });
            assert!(
                (at - ratified).abs() < AUDIBLE_STEP_DB,
                "{kind:?}: {at:.2} vs {ratified:.2} dB"
            );
        }
    }

    /// Every hit falls to silence over its last millisecond: an open hat is
    /// cut while it sounds, and a cut without the choke's fade clicks.
    #[test]
    fn every_hit_ends_in_silence() {
        let ms = samples_at(0.001, SAMPLE_RATE);
        let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let mut rng = NoiseStream::new(1);
        for kind in DrumKind::ALL {
            let hit = drum_hit(&mut rng, kind, &Kit::UNIT, SAMPLE_RATE);
            let (end, top) = (peak(&hit[hit.len() - ms..]), peak(&hit));
            assert!(
                end < 1e-3 * top,
                "{kind:?}: {end} at its end, {top} at its peak"
            );
        }
    }

    /// A cross-stick's noise outlasts its knock: LAION-CLAP hears a recorded one
    /// cut down to its tones as nearest a bongo (the PR that added the voice
    /// holds the measure).
    #[test]
    fn a_cross_stick_rattles_after_its_knock() {
        let mut noise = NoiseStream::new(1);
        let left: Vec<f32> = (0..STRUCK)
            .flat_map(|_| {
                let hit = CROSS_STICK.hit(&mut noise, 1.0, 1.0, SAMPLE_RATE);
                hit[samples_at(0.05, SAMPLE_RATE)..samples_at(0.09, SAMPLE_RATE)].to_vec()
            })
            .collect();
        let modes = CROSS_STICK.body.expect("a stick knocks on a shell").modes;
        let top = modes.iter().fold(0.0f32, |top, mode| top.max(mode.hz));
        let over = band_db(&left, (top * 1.2, ROLLOFF_HZ)) - band_db(&left, (0.0, top * 1.2));
        assert!(over > 0.0, "{over:.1} dB over its tones' band");
    }

    /// A choke fades the last [`CHOKE_S`] of a hit that still sounds, no step
    /// of the fade past a raised cosine's steepest: one that starts on a step
    /// clicks where it starts.
    #[test]
    fn a_choke_fades_without_a_step() {
        let len = samples_at(CHOKE_S, SAMPLE_RATE);
        let mut hit = vec![1.0f32; 2 * len];
        choke(&mut hit, SAMPLE_RATE);
        assert!(hit[..len].iter().all(|&v| v == 1.0), "faded before its end");
        // f32's rounding of the cosine (opinion)
        const ROUNDING: f32 = 1e-6;
        let steepest = std::f32::consts::FRAC_PI_2 / len as f32;
        for (i, two) in hit.windows(2).enumerate() {
            let step = two[0] - two[1];
            assert!(
                (-ROUNDING..steepest + ROUNDING).contains(&step),
                "a step of {step} at {i}"
            );
        }
        let end = hit[2 * len - 1];
        assert!(end < steepest, "{end} left at its end");
    }

    /// A drum's body rings each of its modes at its tune, its level and its
    /// pace, read a mode at a time, the noise silent.
    #[test]
    fn a_drums_mode_rings_at_its_bodys_tune_level_and_pace() {
        // past the attack's rise
        const FROM_S: f32 = 0.02;
        let body = SNARE.body.expect("the snare has a shell");
        let loudest = body.modes.iter().map(|m| m.db).fold(f32::MIN, f32::max);
        assert_eq!(loudest, 0.0, "the body's level is its loudest mode's");
        for mode in body.modes {
            let one = Drum {
                body: Some(Body {
                    modes: std::slice::from_ref(mode),
                    ..body
                }),
                noise: Noise {
                    level: 0.0,
                    ..SNARE.noise
                },
                ..SNARE
            };
            let hit = one.hit(&mut NoiseStream::new(0), 1.0, 1.0, SAMPLE_RATE);
            let hz = f64::from(mode.hz * body.tune);
            let level = gain_of_db(f64::from(mode.db)) as f32 * body.level;
            for from in [FROM_S, FROM_S + WINDOW_S] {
                let got = partial_db(&hit, hz, from);
                let want = want_partial_db(level, mode.rate * body.pace, from);
                assert!(
                    (got - want).abs() < AUDIBLE_STEP_DB,
                    "the {hz:.0} Hz mode, {from} s in: {got:.1} dB, set to {want:.1}"
                );
            }
        }
    }

    /// A hit's factors stretch every fall in its drum and its length alike, and
    /// raise its noise's band whole: the hit is the one a drum set so plays.
    #[test]
    fn a_hits_factors_stretch_and_raise_its_whole_drum() {
        const FALL: f32 = 1.5;
        const BAND: f32 = 1.2;
        // f32's rounding (opinion)
        const ROUNDING: f32 = 1e-4;
        for (name, drum) in [("snare", SNARE), ("hat", HAT)] {
            let got = drum.hit(&mut NoiseStream::new(6), FALL, BAND, SAMPLE_RATE);
            let set = Drum {
                len_s: drum.len_s * FALL,
                attack_s: drum.attack_s,
                body: drum.body.map(|body| Body {
                    pace: body.pace / FALL,
                    ..body
                }),
                noise: Noise {
                    lo_hz: drum.noise.lo_hz * BAND,
                    hi_hz: drum.noise.hi_hz * BAND,
                    decay: drum.noise.decay / FALL,
                    ..drum.noise
                },
            };
            let want = set.hit(&mut NoiseStream::new(6), 1.0, 1.0, SAMPLE_RATE);
            assert_eq!(got.len(), want.len(), "{name}");
            let near = (got.iter().zip(&want)).all(|(a, b)| (a - b).abs() < ROUNDING);
            assert!(near, "{name} isn't the drum set so");
        }
    }

    /// The snare and the hats, body and noise alike, rise over their
    /// `attack_s`: a mode or noise struck in an instant peaked in its first
    /// cycle.
    #[test]
    fn the_snare_and_the_hats_rise_over_their_attack() {
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let mut rng = NoiseStream::new(2);
        for (name, drum) in [("snare", &SNARE), ("hat", &HAT), ("open hat", &OPEN_HAT)] {
            let hit = drum.hit(&mut rng, 1.0, 1.0, SAMPLE_RATE);
            let at = |attacks: f32| samples_at(attacks * drum.attack_s, SAMPLE_RATE);
            let (first, later) = (rms(&hit[..at(0.25)]), rms(&hit[at(1.0)..at(2.0)]));
            assert!(
                first < 0.5 * later,
                "{name}: {first} over its first quarter attack_s, {later} from one attack_s to two"
            );
        }
    }

    /// How long `hit` takes from its peak to fall 20 dB, its level read
    /// over 3 ms windows; the rest of it, if it never does.
    fn fall_s(hit: &[f32]) -> f32 {
        let env: Vec<f32> = hit.iter().map(|v| v.abs()).collect();
        let smooth: Vec<f32> = (env.windows(samples_at(0.003, SAMPLE_RATE)))
            .map(|w| w.iter().sum())
            .collect();
        let top = smooth.iter().copied().fold(0.0, f32::max);
        let at = smooth.iter().position(|&v| v == top).unwrap_or(0);
        let below = smooth[at..]
            .iter()
            .position(|&v| v < 0.1 * top)
            .unwrap_or(smooth.len() - at);
        below as f32 / SAMPLE_RATE as f32
    }

    /// The power of `window` that sounds in `[lo_hz, hi_hz)`, in dB of all
    /// of it.
    pub(super) fn band_db(window: &[f32], (lo_hz, hi_hz): (f32, f32)) -> f32 {
        10.0 * crate::dsp::band_energy_share(window, lo_hz, hi_hz).log10()
    }

    /// Where the playlist's kicks knock (the PR that set the kick holds their
    /// spectrum).
    const KNOCK_HZ: (f32, f32) = (120.0, 250.0);

    /// A kick holds near its peak through its hold, then falls, as the
    /// playlist's kicks do (the PR that set it holds their fall), however far
    /// its kit stretches both: one that falls from its first cycle loses the
    /// body they hold.
    #[test]
    fn a_kick_holds_its_level_then_falls() {
        // how far a held level may move, and the least a fall drops it
        // (opinion)
        const HELD_DB: f64 = 3.0;
        const FALLEN_DB: f64 = 10.0;
        for fall in [1.0, 1.5] {
            let kick = kick(&mut NoiseStream::new(5), fall, SAMPLE_RATE);
            // a cycle of the floor, the sub's longest, so each window holds at
            // least one of its cycles
            let cycle = KICK_FLOOR_HZ.recip();
            let level = |at: f32| {
                let from = samples_at(at, SAMPLE_RATE);
                mean_square_db(&kick[from..from + samples_at(cycle, SAMPLE_RATE)])
            };
            let hold = KICK_HOLD_S * fall;
            let (front, held, fallen) = (
                level(0.0),
                level(hold - cycle),
                level(hold + 2.0 * cycle * fall),
            );
            assert!(
                (front - held).abs() < HELD_DB,
                "x{fall}: {front:.1} dB at its front, {held:.1} at its hold's end"
            );
            assert!(
                held - fallen > FALLEN_DB,
                "x{fall}: {held:.1} dB at its hold's end, {fallen:.1} after"
            );
        }
    }

    /// Past its click, a kick's pitch sounds over its sub, where the
    /// playlist's kicks knock: a sweep that starts under it knocks nowhere.
    #[test]
    fn a_kick_knocks_over_its_sub() {
        let kick = drum_hit(
            &mut NoiseStream::new(5),
            DrumKind::Kick,
            &Kit::UNIT,
            SAMPLE_RATE,
        );
        let from = samples_at(KICK_CLICK_S, SAMPLE_RATE);
        // two cycles of the knock's floor
        let past_click = &kick[from..from + samples_at(2.0 / KNOCK_HZ.0, SAMPLE_RATE)];
        let knock = band_db(past_click, KNOCK_HZ);
        // half its power, so the knock is what sounds there (opinion)
        assert!(knock > -3.0, "{knock:.1} dB in the knock past the click");
    }

    /// A kick's click is dark, as the playlist's kicks' are (the PR that set
    /// it holds their spectrum, and a white click's): a white click put the
    /// kick's top where theirs hold almost nothing.
    #[test]
    fn a_kicks_click_is_dark() {
        let kick = drum_hit(
            &mut NoiseStream::new(5),
            DrumKind::Kick,
            &Kit::UNIT,
            SAMPLE_RATE,
        );
        let top = band_db(&kick, (4000.0, SAMPLE_RATE as f32 / 2.0));
        // a thousandth of a white click's share of the hit alone (opinion)
        assert!(top < -50.0, "{top:.1} dB over 4 kHz");
    }

    /// A kick's click starts at its set level on the kick's front and falls
    /// from there at its set rate: two kicks part by their clicks alone.
    #[test]
    fn a_kicks_click_falls_from_its_front() {
        const SPAN_S: f32 = 0.002;
        let mut rng = NoiseStream::new(5);
        let got = burst_db(SPAN_S, |_| {
            let [a, b] = std::array::from_fn(|_| kick(&mut rng, 1.0, SAMPLE_RATE));
            a.iter().zip(&b).map(|(a, b)| a - b).collect()
        });
        // two clicks, each its own noise, add in power
        let level = KICK_CLICK_LEVEL * std::f32::consts::SQRT_2;
        let want = want_burst_db(level, KICK_CLICK_RATE, (0.0, KICK_CLICK_HZ), SPAN_S);
        assert!(
            (got.iter().zip(want)).all(|(got, want)| (got - want).abs() < BURST_NEAR_DB),
            "a click holds {got:.1?} dB over each {SPAN_S} s, set to {want:.1?}"
        );
    }

    /// The snare's shell rings over the kick's knock and its wires reach past
    /// 4 kHz, as the playlist's snares' do (the PR that set them holds their
    /// spectrum, and the untuned snare's): the recorded kit's modes, untuned,
    /// rang in the knock, and wires cut at 48 dB an octave past 2.2 kHz
    /// stopped short of 4 kHz.
    #[test]
    fn a_snare_is_clear_of_the_knock_and_its_wires_reach_the_top() {
        let snare = drum_hit(
            &mut NoiseStream::new(5),
            DrumKind::Snare,
            &Kit::UNIT,
            SAMPLE_RATE,
        );
        let (knock, top) = (band_db(&snare, KNOCK_HZ), band_db(&snare, (4000.0, 8000.0)));
        // a hundredth and a thousandth, each well clear of the untuned
        // snare's (opinion)
        assert!(knock < -20.0, "{knock:.1} dB in the knock");
        assert!(top > -30.0, "{top:.1} dB at 4-8 kHz");
    }

    /// A closed hat is short and clear of the low mids, as the playlist's
    /// hats are: a hat with a 6 dB an octave skirt rang into them.
    #[test]
    fn a_closed_hat_is_short_and_clear_of_the_low_mids() {
        // the playlist's hats' fall and their level in the low mids, under
        // their whole, as Logic Pro's split reads six of its tracks (the PR
        // that set the hat holds them)
        const THEIR_FALL_S: f32 = 0.027;
        const THEIR_LOW_MIDS_DB: f32 = -27.5;
        const LOW_MIDS_HZ: (f32, f32) = (500.0, 1000.0);
        let hat = drum_hit(
            &mut NoiseStream::new(5),
            DrumKind::Hat,
            &Kit::UNIT,
            SAMPLE_RATE,
        );
        let (fall, low_mids) = (fall_s(&hat), band_db(&hat, LOW_MIDS_HZ));
        // 10 ms over theirs is a hat that rings (opinion)
        assert!(
            fall < THEIR_FALL_S + 0.01,
            "a closed hat falls 20 dB in {fall:.3} s"
        );
        assert!(
            low_mids < THEIR_LOW_MIDS_DB,
            "{low_mids:.1} dB in the low mids"
        );
    }

    /// The hat's band, at the highest a kit raises it, centers under the
    /// lowest corner the drums' chain low-passes at: a hat that started at
    /// the corner, as one did, played little the chain lets through.
    #[test]
    fn a_hat_sounds_under_the_drums_chain() {
        let corner = (Style::ALL.iter())
            .map(|style| style.sound.drums.cutoff_hz)
            .fold(ROLLOFF_HZ, f32::min);
        let Noise { lo_hz, hi_hz, .. } = HAT.noise;
        let center = (lo_hz * hi_hz).sqrt() * highest_hat_band();
        assert!(center < corner, "{center} Hz under {corner} Hz");
    }

    /// Pops spread in level as the ticks in the hiphop references' bare
    /// openings do (LOFI-BIBLE.md §3, Texture), fall as fast, hold most of
    /// their power about the octave those are loudest in, and part in timbre.
    #[test]
    fn a_pop_is_a_tracks_tick() {
        let mut rng = NoiseStream::new(6);
        let pops: Vec<Vec<f32>> = (0..4000)
            .map(|_| crackle_pop(&mut rng, HIPHOP.sound.pop_peak_db, SAMPLE_RATE))
            .collect();
        let mut peaks: Vec<f64> = (pops.iter())
            .map(|pop| pop.iter().fold(0.0f32, |m, v| m.max(v.abs())))
            .map(|peak| 20.0 * f64::from(peak).log10())
            .collect();
        peaks.sort_by(f64::total_cmp);
        let at = |share: f64| peaks[(share * peaks.len() as f64) as usize];
        // the ticks' 10th and 90th percentiles over their median
        let spread = [0.1, 0.9].map(|share| at(share) - at(0.5));
        for (got, want) in spread.into_iter().zip([-13.0, 11.0]) {
            // opinion: how far they may part
            assert!((got - want).abs() < 3.0, "{spread:.1?} dB about the median");
        }
        let power: Vec<f64> = (0..pops[0].len())
            .map(|i| pops.iter().map(|pop| f64::from(pop[i]).powi(2)).sum())
            .collect();
        let loudest = power.iter().fold(0.0f64, |m, &p| m.max(p));
        let peak = power.iter().position(|&p| p == loudest).expect("a peak");
        let fallen = power.iter().rposition(|&p| p > loudest / 100.0);
        let ms = (fallen.expect("a peak") - peak) as f64 / f64::from(SAMPLE_RATE) * 1000.0;
        // opinion: how far they may part
        assert!((ms - 3.0).abs() < 1.0, "a pop falls 20 dB in {ms:.1} ms");
        // opinion: pops of one corner part by less than twice, by their noise
        let mut centroids: Vec<f32> = pops.iter().map(|pop| centroid_hz(pop)).collect();
        centroids.sort_by(f32::total_cmp);
        let [dark, bright] =
            [0.1, 0.9].map(|share| centroids[(share * centroids.len() as f64) as usize]);
        assert!(bright > 2.5 * dark, "{dark:.0} to {bright:.0} Hz");
        // just past what the pops hold (opinion): over 8 kHz the ticks hold
        // less still
        let all = pops.concat();
        let (mid, top) = (
            band_energy_share(&all, 1000.0, 4000.0),
            band_energy_share(&all, 8000.0, 16_000.0),
        );
        assert!(
            mid > 0.5 && top < 0.015,
            "1-4 kHz {mid:.2}, 8-16 kHz {top:.3}"
        );
    }

    /// A pop draws as much at every rate, so the pops after it fall at the same
    /// times.
    #[test]
    fn a_pop_draws_as_much_at_every_rate() {
        let [ratified, at_96_khz] = [SAMPLE_RATE, 96_000].map(|sr| {
            let mut rng = NoiseStream::new(6);
            crackle_pop(&mut rng, HIPHOP.sound.pop_peak_db, sr);
            rng.unit()
        });
        assert_eq!(ratified, at_96_khz);
    }
}
