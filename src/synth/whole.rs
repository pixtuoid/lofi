//! The whole-lane chain behind `render_lane`.

use super::recipe::{Bed, Gains, PadTone, Part, Recipe, part};
use super::voices::{chord, drum_hit};
use super::{NoteVoice, SR, n_samples, place, samples_at};
use crate::compose::kicks;
use crate::compose::{Chair, Hit, Kit, Lane, Note, Score};
use crate::dsp::{NoiseStream, SAMPLE_RATE, bandpass, gain_of_db, lowpass, white_noise_gain};

fn scale(buf: &mut [f32], gain: f64) {
    buf.iter_mut().for_each(|v| *v *= gain as f32);
}

/// How long the day texture bed loops.
const BED_LOOP_SAMPLES: usize = 1 << 19;

/// Vinyl-crackle pop density shared by every room-tone bed — one knob, so the
/// day and night textures age identically.
pub(crate) const CRACKLE_POPS_PER_SEC: f32 = 0.18;

/// The texture's tape hiss: noise under this low-pass, at this level.
pub(crate) const HISS_HZ: f32 = 3800.0;
pub(crate) const HISS_LEVEL: f32 = 0.010;

/// One vinyl-crackle pop at `sr`, and the gain it mixes in at.
pub(crate) fn crackle_pop(rng: &mut NoiseStream, sr: u32) -> (Vec<f32>, f32) {
    let pn = samples_at(0.003 + 0.004 * rng.unit(), sr);
    let white = white_noise_gain(sr);
    let pop = (0..pn)
        .map(|i| rng.norm() * white * (-(i as f32 / sr as f32) * 800.0).exp())
        .collect();
    (pop, 0.03 + 0.06 * rng.unit())
}

/// The vinyl/room texture bed: tape hiss + sparse soft crackle. Its crackle
/// draws from the caller's stream ON PURPOSE — unpitched, so variation is a
/// feature; everything melodic comes from the [`Score`].
pub(crate) fn texture_bed(rng: &mut NoiseStream) -> Vec<f32> {
    let mut buf = room_bed(BED_LOOP_SAMPLES, rng);
    scale(&mut buf, TEXTURE_GAIN);
    buf
}

/// The texture bed's gain, day or night (opinion).
pub(crate) const TEXTURE_GAIN: f64 = 1.8833;

/// The latest a crackle pop starts, before the bed's end.
const LAST_POP_BEFORE_END_S: f32 = 0.01;

/// The room's bed, a loop of `n` samples: hiss, then the crackle's pops,
/// drawn from `rng` in that order.
fn room_bed(n: usize, rng: &mut NoiseStream) -> Vec<f32> {
    let raw: Vec<f32> = (0..n).map(|_| rng.norm()).collect();
    // between copies of itself, as the loop plays it: filtered alone, its ends
    // would ring into the FFT's padding, not into each other, a click at the
    // seam
    let mut buf: Vec<f32> = lowpass(&raw.repeat(3), HISS_HZ)[n..2 * n]
        .iter()
        .map(|hiss| hiss * HISS_LEVEL)
        .collect();
    let n_pops = (n as f32 / SR * CRACKLE_POPS_PER_SEC) as usize;
    for _ in 0..n_pops {
        let at = rng.unit() * (n as f32 / SR - LAST_POP_BEFORE_END_S);
        let (pop, gain) = crackle_pop(rng, SAMPLE_RATE);
        place(&mut buf, &pop, at, gain);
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

/// The lofi master chain, applied per MUSICAL stem (texture skips it — it
/// IS the medium). No hiss here: per-stem hiss STACKS across the musical
/// stems, so the medium noise is `texture_bed`'s job, exactly once.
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

/// ONE site, so a stem can't silently skip the ratified post: `buf` through
/// the tape at `drive`, between its `gains`.
fn master(mut buf: Vec<f32>, drive: f32, gains: Gains) -> Vec<f32> {
    scale(&mut buf, gains.into_tape);
    let mut out = lofi_post(&buf, drive);
    scale(&mut out, gains.out);
    out
}

/// The night texture's duck under each kick: down this far, then back up
/// over this long.
pub(crate) const DUCK_DB: f32 = -4.0;
pub(crate) const DUCK_RELEASE_S: f32 = 0.15;

/// The sidechain every lane but the drums and the room sits under: what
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

/// `buf`, a loop of a lane, down to `db` under each of `kicks`: a late kick's
/// dip wraps, since the loop repeats into it.
fn duck(buf: &mut [f32], kicks: &[f32], db: f32, attack_s: f32, release_s: f32) {
    let floor = gain_of_db(f64::from(db));
    let (attack, release) = (n_samples(attack_s), n_samples(release_s));
    let len = buf.len();
    for &kick in kicks {
        let at = n_samples(kick);
        for since in 0..attack + release {
            buf[(at + since) % len] *= sidechain_gain(since, floor, attack, release) as f32;
        }
    }
}

/// `buf`, a loop of a generated lane, under `kicks`' sidechain.
fn sidechain(buf: &mut [f32], kicks: &[f32]) {
    duck(
        buf,
        kicks,
        SIDECHAIN_DB,
        SIDECHAIN_ATTACK_S,
        SIDECHAIN_RELEASE_S,
    );
}

fn night_texture_core(loop_secs: f32, kick_times: &[f32], rng: &mut NoiseStream) -> Vec<f32> {
    let mut buf = room_bed(n_samples(loop_secs), rng);
    scale(&mut buf, TEXTURE_GAIN);
    duck(&mut buf, kick_times, DUCK_DB, 0.0, DUCK_RELEASE_S);
    buf
}

/// The bright master's one-pole tilt shelf: its corner, and how far above
/// it the top lifts.
pub(crate) const TILT_HZ: f32 = 1200.0;
pub(crate) const TILT_LIFT: f32 = 0.8;

/// The "bright" master for GENERATED takes: a one-pole tilt shelf. FROZEN
/// takes keep their darker chain — brightening them would invalidate their
/// fingerprint pins.
fn brighten(buf: &mut [f32]) {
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
) -> Vec<f32> {
    let mut buf = vec![0.0f32; n_samples(bar_s * loop_bars as f32)];
    for b in 0..loop_bars {
        place(&mut buf, &bar(b), b as f32 * bar_s, 1.0);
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
/// Every lane but the day [`Lane::Texture`] is a whole number of the score's
/// loops long, so a caller loops them in phase; the day texture runs free on
/// its own length.
pub fn render_lane(score: &Score, lane: Lane, rng: &mut NoiseStream) -> Vec<f32> {
    let mut buf = render_part(&part(score, lane, Chair::First), score.loop_secs(), rng);
    brighten(&mut buf);
    if sidechained(lane) {
        sidechain(&mut buf, &kicks(&score.drums));
    }
    buf
}

/// `part` through its whole-lane core, over a loop `loop_s` long unless the
/// part sets its own length (a pad its chords' bars, a free bed its own):
/// what [`render_lane`] brightens, and the frozen takes' parts.
pub(super) fn render_part(part: &Part<'_>, loop_s: f32, rng: &mut NoiseStream) -> Vec<f32> {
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
        Part::Bed { sound, .. } => match sound.bed {
            Bed::Free => texture_bed(rng),
            Bed::Breathing => night_texture_core(loop_s, &part.ducks(), rng),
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
        let rendered = render_part(&pad, 8.0 * bar_s, &mut NoiseStream::new(0));
        assert_eq!(rendered.len(), n_samples(2.0 * bar_s));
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

    /// As the stream's `a_tape_takes_each_gain_once`.
    #[test]
    fn master_takes_each_gain_once() {
        let play = |gains, level: f32| {
            let tone = (0..n_samples(0.1))
                .map(|i| level * (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin())
                .collect();
            master(tone, 1.0, gains)
        };
        let bare = Gains {
            into_tape: 1.0,
            out: 1.0,
        };
        let got = play(
            Gains {
                into_tape: 0.5,
                out: 3.0,
            },
            1.0,
        );
        for (got, bare) in got.iter().zip(play(bare, 0.5)) {
            assert!((got - bare * 3.0).abs() < 1e-5, "{got} for {}", bare * 3.0);
        }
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
        let lane = events_stem_voiced(DUR_S, &[note], HIPHOP.sound.bass, bass_note);
        let added = third_db(&lane) - third_db(&voice);
        // 3 dB, twice its power, is a harmonic the tape writes (opinion)
        assert!(added < 3.0, "the tape adds {added:.1} dB of 3rd harmonic");
    }

    /// A bed loops as one piece of noise: the hiss's low-pass keeps its second
    /// differences small, so a step where the loop wraps stands out in them.
    /// The loop is too short to draw a pop and no power of two, so the filter
    /// pads it.
    #[test]
    fn a_bed_loops_without_a_seam() {
        // the wrap's rms second difference over the bed's own (opinion: a
        // bound between what the bed reads with its copies and without them)
        const STEP: f32 = 3.0;
        let n = n_samples(1.0);
        let (mut wrap, mut body) = (0.0, 0.0);
        for seed in 0..8 {
            let bed = room_bed(n, &mut NoiseStream::new(seed));
            let bend = |i: usize| (bed[(i + n - 1) % n] - 2.0 * bed[i] + bed[(i + 1) % n]).powi(2);
            wrap += f32::midpoint(bend(0), bend(n - 1));
            body += (0..n).map(bend).sum::<f32>() / n as f32;
        }
        let step = (wrap / body).sqrt();
        assert!(step <= STEP, "the bed steps where it loops: {step:.1}");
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

    /// A lane's level is given ([`Gains`]), never read off what it plays: with
    /// every note of its second half struck twice at once, its first half
    /// sounds as it did.
    #[test]
    fn a_lane_plays_a_note_as_loud_whatever_else_it_plays() {
        use crate::compose::compose;
        // what the filters ring ahead of the first doubled note, re the
        // lane's peak; turned to its peak, the half would sound half as loud
        const RING: f32 = 0.01;
        fn double<T: Clone>(events: &mut Vec<T>, late: impl Fn(&T) -> bool) {
            let twice: Vec<T> = events.iter().filter(|e| late(e)).cloned().collect();
            events.extend(twice);
        }
        for style in crate::style::STYLES {
            let score = compose(style, 0);
            let half = score.loop_secs() / 2.0;
            for lane in Lane::ALL {
                let mut doubled = score.clone();
                match lane {
                    Lane::Sparkle => double(&mut doubled.sparkle, |n| n.at >= half),
                    Lane::Comp => double(&mut doubled.comps[0].notes, |n| n.at >= half),
                    Lane::Bass => double(&mut doubled.bass, |n| n.at >= half),
                    Lane::Drums => double(&mut doubled.drums, |h| h.at >= half),
                    // `Score::bar_chords` is a chord a bar, of as many notes
                    // in every song, and a bed plays none: neither can be
                    // struck twice
                    Lane::Pad | Lane::Texture => continue,
                }
                let render = |score| render_lane(score, lane, &mut NoiseStream::new(2));
                let (once, twice) = (render(&score), render(&doubled));
                let peak = |b: &[f32]| b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                let clear = n_samples(half * 0.9);
                let off = (once[..clear].iter().zip(&twice))
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                assert!(
                    off <= RING * peak(&once),
                    "{style:?}'s {lane:?} moved by {off} of its peak {}",
                    peak(&once)
                );
                assert!(
                    peak(&twice[clear..]) > 1.2 * peak(&once[clear..]),
                    "{style:?}'s {lane:?} plays its second half no louder struck twice"
                );
            }
        }
    }

    /// How loud each voice sounds one note through its lane's chain, and the
    /// texture its bed: what a mix is balanced on, so a voice retuned at its
    /// lane's old gains moves the mix, and a part rewritten doesn't. A row holds its own voice alone: over
    /// the 400 ms it is read, two voices rank otherwise than a model of the ear
    /// ranks them (the PR that added this holds both readings).
    #[test]
    fn a_voice_sounds_its_note_at_its_level() {
        use crate::audition::loudest_lufs;
        use crate::compose::{Comp, DrumKind, Instrument, compose};
        use crate::style::SLEEP;
        use crate::synth::AUDIBLE_STEP_DB;
        // each lane's note, amid those its songs play
        let note = |midi, vel, dur| Note {
            at: 0.0,
            midi,
            vel,
            dur,
        };
        let comp = note(60, 0.5, 1.0);
        let song = |style| Score {
            // a tempo of its own: the pad's level moves with how long it
            // holds a chord
            bpm: 80.0,
            bar_chords: [[60, 64, 67, 71]; 8],
            sparkle: vec![note(72, 0.35, 2.0)],
            bass: vec![note(33, 0.65, 0.5)],
            // a kick's sidechain would dip the others' notes
            drums: Vec::new(),
            kit: Kit::UNIT,
            ..compose(style, 0)
        };
        type Row = (Lane, Option<Instrument>, f64);
        let hiphop: &[Row] = &[
            (Lane::Pad, None, -8.0),
            (Lane::Drums, None, -9.3),
            (Lane::Texture, None, -30.9),
            (Lane::Bass, None, -11.2),
            (Lane::Sparkle, Some(Instrument::Pluck), -12.8),
            (Lane::Sparkle, Some(Instrument::Kalimba), -12.7),
            (Lane::Sparkle, Some(Instrument::EpVel), -15.4),
            (Lane::Comp, Some(Instrument::EpVel), -15.0),
            (Lane::Comp, Some(Instrument::Guitar), -18.0),
            (Lane::Comp, Some(Instrument::Piano), -18.1),
        ];
        let sleep: &[Row] = &[
            (Lane::Pad, None, -6.7),
            (Lane::Drums, None, -7.5),
            (Lane::Texture, None, -30.5),
            (Lane::Bass, None, -11.2),
            (Lane::Sparkle, Some(Instrument::Vibraphone), -11.8),
            (Lane::Sparkle, Some(Instrument::EpVel), -14.3),
            (Lane::Comp, Some(Instrument::EpVel), -15.0),
        ];
        let mut off = Vec::new();
        for (style, rows) in [(&HIPHOP, hiphop), (&SLEEP, sleep)] {
            let song = song(style);
            let kick = Score {
                drums: vec![Hit {
                    at: 0.0,
                    kind: DrumKind::Kick,
                    gain: 1.0,
                }],
                ..song.clone()
            };
            let mut strikes = vec![
                (Lane::Pad, None, song.clone()),
                (Lane::Bass, None, song.clone()),
                (Lane::Drums, None, kick),
                (Lane::Texture, None, song.clone()),
            ];
            for &(lead_instrument, _) in style.writing.lead.instruments {
                let score = Score {
                    lead_instrument,
                    ..song.clone()
                };
                strikes.push((Lane::Sparkle, Some(lead_instrument), score));
            }
            for (instrument, _) in style.writing.comp_instruments() {
                let mut score = song.clone();
                score.comps[Chair::First as usize] = Comp {
                    instrument,
                    notes: vec![comp],
                };
                strikes.push((Lane::Comp, Some(instrument), score));
            }
            for (lane, instrument, score) in strikes {
                let got = loudest_lufs(&render_lane(&score, lane, &mut NoiseStream::new(0)));
                let row = rows.iter().find(|&&(l, i, _)| (l, i) == (lane, instrument));
                if row.is_none_or(|&(.., want)| (got - want).abs() > AUDIBLE_STEP_DB) {
                    let instrument = instrument
                        .map_or("None".to_owned(), |i| format!("Some(Instrument::{i:?})"));
                    off.push(format!(
                        "{style:?}: (Lane::{lane:?}, {instrument}, {got:.1}), for {row:?}"
                    ));
                }
            }
        }
        assert!(
            off.is_empty(),
            "voices off their level, or without a row: if you meant that, set the rows these lines give: {off:#?}"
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
                        bed.iter().all(|v| v.is_finite()),
                        "{style:?} seed {seed} {name}: a sample isn't finite"
                    );
                }
                // every musical lane phase-locks; only a free bed runs on its own
                for (name, bed) in [
                    ("pad", pad),
                    ("sparkle", sparkle),
                    ("comp", comp),
                    ("drums", drums),
                    ("bass", bass),
                ] {
                    assert_eq!(bed.len(), n, "{style:?} seed {seed} {name} length");
                }
                match style.sound.bed {
                    Bed::Free => assert_eq!(
                        texture.len(),
                        1 << 19,
                        "the ratified texture loop; a new length is a new sound"
                    ),
                    Bed::Breathing => assert_eq!(texture.len(), n),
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
