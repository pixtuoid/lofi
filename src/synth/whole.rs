//! The whole-lane chain behind `render_lane`.

use super::recipe::{PadTone, Part, Recipe, part};
use super::voices::{chord, drum_hit};
use super::{NoteVoice, SR, n_samples, place, samples_at};
use crate::compose::kicks;
use crate::compose::{Chair, Hit, Kit, Lane, Note, Score, Spread};
use crate::dsp::{NoiseStream, SAMPLE_RATE, bandpass, gain_of_db, lowpass, white_noise_gain};

/// Scales `buf` to peak at `peak`, and returns the gain it applied.
fn normalize(buf: &mut [f32], peak: f32) -> f32 {
    let m = buf.iter().fold(0.0f32, |a, &v| a.max(v.abs())).max(1e-9);
    let gain = peak / m;
    buf.iter_mut().for_each(|v| *v *= gain);
    gain
}

/// A whole-lane render and the gains its peak normalizations applied.
#[derive(Debug)]
pub struct Staged {
    /// The render.
    pub buf: Vec<f32>,
    /// The first gain, which sets the level into the drive, and the product of
    /// the rest, both 1 for the texture. The stream's staging stands in for the
    /// two.
    pub gains: [f32; 2],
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

/// Tape wow and flutter, `(rate_hz, pitch deviation)` pairs as
/// [`warp_resample`](crate::dsp::warp_resample) takes them.
pub(crate) const WARPS: [(f32, f32); 2] = [WOW, (8.0, 0.0006)];

/// The slow, deep warp of [`WARPS`], named apart so what leans on it finds
/// it by name, not by place.
pub(crate) const WOW: (f32, f32) = (0.7, 0.0025);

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
    let warped = crate::dsp::warp_resample(buf, &WARPS);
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

/// ONE site, so a stem can't silently skip the ratified post: `buf` to
/// `peak`, which sets the level into the drive, then through the tape and
/// back to `peak`.
fn master(mut buf: Vec<f32>, drive: f32, peak: f32) -> Staged {
    let gain_in = normalize(&mut buf, peak);
    let mut out = lofi_post(&buf, drive);
    let gain = normalize(&mut out, peak);
    Staged {
        buf: out,
        gains: [gain_in, gain],
    }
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

/// The "bright" master for GENERATED takes: the tilt, then re-normalize to the
/// lane's pre-tilt peak, returning that gain. FROZEN takes keep their darker
/// chain — brightening them would invalidate their fingerprint pins.
fn brighten(buf: &mut [f32]) -> f32 {
    let pre_peak = buf.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
    tilt(buf);
    normalize(buf, pre_peak.max(1e-6))
}

/// The one-pole tilt shelf.
fn tilt(buf: &mut [f32]) {
    let a = (-std::f32::consts::TAU * TILT_HZ / SR).exp();
    let mut lp = 0.0f32;
    for s in buf.iter_mut() {
        lp = a * lp + (1.0 - a) * *s;
        *s += TILT_LIFT * (*s - lp);
    }
}

/// A pad in `tone` over `loop_bars` bars `bar_s` long, `bar` giving each
/// bar's sound.
pub(super) fn pad_core(
    tone: PadTone,
    bar_s: f32,
    loop_bars: usize,
    bar: impl Fn(usize) -> Vec<f32>,
) -> Staged {
    let mut buf = vec![0.0f32; n_samples(bar_s * loop_bars as f32)];
    for b in 0..loop_bars {
        place(&mut buf, &bar(b), b as f32 * bar_s, 1.0);
    }
    let mut buf = lowpass(&buf, tone.cutoff_hz);
    for (i, v) in buf.iter_mut().enumerate() {
        *v *= tone.bed_swell(i);
    }
    master(buf, DRIVE, tone.peak)
}

/// A note lane's stem over a loop `loop_secs` long: each of `events` through
/// `note_fn`, then `recipe`'s low-pass, its peak and its tape.
pub(super) fn events_stem_voiced(
    loop_secs: f32,
    events: &[Note],
    recipe: Recipe,
    note_fn: NoteVoice,
) -> Staged {
    master(
        voiced_notes(loop_secs, events, recipe.cutoff_hz, note_fn),
        recipe.drive,
        recipe.peak,
    )
}

/// [`events_stem_voiced`] before its peak and tape: each of `events` through
/// `note_fn`, low-passed.
fn voiced_notes(loop_secs: f32, events: &[Note], cutoff_hz: f32, note_fn: NoteVoice) -> Vec<f32> {
    let mut buf = vec![0.0f32; n_samples(loop_secs)];
    for n in events {
        place(
            &mut buf,
            &note_fn(n.midi, n.dur, n.vel, SAMPLE_RATE),
            n.at,
            1.0,
        );
    }
    lowpass(&buf, cutoff_hz)
}

/// The drums' stem over a loop `loop_secs` long: each hit of `table` on
/// `kit`, then `recipe`'s low-pass, its peak and its tape.
pub(super) fn drums_core(
    loop_secs: f32,
    table: &[Hit],
    kit: &Kit,
    recipe: Recipe,
    rng: &mut NoiseStream,
) -> Staged {
    let mut buf = vec![0.0f32; n_samples(loop_secs)];
    for h in table {
        let hit = drum_hit(rng, h.kind, kit, SAMPLE_RATE);
        place(&mut buf, &hit, h.at, h.gain);
    }
    master(lowpass(&buf, recipe.cutoff_hz), recipe.drive, recipe.peak)
}

/// Render one lane of `score`'s loop to mono f32 at [`SAMPLE_RATE`], peaking
/// at most 1.0, for lofi's tools to audition: unarranged, so the comp plays
/// its song's first. Every lane is the score's loop long, so a caller loops
/// them in phase.
pub fn render_lane(score: &Score, lane: Lane, rng: &mut NoiseStream) -> Vec<f32> {
    staged_lane(score, lane, rng).buf
}

/// [`render_lane`], with the gains its peak normalizations applied.
pub fn staged_lane(score: &Score, lane: Lane, rng: &mut NoiseStream) -> Staged {
    let part = part(score, lane, Chair::First);
    let mut staged = render_part(&part, score.loop_secs(), rng);
    if matches!(part, Part::Crackle) {
        // a pop sets its own level, which a peak, the loudest pop's, would move
        tilt(&mut staged.buf);
    } else {
        staged.gains[1] *= brighten(&mut staged.buf);
    }
    if sidechained(lane) {
        sidechain(&mut staged.buf, &kicks(&score.drums));
    }
    staged
}

/// `part` through its whole-lane core, over a loop `loop_s` long unless the
/// part sets its own length, as a pad does by its chords' bars: what
/// [`render_lane`] brightens, and the frozen takes' parts.
pub(super) fn render_part(part: &Part<'_>, loop_s: f32, rng: &mut NoiseStream) -> Staged {
    match *part {
        // the generated night pad renders NO baked sub — the bass lane owns that register
        Part::Chords {
            chords,
            bar_s,
            sound,
        } => pad_core(sound.pad, bar_s, chords.len(), |bar| {
            chord(sound.chord, &chords[bar], bar_s, SAMPLE_RATE)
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
        Part::Crackle => Staged {
            buf: crackle(loop_s, rng),
            gains: [1.0; 2],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{band_energy_share, centroid_hz};
    use crate::score;
    use crate::style::HIPHOP;
    use crate::synth::voices::bass_note;

    #[test]
    fn a_late_kicks_dip_wraps_the_loop() {
        let len = n_samples(1.0);
        let mut buf = vec![1.0; len];
        sidechain(&mut buf, &[0.95]);
        assert!(buf[0] < 1.0, "the dip stopped at the seam");
        assert_eq!(buf[len / 2], 1.0);
    }

    /// Against the brightened core, with no sidechain of its own to agree
    /// with: a staged pad falls to the floor a kick's attack after it.
    #[test]
    fn a_staged_lane_reaches_the_floor_under_a_kick() {
        let score = crate::compose::compose(&HIPHOP, 0);
        let core = render_part(
            &part(&score, Lane::Pad, Chair::First),
            score.loop_secs(),
            &mut NoiseStream::new(2),
        );
        let mut bright = core.buf;
        brighten(&mut bright);
        let staged = staged_lane(&score, Lane::Pad, &mut NoiseStream::new(2));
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
        let got = f64::from(staged.buf[i] / bright[i]);
        assert!(
            (got - want).abs() < 1e-3,
            "{got} under the kick, for {want}"
        );
    }

    /// A frozen take's pad keeps its own bars however long the generator's
    /// loop grows.
    #[test]
    fn a_pad_renders_the_bars_its_chords_hold() {
        let (chords, bar_s) = ([score::chord_at_bar(0); 2], 2.0);
        let pad = Part::Chords {
            chords: &chords,
            bar_s,
            sound: &HIPHOP.sound,
        };
        let staged = render_part(&pad, 8.0 * bar_s, &mut NoiseStream::new(0));
        assert_eq!(staged.buf.len(), n_samples(2.0 * bar_s));
    }

    #[test]
    fn a_sidechain_falls_to_its_floor_and_comes_back_whole() {
        let (floor, attack, release) = (0.5, 10, 100);
        assert_eq!(sidechain_gain(0, floor, attack, release), 1.0);
        assert_eq!(sidechain_gain(attack, floor, attack, release), floor);
        assert_eq!(
            sidechain_gain(attack + release, floor, attack, release),
            1.0
        );
        assert_eq!(sidechain_gain(0, floor, 0, release), floor);
    }

    #[test]
    fn a_day_lead_sits_above_its_pad() {
        use crate::compose::compose;
        let score = compose(&HIPHOP, 0);
        let mut rng = NoiseStream::new(0);
        let pad = render_lane(&score, Lane::Pad, &mut rng);
        let sparkle = render_lane(&score, Lane::Sparkle, &mut rng);
        assert!(
            centroid_hz(&sparkle) > centroid_hz(&pad) * 1.5,
            "the lead must sit clearly above the pad: {:.0} vs {:.0}",
            centroid_hz(&sparkle),
            centroid_hz(&pad)
        );
    }

    #[test]
    fn lofi_post_saturates_bumps_and_rolls_off() {
        let tau = std::f32::consts::TAU;
        let tone: Vec<f32> = (0..n_samples(2.0))
            .map(|i| (tau * 440.0 * i as f32 / SR).sin() * 0.8)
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

    /// The tape adds little to the bass's own 3rd harmonic, so its lane
    /// sounds what its voice is fitted to: the shared drive's tanh wrote a 3rd
    /// of its own over it.
    #[test]
    fn the_bass_lanes_tape_adds_little_third() {
        const A1: u8 = 33;
        const DUR_S: f32 = 2.0;
        let f = crate::synth::midi_freq(f32::from(A1));
        let third_db = |buf: &[f32]| {
            let at = |hz: f32| band_energy_share(buf, hz * 0.95, hz * 1.05);
            10.0 * (at(3.0 * f) / at(f)).log10()
        };
        let note = Note {
            at: 0.0,
            midi: A1,
            vel: 0.8,
            dur: DUR_S,
        };
        let voice = bass_note(A1, DUR_S, 0.8, SAMPLE_RATE);
        let lane = events_stem_voiced(DUR_S, &[note], HIPHOP.sound.bass, bass_note).buf;
        let added = third_db(&lane) - third_db(&voice);
        // 3 dB, twice its power, is a harmonic the tape writes (opinion)
        assert!(added < 3.0, "the tape adds {added:.1} dB of 3rd harmonic");
    }

    /// The tape's two normalizations, as the staging stands in for them: the
    /// first sets the input's peak, and the second the taped buffer's.
    #[test]
    fn the_master_reports_its_two_normalizations() {
        const PEAK: f32 = 0.7;
        let mut rng = NoiseStream::new(5);
        let dry: Vec<f32> = (0..n_samples(1.0)).map(|_| rng.norm() * 0.3).collect();
        let peak = |b: &[f32]| b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let staged = master(dry.clone(), DRIVE, PEAK);
        assert_eq!(staged.gains[0], PEAK / peak(&dry));
        let into_drive: Vec<f32> = dry.iter().map(|v| v * staged.gains[0]).collect();
        assert_eq!(staged.gains[1], PEAK / peak(&lofi_post(&into_drive, DRIVE)));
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
            .buf
        };
        let rendered = render_part(
            &part(&score, Lane::Drums, Chair::First),
            score.loop_secs(),
            &mut NoiseStream::new(2),
        )
        .buf;
        assert!(rendered == core(&score.kit), "the lane left its song's kit");
        assert!(
            rendered != core(&Kit::UNIT),
            "the lane plays the voices' own kit"
        );
    }

    /// Every part a style's comp draws plays, over the style's songs, as loud
    /// as its pool's first: the stream drives the comp lane's tape at one
    /// staged gain for them all, so a song's comp, as each part writes it,
    /// low-passed and driven at that gain, reads as loud on each. A song's
    /// register still moves one part against the other, so the songs' mean is
    /// what is bounded.
    #[test]
    fn every_comp_part_plays_as_loud_as_its_pools_first() {
        use crate::compose::{CompPart, compose_with};
        use crate::style::{STYLES, Style};
        use crate::synth::AUDIBLE_STEP_DB;
        const SONGS: u64 = 12;
        let comp = |style: &'static Style, seed, comp_part: CompPart| {
            let score = compose_with(style, seed, comp_part);
            let [gain_in, _] = score.staging(Lane::Comp);
            let Part::Notes {
                events,
                voice,
                recipe,
                sound,
            } = part(&score, Lane::Comp, Chair::First)
            else {
                panic!("the comp plays notes");
            };
            let recipe = recipe(sound);
            let notes = voiced_notes(score.loop_secs(), events, recipe.cutoff_hz, voice);
            let staged: Vec<f32> = notes.iter().map(|v| v * gain_in as f32).collect();
            crate::audition::gated_lufs(&[&lofi_post(&staged, recipe.drive)], SAMPLE_RATE)
        };
        for style in STYLES {
            let [(first, _), rest @ ..] = style.writing.comp else {
                panic!("{style:?}'s comp draws no part");
            };
            for &(other, _) in rest {
                let step = (0..SONGS)
                    .map(|seed| comp(style, seed, other) - comp(style, seed, *first))
                    .sum::<f64>()
                    / SONGS as f64;
                let (instrument, first) = (other.instrument(), first.instrument());
                // a step of LUs, which tell LKFS readings apart, is one of dB:
                // "The LKFS unit is equivalent to a decibel" (BS.1770-5, the
                // source `audition::loudness` cites)
                assert!(
                    step.abs() < AUDIBLE_STEP_DB,
                    "{style:?}'s comp on the {instrument:?} {step:+.2} LU re the {first:?}"
                );
            }
        }
    }

    /// A lane's staged render is its core's, brightened, with the brighten's
    /// gain folded into the second, then under the sidechain if it plays
    /// under one: a chord lane, a hit lane and the crackle, tilted alone.
    #[test]
    fn a_staged_lane_is_its_core_brightened() {
        let score = crate::compose::compose(&HIPHOP, 0);
        for lane in [Lane::Texture, Lane::Pad, Lane::Drums] {
            let core = render_part(
                &part(&score, lane, Chair::First),
                score.loop_secs(),
                &mut NoiseStream::new(2),
            );
            let mut bright = core.buf.clone();
            let gain = if lane == Lane::Texture {
                tilt(&mut bright);
                1.0
            } else {
                brighten(&mut bright)
            };
            if sidechained(lane) {
                sidechain(&mut bright, &kicks(&score.drums));
            }
            let staged = staged_lane(&score, lane, &mut NoiseStream::new(2));
            assert!(staged.buf == bright, "{lane:?}'s render");
            assert_eq!(
                staged.gains,
                [core.gains[0], core.gains[1] * gain],
                "{lane:?}"
            );
            assert!(render_lane(&score, lane, &mut NoiseStream::new(2)) == staged.buf);
        }
    }

    #[test]
    fn brighten_lifts_the_top_and_preserves_the_peak() {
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
        let peak = |b: &[f32]| b.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
        assert!(
            (peak(&posted) - peak(&noise)).abs() < 1e-3,
            "brighten must re-normalize to the pre-tilt peak"
        );
    }

    #[test]
    fn generated_beds_are_finite_phase_locked_and_in_the_sound_world() {
        // the musical invariants are the compose seed-sweep's job; a couple of
        // seeds per style suffice as the synthesis smoke
        for style in crate::style::STYLES {
            for seed in [0u64, 7] {
                let score = crate::compose::compose(style, seed);
                let mut rng = NoiseStream::new(9);
                let beds = Lane::ALL.map(|l| render_lane(&score, l, &mut rng));
                let n = n_samples(score.loop_secs());
                let [pad, sparkle, comp, drums, texture, bass] = &beds;
                for (name, bed) in [
                    ("pad", pad),
                    ("sparkle", sparkle),
                    ("comp", comp),
                    ("drums", drums),
                    ("texture", texture),
                    ("bass", bass),
                ] {
                    assert!(
                        bed.iter().all(|v| v.is_finite() && v.abs() <= 1.0),
                        "{style:?} seed {seed} {name}: NaN/over-peak"
                    );
                    // every lane phase-locks
                    assert_eq!(bed.len(), n, "{style:?} seed {seed} {name} length");
                }
                let low = band_energy_share(drums, 62.5, 125.0);
                let mid = band_energy_share(drums, 125.0, 250.0);
                assert!(
                    low > 0.2 && low > mid * 0.8,
                    "{style:?} seed {seed}: drums lost the kick floor ({low:.3}/{mid:.3})"
                );
                let sub = band_energy_share(bass, 31.0, 125.0);
                assert!(
                    sub > 0.35 && sub > band_energy_share(bass, 250.0, 1000.0),
                    "{style:?} seed {seed}: the bass lane must own the sub ({sub:.3})"
                );
            }
        }
    }
}
