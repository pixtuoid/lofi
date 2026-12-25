//! A drummer's part: how each stroke of it is struck, and what a seed draws for
//! one, written as a rhythm machine's is, a bar's figure for each piece of the
//! kit, repeated through the song. The kick's alone varies, over
//! [`STATEMENT_BARS`], as a TR-808 plays its basic rhythm as "A / AB / B" and
//! its "AUTO FILL IN" can come every 4 measures
//! (<https://www.sweetwater.com/sweetcare/articles/roland-tr-808-technical-specifications/>).
//! LOFI-BIBLE §2 holds what the tracks' drum stems measured.

use std::collections::BTreeMap;

use super::song::MOST_LEAN;
use super::{
    BEATS_PER_BAR, DrumKind, GEN_LOOP_BARS, HAT_JITTER_S, Hit, PartSwing, SIXTEENTH_BEATS,
    SIXTEENTHS_PER_BAR, STATEMENT_BARS, STEPS_PER_BEAT, STEPS_PER_EIGHTH, Spread, Stage, Swing,
    chance, kicks, kind,
};
use crate::dsp::NoiseStream;

/// How a style's drums are struck, its hats in their song's swing.
pub(crate) struct DrumStyle {
    pub(crate) kick_swing: PartSwing,
    pub(crate) snare_swing: PartSwing,
    /// The gain of a kick on the downbeat, and of any other: the accent is
    /// opinion, where a track's kicks all keep one level.
    pub(crate) downbeat_gain: f32,
    pub(crate) kick_gain: f32,
    /// The snare's gain, which its hats' follow ([`Touch::hats_over_snare`]).
    pub(crate) snare_gain: f32,
    /// The gain of a written stroke marked `--`, and of one marked `++`, over the
    /// same stroke with no mark.
    pub(crate) mark_gains: [f32; 2],
}

/// How a seed draws a song's drums in a style. Its shares and chances are its
/// playlist's drum stems' (the PR that added the part holds their measures),
/// but for the downbeat's kick, and `open_hat_p` where it is 0, sleep's
/// register.
#[derive(Debug)]
pub(crate) struct GrooveChances {
    /// The share of its songs whose snare falls on beat 3 alone, not on 2 and
    /// 4.
    pub(crate) half_time_p: f32,
    /// Each 16th of a bar, the chance a kick figure strikes it where the snare
    /// doesn't. The downbeat's is 1, over the tracks', so drums that enter at a
    /// bar line enter on a kick (opinion).
    pub(crate) kick_p: [f32; SIXTEENTHS_PER_BAR],
    /// The figures its hats keep, each with its weight.
    pub(crate) hat_figures: &'static [(HatFigure, u32)],
    /// The share of its songs that swing, the rest straight.
    pub(crate) swung_p: f32,
    /// The share of its songs whose loop's last hat opens.
    pub(crate) open_hat_p: f32,
}

/// An off-eighth's 16th of its beat.
const OFF_EIGHTH: usize = STEPS_PER_EIGHTH;

/// What a song's hats strike in every bar.
#[derive(Clone, Copy, Debug)]
pub(crate) enum HatFigure {
    Quarters,
    /// The off-eighths alone.
    OffEighths,
    Eighths,
    Sixteenths,
}

impl HatFigure {
    /// Whether it strikes a bar's 16th `step`.
    const fn strikes(self, step: usize) -> bool {
        let step = step % STEPS_PER_BEAT;
        match self {
            HatFigure::Quarters => step == 0,
            HatFigure::OffEighths => step == OFF_EIGHTH,
            HatFigure::Eighths => matches!(step, 0 | OFF_EIGHTH),
            HatFigure::Sixteenths => true,
        }
    }
}

/// The 16ths the snare strikes: a backbeat's, and half-time's.
const BACKBEAT: &[usize] = &[STEPS_PER_BEAT, 3 * STEPS_PER_BEAT];
const HALF_TIME: &[usize] = &[2 * STEPS_PER_BEAT];

/// The chance each half of a statement's second bar, and of its last, draws
/// the kick's figure anew. A new draw may land on the old figure, so a half
/// changes less often than this, and a bar as often as the tracks' do
/// (`a_songs_kick_changes_as_often_and_where_the_tracks_do`).
const KICK_ANEW_P: f32 = 0.5;

/// The hats' gain over the snare's, drawn once a song for the beats' and once
/// for the off-eighths': a track's hats keep these two levels from bar to bar,
/// and either may be the louder. One range serves both styles, since the
/// two playlists' hats sit about as far under their snares (LOFI-BIBLE §2). The
/// range is opinion: it keeps the hats near the share of the kit their voice
/// was fitted at.
pub(super) const HAT_OVER_SNARE: Spread = Spread::between(0.24, 0.88);

/// An odd 16th's hat's gain under its off-eighths': LOFI-BIBLE §2's fill-16ths
/// over its off-8ths, each range at its middle.
const SIXTEENTH_SOFTER: f32 = 50.0 / 80.0;

/// Where in its beat a swung song's off-eighth falls, as most swung tracks' do.
pub(super) const SWUNG: Spread = Spread::between(0.52, 0.64);

/// How far behind the hats a song's kicks land, in seconds: about hiphop's
/// tracks' quartiles, which sleep's can't be told from (LOFI-BIBLE §2).
pub(super) const KICK_LAG: Spread = Spread::between(0.0, 0.013);

/// How far each hit lands from its slot, in seconds, the kick and snare
/// mostly late.
const KICK_JITTER: Spread = Spread::between(-0.003, 0.007);
const SNARE_JITTER: Spread = Spread::between(-0.0024, 0.0056);
const HAT_JITTER: Spread = Spread::between(-HAT_JITTER_S / 2.0, HAT_JITTER_S / 2.0);

/// Each bar's level wobble, which all its hits share, and each hit's own.
pub(super) const WOBBLE: Spread = Spread::between(0.9, 1.1);
const HIT_ACCENT: Spread = Spread::between(0.95, 1.05);

/// The 16ths a bar's kicks strike.
type KickFigure = [bool; SIXTEENTHS_PER_BAR];

/// What a song's drums strike, drawn once and kept through it.
pub(super) struct Groove {
    /// Each bar of a statement's kicks.
    kicks: [KickFigure; STATEMENT_BARS],
    snares: &'static [usize],
    hats: HatFigure,
    /// The 16th of the loop's last bar whose hat opens.
    open_hat: Option<usize>,
    pub(super) touch: Touch,
}

/// How a song's drums are struck, all through it.
#[derive(Debug)]
pub(super) struct Touch {
    /// The hats' gain over the snare's, on the beats and on the off-eighths.
    pub(super) hats_over_snare: [f32; 2],
    /// The hats' swing, and that of each part that swings with them.
    pub(super) swing: Swing,
    /// How far behind the hats the kicks land, in seconds.
    pub(super) kick_lag: f32,
}

/// `hits`' kicks, each by the 16th of the loop it strikes. A swung kick can
/// land nearer the next 16th than its own, so what plays with the kicks reads
/// their 16ths here.
pub(super) fn kicks_by_step(hits: &[Hit], beat_s: f32) -> BTreeMap<usize, f32> {
    let step_s = SIXTEENTH_BEATS * beat_s;
    (kicks(hits).into_iter())
        // its jitter's width later, the earliest kick is past its 16th's start
        // by more than a rounding, and the latest still short of the next's
        .map(|at| (((at + KICK_JITTER.span) / step_s) as usize, at))
        .collect()
}

impl DrumStyle {
    /// `kind` struck for `step` of a bar that starts at `bar_at` and plays
    /// `wobble` loud, clamped so a first bar's jitter can't leave the loop.
    pub(super) fn strike(
        &self,
        rng: &mut NoiseStream,
        touch: &Touch,
        kind: DrumKind,
        step: usize,
        (bar_at, wobble): (f32, f32),
        beat_s: f32,
    ) -> Hit {
        let gain = match kind {
            DrumKind::Kick if step == 0 => self.downbeat_gain,
            DrumKind::Kick => self.kick_gain,
            DrumKind::Snare => self.snare_gain,
            DrumKind::Hat | DrumKind::OpenHat => {
                let [on_beat, off_eighth] =
                    touch.hats_over_snare.map(|over| self.snare_gain * over);
                match step % STEPS_PER_BEAT {
                    0 => on_beat,
                    OFF_EIGHTH => off_eighth,
                    _ => off_eighth * SIXTEENTH_SOFTER,
                }
            }
        };
        let (swing, lag, jitter) = self.timing(touch, kind);
        let at = swing.at(step, beat_s) + lag;
        Hit {
            at: (bar_at + at + jitter.draw(rng)).max(0.0),
            kind,
            gain: gain * wobble * HIT_ACCENT.draw(rng),
        }
    }

    /// The gain of a written stroke of a `lean`, over the same one with none.
    pub(super) fn lean_gain(&self, lean: i8) -> f32 {
        let [softest, hardest] = self.mark_gains;
        let end = if lean < 0 { softest } else { hardest };
        1.0 + (end - 1.0) * f32::from(lean.abs()) / f32::from(MOST_LEAN)
    }

    /// The swing `kind` keeps, how far behind it lands, and how far each hit
    /// strays from there, the last two in seconds.
    fn timing(&self, touch: &Touch, kind: DrumKind) -> (Swing, f32, Spread) {
        match kind {
            DrumKind::Kick => {
                let swing = self.kick_swing.within(touch.swing);
                (swing, touch.kick_lag, KICK_JITTER)
            }
            DrumKind::Snare => (self.snare_swing.within(touch.swing), 0.0, SNARE_JITTER),
            DrumKind::Hat | DrumKind::OpenHat => (touch.swing, 0.0, HAT_JITTER),
        }
    }

    /// How far past the grid `kind` lands on 16th `step`, in seconds.
    pub(super) fn late_s(&self, touch: &Touch, kind: DrumKind, step: usize, beat_s: f32) -> Spread {
        let (swing, lag, jitter) = self.timing(touch, kind);
        Spread::only(swing.late_s(step, beat_s) + lag) + jitter
    }
}

impl GrooveChances {
    /// What `seed`'s drums strike, and the stream each strike goes on drawing
    /// from.
    pub(super) fn groove(&self, seed: u64) -> (Groove, NoiseStream) {
        let mut rng = Stage::Drums.stream(seed);
        let snares = if chance(&mut rng, self.half_time_p) {
            HALF_TIME
        } else {
            BACKBEAT
        };
        let hats = kind(rng.unit(), self.hat_figures);
        let hats_over_snare = [0; 2].map(|_| HAT_OVER_SNARE.draw(&mut rng));
        let swing = if chance(&mut rng, self.swung_p) {
            Swing::Eighths(SWUNG.draw(&mut rng))
        } else {
            Swing::Straight
        };
        let groove = Groove {
            snares,
            hats,
            open_hat: (0..SIXTEENTHS_PER_BAR)
                .rfind(|&step| hats.strikes(step))
                .filter(|_| chance(&mut rng, self.open_hat_p)),
            touch: Touch {
                hats_over_snare,
                swing,
                kick_lag: KICK_LAG.draw(&mut rng),
            },
            kicks: self.kick_figures(&mut rng, snares),
        };
        (groove, rng)
    }

    /// A statement's kicks: a first bar, the second varied from it, the first
    /// again, and the last varied from the second.
    fn kick_figures(
        &self,
        rng: &mut NoiseStream,
        snares: &[usize],
    ) -> [KickFigure; STATEMENT_BARS] {
        let mut anew = |bar, p| self.kicks_anew(bar, p, rng, snares);
        let first = anew([false; SIXTEENTHS_PER_BAR], 1.0);
        let second = anew(first, KICK_ANEW_P);
        let last = anew(second, KICK_ANEW_P);
        [first, second, first, last]
    }

    /// `bar`, each half of it drawn anew by the chance `p`, with no kick under
    /// a snare, as few of the tracks' are.
    fn kicks_anew(
        &self,
        mut bar: KickFigure,
        p: f32,
        rng: &mut NoiseStream,
        snares: &[usize],
    ) -> KickFigure {
        const MIDDLE: usize = SIXTEENTHS_PER_BAR / 2;
        for half in [0..MIDDLE, MIDDLE..SIXTEENTHS_PER_BAR] {
            if chance(rng, p) {
                for step in half {
                    bar[step] = chance(rng, self.kick_p[step]) && !snares.contains(&step);
                }
            }
        }
        bar
    }
}

impl Groove {
    /// What strikes on the 16th `step` of the loop's bar `bar`, in the order
    /// [`lay`](Self::lay) draws for them from its one stream.
    pub(super) fn drums_on(&self, bar: usize, step: usize) -> impl Iterator<Item = DrumKind> {
        let opens = bar == GEN_LOOP_BARS - 1 && self.open_hat == Some(step);
        let hat = if opens {
            DrumKind::OpenHat
        } else {
            DrumKind::Hat
        };
        [
            (self.kicks[bar % STATEMENT_BARS][step], DrumKind::Kick),
            (self.snares.contains(&step), DrumKind::Snare),
            (self.hats.strikes(step), hat),
        ]
        .into_iter()
        .filter_map(|(strikes, kind)| strikes.then_some(kind))
    }

    /// The groove over the loop.
    pub(super) fn lay(
        &self,
        rng: &mut NoiseStream,
        drum_style: &DrumStyle,
        beat_s: f32,
    ) -> Vec<Hit> {
        let mut out = Vec::new();
        for bar in 0..GEN_LOOP_BARS {
            let bar_at = bar as f32 * BEATS_PER_BAR * beat_s;
            let wobble = WOBBLE.draw(rng);
            for step in 0..SIXTEENTHS_PER_BAR {
                for kind in self.drums_on(bar, step) {
                    out.push(drum_style.strike(
                        rng,
                        &self.touch,
                        kind,
                        step,
                        (bar_at, wobble),
                        beat_s,
                    ));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        BEATS_PER_BAR, Drawn, DrumKind, GEN_LOOP_BARS, HAT_JITTER_S, Hit, STATEMENT_BARS, Swing,
    };
    use super::{
        BACKBEAT, Groove, HIT_ACCENT, KICK_JITTER, KICK_LAG, OFF_EIGHTH, SIXTEENTH_BEATS,
        SIXTEENTHS_PER_BAR, SNARE_JITTER, STEPS_PER_BEAT, SWUNG, Touch, kicks_by_step,
    };
    use crate::dsp::NoiseStream;
    use crate::style::{ALL_SWING, HIPHOP, SLEEP, STYLES, Style, drawn_styles};

    /// The songs each share is read over.
    const SONGS: u64 = 2000;

    const HATS: &[DrumKind] = &[DrumKind::Hat, DrumKind::OpenHat];

    /// An onset's f32 rounding over a bar or two (opinion).
    const ROUNDING_S: f32 = 1e-6;

    /// The drums of a seed's song.
    struct Drums {
        hits: Vec<Hit>,
        beat_s: f32,
    }

    impl Drums {
        fn bar_s(&self) -> f32 {
            self.beat_s * BEATS_PER_BAR
        }
    }

    /// The groove a draft of `seed` gives its writer in `style`, played, whoever
    /// writes the style's songs.
    fn drums(style: &Style, seed: u64) -> Drums {
        let chances = style
            .song_chances()
            .expect("a seed draws the style's drums");
        let beat_s = 60.0 / Drawn::of(chances, &style.playing, seed).bpm;
        let (groove, mut rng) = chances.drums.groove(seed);
        let hits = groove.lay(&mut rng, &style.playing.drums, beat_s);
        Drums { hits, beat_s }
    }

    /// The hits of `kinds` in each of `song`'s bars, a hit that anticipates a
    /// bar in the bar it anticipates: how far past the bar's line, in seconds,
    /// and its gain.
    fn hits(song: &Drums, kinds: &[DrumKind]) -> Vec<Vec<(f32, f32)>> {
        let bar_s = song.bar_s();
        let mut bars = vec![Vec::new(); GEN_LOOP_BARS];
        for &Hit { at, kind, gain } in &song.hits {
            if kinds.contains(&kind) {
                let bar = ((at + HAT_JITTER_S) / bar_s) as usize;
                bars[bar].push((at - bar as f32 * bar_s, gain));
            }
        }
        bars
    }

    /// When each of [`hits`] falls.
    fn bars(song: &Drums, kinds: &[DrumKind]) -> Vec<Vec<f32>> {
        let times = |bar: Vec<(f32, f32)>| bar.into_iter().map(|(at, _)| at).collect();
        hits(song, kinds).into_iter().map(times).collect()
    }

    /// Whether two bars strike the same slots, each hit within the widest
    /// jitter of its like.
    fn alike(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= HAT_JITTER_S)
    }

    /// The hats' and the snare's figure repeats every bar and the kick's every
    /// statement, each hit a little off its last place, as a hand's.
    #[test]
    fn a_songs_figures_repeat_as_a_hand_plays_them() {
        for (style, _) in drawn_styles() {
            for seed in 0..64 {
                let song = drums(style, seed);
                for (kinds, every) in [
                    (HATS, 1),
                    (&[DrumKind::Snare], 1),
                    (&[DrumKind::Kick], STATEMENT_BARS),
                ] {
                    let bars = bars(&song, kinds);
                    let mut apart_s = 0.0f32;
                    for (bar, times) in bars.iter().enumerate() {
                        let first = &bars[bar % every];
                        assert!(
                            alike(times, first),
                            "{style:?} seed {seed}: bar {bar}'s {kinds:?} at {times:?}, bar {}'s at {first:?}",
                            bar % every
                        );
                        for (a, b) in times.iter().zip(first) {
                            apart_s = apart_s.max((a - b).abs());
                        }
                    }
                    assert!(
                        apart_s > HAT_JITTER_S / 10.0,
                        "{style:?} seed {seed}: the {kinds:?} repeat to within {apart_s} s"
                    );
                }
            }
        }
    }

    /// A bass that read a kick on another 16th than its figure strikes would play
    /// beside the kick, not with it.
    #[test]
    fn a_kick_is_read_on_the_16th_its_figure_strikes() {
        for (style, chances) in drawn_styles() {
            let bpm = style.playing.bpm;
            for seed in 0..SONGS {
                let (groove, mut rng) = chances.drums.groove(seed);
                let struck: Vec<usize> = (0..GEN_LOOP_BARS * SIXTEENTHS_PER_BAR)
                    .filter(|step| {
                        let bar = step / SIXTEENTHS_PER_BAR;
                        groove.kicks[bar % STATEMENT_BARS][step % SIXTEENTHS_PER_BAR]
                    })
                    .collect();
                for bpm in [bpm.base, bpm.hi()] {
                    let beat_s = 60.0 / bpm;
                    let hits = groove.lay(&mut rng, &style.playing.drums, beat_s);
                    let read: Vec<usize> = kicks_by_step(&hits, beat_s).into_keys().collect();
                    assert_eq!(read, struck, "{style:?} seed {seed} at {bpm} bpm");
                }
            }
        }
    }

    /// Few songs draw a kick near either end of its spreads: at the early one its
    /// jitter puts it before its own 16th's start, and at the late one it lies
    /// nearer the next 16th.
    #[test]
    fn a_kick_is_read_on_its_own_16th_however_early_or_late() {
        for style in STYLES {
            for bpm in [style.playing.bpm.base, style.playing.bpm.hi()] {
                let beat_s = 60.0 / bpm;
                let swung = Swing::Eighths(SWUNG.hi()).delay_s(beat_s);
                let latest = swung + KICK_LAG.hi() + KICK_JITTER.hi();
                for late in [KICK_LAG.base + KICK_JITTER.base, latest] {
                    let steps = 1..GEN_LOOP_BARS * SIXTEENTHS_PER_BAR;
                    let hits: Vec<Hit> = (steps.clone())
                        .map(|step| Hit {
                            at: step as f32 * SIXTEENTH_BEATS * beat_s + late,
                            kind: DrumKind::Kick,
                            gain: 1.0,
                        })
                        .collect();
                    let read: Vec<usize> = kicks_by_step(&hits, beat_s).into_keys().collect();
                    let struck: Vec<usize> = steps.collect();
                    assert_eq!(read, struck, "{style:?} at {bpm} bpm, {late} s late");
                }
            }
        }
    }

    /// The gains of `song`'s hats at each 16th of a beat, and of its kicks on
    /// the downbeat and off it, each over its bar's first snare's.
    fn over_the_snare(song: &Drums) -> ([Vec<f32>; STEPS_PER_BEAT], [Vec<f32>; 2]) {
        let mut hats: [Vec<f32>; STEPS_PER_BEAT] = Default::default();
        let mut kicks: [Vec<f32>; 2] = Default::default();
        let [snare_bars, kick_bars] =
            [DrumKind::Snare, DrumKind::Kick].map(|kind| hits(song, &[kind]));
        let hat_bars = hits(song, HATS);
        for ((snares, kick_bar), hat_bar) in (snare_bars.iter().zip(&kick_bars)).zip(&hat_bars) {
            let snare = snares[0].1;
            let first = if on_an_off_eighth(&(hat_bar[0].0 / song.beat_s)) {
                OFF_EIGHTH
            } else {
                0
            };
            for (i, (_, gain)) in hat_bar.iter().enumerate() {
                let step = first + i * SIXTEENTHS_PER_BAR / hat_bar.len();
                hats[step % STEPS_PER_BEAT].push(gain / snare);
            }
            for (i, (_, gain)) in kick_bar.iter().enumerate() {
                kicks[usize::from(i > 0)].push(gain / snare);
            }
        }
        (hats, kicks)
    }

    /// The least and the greatest of `values`, or of none, a pair that no value
    /// falls between.
    fn range(values: &[f32]) -> (f32, f32) {
        let none = (f32::INFINITY, f32::NEG_INFINITY);
        (values.iter()).fold(none, |(lo, hi), &v| (lo.min(v), hi.max(v)))
    }

    /// A track's hats keep each place's level from bar to bar, and either the
    /// beats' or the off-eighths' may be the louder (LOFI-BIBLE §2). A song's
    /// kicks keep one level on the downbeat and one off it. Each hit has an
    /// accent of its own, and all of a bar's share its wobble.
    #[test]
    fn a_songs_hats_and_kicks_keep_each_places_level() {
        const ROUNDING: f32 = 1e-4;
        // how far accents alone set two hits apart, and two read over a snare
        let accent = HIT_ACCENT.hi() / HIT_ACCENT.base + ROUNDING;
        let accents = accent * accent;
        for (style, _) in drawn_styles() {
            let mut louder = [0; 2];
            let (mut accented, mut wobbling) = ([0; 3], 0);
            for seed in 0..64 {
                let song = drums(style, seed);
                let (hats, kicks) = over_the_snare(&song);
                for place in hats.iter().chain(&kicks) {
                    let (lo, hi) = range(place);
                    assert!(
                        hi <= lo * accents,
                        "{style:?} seed {seed}: one place's hits play from {lo} to {hi}"
                    );
                }
                for (songs, kinds) in
                    (accented.iter_mut()).zip([HATS, &[DrumKind::Snare], &[DrumKind::Kick]])
                {
                    let bars = hits(&song, kinds);
                    let (statement, answer) = bars.split_at(STATEMENT_BARS);
                    // over the same hits of the answer's bar, a bar's differ by
                    // their accents alone
                    let accents_differ = statement.iter().zip(answer).any(|(bar, again)| {
                        let over: Vec<f32> =
                            bar.iter().zip(again).map(|(a, b)| a.1 / b.1).collect();
                        let (lo, hi) = range(&over);
                        hi > lo * (1.0 + ROUNDING)
                    });
                    *songs += u32::from(accents_differ);
                }
                let (beats, off_eighths) = (&hats[0], &hats[OFF_EIGHTH]);
                if !beats.is_empty() && !off_eighths.is_empty() {
                    let (beats, off_eighths) = (range(beats), range(off_eighths));
                    louder[0] += u32::from(beats.0 > off_eighths.1);
                    louder[1] += u32::from(off_eighths.0 > beats.1);
                }
                let snares = hits(&song, &[DrumKind::Snare]).concat();
                let (lo, hi) = range(&snares.iter().map(|&(_, gain)| gain).collect::<Vec<_>>());
                wobbling += u32::from(hi > lo * accent);
            }
            assert!(
                louder.iter().all(|&songs| songs > 0),
                "{style:?}: songs whose beats' hats are the louder, and whose off-eighths': {louder:?}"
            );
            assert!(
                accented.iter().all(|&songs| songs > 0),
                "{style:?}: songs whose hats, whose snares and whose kicks each take their own accents: {accented:?}"
            );
            assert!(wobbling > 0, "{style:?}: no song's bars wobble");
        }
    }

    /// The snare is over every hat, an off-eighth's hat over the odd 16ths',
    /// and the downbeat's kick over the others by more than an accent.
    #[test]
    fn the_snare_the_off_eighths_and_the_downbeat_play_louder() {
        for (style, _) in drawn_styles() {
            let mut kicks: [Vec<f32>; 2] = Default::default();
            for seed in 0..64 {
                let (hats, song) = over_the_snare(&drums(style, seed));
                let loudest = range(&hats.concat()).1;
                assert!(
                    loudest < 1.0,
                    "{style:?} seed {seed}: a hat at {loudest} of its snare"
                );
                let [_, e, and, a] = &hats;
                let (odd, off_eighths) = (range(&[&e[..], a].concat()).1, range(and).0);
                assert!(
                    odd < off_eighths,
                    "{style:?} seed {seed}: an odd 16th's hat at {odd}, an off-eighth's at {off_eighths}"
                );
                for (all, song) in kicks.iter_mut().zip(song) {
                    all.extend(song);
                }
            }
            let [downbeats, others] =
                kicks.map(|gains| gains.iter().sum::<f32>() / gains.len() as f32);
            assert!(
                downbeats > others * HIT_ACCENT.hi(),
                "{style:?}: the downbeats' kicks at {downbeats}, the others at {others}"
            );
        }
    }

    /// The snare strikes 2 and 4, or 3 alone, each within the widest jitter of
    /// its beat, and on average lands within a millisecond of the quartiles of
    /// the tracks', which are read behind their hats (LOFI-BIBLE §2). A beat's
    /// hat never swings, so ours is read against the grid.
    #[test]
    fn a_snare_lands_on_its_beat() {
        for (style, [early, late]) in [(&HIPHOP, [-0.0047, 0.0012]), (&SLEEP, [-0.0074, 0.0015])] {
            let mut offs = Vec::new();
            for seed in 0..64 {
                let song = drums(style, seed);
                for snares in bars(&song, &[DrumKind::Snare]) {
                    let beats: Vec<f32> = (snares.iter())
                        .map(|at| (at / song.beat_s).round())
                        .collect();
                    assert!(
                        matches!(beats[..], [1.0, 3.0] | [2.0]),
                        "{style:?} seed {seed}: a bar's snares fall {beats:?} beats in"
                    );
                    for (at, beat) in snares.iter().zip(beats) {
                        let off = at - beat * song.beat_s;
                        assert!(
                            off.abs() <= HAT_JITTER_S,
                            "{style:?} seed {seed}: a snare lands {off} s off its beat"
                        );
                        offs.push(off);
                    }
                }
            }
            let mean = offs.iter().sum::<f32>() / offs.len() as f32;
            assert!(
                (early - 0.001..=late + 0.001).contains(&mean),
                "{style:?}: the songs' snares land {mean} s off their beats on average"
            );
        }
    }

    /// Asserts that `ours`, a share of our songs', is the tracks', `n` of
    /// `of`, to within two standard errors of theirs.
    fn assert_as_often_as_the_tracks(what: &str, ours: f64, [n, of]: [u32; 2]) {
        let (tracks, of) = (f64::from(n) / f64::from(of), f64::from(of));
        let error = (tracks * (1.0 - tracks) / of).sqrt();
        assert!(
            (ours - tracks).abs() <= 2.0 * error,
            "{what}: {ours:.4} of ours, {tracks:.4} of the tracks'"
        );
    }

    /// The figure each track's hats keep most, counted over each playlist's
    /// tracks, and read from how many of a bar's hats fall on a beat and how
    /// many on an off-eighth.
    #[test]
    fn a_songs_hats_keep_each_figure_as_often_as_the_tracks() {
        for (style, tracks) in [(&HIPHOP, [12, 3, 52, 18]), (&SLEEP, [10, 5, 21, 1])] {
            let mut songs = [0u32; 4];
            for seed in 0..SONGS {
                let song = drums(style, seed);
                let hats = bars(&song, HATS).remove(0);
                let places = hats.iter().map(|at| at / song.beat_s);
                let on_a_beat = |place: &f32| (place - place.round()).abs() < 0.1;
                let beats = places.clone().filter(on_a_beat).count();
                let off_eighths = places.filter(on_an_off_eighth).count();
                songs[match (hats.len(), beats, off_eighths) {
                    (4, 4, 0) => 0,
                    (4, 0, 4) => 1,
                    (8, 4, 4) => 2,
                    (16, 4, 4) => 3,
                    _ => panic!("{style:?} seed {seed}: no figure strikes {hats:?}"),
                }] += 1;
            }
            let of = tracks.iter().sum();
            for ((songs, n), name) in (songs.into_iter().zip(tracks)).zip([
                "quarters",
                "off-eighths",
                "eighths",
                "sixteenths",
            ]) {
                let ours = f64::from(songs) / SONGS as f64;
                assert_as_often_as_the_tracks(&format!("{style:?} {name}"), ours, [n, of]);
            }
        }
    }

    /// The tracks' kick figures that strike each 16th, of 244 and of 84, a
    /// figure for each bar of four. A song's are read from its groove, where
    /// swing moves none, but for the downbeat's, always struck, and beats 2 and
    /// 4, which the tracks' snares seldom leave free.
    #[test]
    fn a_songs_kick_strikes_each_16th_as_often_as_the_tracks() {
        for (style, of, tracks) in [
            (
                &HIPHOP,
                244,
                [229, 4, 25, 20, 5, 2, 37, 20, 39, 22, 150, 11, 4, 7, 9, 26],
            ),
            (
                &SLEEP,
                84,
                [80, 0, 6, 6, 1, 0, 13, 1, 5, 0, 44, 2, 1, 5, 8, 8],
            ),
        ] {
            let chances = style
                .song_chances()
                .expect("a seed draws the style's drums");
            let grooves: Vec<Groove> = (0..SONGS)
                .map(|seed| chances.drums.groove(seed).0)
                .collect();
            for (step, n) in tracks.into_iter().enumerate() {
                if step == 0 || BACKBEAT.contains(&step) {
                    continue;
                }
                let struck = grooves.iter().filter(|groove| groove.kicks[0][step]);
                let ours = struck.count() as f64 / SONGS as f64;
                assert_as_often_as_the_tracks(&format!("{style:?} 16th {step}"), ours, [n, of]);
            }
        }
    }

    /// Where a statement's kicks change, over both playlists' tracks: the 68
    /// whose kick is sure and whose third bar repeats the first, and the 53 of
    /// their changes whose steps are.
    #[test]
    fn a_songs_kick_changes_as_often_and_where_the_tracks_do() {
        for (style, _) in drawn_styles() {
            let [
                mut second_bars,
                mut last_bars,
                mut first_half,
                mut second_half,
            ] = [0.0; 4];
            for seed in 0..SONGS {
                let song = drums(style, seed);
                let half = |bar: &Vec<f32>, second: bool| -> Vec<f32> {
                    let middle = song.bar_s() / 2.0 - HAT_JITTER_S;
                    (bar.iter().copied().filter(|&at| (at >= middle) == second)).collect()
                };
                let kicks = bars(&song, &[DrumKind::Kick]);
                assert!(
                    alike(&kicks[2], &kicks[0]),
                    "{style:?} seed {seed}: the third bar's kicks {:?} aren't the first's {:?}",
                    kicks[2],
                    kicks[0]
                );
                for (from, to, changes) in [(0, 1, &mut second_bars), (1, 3, &mut last_bars)] {
                    let [first, second] =
                        [false, true].map(|h| !alike(&half(&kicks[from], h), &half(&kicks[to], h)));
                    *changes += f64::from(u8::from(first || second));
                    first_half += f64::from(u8::from(first));
                    second_half += f64::from(u8::from(second));
                }
            }
            let (songs, changes) = (SONGS as f64, second_bars + last_bars);
            for (what, ours, tracks) in [
                ("second bars that change", second_bars / songs, [37, 68]),
                ("last bars that change", last_bars / songs, [35, 68]),
                ("changes in the first half", first_half / changes, [28, 53]),
                (
                    "changes in the second half",
                    second_half / changes,
                    [35, 53],
                ),
            ] {
                assert_as_often_as_the_tracks(&format!("{style:?} {what}"), ours, tracks);
            }
        }
    }

    /// Whether a hit `place` beats in falls on an off-eighth, straight or
    /// swung.
    fn on_an_off_eighth(place: &f32) -> bool {
        (0.45..0.7).contains(&place.fract())
    }

    /// How far past the straight off-eighth each of `song`'s hits of `kinds`
    /// near one lands, in seconds.
    fn off_eighths_late_s(song: &Drums, kinds: &[DrumKind]) -> Vec<f32> {
        let beat_s = song.beat_s;
        (song.hits.iter())
            .filter(|hit| kinds.contains(&hit.kind))
            .map(|hit| hit.at / beat_s)
            .filter(on_an_off_eighth)
            .map(|place| (place.fract() - 0.5) * beat_s)
            .collect()
    }

    /// How far `song`'s swing delays its off-eighth hats, in seconds, where its
    /// figure has them.
    fn hats_late_s(song: &Drums) -> Option<f32> {
        let hats = off_eighths_late_s(song, HATS);
        (!hats.is_empty()).then(|| hats.iter().sum::<f32>() / hats.len() as f32)
    }

    /// The tracks whose snare keeps one of the two places, those whose hats'
    /// off-eighths could be timed, and the quartiles of the swung ones' places
    /// in the beat.
    #[test]
    fn a_songs_snare_and_swing_fall_as_the_tracks_do() {
        const SWUNG_FROM: f32 = 0.52;
        for (style, half_time, swung, [low, high]) in [
            (&HIPHOP, [8, 79], [44, 89], [0.54, 0.61]),
            (&SLEEP, [5, 32], [28, 36], [0.56, 0.61]),
        ] {
            let mut on_three = 0u32;
            let mut places = Vec::new();
            for seed in 0..SONGS {
                let song = drums(style, seed);
                on_three += u32::from(bars(&song, &[DrumKind::Snare])[0].len() == 1);
                places.extend(hats_late_s(&song).map(|late| 0.5 + late / song.beat_s));
            }
            let past = |from: f32| places.iter().filter(|&&place| place >= from).count() as f64;
            let (swung_songs, [swung_tracks, _]) = (past(SWUNG_FROM), swung);
            for (what, ours, tracks) in [
                ("half-time", f64::from(on_three) / SONGS as f64, half_time),
                ("swung", swung_songs / places.len() as f64, swung),
                (
                    "past the lower quartile",
                    past(low) / swung_songs,
                    [swung_tracks * 3 / 4, swung_tracks],
                ),
                (
                    "past the upper quartile",
                    past(high) / swung_songs,
                    [swung_tracks / 4, swung_tracks],
                ),
            ] {
                assert_as_often_as_the_tracks(&format!("{style:?} {what}"), ours, tracks);
            }
        }
    }

    /// The median track's lag in each playlist, over the 108 and 44 that were
    /// timed, and hiphop's quartiles, which both styles draw between, to the
    /// millisecond (LOFI-BIBLE §2). A downbeat's hat never swings, so its kick
    /// is read against the grid.
    #[test]
    fn a_songs_kick_lands_behind_its_hats_as_the_tracks_do() {
        const QUARTILES_S: [f32; 2] = [0.0, 0.0135];
        for (style, median_s, tracks) in [(&HIPHOP, 0.008, 108), (&SLEEP, 0.009, 44)] {
            let later = (0..SONGS).filter(|&seed| {
                let kicks = bars(&drums(style, seed), &[DrumKind::Kick]);
                kicks.iter().map(|bar| bar[0]).sum::<f32>() / kicks.len() as f32 > median_s
            });
            let ours = later.count() as f64 / SONGS as f64;
            let what = format!("{style:?} kicks later than the median track's");
            assert_as_often_as_the_tracks(&what, ours, [tracks / 2, tracks]);
        }
        for (ours, tracks) in [KICK_LAG.base, KICK_LAG.hi()].into_iter().zip(QUARTILES_S) {
            assert!(
                (ours - tracks).abs() < 0.001,
                "the songs' lags end at {ours} s, the tracks' quartile at {tracks} s"
            );
        }
    }

    #[test]
    fn an_odd_16ths_hat_lands_halfway_between_its_neighbours() {
        for (style, _) in drawn_styles() {
            let mut swung = 0;
            for seed in 0..256 {
                let song = drums(style, seed);
                let hats = (song.hits.iter())
                    .filter(|hit| HATS.contains(&hit.kind))
                    .map(|hit| hit.at);
                let hats: Vec<f32> = hats.collect();
                if hats.len() < GEN_LOOP_BARS * SIXTEENTHS_PER_BAR {
                    continue;
                }
                for around in hats.windows(3).step_by(2) {
                    let off = around[1] - around[0].midpoint(around[2]);
                    assert!(
                        off.abs() <= HAT_JITTER_S,
                        "{style:?} seed {seed}: the hat at {} s is {off} s off halfway",
                        around[1]
                    );
                }
                // so late that an odd 16th left straight, or swung whole, would
                // miss halfway by more than the jitter
                swung +=
                    u32::from(hats_late_s(&song).is_some_and(|late| late > 4.0 * HAT_JITTER_S));
            }
            assert!(swung > 0, "{style:?}: no song swings its 16ths");
        }
    }

    #[test]
    fn no_kick_falls_under_a_snare() {
        for (style, _) in drawn_styles() {
            for seed in 0..SONGS {
                let song = drums(style, seed);
                let of = |kind| (song.hits.iter()).filter(move |hit| hit.kind == kind);
                for kick in of(DrumKind::Kick) {
                    assert!(
                        of(DrumKind::Snare)
                            .all(|snare| (kick.at - snare.at).abs() > song.beat_s / 8.0),
                        "{style:?} seed {seed}: the kick at {} s is under a snare",
                        kick.at
                    );
                }
            }
        }
    }

    /// Hiphop's swung tracks swing the kick with the hats, and sleep's keep it
    /// straight under them (LOFI-BIBLE §2).
    #[test]
    fn the_kick_swings_with_the_hats_where_the_tracks_kick_does() {
        let lag = (KICK_LAG.base + KICK_JITTER.base - HAT_JITTER_S / 2.0)
            ..=(KICK_LAG.hi() + KICK_JITTER.hi() + HAT_JITTER_S / 2.0);
        for (style, swings) in [(&HIPHOP, true), (&SLEEP, false)] {
            let mut told_apart = 0;
            for seed in 0..64 {
                let song = drums(style, seed);
                let Some(hats_late) = hats_late_s(&song) else {
                    continue;
                };
                let expected = if swings { hats_late } else { 0.0 };
                for late in off_eighths_late_s(&song, &[DrumKind::Kick]) {
                    assert!(
                        lag.contains(&(late - expected)),
                        "{style:?} seed {seed}: a kick {late} s past the off-eighth, its hats {hats_late}"
                    );
                    told_apart += u32::from(hats_late > *lag.end());
                }
            }
            assert!(
                told_apart > 0,
                "{style:?}: no kick under hats swung past its lag"
            );
        }
    }

    /// A written song is read by where a drum may land, so that is where the
    /// drummer strikes it, whether or not its style's kick swings.
    #[test]
    fn a_drum_lands_as_late_as_its_drummer_says() {
        let (bar_at, beat_s) = (3.0, 0.75);
        let touch = Touch {
            hats_over_snare: [1.0; 2],
            swing: Swing::Eighths(0.7),
            kick_lag: 0.01,
        };
        for style in STYLES {
            let drum_style = &style.playing.drums;
            for (kind, step) in (DrumKind::ALL.into_iter())
                .flat_map(|kind| (0..SIXTEENTHS_PER_BAR).map(move |step| (kind, step)))
            {
                let late = drum_style.late_s(&touch, kind, step, beat_s);
                let on_grid = bar_at + step as f32 * SIXTEENTH_BEATS * beat_s;
                let past = (0..64).map(|seed| {
                    let rng = &mut NoiseStream::new(seed);
                    drum_style
                        .strike(rng, &touch, kind, step, (bar_at, 1.0), beat_s)
                        .at
                        - on_grid
                });
                let (soonest, latest) = past.fold((f32::MAX, f32::MIN), |(lo, hi), past| {
                    (lo.min(past), hi.max(past))
                });
                let off = [soonest - late.base, late.hi() - latest];
                // it may land anywhere in the range, and nowhere else
                let slack = -ROUNDING_S..late.span / 4.0;
                assert!(
                    off.iter().all(|off| slack.contains(off)),
                    "{style:?}'s {kind:?} on {step}: {off:?} s off"
                );
            }
        }
    }

    /// A soft snare between the beats lands with a swung hat on its 16th, or
    /// stays straight under it.
    #[test]
    fn a_snare_swings_with_the_hats_where_its_style_says() {
        let beat_s = 0.75;
        for swing in [Swing::Eighths(0.6), Swing::Sixteenths(0.6)] {
            let touch = Touch {
                hats_over_snare: [1.0; 2],
                swing,
                kick_lag: 0.0,
            };
            for (style, falls) in [(&ALL_SWING, swing), (&SLEEP, Swing::Straight)] {
                let drum_style = &style.playing.drums;
                for step in 1..SIXTEENTHS_PER_BAR {
                    let rng = &mut NoiseStream::new(step as u64);
                    let hit =
                        drum_style.strike(rng, &touch, DrumKind::Snare, step, (0.0, 1.0), beat_s);
                    let off = hit.at - falls.at(step, beat_s);
                    assert!(
                        (SNARE_JITTER.base - ROUNDING_S..=SNARE_JITTER.hi() + ROUNDING_S)
                            .contains(&off),
                        "{style:?} in {swing:?}: on {step}, {off} s off"
                    );
                }
            }
        }
    }

    /// The open hats among the hats Logic Pro's split gives six of hiphop's
    /// tracks. Ours is its loop's last hat.
    #[test]
    fn a_hat_opens_as_rarely_as_the_tracks() {
        let (mut open, mut hats) = (0, 0);
        for seed in 0..SONGS {
            let kinds: Vec<_> = (drums(&HIPHOP, seed).hits.iter())
                .map(|hit| hit.kind)
                .filter(|kind| HATS.contains(kind))
                .collect();
            let (last, before) = kinds.split_last().unwrap();
            assert!(
                !before.contains(&DrumKind::OpenHat),
                "seed {seed}: a hat opens before the loop's last"
            );
            open += u32::from(*last == DrumKind::OpenHat);
            hats += kinds.len();
        }
        assert!(open > 0, "no hat opens");
        let ours = f64::from(open) / hats as f64;
        assert_as_often_as_the_tracks("open hats", ours, [1, 724]);
    }
}
