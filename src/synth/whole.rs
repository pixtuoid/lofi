//! The whole-lane chain behind `render_lane`.

use super::recipe::{Gains, PadTone, Part, Recipe, part};
use super::voices::{chord, drum_hit};
use super::wow_flutter::WowFlutter;
use super::{NoteVoice, n_samples, place, samples_at};
use crate::compose::kicks;
use crate::compose::{Chair, HeldChord, Hit, Kit, Lane, Note, Score, Spread};
use crate::dsp::onepole::Tilt;
use crate::dsp::{NoiseStream, SAMPLE_RATE, bandpass, gain_of_db, lowpass, white_noise_gain};

fn scale(buf: &mut [f32], gain: f64) {
    buf.iter_mut().for_each(|v| *v *= gain as f32);
}

/// How often the vinyl's crackle pops a second, on average.
pub(crate) const CRACKLE_POPS_PER_SEC: f32 = 0.18;

/// What each pop draws its length and its level from, and how fast its noise
/// falls, a second.
const POP_S: Spread = Spread::between(0.003, 0.007);
const POP_LEVEL: Spread = Spread::between(0.056, 0.168);
const POP_DECAY: f32 = 800.0;

/// One vinyl-crackle pop at `sr`, at its level.
pub(crate) fn crackle_pop(rng: &mut NoiseStream, sr: u32) -> Vec<f32> {
    let len = samples_at(POP_S.draw(rng), sr);
    let white = white_noise_gain(sr);
    let mut pop: Vec<f32> = (0..len)
        .map(|i| rng.norm() * white * (-(i as f32 / sr as f32) * POP_DECAY).exp())
        .collect();
    let level = POP_LEVEL.draw(rng);
    pop.iter_mut().for_each(|v| *v *= level);
    pop
}

/// The vinyl's crackle, a loop of `secs`: pops at even odds anywhere, none cut
/// by the loop's end, drawn from the caller's stream ON PURPOSE — unpitched,
/// so variation is a feature; everything melodic comes from the [`Score`].
pub(super) fn crackle(secs: f32, rng: &mut NoiseStream) -> Vec<f32> {
    let mut buf = vec![0.0; n_samples(secs)];
    for _ in 0..(secs * CRACKLE_POPS_PER_SEC).round() as usize {
        let at = rng.unit() * (secs - POP_S.hi());
        place(&mut buf, &crackle_pop(rng, SAMPLE_RATE), at, 1.0);
    }
    buf
}

/// The tape drive of the pad, and of every lane whose
/// [`Recipe`] keeps it.
pub(crate) const DRIVE: f32 = 1.6;

/// The tape's head bump: the band it lifts, low enough to catch the bass
/// fundamentals (`.claude/skills/procedural-lofi/reference/LOFI-BIBLE.md`
/// §4), and how much of that band adds back.
pub(crate) const HEAD_BUMP_HZ: (f32, f32) = (60.0, 120.0);
pub(crate) const HEAD_BUMP_MIX: f32 = 0.35;

/// Where the tape's top rolls off.
pub(crate) const ROLLOFF_HZ: f32 = 6500.0;

/// The lofi master chain, applied per MUSICAL stem: the crackle skips it, the
/// record's own noise and not the music on it.
fn lofi_post(buf: &[f32], drive: f32) -> Vec<f32> {
    // every whole lane on one tape, so a take's lanes bend together
    let wow_flutter = WowFlutter::new(&mut NoiseStream::new(0));
    let warped = crate::dsp::warp_resample(buf, |t| wow_flutter.lead_s(t));
    let t = drive.tanh();
    let sat: Vec<f32> = warped.iter().map(|&x| (x * drive).tanh() / t).collect();
    let bump = bandpass(&sat, HEAD_BUMP_HZ.0, HEAD_BUMP_HZ.1);
    let bumped: Vec<f32> = sat
        .iter()
        .zip(&bump)
        .map(|(&x, &b)| x + HEAD_BUMP_MIX * b)
        .collect();
    lowpass(&bumped, ROLLOFF_HZ)
}

/// ONE site, so a stem can't silently skip the ratified post: `buf` through
/// the tape at `drive`, between its `gains`.
fn master(mut buf: Vec<f32>, drive: f32, gains: Gains) -> Vec<f32> {
    scale(&mut buf, gains.into_tape);
    let mut out = lofi_post(&buf, drive);
    scale(&mut out, gains.out);
    out
}

/// The sidechain every lane but the drums and the crackle sits under: what
/// Lofi Girl's stems do around a kick (LOFI-BIBLE.md §2, measured in the commit
/// that set these). Its attack keeps a held chord from clicking.
pub(crate) const SIDECHAIN_DB: f32 = -6.0;
pub(crate) const SIDECHAIN_ATTACK_S: f32 = 0.01;
pub(crate) const SIDECHAIN_RELEASE_S: f32 = 0.19;

/// Whether `lane` plays under the kicks' sidechain.
pub(crate) fn sidechained(lane: Lane) -> bool {
    matches!(lane, Lane::Pad | Lane::Sparkle | Lane::Comp | Lane::Bass)
}

/// A lane's gain `since` samples into a duck to `floor`.
pub(crate) fn sidechain_gain(since: usize, floor: f64, attack: usize, release: usize) -> f64 {
    if since < attack {
        1.0 - (1.0 - floor) * since as f64 / attack as f64
    } else if since < attack + release {
        floor + (1.0 - floor) * (since - attack) as f64 / release as f64
    } else {
        1.0
    }
}

/// `buf`, a loop of a generated lane, under `kicks`' sidechain: a late kick's
/// dip wraps, since the loop repeats into it.
fn sidechain(buf: &mut [f32], kicks: &[f32]) {
    let floor = gain_of_db(f64::from(SIDECHAIN_DB));
    let [attack, release] = [SIDECHAIN_ATTACK_S, SIDECHAIN_RELEASE_S].map(n_samples);
    let len = buf.len();
    for &kick in kicks {
        let at = n_samples(kick);
        for since in 0..attack + release {
            buf[(at + since) % len] *= sidechain_gain(since, floor, attack, release) as f32;
        }
    }
}

/// The bright master's one-pole tilt shelf: its corner, and how far above
/// it the top lifts.
pub(crate) const TILT_HZ: f32 = 1200.0;
pub(crate) const TILT_LIFT: f32 = 0.8;

/// The "bright" master for GENERATED takes: a one-pole tilt shelf. FROZEN
/// takes keep their darker chain — brightening them would invalidate their
/// fingerprint pins.
fn brighten(buf: &mut [f32]) {
    let mut wide: Vec<f64> = buf.iter().map(|&v| f64::from(v)).collect();
    Tilt::new(TILT_HZ, f64::from(TILT_LIFT), SAMPLE_RATE).process(&mut wide);
    for (v, w) in buf.iter_mut().zip(wide) {
        *v = w as f32;
    }
}

/// A pad in `tone` over the loop its `chords` fill, `voice` giving the sound
/// of each by its index.
pub(super) fn pad_core(
    tone: PadTone,
    chords: &[HeldChord],
    voice: impl Fn(usize) -> Vec<f32>,
) -> Vec<f32> {
    let loop_s = chords.last().map_or(0.0, |last| last.at + last.dur);
    let mut buf = vec![0.0f32; n_samples(loop_s)];
    for (i, chord) in chords.iter().enumerate() {
        place(&mut buf, &voice(i), chord.at, 1.0);
    }
    let mut buf = lowpass(&buf, tone.cutoff_hz);
    for (i, v) in buf.iter_mut().enumerate() {
        *v *= tone.bed_swell(i);
    }
    master(buf, DRIVE, tone.gains)
}

/// A note lane's stem over a loop `loop_secs` long: each of `events` through
/// `note_fn`, then `recipe`'s low-pass and its tape.
pub(super) fn events_stem_voiced(
    loop_secs: f32,
    events: &[Note],
    recipe: Recipe,
    note_fn: NoteVoice,
) -> Vec<f32> {
    let mut buf = vec![0.0f32; n_samples(loop_secs)];
    for n in events {
        place(
            &mut buf,
            &note_fn(n.midi, n.dur, n.vel, SAMPLE_RATE),
            n.at,
            1.0,
        );
    }
    master(lowpass(&buf, recipe.cutoff_hz), recipe.drive, recipe.gains)
}

/// The drums' stem over a loop `loop_secs` long: each hit of `table` on
/// `kit`, then `recipe`'s low-pass and its tape.
pub(super) fn drums_core(
    loop_secs: f32,
    table: &[Hit],
    kit: &Kit,
    recipe: Recipe,
    rng: &mut NoiseStream,
) -> Vec<f32> {
    let mut buf = vec![0.0f32; n_samples(loop_secs)];
    for h in table {
        let hit = drum_hit(rng, h.kind, kit, SAMPLE_RATE);
        place(&mut buf, &hit, h.at, h.gain);
    }
    master(lowpass(&buf, recipe.cutoff_hz), recipe.drive, recipe.gains)
}

/// Render one lane of `score`'s loop to mono f32 at [`SAMPLE_RATE`], for
/// lofi's tools to audition: unarranged, so the comp plays its song's first.
/// Every lane is the score's loop long, so a caller loops them in phase.
pub fn render_lane(score: &Score, lane: Lane, rng: &mut NoiseStream) -> Vec<f32> {
    let mut buf = render_part(&part(score, lane, Chair::First), score.loop_secs(), rng);
    brighten(&mut buf);
    if sidechained(lane) {
        sidechain(&mut buf, &kicks(&score.drums));
    }
    buf
}

/// `part` through its whole-lane core, over a loop `loop_s` long unless the
/// part sets its own length, as a pad does by its chords: what
/// [`render_lane`] brightens, and the frozen takes' parts.
pub(super) fn render_part(part: &Part<'_>, loop_s: f32, rng: &mut NoiseStream) -> Vec<f32> {
    match *part {
        // the generated night pad renders NO baked sub — the bass lane owns that register
        Part::Chords { chords, sound } => pad_core(sound.pad, chords, |i| {
            chord(sound.chord, &chords[i].notes, chords[i].dur, SAMPLE_RATE)
        }),
        Part::Notes {
            events,
            voice,
            recipe,
            sound,
        } => events_stem_voiced(loop_s, events, recipe(sound), voice),
        Part::Hits {
            hits,
            kit,
            recipe,
            sound,
        } => drums_core(loop_s, hits, &kit, recipe(sound), rng),
        Part::Crackle => crackle(loop_s, rng),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::band_energy_share;
    use crate::style::HIPHOP;
    use crate::synth::SR;

    #[test]
    fn a_late_kicks_dip_wraps_the_loop() {
        let len = n_samples(1.0);
        let mut buf = vec![1.0; len];
        sidechain(&mut buf, &[0.95]);
        assert!(buf[0] < 1.0, "the dip stopped at the seam");
        assert_eq!(buf[len / 2], 1.0);
    }

    /// Against the brightened core, with no sidechain of its own to agree
    /// with: a pad falls to the floor a kick's attack after it.
    #[test]
    fn a_lane_reaches_the_floor_under_a_kick() {
        let score = crate::compose::compose(&HIPHOP, 0);
        let mut bright = render_part(
            &part(&score, Lane::Pad, Chair::First),
            score.loop_secs(),
            &mut NoiseStream::new(2),
        );
        brighten(&mut bright);
        let pad = render_lane(&score, Lane::Pad, &mut NoiseStream::new(2));
        let times = kicks(&score.drums);
        let span = SIDECHAIN_ATTACK_S + SIDECHAIN_RELEASE_S;
        let kick = (times.windows(2))
            .find(|w| {
                w[1] - w[0] > span
                    && bright[n_samples(w[1])..]
                        .iter()
                        .take(4410)
                        .any(|v| v.abs() > 0.01)
            })
            .map(|w| w[1])
            .expect("a kick clear of the last one, under a chord");
        let at = n_samples(kick) + n_samples(SIDECHAIN_ATTACK_S);
        let i = at
            + (0..4410)
                .find(|j| bright[at + j].abs() > 0.01)
                .expect("the chord sounds");
        let elapsed = (i - at) as f64 / n_samples(SIDECHAIN_RELEASE_S) as f64;
        let floor = gain_of_db(f64::from(SIDECHAIN_DB));
        let want = floor + (1.0 - floor) * elapsed;
        let got = f64::from(pad[i] / bright[i]);
        assert!(
            (got - want).abs() < 1e-3,
            "{got} under the kick, for {want}"
        );
    }

    #[test]
    fn a_sidechain_falls_to_its_floor_and_comes_back_whole() {
        let (floor, attack, release) = (0.5, 10, 100);
        assert_eq!(sidechain_gain(0, floor, attack, release), 1.0);
        assert_eq!(sidechain_gain(attack / 2, floor, attack, release), 0.75);
        assert_eq!(sidechain_gain(attack, floor, attack, release), floor);
        assert_eq!(
            sidechain_gain(attack + release / 2, floor, attack, release),
            0.75
        );
        assert_eq!(
            sidechain_gain(attack + release, floor, attack, release),
            1.0
        );
        assert_eq!(sidechain_gain(0, floor, 0, release), floor);
    }

    /// Taken before the tape instead, `out` moves no voice by as much as
    /// `a_voice_sounds_its_note_at_its_level` lets it.
    #[test]
    fn masters_out_gain_moves_the_level_alone() {
        let play = |out| {
            // loud enough to saturate
            let tone = (0..n_samples(0.1))
                .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin())
                .collect();
            master(
                tone,
                1.0,
                Gains {
                    into_tape: 1.0,
                    out,
                },
            )
        };
        for (got, unity) in play(3.0).iter().zip(play(1.0)) {
            assert!(
                (got - 3.0 * unity).abs() < 1e-5,
                "{got} for {}",
                3.0 * unity
            );
        }
    }

    #[test]
    fn lofi_post_saturates_bumps_and_rolls_off() {
        let tau = std::f32::consts::TAU;
        let tone: Vec<f32> = (0..n_samples(2.0))
            .map(|i| (tau * 440.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.8)
            .collect();
        let posted = lofi_post(&tone, 1.6);
        let third = band_energy_share(&posted, 1200.0, 1450.0);
        assert!(
            third > 0.005,
            "tanh drive must write a 3rd harmonic: {third:.4}"
        );
        let mut rng = NoiseStream::new(21);
        let noise: Vec<f32> = (0..n_samples(2.0)).map(|_| rng.norm() * 0.3).collect();
        let posted_n = lofi_post(&noise, 1.6);
        let bump_in = band_energy_share(&noise, 80.0, 120.0);
        let bump_out = band_energy_share(&posted_n, 80.0, 120.0);
        assert!(
            bump_out > bump_in * 1.3,
            "head bump must lift 80-120Hz: {bump_in:.4} -> {bump_out:.4}"
        );
        // only this reds on a revert to the old 80-120 floor
        let low_in = band_energy_share(&noise, 60.0, 80.0);
        let low_out = band_energy_share(&posted_n, 60.0, 80.0);
        assert!(
            low_out > low_in * 1.3,
            "head bump must reach down to 60Hz: {low_in:.4} -> {low_out:.4}"
        );
        let top = band_energy_share(&posted_n, 7000.0, 12000.0);
        assert!(top < 0.001, "HF must die past the 6.5k rolloff: {top:.5}");
    }

    /// A loop holds a whole number of pops, which must average the rate over
    /// loops of every length, not fall under it.
    #[test]
    fn loops_of_crackle_average_its_rate() {
        let mut rng = NoiseStream::new(7);
        let wants = (30..60).map(|tenths| tenths as f32 / 10.0);
        let over: f32 = (wants.clone())
            .map(|want| {
                let buf = crackle(want / CRACKLE_POPS_PER_SEC, &mut rng);
                let pops = buf.windows(2).filter(|w| w[0] == 0.0 && w[1] != 0.0);
                pops.count() as f32 - want
            })
            .sum();
        let mean = over / wants.count() as f32;
        assert!(
            mean.abs() < 0.1,
            "a loop plays {mean:+.2} pops off its rate"
        );
    }

    /// The whole lane plays its song's kit, not the voices' own.
    #[test]
    fn a_whole_drums_lane_plays_its_songs_kit() {
        let score = crate::compose::compose(&HIPHOP, 0);
        assert_ne!(score.kit, Kit::UNIT, "seed 0 draws the voices' own kit");
        let core = |kit| {
            let rng = &mut NoiseStream::new(2);
            drums_core(
                score.loop_secs(),
                &score.drums,
                kit,
                HIPHOP.sound.drums,
                rng,
            )
        };
        let rendered = render_part(
            &part(&score, Lane::Drums, Chair::First),
            score.loop_secs(),
            &mut NoiseStream::new(2),
        );
        assert!(rendered == core(&score.kit), "the lane left its song's kit");
        assert!(
            rendered != core(&Kit::UNIT),
            "the lane plays the voices' own kit"
        );
    }

    #[test]
    fn brighten_lifts_the_top() {
        let mut rng = NoiseStream::new(17);
        let noise: Vec<f32> = (0..n_samples(2.0)).map(|_| rng.norm() * 0.3).collect();
        let mut posted = noise.clone();
        brighten(&mut posted);
        // a hi/lo RATIO, not a share-of-total: the tilt lifts most of the
        // spectrum, so the denominator grows too
        let ratio =
            |b: &[f32]| band_energy_share(b, 4000.0, 8000.0) / band_energy_share(b, 100.0, 500.0);
        let (r_in, r_out) = (ratio(&noise), ratio(&posted));
        assert!(
            r_out > r_in * 2.0,
            "tilt must lift hi/lo by the shelf: {r_in:.3} -> {r_out:.3}"
        );
    }
}
