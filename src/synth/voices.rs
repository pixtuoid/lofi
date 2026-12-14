//! The note and hit voices.

use super::{NoteVoice, env_ar, midi_freq, samples_at};
use crate::compose::{DrumKind, LeadVoice};
use crate::dsp::{NoiseStream, bandpass_at, soft_bandpass_at, white_noise_gain};

/// An electric piano's three partials: each one's fall rate; the 3rd's weight
/// and its ratio to the note, slightly sharp of a harmonic. The 2nd's weight is
/// the caller's `h2`.
const EP_RATE: f32 = 5.5;
const EP_H2_RATE: f32 = 9.0;
const EP_H3_LEVEL: f32 = 0.12;
const EP_H3_RATIO: f32 = 3.01;
const EP_H3_RATE: f32 = 14.0;
/// The velocity-keyed 2nd harmonic: its weight at rest and what velocity
/// squared adds.
const EP_VEL_H2_BASE: f32 = 0.18;
const EP_VEL_H2_GAIN: f32 = 0.45;

/// One soft electric-piano note; `h2` is the 2nd-harmonic weight — the one axis
/// Phase 0's anchor EP, which fixes it, and the EP that ships, which keys it to
/// the velocity, differ on.
pub(super) fn ep_pluck_h2(midi: u8, dur_s: f32, vel: f32, h2: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            let sig = (tau * f * t).sin() * (-t * EP_RATE).exp()
                + h2 * (tau * 2.0 * f * t).sin() * (-t * EP_H2_RATE).exp()
                + EP_H3_LEVEL * (tau * EP_H3_RATIO * f * t).sin() * (-t * EP_H3_RATE).exp();
            sig * vel
        })
        .collect()
}

/// One mode of a struck drum, ringing at `db` under its drum's loudest and
/// falling at `rate` a second: the second-order section a modal model gives
/// each mode, in which "each second-order filter implements one ringing
/// partial overtone in response to an excitation"
/// (<https://ccrma.stanford.edu/~jos/pasp/Modal_Representation.html>). The
/// section is the band-pass `s / ((s + rate)² + ω²)`, whose response to any
/// excitation holds no DC: a sine from phase 0 holds some, and a kick's
/// modes summed that way lifted its sub.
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

/// A drum's body: the recorded kit's six strongest spectral peaks under
/// 1.2 kHz over its hits' first 300 ms, as modes at `level`, each with the
/// rate its level fell at there, `pace` times as fast. The recording's modes
/// keep their rates' ratios, and the pace sets the fall LOFI-BIBLE.md §3
/// measures on the playlist's.
struct Body {
    modes: &'static [Mode],
    level: f32,
    pace: f32,
}

/// A struck drum, "a sinusoidal model with some kind of noise model", the
/// noise "pseudo-random numbers passed through a filter"
/// (<https://ccrma.stanford.edu/~jos/sasp/Spectral_Modeling_Synthesis.html>):
/// its body over its noise, for `len_s`, long enough that all but an open
/// hat has fallen 35 dB where it ends (opinion). The snare's and the hats'
/// levels hold their kinds' energy under the drums' low-pass, the kit's
/// balance the mix's levels are fitted around, as the commit that set them
/// measures; the kick keeps its sub as it was, and its knock adds to it.
///
/// The strike's force is the pulse `e^(-t / attack_s) / attack_s`, which
/// the body answers and the noise rises as, so a hit swells to its peak as
/// the recorded kit's do, where a hit struck in an instant peaked in its
/// first sample.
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

/// The order of a drum's noise band under the hats': it falls 48 dB an
/// octave past its edges, and leaves the band over 3 kHz, where the card's
/// split (`study/analyze.py`'s `drum_hits`) hears hats, to the hats.
/// Shallower, a snare's wires and a kick's beater read there as hats on hits
/// no hat sits on, and too few hits stay clear of one for the card to read
/// their rows.
const UNDER_HATS: u8 = 8;

/// How long a hit's end fades for, on a raised cosine: an open hat is cut
/// while it still sounds, as a foot closes it, and the fade ends it without
/// a click.
const CHOKE_S: f32 = 0.02;

impl Drum {
    /// One hit, its noise fresh from `rng`.
    fn hit(&self, rng: &mut NoiseStream, sr: u32) -> Vec<f32> {
        let n = samples_at(self.len_s, sr);
        let white = white_noise_gain(sr);
        let raw: Vec<f32> = (0..n).map(|_| rng.norm() * white).collect();
        let Noise {
            lo_hz,
            hi_hz,
            order,
            level,
            decay,
        } = self.noise;
        let noise = soft_bandpass_at(&raw, lo_hz, hi_hz, order, sr);
        let tau = std::f32::consts::TAU;
        let attack_rate = self.attack_s.recip();
        let modes: Vec<StruckMode> = (self.body.iter())
            .flat_map(|body| {
                (body.modes.iter()).map(|m| {
                    let amp = 10f32.powf(m.db / 20.0) * body.level;
                    StruckMode::new(amp, tau * m.hz, m.rate * body.pace, attack_rate)
                })
            })
            .collect();
        let choke = samples_at(CHOKE_S, sr).min(n);
        noise
            .iter()
            .enumerate()
            .map(|(i, noise)| {
                let t = i as f32 / sr as f32;
                let body: f32 = modes.iter().map(|m| m.at(t)).sum();
                let left = (n - i) as f32 / choke as f32;
                let fade = if left < 1.0 {
                    0.5 - 0.5 * (std::f32::consts::PI * left).cos()
                } else {
                    1.0
                };
                let rise = 1.0 - (-t * attack_rate).exp();
                (body + noise * level * (-t * decay).exp() * rise) * fade
            })
            .collect()
    }
}

/// A mode as a strike drives it: `s / ((s + rate)² + ω²)` times the
/// strike's `attack_rate / (s + attack_rate)`, split into the partial
/// fractions `a·e^(-attack_rate·t) + e^(-rate·t)·(b·cos ωt + c·sin ωt)`, so
/// it starts from rest and its sum holds no DC. Its ring is scaled back to
/// `amp`: the strike shapes how a mode starts, and the mode's level stays its
/// own.
struct StruckMode {
    a: f32,
    b: f32,
    c: f32,
    w: f32,
    rate: f32,
    attack_rate: f32,
}

impl StruckMode {
    fn new(amp: f32, w: f32, rate: f32, attack_rate: f32) -> Self {
        let d = (rate - attack_rate).powi(2) + w * w;
        let b = attack_rate * attack_rate / d;
        let c = (attack_rate * (rate * rate + w * w) / d - b * rate) / w;
        let scale = amp / b.hypot(c);
        Self {
            a: -b * scale,
            b: b * scale,
            c: c * scale,
            w,
            rate,
            attack_rate,
        }
    }

    fn at(&self, t: f32) -> f32 {
        let (sin, cos) = (self.w * t).sin_cos();
        self.a * (-self.attack_rate * t).exp()
            + (self.b * cos + self.c * sin) * (-self.rate * t).exp()
    }
}

/// The kick's sub: a sine whose pitch starts `KICK_SWEEP_HZ` over
/// `KICK_FLOOR_HZ` and swoops down to it at `KICK_SWEEP_RATE`, as a
/// synthesized kick's "always swoops down"
/// (<https://www.soundonsound.com/techniques/practical-bass-drum-synthesis>),
/// its level falling at `KICK_DECAY_RATE`. LOFI-BIBLE.md §3 holds why it
/// stays as it was under the knock.
const KICK_FLOOR_HZ: f32 = 44.0;
const KICK_SWEEP_HZ: f32 = 50.0;
const KICK_SWEEP_RATE: f32 = 40.0;
const KICK_DECAY_RATE: f32 = 27.0;

/// The kick's knock over its sub, the recorded kick's modes but its lowest,
/// the fundamental its sub stands for: the two beat, and the card's fall,
/// read off a beating envelope, jumped with their phase. Its beater is
/// noise through the band that kick's first 30 ms fill over its knock.
const KICK: Drum = Drum {
    len_s: 0.37,
    attack_s: 0.004,
    body: Some(Body {
        modes: &[
            Mode::new(166.0, -3.0, 12.0),
            Mode::new(223.0, 0.0, 6.0),
            Mode::new(293.0, -5.0, 6.0),
            Mode::new(379.0, -11.0, 8.0),
            Mode::new(448.0, -9.0, 3.0),
        ],
        level: 0.2,
        pace: 1.45,
    }),
    noise: Noise {
        lo_hz: 150.0,
        hi_hz: 2000.0,
        order: UNDER_HATS,
        level: 1.0,
        decay: 50.0,
    },
};

fn kick(rng: &mut NoiseStream, sr: u32) -> Vec<f32> {
    let mut buf = KICK.hit(rng, sr);
    let tau = std::f32::consts::TAU;
    let mut phase = 0.0f32;
    for (i, slot) in buf.iter_mut().enumerate() {
        let t = i as f32 / sr as f32;
        let f = KICK_SWEEP_HZ * (-t * KICK_SWEEP_RATE).exp() + KICK_FLOOR_HZ;
        phase += tau * f / sr as f32;
        *slot += phase.sin() * (-t * KICK_DECAY_RATE).exp();
    }
    buf
}

/// The snare: the recorded kit's snare's head modes, and its wires, noise
/// that with them puts the snare where LOFI-BIBLE.md §3 measures the
/// playlist's snares.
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
        level: 0.162,
        pace: 4.0,
    }),
    noise: Noise {
        lo_hz: 700.0,
        hi_hz: 2200.0,
        order: UNDER_HATS,
        level: 1.35,
        decay: 62.0,
    },
};

/// A closed hat: noise centered where LOFI-BIBLE.md §3 measures the
/// playlist's hats, at a level under the kick's and the snare's.
const HAT: Drum = Drum {
    len_s: 0.15,
    attack_s: 0.003,
    body: None,
    noise: Noise {
        lo_hz: 1700.0,
        hi_hz: 6000.0,
        order: 1,
        level: 0.116,
        decay: 40.0,
    },
};
/// An open hat: a closed one, left to ring until a foot chokes it.
const OPEN_HAT: Drum = Drum {
    len_s: 0.35,
    noise: Noise {
        decay: 9.0,
        ..HAT.noise
    },
    ..HAT
};

/// The velocity-keyed 2nd-harmonic EP voice (the Rhodes "bell vs bark"), shared
/// by the night events AND the day takes' sparkle/keys.
pub(super) fn ep_pluck_vel(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    ep_pluck_h2(
        midi,
        dur_s,
        vel,
        EP_VEL_H2_BASE + EP_VEL_H2_GAIN * vel * vel,
        sr,
    )
}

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
    salt: 0,
    len_s: 0.006,
    band: (2000.0, 5000.0),
    decay: 700.0,
    level: 0.10,
};

/// The plucked-string lead voice ("nylon" family).
fn pluck_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    let h2 = PLUCK_H2_BASE + PLUCK_H2_VEL * vel;
    // decay follows pitch (higher strings die faster) and breathes per note; the
    // velocity BITS are the jitter source, not an rng, so identical inputs still
    // render identical buffers (the purity contract)
    let pitch_k = 1.0 + (f32::from(midi) - PLUCK_REF_MIDI) * PLUCK_PITCH_K;
    let breath = PLUCK_BREATH_BASE + PLUCK_BREATH_SPAN * (vel * PLUCK_BREATH_MIX).fract();
    let d = PLUCK_DECAY * pitch_k * breath;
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
            sig * attack * vel
        })
        .collect();
    strike(&mut buf, PLUCK_PICK, midi, vel, sr);
    buf
}

/// A struck note's noise: `len_s` of white noise in `band`, falling at
/// `decay` per second from `level`, seeded by the note XOR `salt`, so
/// identical notes strike identical noise and two voices' strikes differ.
#[derive(Clone, Copy)]
struct Strike {
    salt: u64,
    len_s: f32,
    band: (f32, f32),
    decay: f32,
    level: f32,
}

/// Adds `strike`'s noise for the note `(midi, vel)` to the head of `buf`.
fn strike(buf: &mut [f32], strike: Strike, midi: u8, vel: f32, sr: u32) {
    let pn = samples_at(strike.len_s, sr);
    let mut prng =
        NoiseStream::new(strike.salt ^ (u64::from(midi) << 32) ^ u64::from(vel.to_bits()));
    let white = white_noise_gain(sr);
    let raw: Vec<f32> = (0..pn).map(|_| prng.norm() * white).collect();
    let noise = bandpass_at(&raw, strike.band.0, strike.band.1, sr);
    for (i, &v) in noise.iter().enumerate() {
        if let Some(slot) = buf.get_mut(i) {
            *slot += v * (-(i as f32 / sr as f32) * strike.decay).exp() * strike.level * vel;
        }
    }
}

/// The bass's attack length, and the share of the note its release takes.
const BASS_ATTACK_S: f32 = 0.03;
const BASS_RELEASE_SHARE: f32 = 0.5;
/// The bass's drive into the tanh: at rest and what velocity adds.
const BASS_DRIVE_BASE: f32 = 1.1;
const BASS_DRIVE_VEL: f32 = 1.6;
/// The level a note settles to after its onset, how far above that it starts
/// and how fast it falls there.
const BASS_BODY_SETTLED: f32 = 0.75;
const BASS_BODY_ONSET: f32 = 0.25;
const BASS_BODY_RATE: f32 = 2.0;

/// The bass voice: sine + vel-keyed tanh harmonics, soft attack so the kick
/// keeps the transient, held-note plateau envelope.
pub(super) fn bass_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    // half-note release: a sub tail crossing into the next root reads as mud
    let env = env_ar(n, BASS_ATTACK_S, dur_s * BASS_RELEASE_SHARE, sr);
    let drive = BASS_DRIVE_BASE + BASS_DRIVE_VEL * vel;
    let norm = drive.tanh();
    (0..n)
        .map(|i| {
            let t = i as f32 / sr as f32;
            // the note settles slightly after the onset, like a damped string
            let body = BASS_BODY_SETTLED + BASS_BODY_ONSET * (-t * BASS_BODY_RATE).exp();
            let sig = ((tau * f * t).sin() * drive).tanh() / norm;
            sig * env(i) * body * vel
        })
        .collect()
}

/// The kalimba's decay: the MIDI note whose decay is the base, how much a
/// semitone off it scales that, the floor of that scale, the per-note jitter's
/// floor, span and velocity multiplier, and the base decay rate.
const KALIMBA_REF_MIDI: f32 = 72.0;
const KALIMBA_PITCH_K: f32 = 0.025;
const KALIMBA_PITCH_K_MIN: f32 = 0.2;
const KALIMBA_BREATH_BASE: f32 = 0.9;
const KALIMBA_BREATH_SPAN: f32 = 0.2;
const KALIMBA_BREATH_MIX: f32 = 91.7;
const KALIMBA_DECAY: f32 = 2.6;
/// The attack's length.
const KALIMBA_ATTACK_S: f32 = 0.002;
/// The 2nd partial: its weight, its ratio to the note, and how its fall
/// scales with, and is offset from, the fundamental's.
const KALIMBA_H2_LEVEL: f32 = 0.20;
const KALIMBA_H2_RATIO: f32 = 5.9;
const KALIMBA_H2_DECAY_K: f32 = 5.0;
const KALIMBA_H2_DECAY_ADD: f32 = 14.0;
/// The 3rd partial: its weight, its ratio and its fixed fall rate.
const KALIMBA_H3_LEVEL: f32 = 0.08;
const KALIMBA_H3_RATIO: f32 = 16.5;
const KALIMBA_H3_RATE: f32 = 40.0;
/// The resonator body's thump.
const KALIMBA_THUMP: Strike = Strike {
    salt: 0x4B41_4C49,
    len_s: 0.010,
    band: (120.0, 700.0),
    decay: 350.0,
    level: 0.12,
};

/// The kalimba lead voice: a plucked tine — inharmonic cantilever modes near
/// 1 : 5.9 : 16.5, fast-dying overtones, a resonator-body thump.
fn kalimba_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    // higher tines die faster; the vel BITS jitter decay per note, not an rng,
    // so identical inputs still render identical buffers (the purity contract)
    // floored, so a low note still dies away
    let pitch_k =
        (1.0 + (f32::from(midi) - KALIMBA_REF_MIDI) * KALIMBA_PITCH_K).max(KALIMBA_PITCH_K_MIN);
    let breath = KALIMBA_BREATH_BASE + KALIMBA_BREATH_SPAN * (vel * KALIMBA_BREATH_MIX).fract();
    let d = KALIMBA_DECAY * pitch_k * breath;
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
            sig * attack * vel
        })
        .collect();
    strike(&mut buf, KALIMBA_THUMP, midi, vel, sr);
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
    salt: 0x5649_4245,
    len_s: 0.008,
    band: (600.0, 1800.0),
    decay: 500.0,
    level: 0.06,
};

/// The vibraphone lead voice: a struck bar tuned to 1 : 4 : ~9.8 partials,
/// long ring, the rotating-fan tremolo baked in.
fn vibe_note(midi: u8, dur_s: f32, vel: f32, sr: u32) -> Vec<f32> {
    let n = samples_at(dur_s, sr);
    let f = midi_freq(f32::from(midi));
    let tau = std::f32::consts::TAU;
    let pitch_k = 1.0 + (f32::from(midi) - VIBE_REF_MIDI) * VIBE_PITCH_K;
    let d = VIBE_DECAY * pitch_k;
    // the vel BITS detune the fan rate per note (purity contract, as above)
    let trem_hz = VIBE_TREM_BASE_HZ + VIBE_TREM_SPAN_HZ * (vel * VIBE_TREM_MIX).fract();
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
            sig * attack * trem * vel
        })
        .collect();
    strike(&mut buf, VIBE_MALLET, midi, vel, sr);
    buf
}

/// A pad's chord voice: how long a chord rings past its bar, its notes'
/// attack, each note's later by a step, their release, the 2nd and 3rd
/// harmonics' weights, and the voice's gain.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChordTone {
    pub(crate) ring_s: f32,
    pub(crate) attack_s: f32,
    pub(crate) attack_step_s: f32,
    pub(crate) release_s: f32,
    pub(crate) h2: f32,
    pub(crate) h3: f32,
    pub(crate) gain: f32,
}

/// One pad chord in `tone`, held through the bar and its ring.
pub(super) fn chord(tone: ChordTone, chord: &[u8; 4], bar_s: f32, sr: u32) -> Vec<f32> {
    let tau = std::f32::consts::TAU;
    let nd = samples_at(bar_s + tone.ring_s, sr);
    let mut sig = vec![0.0f32; nd];
    for (i, &m) in chord.iter().enumerate() {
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
            *slot += partials * env(j) * tone.gain;
        }
    }
    sig
}

/// Every hit's NOISE is fresh each call, drawn from `rng`.
pub(super) fn drum_hit(rng: &mut NoiseStream, kind: DrumKind, sr: u32) -> Vec<f32> {
    match kind {
        DrumKind::Kick => kick(rng, sr),
        DrumKind::Snare => SNARE.hit(rng, sr),
        DrumKind::Hat => HAT.hit(rng, sr),
        DrumKind::OpenHat => OPEN_HAT.hit(rng, sr),
    }
}

impl LeadVoice {
    /// The voice that sings the lead.
    pub(super) fn voice(self) -> NoteVoice {
        match self {
            Self::EpVel => ep_pluck_vel,
            Self::Pluck => pluck_note,
            Self::Kalimba => kalimba_note,
            Self::Vibraphone => vibe_note,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::SAMPLE_RATE;
    use crate::synth::{ROLLOFF_HZ, n_samples};

    #[test]
    fn new_lead_voices_are_pure_finite_and_keep_their_decay_character() {
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let tail_ratio = |b: &[f32]| {
            let q = b.len() / 4;
            rms(&b[b.len() - q..]) / rms(&b[..q]).max(1e-9)
        };
        let (kal, vib) = (
            kalimba_note(72, 2.0, 0.5, SAMPLE_RATE),
            vibe_note(72, 2.0, 0.5, SAMPLE_RATE),
        );
        for (name, buf) in [("kalimba", &kal), ("vibe", &vib)] {
            assert_eq!(buf.len(), n_samples(2.0), "{name}: wrong note length");
            assert!(buf.iter().all(|v| v.is_finite()), "{name}: non-finite");
            assert!(rms(buf) > 1e-4, "{name}: silent note");
        }
        // purity contract: identical inputs render identical buffers
        assert_eq!(kal, kalimba_note(72, 2.0, 0.5, SAMPLE_RATE));
        assert_eq!(vib, vibe_note(72, 2.0, 0.5, SAMPLE_RATE));
        // the tine dies fast, the bar rings — that ordering IS the two timbres
        assert!(
            tail_ratio(&vib) > 2.0 * tail_ratio(&kal),
            "vibe tail {} must ring well past the kalimba tail {}",
            tail_ratio(&vib),
            tail_ratio(&kal)
        );
    }

    #[test]
    fn a_voice_at_48_khz_peaks_where_it_does_at_the_ratified_rate() {
        const RATE: u32 = 48_000;
        // Goertzel's power at `hz`
        // (<https://en.wikipedia.org/wiki/Goertzel_algorithm#Power-spectrum_terms>)
        let power = |buf: &[f32], sr: u32, hz: f64| {
            let c = 2.0 * (std::f64::consts::TAU * hz / f64::from(sr)).cos();
            let (s1, s2) = buf
                .iter()
                .fold((0.0, 0.0), |(s1, s2), &x| (f64::from(x) + c * s1 - s2, s1));
            s1 * s1 + s2 * s2 - c * s1 * s2
        };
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
        let notes: [(&str, NoteVoice); 5] = [
            ("ep", ep_pluck_vel),
            ("pluck", pluck_note),
            ("kalimba", kalimba_note),
            ("vibe", vibe_note),
            ("bass", bass_note),
        ];
        type Render = Box<dyn Fn(u32) -> Vec<f32>>;
        let mut voices: Vec<(String, Render, (f64, f64))> = Vec::new();
        for (name, voice) in notes {
            voices.push((name.into(), Box::new(move |sr| voice(69, 1.0, 0.8, sr)), a4));
        }
        for style in crate::style::STYLES {
            let tone = style.sound.chord;
            let render = move |sr| chord(tone, &[69; 4], 1.0, sr);
            voices.push((format!("{style:?} chord"), Box::new(render), a4));
        }
        for (name, kind, band) in [
            ("kick", DrumKind::Kick, (30.0, 200.0)),
            ("snare", DrumKind::Snare, (150.0, 260.0)),
        ] {
            let hit = move |sr| drum_hit(&mut NoiseStream::new(3), kind, sr);
            voices.push((name.into(), Box::new(hit), band));
        }
        for (name, render, band) in voices {
            let want = peak_hz(&render(SAMPLE_RATE), SAMPLE_RATE, band);
            let got = peak_hz(&render(RATE), RATE, band);
            assert!(
                (got - want).abs() <= 1.0,
                "{name}: {got} Hz at {RATE} vs {want} Hz"
            );
        }
    }

    /// A hat strikes fresh noise each hit, as a kick and a snare do: a hat
    /// the same every hit reads as a machine (opinion).
    #[test]
    fn a_hat_strikes_fresh_noise_each_hit() {
        let mut rng = NoiseStream::new(0);
        for kind in [DrumKind::Hat, DrumKind::OpenHat] {
            let first = drum_hit(&mut rng, kind, SAMPLE_RATE);
            assert_ne!(first, drum_hit(&mut rng, kind, SAMPLE_RATE), "{kind:?}");
        }
    }

    /// Every hit falls to silence over its last millisecond: an open hat is
    /// cut while it sounds, and a cut without the choke's fade clicks.
    #[test]
    fn every_hit_ends_in_silence() {
        let ms = samples_at(0.001, SAMPLE_RATE);
        let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let mut rng = NoiseStream::new(1);
        for kind in [
            DrumKind::Kick,
            DrumKind::Snare,
            DrumKind::Hat,
            DrumKind::OpenHat,
        ] {
            let hit = drum_hit(&mut rng, kind, SAMPLE_RATE);
            let (end, top) = (peak(&hit[hit.len() - ms..]), peak(&hit));
            assert!(
                end < 1e-3 * top,
                "{kind:?}: {end} at its end, {top} at its peak"
            );
        }
    }

    /// A hat, all noise, rises over its strike: noise struck in an instant
    /// peaked in its first sample. A kick's and a snare's modes start
    /// together, so their first millisecond is their body's onset.
    #[test]
    fn a_hat_rises_over_its_strike() {
        let ms = samples_at(0.001, SAMPLE_RATE);
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        let mut rng = NoiseStream::new(2);
        for kind in [DrumKind::Hat, DrumKind::OpenHat] {
            let hit = drum_hit(&mut rng, kind, SAMPLE_RATE);
            let (first, later) = (rms(&hit[..ms]), rms(&hit[3 * ms..6 * ms]));
            assert!(
                first < 0.5 * later,
                "{kind:?}: {first} in its first ms, {later} 3-6 ms in"
            );
        }
    }

    /// A struck mode is its ring convolved with the strike's pulse, up to its
    /// level: the partial fractions are the one place a sign slip still
    /// sounds like a drum, and no other test reads them.
    #[test]
    fn a_struck_mode_is_its_ring_convolved_with_the_strike() {
        const STEPS: usize = 4000;
        let tau = std::f64::consts::TAU;
        for drum in [&KICK, &SNARE] {
            let body = drum.body.as_ref().expect("a drum with a body");
            let attack_rate = drum.attack_s.recip();
            for mode in body.modes {
                let (w, rate) = (tau * f64::from(mode.hz), f64::from(mode.rate * body.pace));
                let impulse =
                    |u: f64| (-rate * u).exp() * ((w * u).cos() - rate / w * (w * u).sin());
                let pulse = |v: f64| f64::from(attack_rate) * (-f64::from(attack_rate) * v).exp();
                // Simpson's rule over [0, t]
                let convolved = |t: f64| {
                    let h = t / STEPS as f64;
                    let f = |i: usize| impulse(i as f64 * h) * pulse(t - i as f64 * h);
                    let inner: f64 = (1..STEPS)
                        .map(|i| f(i) * if i % 2 == 1 { 4.0 } else { 2.0 })
                        .sum();
                    (f(0) + inner + f(STEPS)) * h / 3.0
                };
                let struck = StruckMode::new(1.0, w as f32, rate as f32, attack_rate);
                let times = (0..=20).map(|i| f64::from(i) * 0.002);
                let (got, want): (Vec<f64>, Vec<f64>) = times
                    .map(|t| (f64::from(struck.at(t as f32)), convolved(t)))
                    .unzip();
                let level = got.iter().zip(&want).map(|(g, w)| g * w).sum::<f64>()
                    / want.iter().map(|w| w * w).sum::<f64>();
                let worst = got
                    .iter()
                    .zip(&want)
                    .map(|(g, w)| (g - level * w).abs())
                    .fold(0.0, f64::max);
                let top = got.iter().fold(0.0, |m: f64, g| m.max(g.abs()));
                assert!(
                    worst < 1e-4 * top,
                    "{} Hz: off by {worst} of {top}",
                    mode.hz
                );
            }
        }
    }

    /// The hat's band centers under the lowest corner the drums' chain
    /// low-passes at: a hat that started at the corner, as one did, played
    /// nothing the chain lets through.
    #[test]
    fn a_hat_sounds_under_the_drums_chain() {
        let corner = (crate::style::STYLES.iter())
            .map(|style| style.sound.drums.cutoff_hz)
            .fold(ROLLOFF_HZ, f32::min);
        let Noise { lo_hz, hi_hz, .. } = HAT.noise;
        let center = (lo_hz * hi_hz).sqrt();
        assert!(center < corner, "{center} Hz under {corner} Hz");
    }
}
