//! A drummer's part, written as a rhythm machine's is: a bar's figure for each
//! piece of the kit, repeated through the song. The kick's alone varies, over
//! [`STATEMENT_BARS`], as a TR-808 plays its basic rhythm as "A / AB / B" and
//! its "AUTO FILL IN" can come every 4 measures
//! (<https://www.sweetwater.com/sweetcare/articles/roland-tr-808-technical-specifications/>).
//! LOFI-BIBLE §2 holds what the tracks' drum stems measured.

use super::{
    BEATS_PER_BAR, DrumKind, GEN_LOOP_BARS, HAT_JITTER_S, Hit, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR,
    STATEMENT_BARS, STEPS_PER_BEAT, Spread, chance, kind, swing_delay,
};
use crate::dsp::NoiseStream;

/// How a style's songs draw their drums. Its shares and chances are its
/// playlist's drum stems' (the PR that added the part holds their measures),
/// but for the downbeat's kick, and `open_hat_p` where it is 0, sleep's
/// register.
pub(crate) struct DrumPart {
    /// The share of its songs whose snare falls on beat 3 alone, not on 2 and
    /// 4.
    pub(crate) half_time_p: f32,
    /// Each 16th of a bar, the chance a kick figure strikes it. The downbeat's
    /// is 1, over the tracks', so drums that enter at a bar line enter on a
    /// kick (opinion).
    pub(crate) kick_p: [f32; SIXTEENTHS_PER_BAR],
    /// The figures its hats keep, each with its weight.
    pub(crate) hat_figures: &'static [(HatFigure, u32)],
    /// The share of its songs that swing, the rest straight.
    pub(crate) swung_p: f32,
    /// Whether the kick swings with the hats or stays straight.
    pub(crate) kick_swings: bool,
    /// The share of its songs whose loop's last hat opens.
    pub(crate) open_hat_p: f32,
    /// The gain of a kick on the downbeat, and of any other.
    pub(crate) downbeat_gain: f32,
    pub(crate) kick_gain: f32,
    /// The snare's gain, which its hats' follow ([`HAT_OVER_SNARE`]).
    pub(crate) snare_gain: f32,
}

/// The off-eighth's 16th of a beat.
const OFF_BEAT: usize = STEPS_PER_BEAT / 2;

/// What a song's hats strike in every bar.
#[derive(Clone, Copy)]
pub(crate) enum HatFigure {
    Quarters,
    /// The off-eighths alone.
    OffBeats,
    Eighths,
    Sixteenths,
}

impl HatFigure {
    /// Whether it strikes a bar's 16th `step`.
    const fn strikes(self, step: usize) -> bool {
        let step = step % STEPS_PER_BEAT;
        match self {
            HatFigure::Quarters => step == 0,
            HatFigure::OffBeats => step == OFF_BEAT,
            HatFigure::Eighths => matches!(step, 0 | OFF_BEAT),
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

/// The hats' gain over the snare's, drawn once a song for those on the beat
/// and once for those off it: a track's hats keep these two levels from bar to
/// bar, and either may be the louder. One range serves both styles, since the
/// two playlists' hats sit about as far under their snares (LOFI-BIBLE §2). The
/// range is opinion: it keeps the hats near the share of the kit their voice
/// was fitted at.
const HAT_OVER_SNARE: Spread = Spread::between(0.24, 0.88);

/// An odd 16th's hat's gain under its off-eighths': LOFI-BIBLE §2's fill-16ths
/// over its off-8ths, each range at its middle.
const SIXTEENTH_SOFTER: f32 = 50.0 / 80.0;

/// A straight song's swing, and a swung one's, as [`swing_delay`] reads them:
/// a swung off-eighth sits at 0.52 to 0.64 of its beat, as most swung tracks'
/// do.
const STRAIGHT: f32 = 0.5;
const SWUNG: Spread = Spread::between(0.54, 0.78);

/// How much of the off-eighth's swing each 16th of a beat takes, so an odd
/// one stays halfway between its neighbours.
const SWING_SHARE: [f32; STEPS_PER_BEAT] = [0.0, 0.5, 1.0, 0.5];

/// How far behind the hats a song's kicks land, in seconds: hiphop's tracks'
/// quartiles, which sleep's can't be told from.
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
struct Groove {
    /// Each bar of a statement's kicks.
    kicks: [Kicks; STATEMENT_BARS],
    snares: &'static [usize],
    /// Each 16th's hat, at its gain.
    hat_gains: [Option<f32>; SIXTEENTHS_PER_BAR],
    /// The 16th of the loop's last bar whose hat opens.
    open_hat: Option<usize>,
    hat_swing: f32,
    kick_swing: f32,
    kick_lag: f32,
}

impl DrumPart {
    /// The part over the loop.
    pub(super) fn write(&self, rng: &mut NoiseStream, beat_s: f32) -> Vec<Hit> {
        self.groove(rng).lay(rng, self, beat_s)
    }

    fn groove(&self, rng: &mut NoiseStream) -> Groove {
        let snares = if chance(rng, self.half_time_p) {
            HALF_TIME
        } else {
            BACKBEAT
        };
        let figure = kind(rng.unit(), self.hat_figures);
        let mut hat_gain = || self.snare_gain * HAT_OVER_SNARE.draw(rng);
        let (on_beat, off_beat) = (hat_gain(), hat_gain());
        let hat = |step: usize| match step % STEPS_PER_BEAT {
            0 => on_beat,
            OFF_BEAT => off_beat,
            _ => off_beat * SIXTEENTH_SOFTER,
        };
        let hat_swing = if chance(rng, self.swung_p) {
            SWUNG.draw(rng)
        } else {
            STRAIGHT
        };
        Groove {
            snares,
            hat_gains: std::array::from_fn(|step| figure.strikes(step).then(|| hat(step))),
            open_hat: (0..SIXTEENTHS_PER_BAR)
                .rfind(|&step| figure.strikes(step))
                .filter(|_| chance(rng, self.open_hat_p)),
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

    /// A statement's kicks: a first bar, the second varied from it, the first
    /// again, and the last varied from the second.
    fn kicks(&self, rng: &mut NoiseStream, snares: &[usize]) -> [Kicks; STATEMENT_BARS] {
        let mut anew = |bar, p| self.kicks_anew(bar, p, rng, snares);
        let first = anew([false; SIXTEENTHS_PER_BAR], 1.0);
        let second = anew(first, KICK_ANEW_P);
        let last = anew(second, KICK_ANEW_P);
        [first, second, first, last]
    }

    /// `bar`, each half of it drawn anew by the chance `p`, with no kick under
    /// a snare, as few of the tracks' are.
    fn kicks_anew(&self, mut bar: Kicks, p: f32, rng: &mut NoiseStream, snares: &[usize]) -> Kicks {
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
    /// The groove over the loop, clamped non-negative so a bar-0 jitter can't
    /// leave it.
    fn lay(&self, rng: &mut NoiseStream, part: &DrumPart, beat_s: f32) -> Vec<Hit> {
        let step_s = SIXTEENTH_BEATS * beat_s;
        let mut out = Vec::new();
        for bar in 0..GEN_LOOP_BARS {
            let bar_at = bar as f32 * BEATS_PER_BAR * beat_s;
            let wobble = WOBBLE.draw(rng);
            let mut hit = |kind: DrumKind, at: f32, jitter: Spread, gain: f32| {
                out.push(Hit {
                    at: (bar_at + at + jitter.draw(rng)).max(0.0),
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
                if let Some(gain) = self.hat_gains[step] {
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
    use super::{
        HIT_ACCENT, KICK_JITTER, KICK_LAG, OFF_BEAT, SIXTEENTHS_PER_BAR, SNARE_JITTER,
        STEPS_PER_BEAT,
    };
    use crate::dsp::NoiseStream;
    use crate::style::{HIPHOP, SLEEP, STYLES};

    /// The songs each share is read over.
    const SONGS: u64 = 2000;

    const HATS: &[DrumKind] = &[DrumKind::Hat, DrumKind::OpenHat];

    /// The hits of `kinds` in each of `score`'s bars, a hit that anticipates a
    /// bar in the bar it anticipates: how far past the bar's line, and its gain.
    fn hits(score: &Score, kinds: &[DrumKind]) -> Vec<Vec<(f32, f32)>> {
        let bar_s = score.bar_s();
        let mut bars = vec![Vec::new(); GEN_LOOP_BARS];
        for &Hit { at, kind, gain } in &score.drums {
            if kinds.contains(&kind) {
                let bar = ((at + HAT_JITTER_S) / bar_s) as usize;
                bars[bar].push((at - bar as f32 * bar_s, gain));
            }
        }
        bars
    }

    /// Where each of [`hits`] falls.
    fn bars(score: &Score, kinds: &[DrumKind]) -> Vec<Vec<f32>> {
        let places = |bar: Vec<(f32, f32)>| bar.into_iter().map(|(at, _)| at).collect();
        hits(score, kinds).into_iter().map(places).collect()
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
                let hats = bars(&compose(style, seed), HATS);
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

    /// The gains of `score`'s hats at each 16th of a beat, and of its kicks on
    /// the downbeat and off it, each over its bar's first snare's.
    fn over_the_snare(score: &Score) -> ([Vec<f32>; STEPS_PER_BEAT], [Vec<f32>; 2]) {
        let mut hats: [Vec<f32>; STEPS_PER_BEAT] = Default::default();
        let mut kicks: [Vec<f32>; 2] = Default::default();
        let [snare_bars, kick_bars] =
            [DrumKind::Snare, DrumKind::Kick].map(|kind| hits(score, &[kind]));
        let hat_bars = hits(score, HATS);
        for ((snares, kick_bar), hat_bar) in (snare_bars.iter().zip(&kick_bars)).zip(&hat_bars) {
            let snare = snares[0].1;
            let first = if on_an_off_eighth(&(hat_bar[0].0 / score.beat_s())) {
                OFF_BEAT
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

    /// The least and the greatest of `gains`.
    fn range(gains: &[f32]) -> (f32, f32) {
        (gains.iter()).fold((f32::MAX, 0.0), |(lo, hi), &g| (lo.min(g), hi.max(g)))
    }

    /// A track's hats keep each place's level from bar to bar, and either the
    /// beats' or the off-beats' may be the louder (LOFI-BIBLE §2). A song's
    /// kicks keep one level on the downbeat and one off it, and all of a bar's
    /// hits share its wobble.
    #[test]
    fn a_songs_hats_and_kicks_keep_each_places_level() {
        // a hit's own accent, over its bar's snare's
        let accents = (HIT_ACCENT.hi() / HIT_ACCENT.base).powi(2) + 1e-4;
        for style in STYLES {
            let mut louder = [0; 2];
            let mut snares = Vec::new();
            for seed in 0..64 {
                let score = compose(style, seed);
                let (hats, kicks) = over_the_snare(&score);
                for place in hats.iter().chain(&kicks) {
                    let (lo, hi) = range(place);
                    assert!(
                        hi <= lo * accents,
                        "{style:?} seed {seed}: one place's hits play from {lo} to {hi}"
                    );
                }
                let (beats, off_beats) = (&hats[0], &hats[OFF_BEAT]);
                if !beats.is_empty() && !off_beats.is_empty() {
                    let (beats, off_beats) = (range(beats), range(off_beats));
                    louder[0] += u32::from(beats.0 > off_beats.1);
                    louder[1] += u32::from(off_beats.0 > beats.1);
                }
                let struck = hits(&score, &[DrumKind::Snare]).concat();
                snares.extend(struck.into_iter().map(|(_, gain)| gain));
            }
            assert!(
                louder.iter().all(|&songs| songs > 0),
                "{style:?}: songs whose beats' hats are the louder, and whose off-beats': {louder:?}"
            );
            let (lo, hi) = range(&snares);
            assert!(
                hi > lo * accents,
                "{style:?}: the bars don't wobble, their snares from {lo} to {hi}"
            );
        }
    }

    /// The snare is over every hat, an off-eighth's hat over the odd 16ths',
    /// and the downbeat's kick over the others.
    #[test]
    fn a_songs_snare_off_beats_and_downbeat_lead() {
        for style in STYLES {
            let mut kicks: [Vec<f32>; 2] = Default::default();
            for seed in 0..64 {
                let (hats, song) = over_the_snare(&compose(style, seed));
                let loudest = range(&hats.concat()).1;
                assert!(
                    loudest < 1.0,
                    "{style:?} seed {seed}: a hat at {loudest} of its snare"
                );
                let [_, e, and, a] = &hats;
                let (odd, off_beats) = (range(&[&e[..], a].concat()).1, range(and).0);
                assert!(
                    odd < off_beats,
                    "{style:?} seed {seed}: an odd 16th's hat at {odd}, an off-eighth's at {off_beats}"
                );
                for (all, song) in kicks.iter_mut().zip(song) {
                    all.extend(song);
                }
            }
            let [downbeats, others] =
                kicks.map(|gains| gains.iter().sum::<f32>() / gains.len() as f32);
            assert!(
                downbeats > others,
                "{style:?}: the downbeats' kicks at {downbeats}, the others at {others}"
            );
        }
    }

    #[test]
    fn a_kick_strikes_every_downbeat() {
        for style in STYLES {
            for seed in 0..SONGS {
                for (bar, kicks) in
                    (bars(&compose(style, seed), &[DrumKind::Kick]).iter()).enumerate()
                {
                    assert!(
                        (kicks.first()).is_some_and(|&at| at <= KICK_LAG.hi() + KICK_JITTER.hi()),
                        "{style:?} seed {seed}: bar {bar}'s kicks {kicks:?} leave its downbeat out"
                    );
                }
            }
        }
    }

    /// The snare strikes 2 and 4, or 3 alone, and lands with the hats on the
    /// beat, neither dragged nor swung (LOFI-BIBLE §2).
    #[test]
    fn a_snare_lands_on_its_beat() {
        for style in STYLES {
            for seed in 0..64 {
                let score = compose(style, seed);
                for snares in bars(&score, &[DrumKind::Snare]) {
                    let beats: Vec<u32> = (snares.iter())
                        .map(|at| (at / score.beat_s()).round() as u32 + 1)
                        .collect();
                    assert!(
                        matches!(beats[..], [2, 4] | [3]),
                        "{style:?} seed {seed}: a bar's snares fall on {beats:?}"
                    );
                    for at in snares {
                        let late = at - (at / score.beat_s()).round() * score.beat_s();
                        assert!(
                            (SNARE_JITTER.base - 1e-5..=SNARE_JITTER.hi() + 1e-5).contains(&late),
                            "{style:?} seed {seed}: a snare lands {late} s off its beat"
                        );
                    }
                }
            }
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
                let score = compose(style, seed);
                let hats = bars(&score, HATS).remove(0);
                let places = hats.iter().map(|at| at / score.beat_s());
                let on_a_beat = |place: &f32| (place - place.round()).abs() < 0.1;
                let beats = places.clone().filter(on_a_beat).count();
                let off_beats = places.filter(on_an_off_eighth).count();
                songs[match (hats.len(), beats, off_beats) {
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
                "off-beats",
                "eighths",
                "sixteenths",
            ]) {
                let ours = f64::from(songs) / SONGS as f64;
                assert_as_often_as_the_tracks(&format!("{style:?} {name}"), ours, [n, of]);
            }
        }
    }

    /// The tracks' kick figures that strike each 16th, of 244 and of 84, a
    /// figure for each bar of four. A song's first bar is read at the 16ths its
    /// snare leaves free, but for the downbeat, which it always strikes.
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
            let grooves: Vec<_> = (0..SONGS)
                .map(|seed| style.writing.drums.groove(&mut NoiseStream::new(seed)))
                .collect();
            for (step, n) in tracks.into_iter().enumerate().skip(1) {
                let free: Vec<bool> = (grooves.iter())
                    .filter(|groove| !groove.snares.contains(&step))
                    .map(|groove| groove.kicks[0][step])
                    .collect();
                let struck = free.iter().filter(|&&kick| kick).count();
                let ours = struck as f64 / free.len() as f64;
                assert_as_often_as_the_tracks(&format!("{style:?} 16th {step}"), ours, [n, of]);
            }
        }
    }

    /// Where a statement's kicks change, over both playlists' tracks: the 68
    /// whose kick is sure and whose third bar repeats the first, and the 53 of
    /// their changes whose steps are.
    #[test]
    fn a_songs_kick_changes_as_often_and_where_the_tracks_do() {
        for style in STYLES {
            let [mut seconds, mut lasts, mut first_half, mut second_half] = [0.0; 4];
            for seed in 0..SONGS {
                let score = compose(style, seed);
                let half = |bar: &Vec<f32>, second: bool| -> Vec<f32> {
                    let middle = score.bar_s() / 2.0 - HAT_JITTER_S;
                    (bar.iter().copied().filter(|&at| (at >= middle) == second)).collect()
                };
                let kicks = bars(&score, &[DrumKind::Kick]);
                assert!(
                    alike(&kicks[2], &kicks[0]),
                    "{style:?} seed {seed}: the third bar's kicks {:?} aren't the first's {:?}",
                    kicks[2],
                    kicks[0]
                );
                for (from, to, changes) in [(0, 1, &mut seconds), (1, 3, &mut lasts)] {
                    let [first, second] =
                        [false, true].map(|h| !alike(&half(&kicks[from], h), &half(&kicks[to], h)));
                    *changes += f64::from(u8::from(first || second));
                    first_half += f64::from(u8::from(first));
                    second_half += f64::from(u8::from(second));
                }
            }
            let (songs, changes) = (SONGS as f64, seconds + lasts);
            for (what, ours, tracks) in [
                ("second bars that change", seconds / songs, [37, 68]),
                ("last bars that change", lasts / songs, [35, 68]),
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

    /// How far past the straight off-eighth each of `score`'s hits of `kinds`
    /// near one lands, in seconds.
    fn off_eighths(score: &Score, kinds: &[DrumKind]) -> Vec<f32> {
        let beat_s = score.beat_s();
        (score.drums.iter())
            .filter(|hit| kinds.contains(&hit.kind))
            .map(|hit| hit.at / beat_s)
            .filter(on_an_off_eighth)
            .map(|place| (place.fract() - 0.5) * beat_s)
            .collect()
    }

    /// The mean lateness of `score`'s off-eighth hats, where its figure has
    /// them.
    fn hats_swing(score: &Score) -> Option<f32> {
        let hats = off_eighths(score, HATS);
        (!hats.is_empty()).then(|| hats.iter().sum::<f32>() / hats.len() as f32)
    }

    /// The tracks whose snare keeps one of the two places, and those whose
    /// hats' off-eighths could be timed, a swung one's at 0.52 of the beat or
    /// later.
    #[test]
    fn a_songs_snare_and_swing_fall_as_often_as_the_tracks() {
        const SWUNG_FROM: f32 = 0.02;
        for (style, half_time, swung) in [(&HIPHOP, [8, 79], [44, 89]), (&SLEEP, [5, 32], [28, 36])]
        {
            let [mut on_three, mut timed, mut late] = [0u32; 3];
            for seed in 0..SONGS {
                let score = compose(style, seed);
                on_three += u32::from(bars(&score, &[DrumKind::Snare])[0].len() == 1);
                if let Some(swing) = hats_swing(&score) {
                    timed += 1;
                    late += u32::from(swing >= SWUNG_FROM * score.beat_s());
                }
            }
            let ours = f64::from(on_three) / SONGS as f64;
            assert_as_often_as_the_tracks(&format!("{style:?} half-time"), ours, half_time);
            let ours = f64::from(late) / f64::from(timed);
            assert_as_often_as_the_tracks(&format!("{style:?} swung"), ours, swung);
        }
    }

    /// The median tracks' lags, over the 108 and 44 that were timed: half the
    /// tracks' kicks lag further. A downbeat's hat never swings, so its kick is
    /// read against the grid.
    #[test]
    fn a_songs_kick_lands_behind_its_hats_as_the_tracks_do() {
        for (style, median_s, tracks) in [(&HIPHOP, 0.008, 108), (&SLEEP, 0.009, 44)] {
            let later = (0..SONGS).filter(|&seed| {
                let kicks = bars(&compose(style, seed), &[DrumKind::Kick]);
                let downbeats: f32 = kicks.iter().map(|bar| bar[0]).sum();
                downbeats / kicks.len() as f32 > median_s
            });
            let ours = later.count() as f64 / SONGS as f64;
            let what = format!("{style:?} kicks later than the median track's");
            assert_as_often_as_the_tracks(&what, ours, [tracks / 2, tracks]);
        }
    }

    #[test]
    fn an_odd_16ths_hat_lands_halfway_between_its_neighbours() {
        for style in STYLES {
            let mut swung = 0;
            for seed in 0..256 {
                let score = compose(style, seed);
                let hats = (score.drums.iter())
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
                swung +=
                    u32::from(hats_swing(&score).is_some_and(|late| late > 4.0 * HAT_JITTER_S));
            }
            assert!(swung > 0, "{style:?}: no song swings its 16ths");
        }
    }

    #[test]
    fn no_kick_falls_under_a_snare() {
        for style in STYLES {
            for seed in 0..SONGS {
                let score = compose(style, seed);
                let of = |kind| (score.drums.iter()).filter(move |hit| hit.kind == kind);
                for kick in of(DrumKind::Kick) {
                    assert!(
                        of(DrumKind::Snare)
                            .all(|snare| (kick.at - snare.at).abs() > score.beat_s() / 8.0),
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
                let score = compose(style, seed);
                let Some(swing) = hats_swing(&score) else {
                    continue;
                };
                let with = if swings { swing } else { 0.0 };
                for late in off_eighths(&score, &[DrumKind::Kick]) {
                    assert!(
                        lag.contains(&(late - with)),
                        "{style:?} seed {seed}: a kick {late} s past the off-eighth, its hats {swing}"
                    );
                    told_apart += u32::from(swing > *lag.end());
                }
            }
            assert!(
                told_apart > 0,
                "{style:?}: no kick under hats swung past its lag"
            );
        }
    }

    /// The open hats among the hats Logic Pro's split gives six of hiphop's
    /// tracks. Ours is its loop's last hat.
    #[test]
    fn a_hat_opens_as_rarely_as_the_tracks() {
        let (mut open, mut hats) = (0, 0);
        for seed in 0..SONGS {
            let kinds: Vec<_> = (compose(&HIPHOP, seed).drums.iter())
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
