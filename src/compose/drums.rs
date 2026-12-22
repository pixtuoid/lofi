//! A drummer's part, written as a rhythm machine's is: a bar's figure for each
//! piece of the kit, repeated through the song. The kick's alone varies, over
//! [`STATEMENT_BARS`], as a TR-808 plays its basic rhythm as "A / AB / B" and
//! its "AUTO FILL IN" as often as every 4 measures
//! (<https://www.sweetwater.com/sweetcare/articles/roland-tr-808-technical-specifications/>).
//! LOFI-BIBLE §2 holds what the tracks' drum stems measured.

use super::{
    BEATS_PER_BAR, DrumKind, GEN_LOOP_BARS, HAT_JITTER_S, Hit, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR,
    STATEMENT_BARS, STEPS_PER_BEAT, Spread, chance, kind, swing_delay,
};
use crate::dsp::NoiseStream;

/// How a style's songs draw their drums. Its shares and chances are its
/// playlist's drum stems'.
pub(crate) struct DrumPart {
    /// The share of its songs whose snare falls on beat 3 alone, not on 2 and
    /// 4.
    pub(crate) half_time_p: f32,
    /// Each 16th of a bar, the chance a kick figure strikes it.
    pub(crate) kick_p: [f32; SIXTEENTHS_PER_BAR],
    /// The note values its hats keep, each with its weight.
    pub(crate) hats: &'static [(HatStep, u32)],
    /// The share of its songs that swing, the rest straight.
    pub(crate) swung_p: f32,
    /// Whether the kick swings with the hats or stays straight.
    pub(crate) kick_swings: bool,
    /// The share of its songs whose loop's last hat opens.
    pub(crate) open_hat_p: f32,
    /// The gain of a kick on the downbeat, and of any other.
    pub(crate) downbeat_gain: f32,
    pub(crate) kick_gain: f32,
    pub(crate) snare_gain: f32,
}

/// The note value a song's hats keep.
#[derive(Clone, Copy)]
pub(crate) enum HatStep {
    Quarter,
    Eighth,
    Sixteenth,
}

impl HatStep {
    /// The 16ths from one hat to the next.
    const fn steps(self) -> usize {
        match self {
            HatStep::Quarter => STEPS_PER_BEAT,
            HatStep::Eighth => STEPS_PER_BEAT / 2,
            HatStep::Sixteenth => 1,
        }
    }
}

/// The 16ths the snare strikes: a backbeat's, and half-time's.
const BACKBEAT: &[usize] = &[STEPS_PER_BEAT, 3 * STEPS_PER_BEAT];
const HALF_TIME: &[usize] = &[2 * STEPS_PER_BEAT];

/// The chance a statement's second bar draws the kick's figure anew, and its
/// last bar again. A new draw may land on the old figure, so songs change less
/// often than this: as often as the tracks do
/// (`a_songs_kick_answers_and_turns_as_often_as_the_tracks`).
const KICK_ANEW_P: f32 = 0.7;

/// The hats' gain over the snare's, drawn once a song for those on the beat
/// and once for those off it: a track's hats keep these two levels from bar to
/// bar, and either may be the louder. Both playlists' hats sit as far under
/// their snares.
const HAT_OVER_SNARE: Spread = Spread::between(0.24, 0.88);

/// A 16th hat's gain under its off-eighths': LOFI-BIBLE §2's fill-16ths over
/// its off-8ths, each range at its middle.
const SIXTEENTH_SOFTER: f32 = 50.0 / 80.0;

/// A straight song's swing, and a swung one's, as [`swing_delay`] reads them:
/// a swung off-eighth sits at 0.52 to 0.64 of its beat.
const STRAIGHT: f32 = 0.5;
const SWUNG: Spread = Spread::between(0.54, 0.78);

/// How much of the off-eighth's swing each 16th of a beat takes, so an odd
/// one stays halfway between its neighbours.
const SWING_SHARE: [f32; STEPS_PER_BEAT] = [0.0, 0.5, 1.0, 0.5];

/// How far behind the hats a song's kicks land, in seconds, the width of the
/// tracks' quartiles.
const KICK_LAG: Spread = Spread::between(0.0, 0.013);

/// How far each hit lands from its slot, in seconds, the kick and snare
/// mostly late.
const KICK_JITTER: Spread = Spread::between(-0.003, 0.007);
const SNARE_JITTER: Spread = Spread::between(-0.0024, 0.0056);
const HAT_JITTER: Spread = Spread::between(-HAT_JITTER_S / 2.0, HAT_JITTER_S / 2.0);

/// Each bar's level wobble, which all its hits share, and each hit's own.
const WOBBLE: Spread = Spread::between(0.9, 1.1);
const HIT_ACCENT: Spread = Spread::between(0.95, 1.05);

/// The 16ths of a bar a kick strikes.
type Kicks = [bool; SIXTEENTHS_PER_BAR];

/// What a song's drums strike, drawn once and kept through it.
struct Figure {
    /// Each bar of a statement's kicks.
    kicks: [Kicks; STATEMENT_BARS],
    snares: &'static [usize],
    /// Each 16th's hat, at its gain.
    hats: [Option<f32>; SIXTEENTHS_PER_BAR],
    /// The 16th of the loop's last bar whose hat opens.
    open_hat: Option<usize>,
    hat_swing: f32,
    kick_swing: f32,
    kick_lag: f32,
}

impl DrumPart {
    /// The part over the loop.
    pub(super) fn write(&self, rng: &mut NoiseStream, beat_s: f32) -> Vec<Hit> {
        self.figure(rng).lay(rng, self, beat_s)
    }

    fn figure(&self, rng: &mut NoiseStream) -> Figure {
        let snares = if chance(rng, self.half_time_p) {
            HALF_TIME
        } else {
            BACKBEAT
        };
        let every = kind(rng.unit(), self.hats).steps();
        let mut hat_gain = || self.snare_gain * HAT_OVER_SNARE.draw(rng);
        let (on_beat, off_beat) = (hat_gain(), hat_gain());
        let hat = |step: usize| match step % STEPS_PER_BEAT {
            0 => on_beat,
            2 => off_beat,
            _ => off_beat * SIXTEENTH_SOFTER,
        };
        let hat_swing = if chance(rng, self.swung_p) {
            SWUNG.draw(rng)
        } else {
            STRAIGHT
        };
        Figure {
            snares,
            hats: std::array::from_fn(|step| step.is_multiple_of(every).then(|| hat(step))),
            open_hat: chance(rng, self.open_hat_p).then_some(SIXTEENTHS_PER_BAR - every),
            hat_swing,
            kick_swing: if self.kick_swings {
                hat_swing
            } else {
                STRAIGHT
            },
            kick_lag: KICK_LAG.draw(rng),
            kicks: self.kicks(rng, snares),
        }
    }

    /// A statement's kicks: a first bar, which the second may answer and the
    /// last may turn from, each by a second half of its own, where over half
    /// of the hits the tracks change fall.
    fn kicks(&self, rng: &mut NoiseStream, snares: &[usize]) -> [Kicks; STATEMENT_BARS] {
        let first = self.kicks_from(0, [false; SIXTEENTHS_PER_BAR], rng, snares);
        let mut or_anew = |bar: Kicks| {
            if chance(rng, KICK_ANEW_P) {
                self.kicks_from(SIXTEENTHS_PER_BAR / 2, first, rng, snares)
            } else {
                bar
            }
        };
        let second = or_anew(first);
        let last = or_anew(second);
        [first, second, first, last]
    }

    /// `bar` with its kicks drawn anew from the 16th `from` on, none under a
    /// snare, as few of the tracks' are.
    fn kicks_from(
        &self,
        from: usize,
        mut bar: Kicks,
        rng: &mut NoiseStream,
        snares: &[usize],
    ) -> Kicks {
        for step in from..SIXTEENTHS_PER_BAR {
            bar[step] = chance(rng, self.kick_p[step]) && !snares.contains(&step);
        }
        bar
    }
}

impl Figure {
    /// The figure over the loop, clamped non-negative so a bar-0 jitter can't
    /// leave it.
    fn lay(&self, rng: &mut NoiseStream, part: &DrumPart, beat_s: f32) -> Vec<Hit> {
        let step_s = SIXTEENTH_BEATS * beat_s;
        let mut out = Vec::new();
        for bar in 0..GEN_LOOP_BARS {
            let bar_at = bar as f32 * BEATS_PER_BAR * beat_s;
            let wobble = WOBBLE.draw(rng);
            let mut hit = |kind: DrumKind, at: f32, jitter: Spread, gain: f32| {
                out.push(Hit {
                    at: jitter.after(bar_at + at, rng).max(0.0),
                    kind,
                    gain: gain * wobble * HIT_ACCENT.draw(rng),
                });
            };
            for step in 0..SIXTEENTHS_PER_BAR {
                let at = step as f32 * step_s;
                let swung = |swing: f32| {
                    at + SWING_SHARE[step % STEPS_PER_BEAT] * swing_delay(swing, 2.0 * step_s)
                };
                if self.kicks[bar % STATEMENT_BARS][step] {
                    let gain = if step == 0 {
                        part.downbeat_gain
                    } else {
                        part.kick_gain
                    };
                    let at = swung(self.kick_swing) + self.kick_lag;
                    hit(DrumKind::Kick, at, KICK_JITTER, gain);
                }
                if self.snares.contains(&step) {
                    hit(DrumKind::Snare, at, SNARE_JITTER, part.snare_gain);
                }
                if let Some(gain) = self.hats[step] {
                    let opens = bar == GEN_LOOP_BARS - 1 && self.open_hat == Some(step);
                    let kind = if opens {
                        DrumKind::OpenHat
                    } else {
                        DrumKind::Hat
                    };
                    hit(kind, swung(self.hat_swing), HAT_JITTER, gain);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        DrumKind, GEN_LOOP_BARS, HAT_JITTER_S, Hit, STATEMENT_BARS, Score, compose,
    };
    use super::{KICK_JITTER, KICK_LAG};
    use crate::style::{HIPHOP, SLEEP, STYLES};

    /// The songs each share is read over.
    const SONGS: u64 = 2000;

    /// The hits of `kinds` in each of `score`'s bars, timed from the bar's
    /// line, a hit that anticipates a bar in the bar it anticipates.
    fn bars(score: &Score, kinds: &[DrumKind]) -> Vec<Vec<f32>> {
        let bar_s = score.bar_s();
        let mut bars = vec![Vec::new(); GEN_LOOP_BARS];
        for &Hit { at, kind, .. } in &score.drums {
            if kinds.contains(&kind) {
                let bar = ((at + HAT_JITTER_S) / bar_s) as usize;
                bars[bar].push(at - bar as f32 * bar_s);
            }
        }
        bars
    }

    /// Whether two bars strike the same slots, each hit within the widest
    /// jitter of its like.
    fn alike(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= HAT_JITTER_S)
    }

    #[test]
    fn a_songs_hats_play_one_figure_every_bar() {
        for style in STYLES {
            for seed in 0..64 {
                let hats = bars(&compose(style, seed), &[DrumKind::Hat, DrumKind::OpenHat]);
                for (bar, hits) in hats.iter().enumerate() {
                    assert!(
                        alike(hits, &hats[0]),
                        "{style:?} seed {seed}: bar {bar}'s hats {hits:?} aren't bar 0's {:?}",
                        hats[0]
                    );
                }
            }
        }
    }

    #[test]
    fn the_answers_drums_repeat_the_statements() {
        for style in STYLES {
            for seed in 0..64 {
                let score = compose(style, seed);
                for kind in [DrumKind::Kick, DrumKind::Snare] {
                    let hits = bars(&score, &[kind]);
                    let (statement, answer) = hits.split_at(STATEMENT_BARS);
                    assert!(
                        statement.iter().zip(answer).all(|(a, b)| alike(a, b)),
                        "{style:?} seed {seed}: {kind:?} {statement:?} then {answer:?}"
                    );
                }
            }
        }
    }

    /// The tracks a statement's second bar differs from its first on, and its
    /// last from its second: of both playlists' 68 whose kick is sure and
    /// whose third bar repeats the first.
    #[test]
    fn a_songs_kick_answers_and_turns_as_often_as_the_tracks() {
        for style in STYLES {
            let (mut answers, mut turns) = (0, 0);
            for seed in 0..SONGS {
                let kicks = bars(&compose(style, seed), &[DrumKind::Kick]);
                answers += u64::from(!alike(&kicks[1], &kicks[0]));
                turns += u64::from(!alike(&kicks[3], &kicks[1]));
            }
            for (name, n, tracks) in [
                ("answers", answers, 37.0 / 68.0),
                ("turns", turns, 35.0 / 68.0),
            ] {
                let share = n as f64 / SONGS as f64;
                assert!(
                    (share - tracks).abs() < 0.05,
                    "{style:?}: the kick {name} in {share:.3} of songs, {tracks:.3} of tracks"
                );
            }
        }
    }

    /// Hiphop's swung tracks play the kick's off-eighths where their hats' are,
    /// 0.575 of the beat against 0.586; sleep's play them straight, 0.510
    /// against 0.569, and the two don't move together over its tracks.
    #[test]
    fn the_kick_swings_with_the_hats_where_the_tracks_kick_does() {
        for (style, swings) in [(&HIPHOP, true), (&SLEEP, false)] {
            let mut latest = 0.0f32;
            for seed in 0..64 {
                let score = compose(style, seed);
                let beat_s = score.beat_s();
                for hit in score.drums.iter().filter(|h| h.kind == DrumKind::Kick) {
                    let place = (hit.at / beat_s).fract();
                    if (0.45..0.7).contains(&place) {
                        latest = latest.max((place - 0.5) * beat_s);
                    }
                }
            }
            let straight = KICK_LAG.hi() + KICK_JITTER.hi();
            assert_eq!(
                latest > straight,
                swings,
                "{style:?}: a kick's off-eighth {latest} s late, straight ones at most {straight}"
            );
        }
    }

    /// The references' split reads one open hat in 724 hat hits, on one track
    /// of six (1.6% of its own); sleep plays none (the sleepy register).
    #[test]
    fn an_open_hat_is_as_rare_as_the_tracks() {
        for (style, most) in [(&HIPHOP, 0.015), (&SLEEP, 0.0)] {
            let (mut open, mut hats) = (0, 0);
            for seed in 0..SONGS {
                for hit in &compose(style, seed).drums {
                    open += u32::from(hit.kind == DrumKind::OpenHat);
                    hats += u32::from(matches!(hit.kind, DrumKind::Hat | DrumKind::OpenHat));
                }
            }
            let share = f64::from(open) / f64::from(hats);
            assert!(share <= most, "{style:?}: {share:.4} of hats open");
            assert_eq!(open > 0, most > 0.0, "{style:?}: {open} open hats");
        }
    }
}
