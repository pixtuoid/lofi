//! The whole-lane chain behind `render_lane`.

use super::recipe::{Gains, PadTone, Part, Recipe, part};
use super::voices::{chord, drum_hit};
use super::wow_flutter::WowFlutter;
use super::{NoteVoice, n_samples, place, samples_at};
use crate::compose::kicks;
use crate::compose::{Chair, HeldChord, Hit, Kit, Lane, Note, Score};
use crate::dsp::biquad::butter_lowpass;
use crate::dsp::onepole::Tilt;
use crate::dsp::{NoiseStream, SAMPLE_RATE, bandpass, gain_of_db, lowpass};

fn scale(buf: &mut [f32], gain: f64) {
    buf.iter_mut().for_each(|v| *v *= gain as f32);
}

/// How often the vinyl's crackle pops a second, on average, as the ticks in the
/// hiphop references' bare openings do (LOFI-BIBLE.md §3, Texture).
pub(crate) const CRACKLE_POPS_PER_SEC: f32 = 4.6;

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

/// The vinyl's crackle, a loop of `secs`: pops at even odds anywhere, none cut
/// by the loop's end, their peaks drawn about `pop_peak_db`. They draw from the
/// caller's stream ON PURPOSE — unpitched, so variation is a feature;
/// everything melodic comes from the [`Score`].
pub(super) fn crackle(secs: f32, pop_peak_db: f64, rng: &mut NoiseStream) -> Vec<f32> {
    let mut buf = vec![0.0; n_samples(secs)];
    for _ in 0..(secs * CRACKLE_POPS_PER_SEC).round() as usize {
        let at = rng.unit() * (secs - POP_S);
        place(
            &mut buf,
            &crackle_pop(rng, pop_peak_db, SAMPLE_RATE),
            at,
            1.0,
        );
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
        Part::Crackle { pop_peak_db } => crackle(loop_s, pop_peak_db, rng),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{band_energy_share, centroid_hz};
    use crate::score;
    use crate::style::HIPHOP;
    use crate::synth::SR;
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
        let bar_s = 2.0;
        let chords = super::super::frozen::a_bar_each([score::chord_at_bar(0); 2], bar_s);
        let pad = Part::Chords {
            chords: &chords,
            sound: &HIPHOP.sound,
        };
        let rendered = render_part(&pad, 8.0 * bar_s, &mut NoiseStream::new(0));
        assert_eq!(rendered.len(), n_samples(2.0 * bar_s));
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

    /// A loop's end cuts none of its pops.
    #[test]
    fn a_loop_holds_its_pops_whole() {
        let one_pop = CRACKLE_POPS_PER_SEC.recip();
        let whole = crackle_pop(&mut NoiseStream::new(6), 0.0, SAMPLE_RATE).len();
        for seed in 0..200 {
            let mut rng = NoiseStream::new(seed);
            let buf = crackle(one_pop, HIPHOP.sound.pop_peak_db, &mut rng);
            let from = buf.iter().position(|&v| v != 0.0).expect("a pop");
            let to = buf.iter().rposition(|&v| v != 0.0).expect("a pop");
            assert_eq!(to + 1 - from, whole, "seed {seed}'s pop is cut");
        }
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
                    Lane::Pad => double(&mut doubled.chords, |c| c.at >= half),
                    // the crackle plays no note to strike twice
                    Lane::Texture => continue,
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
                // power, for the tape holds the drums' peaks down
                let power = |b: &[f32]| b.iter().map(|v| v * v).sum::<f32>();
                assert!(
                    power(&twice[clear..]) > 1.5 * power(&once[clear..]),
                    "{style:?}'s {lane:?} plays its second half no louder struck twice"
                );
            }
        }
    }

    /// How loud each voice sounds one note through its lane's chain, and the
    /// texture its crackle: what a mix is balanced on, so a voice retuned at its
    /// lane's old gains moves the mix, and a part rewritten doesn't. A row holds
    /// its own voice alone: over the 400 ms it is read, two voices rank otherwise
    /// than a model of the ear ranks them (the PR that added this holds both
    /// readings).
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
            // the crackle's pops are counted, and drawn, by the loop's length
            bpm: 80.0,
            // the pad's level moves with how long it holds a chord
            chords: vec![HeldChord {
                at: 0.0,
                dur: 3.0,
                notes: vec![60, 64, 67, 71],
            }],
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
            (Lane::Texture, None, -46.7),
            (Lane::Bass, None, -11.2),
            (Lane::Sparkle, Some(Instrument::Pluck), -12.8),
            (Lane::Sparkle, Some(Instrument::Kalimba), -12.7),
            (Lane::Sparkle, Some(Instrument::EpVel), -15.4),
            (Lane::Comp, Some(Instrument::EpVel), -15.0),
            (Lane::Comp, Some(Instrument::Guitar), -18.0),
            (Lane::Comp, Some(Instrument::Piano), -18.1),
        ];
        let sleep: &[Row] = &[
            (Lane::Pad, None, -10.7),
            (Lane::Drums, None, -7.5),
            (Lane::Texture, None, -58.7),
            (Lane::Bass, None, -11.2),
            (Lane::Sparkle, Some(Instrument::Vibraphone), -13.8),
            (Lane::Sparkle, Some(Instrument::EpVel), -16.3),
            (Lane::Comp, Some(Instrument::EpVel), -18.0),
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
