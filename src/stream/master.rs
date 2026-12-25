//! The master bus: each lane at its gain for how busy the room is, and the
//! ceiling the mix plays under.

use std::collections::VecDeque;

use crate::compose::Lane;
use crate::dsp::gain_of_db;
use crate::synth::Sound;

/// The intensities at which the mix plays pixtuoid's Empty, Moderate and Busy
/// offices.
pub const TIER_INTENSITIES: [f32; 3] = [0.0, 0.5, 1.0];

/// How loud every style's median song plays every room while it is dry, in LUFS:
/// a listener crosses from one style to another as day turns to night, and from
/// room to room as the office fills, and neither may turn the music up or down.
/// Hiphop's in 0.3.0, which leaves the ceiling a rare backstop.
pub const ROOM_LUFS: f64 = -18.2;

/// Each lane's gain at each of [`TIER_INTENSITIES`], ahead of the style's
/// [`level_db`](crate::synth::Sound::level_db), which can turn a rise here into
/// a fall: pixtuoid's `TierGain`s, moved here from
/// <https://github.com/pixtuoid/pixtuoid/blob/a63f1782f477c357666e71a9c1147090b47fe17d/crates/pixtuoid-scene/src/audio/mod.rs#L98-L107>,
/// but the comp's at Empty, the lead's at the working tiers, the drums' there,
/// set toward the scorecard's `drums %` of the hiphop playlist, and the pad's,
/// which are its style's. They say how a lane's gain beside the others' moves
/// with the intensity. How loud a style sounds the lane beside them is its
/// recipe's [`Gains`](crate::synth::Gains), or the crackle's
/// [`pop_peak_db`](crate::synth::Sound::pop_peak_db).
fn tier_gains(sound: &Sound, lane: Lane) -> [f32; 3] {
    match lane {
        Lane::Pad => sound.pad.tier_gains,
        // melody is one of a lofi track's layers (Fields-Meyer 2025, p.115);
        // that it plays at every tier, and how loud, is opinion, but for more
        // at Busy than at Moderate: "busy adds" (docs/phase0-ratification.md)
        Lane::Sparkle => [0.70, 0.50, 0.55],
        // at Empty too, as the playlists' tracks play keys where no kit does
        // (LOFI-BIBLE.md R11), and softest there, so it still rises with the
        // intensity
        Lane::Comp => [0.40, 0.60, 0.70],
        Lane::Drums => [0.0, 0.65, 0.80],
        // the gains each style's `pop_peak_db` is set at
        Lane::Texture => [0.78, 0.84, 0.78],
        // never 0, and rising where the pad's falls: the lane must hold up
        // once the drums and pixtuoid's typing enter and the comp gets louder
        Lane::Bass => [0.60, 0.70, 0.75],
    }
}

/// `lane`'s gain at `intensity` in a song of this `sound`: its [`tier_gains`],
/// raised by the style's [`level_db`](crate::synth::Sound::level_db). Each is
/// read there by itself, so one level raises every lane between two tiers too.
pub(crate) fn lane_gain(sound: &Sound, lane: Lane, intensity: f32) -> f32 {
    let level = sound.level_db.map(|db| gain_of_db(db) as f32);
    at_intensity(tier_gains(sound, lane), intensity) * at_intensity(level, intensity)
}

/// `gains`' at `intensity`: its own at each of [`TIER_INTENSITIES`], linear
/// between them, which is opinion.
fn at_intensity(gains: [f32; 3], intensity: f32) -> f32 {
    let k = usize::from(intensity >= TIER_INTENSITIES[1]);
    let (lo, hi) = (TIER_INTENSITIES[k], TIER_INTENSITIES[k + 1]);
    let t = (intensity - lo) / (hi - lo);
    // exact at both ends, so each anchor plays its tier's gains
    gains[k] * (1.0 - t) + gains[k + 1] * t
}

/// `lane`'s gain at `intensity` where a song of this `sound` plays no note of
/// it: its [`lane_gain`] there, or where that is 0 the one at the nearest of
/// [`TIER_INTENSITIES`] at which it plays, so the tails it rings out, and the
/// entry it next makes, sound at a gain it plays at.
pub(crate) fn resting_gain(sound: &Sound, lane: Lane, intensity: f32) -> f32 {
    let gain = lane_gain(sound, lane, intensity);
    if gain > 0.0 {
        return gain;
    }
    TIER_INTENSITIES
        .map(|tier| (tier, lane_gain(sound, lane, tier)))
        .into_iter()
        .filter(|&(_, gain)| gain > 0.0)
        .min_by(|a, b| (a.0 - intensity).abs().total_cmp(&(b.0 - intensity).abs()))
        .map_or(gain, |(_, gain)| gain)
}

/// The peak no sample of [`render`](crate::Performance::render) passes, after
/// EBU R 128 (<https://tech.ebu.ch/docs/r/r128.pdf>), which recommends "that
/// the True Peak Level of a programme shall not exceed −1 dBTP". Held on
/// sample peaks: a true peak needs oversampling, so a peak between two samples
/// can still pass it.
const CEILING_DBFS: f32 = -1.0;
// a sample past full scale is past what `Frame` promises
const _: () = assert!(CEILING_DBFS <= 0.0);

/// How far ahead the limiter looks: how late the mix plays, and how long the
/// gain takes to fall to a peak's need. Opinion: [Luff]'s example.
///
/// [Luff]: https://signalsmith-audio.co.uk/writing/2022/limiter/
pub(crate) const LOOKAHEAD_S: f64 = 0.005;

/// How many frames late the ceiling plays the mix at `sr`: its
/// [`LOOKAHEAD_S`].
pub(crate) fn lookahead(sr: u32) -> usize {
    (LOOKAHEAD_S * f64::from(sr)) as usize
}

/// How much longer than the lookahead a peak holds the gain down, which keeps
/// it from fluttering between peaks close together. Opinion: [Luff]'s
/// example.
///
/// [Luff]: https://signalsmith-audio.co.uk/writing/2022/limiter/
const HOLD_S: f64 = 0.015;

/// How long the gain takes to double once a peak's hold ends: an exponential
/// rise, "thus resulting in a linear hearing sensation"
/// (<https://users.iem.at/zmoelnig/publications/limiter>). Unlike a one-pole's
/// approach it lands on its target exactly, so the gain back at 1 keeps no
/// trace of the peak. Opinion.
const RELEASE_S: f64 = 0.1;

/// The limiter averages its gains as integer steps of 2^−`GAIN_BITS`, whose
/// running sum keeps no rounding from frames long gone; 40 bits keep the sum
/// over up to 2¹³ frames exact in an `f64`.
const GAIN_BITS: i32 = 40;

/// The master ceiling: a feedforward limiter with a lookahead, then a hard
/// clamp. Each frame's needed gain is held as a moving minimum over the
/// lookahead and the hold, released, then averaged over the lookahead, and the
/// mix played that late: every gain the average takes was held at or under
/// the need of the frame it scales, so the limiter alone holds the ceiling
/// ([Luff]). Each stage is per frame, so no chunking moves it.
///
/// [Luff]: https://signalsmith-audio.co.uk/writing/2022/limiter/
pub(crate) struct Ceiling {
    /// The ceiling's amplitude: in `f32`, the sample type, so a sample limited
    /// to it in `f64` never rounds past it.
    limit: f32,
    /// The frames the moving minimum spans: the lookahead's and the hold's.
    window: u64,
    /// The released gain's factor of rise per frame.
    rise: f64,
    /// The mix's last frames, as many as the lookahead.
    late: VecDeque<[f64; 2]>,
    /// `(frame, need)` for each frame in the window whose need no later frame's
    /// undercuts: increasing in both, so the first is the window's minimum.
    needs: VecDeque<(u64, f64)>,
    /// Frames seen.
    frame: u64,
    /// The held gain, released.
    released: f64,
    /// The released gains over the lookahead and one frame, in steps, and
    /// their sum.
    steps: VecDeque<u64>,
    sum: u64,
}

impl Ceiling {
    pub(crate) fn new(sr: u32) -> Self {
        let rate = f64::from(sr);
        let lookahead = lookahead(sr);
        let window = lookahead + (HOLD_S * rate) as usize + 1;
        let unit = 1u64 << GAIN_BITS;
        // each with room for one more than it keeps: a frame pushes before it
        // pops
        let mut late = VecDeque::with_capacity(lookahead + 1);
        late.resize(lookahead, [0.0; 2]);
        let mut steps = VecDeque::with_capacity(lookahead + 2);
        steps.resize(lookahead + 1, unit);
        Self {
            limit: gain_of_db(f64::from(CEILING_DBFS)) as f32,
            window: window as u64,
            rise: 2f64.powf(1.0 / (RELEASE_S * rate)),
            late,
            needs: VecDeque::with_capacity(window + 1),
            frame: 0,
            released: 1.0,
            steps,
            sum: unit * (lookahead + 1) as u64,
        }
    }

    /// [`limit_heard`](Self::limit_heard), no gain heard.
    #[cfg(test)]
    pub(crate) fn limit(&mut self, buf: &mut [[f64; 2]]) {
        self.limit_heard(buf, |_| ());
    }

    /// Limits `buf`'s stereo frames in place, as late as the lookahead, both
    /// sides at the one gain the louder needs, so the image holds; `heard`
    /// hears each frame's gain as it plays.
    pub(crate) fn limit_heard(&mut self, buf: &mut [[f64; 2]], mut heard: impl FnMut(f64)) {
        let limit = f64::from(self.limit);
        let unit = (1u64 << GAIN_BITS) as f64;
        for x in buf {
            let peak = x[0].abs().max(x[1].abs());
            let need = if peak > limit { limit / peak } else { 1.0 };
            while self.needs.back().is_some_and(|&(_, n)| n >= need) {
                self.needs.pop_back();
            }
            self.needs.push_back((self.frame, need));
            while self
                .needs
                .front()
                .is_some_and(|&(at, _)| at + self.window <= self.frame)
            {
                self.needs.pop_front();
            }
            let held = self.needs.front().map_or(1.0, |&(_, n)| n);
            self.released = held.min(self.released * self.rise);
            // rounded down, so the average stays at or under every need
            let step = (self.released * unit) as u64;
            self.steps.push_back(step);
            self.sum += step;
            self.sum -= self.steps.pop_front().unwrap_or(0);
            self.late.push_back(*x);
            let gain = self.gain();
            heard(gain);
            *x = self
                .late
                .pop_front()
                .unwrap_or_default()
                .map(|side| side * gain);
            self.frame += 1;
        }
    }

    /// The gain the last frame limited played at: the average of the steps.
    pub(crate) fn gain(&self) -> f64 {
        self.sum as f64 / (self.steps.len() as f64 * (1u64 << GAIN_BITS) as f64)
    }

    /// `x` as a sample, clamped to the ceiling.
    pub(crate) fn clamp(&self, x: f64) -> f32 {
        (x as f32).clamp(-self.limit, self.limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::assert_chunk_invariant;
    use crate::dsp::{NoiseStream, SAMPLE_RATE};
    use crate::style::STYLES;

    #[test]
    fn a_lane_rests_at_its_gain_or_else_its_nearest_playing_tiers() {
        let [empty, moderate, busy] = TIER_INTENSITIES;
        let between = f32::midpoint(moderate, busy);
        for (lane, intensity, rests_at) in [
            (Lane::Drums, empty, moderate),
            (Lane::Pad, between, between),
        ] {
            for style in STYLES {
                assert_eq!(
                    resting_gain(&style.sound, lane, intensity),
                    lane_gain(&style.sound, lane, rests_at),
                    "{style:?}'s {lane:?} at {intensity}"
                );
            }
        }
    }

    /// `amplitude` cos at `hz` for `secs`, from its crest.
    fn tone(amplitude: f64, hz: f64, secs: f64) -> Vec<f64> {
        let sr = f64::from(SAMPLE_RATE);
        (0..(secs * sr) as usize)
            .map(|i| amplitude * (std::f64::consts::TAU * hz * i as f64 / sr).cos())
            .collect()
    }

    /// `buf`, centred, through a fresh ceiling's limiter, before its clamp:
    /// one side of it, which plays as the other.
    fn limited(buf: &[f64]) -> (Vec<f64>, Ceiling) {
        let mut ceiling = Ceiling::new(SAMPLE_RATE);
        let mut out: Vec<[f64; 2]> = buf.iter().map(|&x| [x; 2]).collect();
        ceiling.limit(&mut out);
        assert!(
            out.iter().all(|[l, r]| l.to_bits() == r.to_bits()),
            "a centred mix played apart"
        );
        (out.iter().map(|&[l, _]| l).collect(), ceiling)
    }

    /// How many of `buf`'s samples the clamp changes.
    fn clamped(ceiling: &Ceiling, buf: &[f64]) -> usize {
        buf.iter()
            .filter(|&&x| ceiling.clamp(x) != x as f32)
            .count()
    }

    /// The frames the limiter plays its input late by: where a tone from
    /// silence first sounds.
    fn delay(out: &[f64]) -> usize {
        out.iter().position(|&v| v != 0.0).unwrap_or(out.len())
    }

    #[test]
    fn the_limiter_tells_the_gain_each_frame_plays_at() {
        let input: Vec<[f64; 2]> = tone(2.0, 440.0, 0.5).into_iter().map(|x| [x; 2]).collect();
        let (mut out, mut heard) = (input.clone(), Vec::new());
        Ceiling::new(SAMPLE_RATE).limit_heard(&mut out, |gain| heard.push(gain));
        let late = lookahead(SAMPLE_RATE);
        assert_eq!(heard.len(), out.len());
        assert!(heard.iter().any(|&g| g < 1.0), "nothing was turned down");
        let off = (out[late..].iter().zip(&input).zip(&heard[late..]))
            .position(|((y, x), &g)| y[0].to_bits() != (x[0] * g).to_bits());
        assert_eq!(off, None);
    }

    #[test]
    fn a_peak_on_either_side_turns_both_down_alike() {
        let limit = f64::from(Ceiling::new(SAMPLE_RATE).limit);
        let late = lookahead(SAMPLE_RATE);
        for loud in [0, 1] {
            // the loud side's tone, and the quiet side a tenth of it
            let frame = |x: f64| {
                let mut frame = [0.1 * x; 2];
                frame[loud] = x;
                frame
            };
            let mut input: Vec<[f64; 2]> = tone(0.5, 440.0, 0.5).into_iter().map(frame).collect();
            input.extend(tone(2.0, 440.0, 0.5).into_iter().map(frame));
            let mut out = input.clone();
            Ceiling::new(SAMPLE_RATE).limit(&mut out);
            // the quiet side keeps its share of the loud one, so the image holds
            let off = (out[late..].iter().zip(&input)).position(|(y, x)| {
                let (l, q) = (y[loud], y[1 - loud]);
                (q - 0.1 * l).abs() > 1e-12
                    || l.abs() > limit
                    || (l - x[loud]).abs() > 2.0 * x[loud].abs()
            });
            assert_eq!(off, None, "side {loud} loud");
            assert!(
                out.iter().any(|y| y[loud].abs() > 0.99 * limit),
                "side {loud}'s peak never reached the ceiling"
            );
        }
    }

    #[test]
    fn a_burst_from_silence_never_passes_the_ceiling() {
        let mut input = vec![0.0; SAMPLE_RATE as usize / 2];
        input.extend(tone(2.0, 440.0, 1.0));
        let (out, ceiling) = limited(&input);
        assert_eq!(
            clamped(&ceiling, &out),
            0,
            "the clamp caught the limiter's misses"
        );
        let peak = out.iter().fold(0.0f64, |p, v| p.max(v.abs()));
        assert!(
            peak > 0.99 * f64::from(ceiling.limit),
            "the burst should play up to the ceiling: {peak}"
        );
    }

    #[test]
    fn a_sustained_overload_comes_out_limited_not_clipped() {
        let input = tone(2.0, 110.0, 2.0);
        let (out, ceiling) = limited(&input);
        let late = delay(&out);
        let gain = f64::from(ceiling.limit) / 2.0;
        // a limited tone is the tone, quieter; a clipped one is flattened at
        // its crests
        let settled = SAMPLE_RATE as usize / 10;
        let worst = (out[settled..].iter().zip(&input[settled - late..]))
            .fold(0.0f64, |w, (y, x)| w.max((y - x * gain).abs()));
        assert!(
            worst < 1e-3 * f64::from(ceiling.limit),
            "the tone strays {worst} from itself at a steady gain"
        );
        assert_eq!(clamped(&ceiling, &out), 0);
    }

    #[test]
    fn a_quiet_signal_passes_unchanged_at_most_the_lookahead_late() {
        let input = tone(0.1, 440.0, 1.0);
        let (out, _) = limited(&input);
        let late = delay(&out);
        assert!(
            late > 0 && late as f64 <= LOOKAHEAD_S * f64::from(SAMPLE_RATE),
            "the limiter plays {late} frames late"
        );
        let first_diff =
            (out[late..].iter().zip(&input)).position(|(y, x)| y.to_bits() != x.to_bits());
        assert_eq!(first_diff, None, "a sample under the ceiling moved");
    }

    #[test]
    fn the_gain_comes_all_the_way_back_after_an_overload() {
        // noise, so the gains the limiter averages vary frame to frame
        let mut rng = NoiseStream::new(3);
        let mut input: Vec<f64> = (0..SAMPLE_RATE / 2)
            .map(|_| 2.0 * f64::from(rng.norm()))
            .collect();
        input.extend(tone(0.1, 440.0, 2.0));
        let (out, ceiling) = limited(&input);
        let late = delay(&out);
        assert_eq!(clamped(&ceiling, &out), 0, "the overload played unlimited");
        // the last second, long after the overload's release
        let from = out.len() - SAMPLE_RATE as usize;
        let first_diff = (out[from..].iter().zip(&input[from - late..]))
            .position(|(y, x)| y.to_bits() != x.to_bits());
        assert_eq!(
            first_diff, None,
            "the gain never got back to exactly 1, so it still remembers the overload"
        );
    }

    #[test]
    fn a_peak_holds_the_gain_down_then_releases_it_doubling_per_release_time() {
        // a second rate, so a span that counts `SAMPLE_RATE`'s frames misses it
        for sr in [SAMPLE_RATE, 96_000] {
            let frames = |secs: f64| (secs * f64::from(sr)) as usize;
            let (lookahead, hold, release) =
                (frames(LOOKAHEAD_S), frames(HOLD_S), frames(RELEASE_S));
            let mut ceiling = Ceiling::new(sr);
            // a lone peak that needs a quarter of the gain, then silence
            let mut input = vec![0.0; lookahead + hold + 2 * release + 2 * lookahead];
            input[0] = 4.0 * f64::from(ceiling.limit);
            let gains: Vec<f64> = (input.iter())
                .map(|&x| {
                    ceiling.limit(&mut [[x; 2]]);
                    ceiling.gain()
                })
                .collect();
            let held = lookahead + hold;
            assert!(
                gains[lookahead..=held].iter().all(|&g| g == 0.25),
                "the gain must hold at the peak's need through the hold"
            );
            // halfway back one release time on: the box averages the release
            // over the lookahead, so a little under
            let half = gains[held + release];
            let floor = 0.5 * 2f64.powf(-(lookahead as f64) / release as f64);
            assert!(
                (floor..0.5).contains(&half),
                "one release time on, the gain must have doubled: {half}"
            );
            assert!(gains[held + 2 * release - 1] < 1.0, "the release ran fast");
            assert!(
                gains[held + 2 * release + lookahead + 1..]
                    .iter()
                    .all(|&g| g == 1.0),
                "two release times and the lookahead on, the gain must be back at 1"
            );
        }
    }

    #[test]
    fn the_ceiling_plays_in_the_room_it_starts_with() {
        let mut ceiling = Ceiling::new(SAMPLE_RATE);
        let room = |c: &Ceiling| [c.late.capacity(), c.needs.capacity(), c.steps.capacity()];
        let before = room(&ceiling);
        // an overload quieter every frame for two windows, so the moving
        // minimum keeps every frame's need
        let frames = 2 * ceiling.window as usize;
        let limit = f64::from(ceiling.limit);
        let mut input: Vec<[f64; 2]> = (0..frames)
            .map(|i| [limit * (4.0 - 2.0 * i as f64 / frames as f64); 2])
            .collect();
        ceiling.limit(&mut input);
        assert_eq!(room(&ceiling), before, "a buffer grew while playing");
    }

    #[test]
    fn the_ceiling_limits_the_same_however_it_is_chunked() {
        // its sides apart, so a side that drifted from the other shows
        assert_chunk_invariant(
            1,
            || Ceiling::new(SAMPLE_RATE),
            |ceiling, buf| {
                let mut frames: Vec<[f64; 2]> = buf.iter().map(|&x| [x, -0.5 * x]).collect();
                ceiling.limit(&mut frames);
                for (x, [l, r]) in buf.iter_mut().zip(frames) {
                    *x = l + 3.0 * r;
                }
            },
        );
    }
}
