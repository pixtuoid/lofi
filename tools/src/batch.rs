//! What both listening tools select and play: a batch of takes, each the first
//! song of a seed's run, heard at one of pixtuoid's office tiers through either
//! engine.

use std::f64::consts::PI;
use std::ops::Range;

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, Command, FromArgMatches, ValueEnum};
use pixtuoid_lofi::audition::{
    self, Lane, STYLES, Score, TIER_INTENSITIES, lane_gain, render_lane,
};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};

/// How busy pixtuoid's office is, which picks the intensity a take plays at.
#[derive(Clone, Copy, Debug, Default, PartialEq, ValueEnum)]
pub enum Tier {
    /// Nobody at work.
    Empty,
    /// The taste anchor, `demo_2_moderate` in `docs/phase0-ratification.md`.
    #[default]
    Moderate,
    /// Several at work.
    Busy,
}

impl Tier {
    /// lofi's intensity anchor for the tier.
    fn intensity(self) -> f32 {
        let [empty, moderate, busy] = TIER_INTENSITIES;
        match self {
            Tier::Empty => empty,
            Tier::Moderate => moderate,
            Tier::Busy => busy,
        }
    }
}

/// Which engine renders a take. Both play the same score for as long, the
/// whole-lane engine its loop unarranged, so a batch from each is a blind A/B
/// of the stream and its song's form against the loop as the office played it
/// before.
#[derive(Clone, Copy, Debug, Default, PartialEq, ValueEnum)]
pub enum Engine {
    /// The lanes rendered whole as one loop each, then looped and mixed as long
    /// as the song: how pixtuoid's office played lofi before the stream, and
    /// before songs had a form.
    #[value(name = "whole")]
    WholeLane,
    /// A `Performance`, which is what lofi ships, so a sound change is heard
    /// as its listeners will hear it.
    #[default]
    Stream,
}

/// A batch `--batch` names, which picks its own styles, tiers and seeds.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum Named {
    /// What `ab_judge.py` scores a sound change on.
    Judge,
    /// What `study/score.sh`'s scorecard reads: each style's rooms where every
    /// lane plays, a take on each tonic. A song's key sets where its bass's
    /// few roots fall among the band rows, so a sample short of a tonic reads
    /// its draw, not where the style's register sits.
    Card,
}

/// A sweep `--sweep` asks for: the controls each of its takes starts under,
/// and the calls it makes after, each heard when [`Performance::set_controls`]
/// latches it. A call sits in the middle of a bar: a latch falls at a bar
/// line, which a call on it lands on either side of by the latch's timing.
#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub enum Sweep {
    /// Asks for Empty, Busy over the take's middle half, then Empty again,
    /// at full day.
    Intensity,
    /// Asks for daylight from day to night across the first song, a step
    /// every bar, and night for the songs after it.
    Dusk,
    /// Daylight held between night and day, a take in each style.
    Twilight,
    /// Asks for rain over the take's middle half, dry around it, at full day
    /// and a moderate room.
    Rain,
}

/// The songs the dusk sweep spans: a sleep song follows its dusk, since a
/// song's style latches at its first bar.
const DUSK_SONGS: u64 = 2;

/// The twilight sweep's daylights, named for their takes: one in each
/// style, between its ends.
const TWILIGHT: [(&str, f32); 2] = [("quarter", 0.25), ("threequarters", 0.75)];

impl Sweep {
    /// Each take's controls to start under, named for what the sweep holds
    /// still in it.
    fn starts(self) -> Vec<(String, Controls)> {
        let (day, moderate) = (STYLES[0], Tier::Moderate);
        let at_day = Controls::default().with_daylight(day.1);
        match self {
            Sweep::Intensity => vec![(
                day.0.to_owned(),
                at_day.with_intensity(Tier::Empty.intensity()),
            )],
            Sweep::Dusk | Sweep::Rain => {
                vec![(
                    spelled(moderate),
                    at_day.with_intensity(moderate.intensity()),
                )]
            }
            Sweep::Twilight => (TWILIGHT.iter())
                .map(|&(name, daylight)| (name.to_owned(), at_day.with_daylight(daylight)))
                .collect(),
        }
    }

    /// The songs a take spans unless `--songs` says.
    fn songs(self) -> u64 {
        match self {
            Sweep::Dusk => DUSK_SONGS,
            Sweep::Intensity | Sweep::Twilight | Sweep::Rain => 1,
        }
    }

    /// What the sweep asks for in the middle of bar `bar` of a take `bars`
    /// long, whose first song is `first_song_bars` long, `now` being what it
    /// asked for last.
    fn call(
        self,
        bar: usize,
        first_song_bars: usize,
        bars: usize,
        now: Controls,
    ) -> Option<Controls> {
        match self {
            Sweep::Intensity => middle_half(bar, bars).map(|on| {
                let tier = if on { Tier::Busy } else { Tier::Empty };
                now.with_intensity(tier.intensity())
            }),
            Sweep::Rain => middle_half(bar, bars).map(|on| now.with_rain(f32::from(u8::from(on)))),
            Sweep::Dusk => (bar < first_song_bars).then(|| {
                let [(_, day), (_, night)] = STYLES;
                let done = (bar + 1) as f32 / first_song_bars as f32;
                now.with_daylight(day + (night - day) * done)
            }),
            Sweep::Twilight => None,
        }
    }
}

/// Whether the call in the middle of bar `bar` of a take `bars` long starts
/// its middle half (`true`) or ends it (`false`), if either: each latches at
/// the next bar line, so the half spans bars `bars / 4` to `bars - bars / 4`.
fn middle_half(bar: usize, bars: usize) -> Option<bool> {
    let quarter = bars / 4;
    match bar + 1 {
        b if b == quarter => Some(true),
        b if b == bars - quarter => Some(false),
        _ => None,
    }
}

/// What a take plays: each song's controls, which its first bar latches, and
/// its length; then each call its sweep makes, at its frame in the take.
#[derive(Debug, Default)]
pub struct Timeline {
    /// Each song's controls and its length in frames.
    pub songs: Vec<(Controls, usize)>,
    /// Each call's frame and the controls it asks for.
    pub calls: Vec<(usize, Controls)>,
}

/// `verdict.py`'s `MIN_UNTIED`, which `test_verdict.py` reads here: the
/// untied pairs a change to one instrument alone reaches in each group that
/// plays it.
const JUDGE_MIN_UNTIED: usize = 7;

/// The songs over which a style draws every instrument its lead's and its
/// comp's pools hold.
const POOL_SEEDS: u64 = 256;

/// The rooms where every lane plays, as every lane does in the tracks' stems.
const WORKING_ROOMS: [Tier; 2] = [Tier::Moderate, Tier::Busy];

/// The working room the judge batch's seed `start`, from [`POOL_SEEDS`],
/// plays in, the rooms taking turns: a seed's room is its seed's alone, never
/// the floor's size, since the judge pairs takes by name, and a pool's change
/// that moved a seed's room would leave its takes unpaired.
fn working_room(start: u64) -> Tier {
    WORKING_ROOMS[(start - POOL_SEEDS) as usize % WORKING_ROOMS.len()]
}

/// The sweeps the judge batch plays, each a group of its own: those only a
/// listener can judge, which no closed-form test pins.
const JUDGE_SWEEPS: [Sweep; 2] = [Sweep::Twilight, Sweep::Rain];

/// The lanes' noise seed: any fixed value, so a take renders alike on every run
/// and a base and a candidate render differ only by their change.
const LANE_SEED: u64 = 9;

/// The loudest gated level at which every lane's solo take, both styles and
/// [`audition::LUFS_SEEDS`], keeps its peak under full scale, rounded down:
/// `lofi_measure --pins` prints it beside this.
pub const SOLO_SAFE_LUFS: f64 = -28.4;

/// How long, in seconds, a take fades in and out under a raised cosine: cut
/// from a stream or a loop, it starts and ends mid-waveform, and the click
/// there differs by engine, so it could tell a blind A/B's sides apart. The
/// length is opinion.
const EDGE_FADE_S: f64 = 0.01;

/// `value` as its flag spells it, which its takes' names carry too.
///
/// # Panics
///
/// If the variant is one its flag leaves out, which none here is.
pub fn spelled(value: impl ValueEnum) -> String {
    let named = value.to_possible_value().expect("a flag takes the variant");
    named.get_name().to_owned()
}

/// A flag's parser over `names`, reading each as its index.
///
/// # Panics
///
/// Never, as the parser it maps refuses any other name first.
pub fn index_in<const N: usize>(names: [&'static str; N]) -> impl TypedValueParser<Value = usize> {
    PossibleValuesParser::new(names).map(move |name| {
        (names.iter().position(|&n| n == name)).expect("the parser takes only the names")
    })
}

/// The takes a run selects: `--seeds` seeds from `--start`, each `--songs`
/// songs from the run's first, of one `--style` heard at `--tier` or under a
/// `--sweep`, through `--engine`; or the `--batch` named.
#[derive(Args, Clone, Copy, Debug)]
pub struct Batch {
    /// What renders each take
    #[arg(long, value_enum, default_value_t)]
    pub engine: Engine,
    /// The style each take plays
    #[arg(long, default_value = STYLES[0].0, value_parser = index_in(STYLES.map(|(name, _)| name)))]
    style: usize,
    /// How many seeds to play
    #[arg(long, value_name = "N", default_value_t = DEFAULT_SEEDS, value_parser = clap::value_parser!(u64).range(1..))]
    seeds: u64,
    /// The first seed
    #[arg(long, value_name = "SEED", default_value_t = 0)]
    start: u64,
    /// How busy the office is
    #[arg(long, value_enum, default_value_t)]
    tier: Tier,
    /// Controls that move as each take plays
    #[arg(long, value_enum, conflicts_with_all = ["style", "tier"])]
    sweep: Option<Sweep>,
    /// Which of its sweep's starts this batch plays.
    #[arg(skip)]
    sweep_start: usize,
    /// How many songs each take plays [default: the sweep's, or 1]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    songs: Option<u64>,
    /// A set of takes that picks its own styles, tiers and seeds
    #[arg(
        long = "batch",
        value_name = "BATCH",
        value_enum,
        conflicts_with_all = ["style", "seeds", "start", "tier", "sweep", "songs"]
    )]
    named: Option<Named>,
}

/// A run's seeds when `--seeds` names none (opinion).
const DEFAULT_SEEDS: u64 = 12;

impl Batch {
    /// The batch `flags` select.
    ///
    /// # Errors
    ///
    /// If a flag is unknown, or its value or another flag rules it out: these
    /// tools render what the A/B gate judges, so an unusable flag fails instead
    /// of rendering or measuring a different take than the one asked for.
    pub fn from_flags(flags: &[&str]) -> Result<Self, clap::Error> {
        let command = Self::augment_args(Command::new("batch").no_binary_name(true));
        Self::from_arg_matches(&command.try_get_matches_from(flags)?)
    }

    /// The batches the run plays: one per start of its sweep, each of its
    /// named batch's, or this one, through its engine.
    pub fn runs(&self) -> Vec<Batch> {
        if let Some(sweep) = self.sweep {
            return (0..sweep.starts().len())
                .map(|sweep_start| Batch {
                    sweep_start,
                    ..*self
                })
                .collect();
        }
        match self.named {
            None => vec![*self],
            Some(Named::Judge) => {
                let at = Batch {
                    named: None,
                    ..*self
                };
                let tiers = (0..STYLES.len()).flat_map(|style| {
                    let empty = Batch {
                        style,
                        start: 0,
                        tier: Tier::Empty,
                        ..at
                    };
                    // the lead sings alone at empty, over no beat or comp
                    let lead = Batch {
                        seeds: empty.floor_seeds(0, Score::lead_instrument_name),
                        ..empty
                    };
                    // the comp plays in the working rooms, whose floor's
                    // JUDGE_MIN_UNTIED seeds or more also carry a change to any
                    // lane empty mutes. They start at POOL_SEEDS, past the songs
                    // the lead's floor is counted over, so the style's group
                    // holds each seed once: not at the lead's floor's end, which
                    // a lead's weight moves, renaming them all; and each seed is
                    // a run of its own, in its working_room
                    let comp = empty.floor_seeds(POOL_SEEDS, Score::comp_instrument_name);
                    let rooms = (POOL_SEEDS..POOL_SEEDS + comp).map(move |start| Batch {
                        start,
                        seeds: 1,
                        tier: working_room(start),
                        ..empty
                    });
                    std::iter::once(lead).chain(rooms)
                });
                // a sweep's take plays its style's lead and comp, so it plays
                // the larger of their floors, from a start of its own that no
                // pool's weights move: a floor's change adds or drops songs at
                // its own take's end alone, renaming no other take, and as a
                // floor never passes POOL_SEEDS its group holds each seed once
                let sweeps = JUDGE_SWEEPS.into_iter().flat_map(move |sweep| {
                    (0..sweep.starts().len()).map(move |sweep_start| {
                        let take = Batch {
                            sweep: Some(sweep),
                            sweep_start,
                            start: sweep_start as u64 * POOL_SEEDS,
                            ..at
                        };
                        let floor = |part| take.floor_seeds(take.start, part);
                        Batch {
                            seeds: floor(Score::lead_instrument_name)
                                .max(floor(Score::comp_instrument_name)),
                            ..take
                        }
                    })
                });
                tiers.chain(sweeps).collect()
            }
            Some(Named::Card) => (0..STYLES.len())
                .flat_map(|style| {
                    let at = Batch {
                        style,
                        named: None,
                        seeds: 1,
                        ..*self
                    };
                    // the working rooms in turn, half the takes each, as the
                    // judge batch splits them
                    let rooms = WORKING_ROOMS.into_iter().cycle();
                    (at.tonic_seeds().into_iter().zip(rooms)).map(move |(start, tier)| Batch {
                        start,
                        tier,
                        ..at
                    })
                })
                .collect(),
        }
    }

    /// The first seed on each tonic from [`POOL_SEEDS`], where the judge
    /// batch's working rooms start, in seed order.
    fn tonic_seeds(&self) -> Vec<u64> {
        let mut seeds: Vec<(u8, u64)> = Vec::new();
        for seed in POOL_SEEDS.. {
            let tonic = self.score(seed).tonic_pc();
            if !seeds.iter().any(|&(t, _)| t == tonic) {
                seeds.push((tonic, seed));
                if seeds.len() == usize::from(audition::OCTAVE) {
                    break;
                }
            }
        }
        seeds.into_iter().map(|(_, seed)| seed).collect()
    }

    /// The take's first name: its sweep's, or else its style's.
    pub fn group_name(&self) -> String {
        (self.sweep).map_or_else(|| STYLES[self.style].0.to_owned(), spelled)
    }

    /// The take's second name: what its sweep holds still, or else its tier.
    pub fn mix_name(&self) -> String {
        match self.sweep {
            Some(sweep) => sweep.starts().swap_remove(self.sweep_start).0,
            None => spelled(self.tier),
        }
    }

    /// The fewest seeds from `start` that give every instrument of a part,
    /// which `instrument` reads off a score, [`JUDGE_MIN_UNTIED`] takes: every
    /// one the take's style draws over the [`POOL_SEEDS`] songs from there.
    fn floor_seeds(&self, start: u64, instrument: fn(&Score) -> &'static str) -> u64 {
        let drawn: Vec<&str> = (start..start + POOL_SEEDS)
            .map(|seed| instrument(&self.score(seed)))
            .collect();
        let floor = |n: usize| {
            (drawn.iter())
                .all(|v| drawn[..n].iter().filter(|&w| w == v).count() >= JUDGE_MIN_UNTIED)
        };
        (1..=drawn.len())
            .find(|&n| floor(n))
            .expect("the pool's songs give every instrument the floor") as u64
    }

    /// The seeds the batch plays, a take each.
    pub fn seeds(&self) -> Range<u64> {
        self.start..self.start + self.seeds
    }

    /// What every take starts under: its sweep's start, or else the style's
    /// daylight and the tier's intensity.
    pub fn controls(&self) -> Controls {
        match self.sweep {
            Some(sweep) => sweep.starts()[self.sweep_start].1,
            None => Controls::default()
                .with_daylight(STYLES[self.style].1)
                .with_intensity(self.tier.intensity()),
        }
    }

    /// The songs a take plays.
    pub fn songs(&self) -> u64 {
        (self.songs.or(self.sweep.map(Sweep::songs))).unwrap_or(1)
    }

    /// The score of `seed`'s take's first song, the run's first, whichever
    /// engine renders it.
    pub fn score(&self, seed: u64) -> Score {
        audition::song_score(seed, 0, self.controls())
    }

    /// What `seed`'s take plays: each song under the controls asked for last
    /// before its first bar, and each call at its bar's middle frame.
    pub fn timeline(&self, seed: u64) -> Timeline {
        let songs = self.songs();
        let mut asked = self.controls();
        let mut timeline = Timeline::default();
        let mut song_start = 0;
        // each song's bars, known before a call is made: only a sweep that never
        // moves the daylight reads the take's bar count, so every song keeps the
        // first's style, and a beatless form keeps its bars
        let counts: Vec<usize> = (0..songs)
            .map(|k| audition::song_form(seed, k, asked).bars())
            .collect();
        let take_bars = counts.iter().sum();
        let mut bar = 0;
        for k in 0..songs {
            let bars = audition::bar_frames(seed, k, asked);
            let len = audition::song_len(seed, k, asked);
            timeline.songs.push((asked, len));
            for (j, &onset) in bars.iter().enumerate() {
                let end = bars.get(j + 1).copied().unwrap_or(len);
                let call =
                    (self.sweep).and_then(|sweep| sweep.call(bar, counts[0], take_bars, asked));
                bar += 1;
                if let Some(next) = call {
                    timeline
                        .calls
                        .push((song_start + onset.midpoint(end), next));
                    asked = next;
                }
            }
            song_start += len;
        }
        timeline
    }

    /// `seed`'s take as a `Performance` plays it, each call made at its
    /// frame.
    pub fn perform(&self, seed: u64) -> Vec<Frame> {
        self.perform_with(seed, |performance, out| performance.render(out))
    }

    /// [`perform`](Self::perform), each stretch between its calls played by
    /// `render`.
    pub fn perform_with(
        &self,
        seed: u64,
        render: impl FnMut(&mut Performance, &mut [Frame]),
    ) -> Vec<Frame> {
        self.play(seed, &self.timeline(seed), render)
    }

    /// `seed`'s `timeline` as a `Performance` plays it, each stretch between
    /// its calls played by `render`.
    fn play(
        &self,
        seed: u64,
        timeline: &Timeline,
        mut render: impl FnMut(&mut Performance, &mut [Frame]),
    ) -> Vec<Frame> {
        let mut frames = vec![Frame::default(); timeline.songs.iter().map(|&(_, len)| len).sum()];
        let mut performance = Performance::new(seed, self.controls());
        let mut done = 0;
        for &(at, controls) in &timeline.calls {
            render(&mut performance, &mut frames[done..at]);
            performance.set_controls(controls);
            done = at;
        }
        render(&mut performance, &mut frames[done..]);
        frames
    }

    /// `seed`'s take through the whole-lane engine: each song of its
    /// [`timeline`](Self::timeline) rendered whole under the controls its
    /// first bar latches, and mixed at `gains` of them, so it lasts as long
    /// as the take a `Performance` plays.
    pub fn whole(
        &self,
        seed: u64,
        gains: impl Fn(Controls) -> [f32; Lane::ALL.len()],
    ) -> Vec<WholeSong> {
        (0..)
            .zip(self.timeline(seed).songs)
            .map(|(k, (controls, len))| WholeSong {
                beds: render_take(&heard_score(seed, k, controls)),
                gains: gains(controls),
                len,
            })
            .collect()
    }

    /// `seed`'s take as `lofi_audition` writes it before it levels it, faded
    /// at its edges: the mix, or with `solo` that lane alone, which only the
    /// whole-lane engine renders.
    pub fn take(&self, seed: u64, solo: Option<Lane>) -> Vec<Frame> {
        let mut take = match self.engine {
            Engine::WholeLane => {
                let gains = |controls| match solo {
                    Some(lane) => Lane::ALL.map(|l| f32::from(u8::from(l == lane))),
                    None => lane_gains(controls),
                };
                (self.whole(seed, gains).into_iter())
                    .flat_map(|song| song.mix())
                    .map(|x| [x; 2])
                    .collect()
            }
            Engine::Stream => self.perform(seed),
        };
        fade_edges(&mut take);
        take
    }
}

/// One song of a whole-lane take.
#[derive(Debug)]
pub struct WholeSong {
    /// Each lane rendered whole, in [`Lane::ALL`] order.
    pub beds: [Vec<f32>; Lane::ALL.len()],
    /// Each lane's gain in the mix, and the song's length in frames.
    gains: [f32; Lane::ALL.len()],
    len: usize,
}

impl WholeSong {
    /// Each bed looping on its own length over the song, at its gain and
    /// [`Performance::MASTER_GAIN`]: the stage where the engine's own mix
    /// meets its ceiling, and the stems the mix sums.
    pub fn stems(&self) -> [Vec<f32>; Lane::ALL.len()] {
        std::array::from_fn(|i| {
            let (bed, gain) = (
                &self.beds[i],
                self.gains[i] * Performance::MASTER_GAIN as f32,
            );
            (0..self.len).map(|n| bed[n % bed.len()] * gain).collect()
        })
    }

    /// The song's mix: its stems summed in [`Lane::ALL`] order.
    pub fn mix(&self) -> Vec<f32> {
        let mut mix = vec![0.0f32; self.len];
        for stem in self.stems() {
            for (slot, x) in mix.iter_mut().zip(stem) {
                *slot += x;
            }
        }
        mix
    }
}

/// Each lane's gain under `controls`, in [`Lane::ALL`] order: lofi's, at the
/// intensity a `Performance` mixes it at.
pub fn lane_gains(controls: Controls) -> [f32; Lane::ALL.len()] {
    Lane::ALL.map(|lane| lane_gain(lane, controls.intensity))
}

/// Song `k` of `seed`'s run as `controls` hear it: with no drums sounding, no
/// kick for a lane to duck under, as a stream song has none.
fn heard_score(seed: u64, k: u64, controls: Controls) -> Score {
    let score = audition::song_score(seed, k, controls);
    if lane_gain(Lane::Drums, controls.intensity) > 0.0 {
        score
    } else {
        audition::unbeaten(&score)
    }
}

/// `score`'s comp as a listing names it: the instrument it opens on, then
/// `>` and the one its form may hand it to, where that is another.
pub fn comp_names(score: &Score) -> String {
    let first = score.comp_instrument_name();
    match score.second_comp_instrument_name() {
        Some(second) => format!("{first}>{second}"),
        None => first.to_owned(),
    }
}

/// `take` faded in from silence and out to it over [`EDGE_FADE_S`].
fn fade_edges(take: &mut [Frame]) {
    let n = (EDGE_FADE_S * f64::from(SAMPLE_RATE)) as usize;
    let last = take.len() - 1;
    for i in 0..n {
        let w = (0.5 * (1.0 - (PI * i as f64 / n as f64).cos())) as f32;
        for at in [i, last - i] {
            take[at] = take[at].map(|v| v * w);
        }
    }
}

/// Every lane of `score` in [`Lane::ALL`] order, each drawing its own fork of
/// [`LANE_SEED`]'s noise, as a stream song's lanes do.
fn render_take(score: &Score) -> [Vec<f32>; Lane::ALL.len()] {
    let mut noise = audition::lane_noise(LANE_SEED);
    std::array::from_fn(|i| render_lane(score, Lane::ALL[i], &mut noise[i]))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// Inverted, a take would duck under kicks nobody hears, and lose the ones
    /// a room does.
    #[test]
    fn a_room_hears_its_drums_only_while_they_sound() {
        for (tier, drums_sound) in [(Tier::Empty, false), (Tier::Moderate, true)] {
            let batch = Batch {
                tier,
                ..parsed(&[])
            };
            let controls = batch.controls();
            let score = audition::song_score(0, 0, controls);
            let expected = if drums_sound {
                score
            } else {
                audition::unbeaten(&score)
            };
            assert_eq!(heard_score(0, 0, controls), expected, "{tier:?}");
        }
    }

    /// A room whose drums don't sound ducks no lane, as a stream song's
    /// doesn't: its take renders the score with no drums, by day and by night.
    #[test]
    fn a_whole_take_with_no_beat_ducks_no_lane() {
        let index = |lane| Lane::ALL.iter().position(|&l| l == lane).expect("a lane");
        for (style, duck) in [(0, Lane::Pad), (1, Lane::Texture)] {
            let batch = Batch {
                style,
                tier: Tier::Empty,
                ..parsed(&[])
            };
            let seed = 0;
            let song = batch.whole(seed, lane_gains).remove(0);
            let (controls, _) = batch.timeline(seed).songs[0];
            let score = audition::song_score(seed, 0, controls);
            assert!(
                song.beds == render_take(&audition::unbeaten(&score)),
                "style {style}: the take isn't the unbeaten score"
            );
            assert!(
                song.beds[index(duck)] != render_take(&score)[index(duck)],
                "style {style}: {duck:?} would duck no differently under the drums"
            );
        }
    }

    /// The texture draws its own fork whatever the lanes before it draw: on
    /// one stream for every lane, its pops would follow theirs.
    #[test]
    fn a_takes_texture_draws_from_its_own_fork() {
        let texture = Lane::ALL
            .iter()
            .position(|&lane| lane == Lane::Texture)
            .expect("a texture lane");
        let score = audition::song_score(0, 0, pixtuoid_lofi::Controls::default());
        let alone = render_lane(
            &score,
            Lane::Texture,
            &mut audition::lane_noise(LANE_SEED)[texture],
        );
        assert!(
            render_take(&score)[texture] == alone,
            "the take's texture drew another lane's noise"
        );
    }

    /// The batch `flags` select.
    fn parsed(flags: &[&str]) -> Batch {
        Batch::from_flags(flags).expect("the flags parse")
    }

    #[test]
    fn a_sweeps_middle_half_spans_its_songs_however_many_bars_each_has() {
        for run in parsed(&["--songs", "3", "--sweep", "intensity"]).runs() {
            let timeline = run.timeline(0);
            let (mut bars, mut start) = (Vec::new(), 0);
            for (k, &(controls, len)) in (0..).zip(&timeline.songs) {
                bars.extend(
                    audition::bar_frames(0, k, controls)
                        .iter()
                        .map(|&at| start + at),
                );
                start += len;
            }
            let counts: Vec<usize> = (0..3)
                .map(|k| audition::song_form(0, k, run.controls()).bars())
                .collect();
            assert!(
                counts.windows(2).any(|w| w[0] != w[1]),
                "the songs share a length: {counts:?}"
            );
            let quarter = bars.len() / 4;
            // each call latches at the first bar line after it
            let latched: Vec<usize> = (timeline.calls.iter())
                .map(|&(at, _)| {
                    bars.iter()
                        .position(|&line| line > at)
                        .expect("a bar after the call")
                })
                .collect();
            assert_eq!(latched, [quarter, bars.len() - quarter]);
        }
    }

    #[test]
    fn every_tier_and_style_plays_under_the_controls_it_names() {
        let [empty, moderate, busy] = TIER_INTENSITIES;
        for (name, intensity) in [("empty", empty), ("moderate", moderate), ("busy", busy)] {
            let batch = parsed(&["--tier", name]);
            assert_eq!(batch.controls().intensity, intensity, "{name}");
        }
        // the parse reads STYLES, and a take's name its score's style
        for (name, _) in STYLES {
            let batch = parsed(&["--style", name]);
            assert_eq!(batch.score(0).style_name(), name);
        }
        assert!(Batch::from_flags(&["--style", "day"]).is_err());
    }

    /// The lead sings alone at empty and the comp plays in the working rooms;
    /// a sweep's take plays both, as many seeds as the part that needs more.
    #[test]
    fn the_judge_batch_gives_every_instrument_the_floor_where_it_plays_and_no_more() {
        /// A part's name, the instrument a score draws for it, and its pool.
        type Part = (
            &'static str,
            fn(&Score) -> &'static str,
            fn(&Score) -> Vec<&'static str>,
        );
        /// The first instrument of `part`'s pool that fewer than
        /// [`JUDGE_MIN_UNTIED`] of `seeds` play, each as `run` composes it:
        /// the pool's own, so one it holds but never draws is short too.
        fn short(run: &Batch, (_, drawn, pool): Part, seeds: &[u64]) -> Option<&'static str> {
            // a score is its style's and its seed's, whatever the room
            let played: Vec<&str> = seeds.iter().map(|&seed| drawn(&run.score(seed))).collect();
            (pool(&run.score(seeds[0])).into_iter())
                .find(|v| played.iter().filter(|&w| w == v).count() < JUDGE_MIN_UNTIED)
        }
        let judge = parsed(&["--batch", "judge"]).runs();
        let parts: [(Part, &[Tier]); 2] = [
            (
                ("lead", Score::lead_instrument_name, Score::lead_pool_names),
                &[Tier::Empty],
            ),
            (
                ("comp", Score::comp_instrument_name, Score::comp_pool_names),
                &WORKING_ROOMS,
            ),
        ];
        for (style, (name, _)) in STYLES.iter().enumerate() {
            for (part @ (part_name, ..), rooms) in parts {
                let runs: Vec<&Batch> = (judge.iter())
                    .filter(|run| {
                        run.style == style && run.sweep.is_none() && rooms.contains(&run.tier)
                    })
                    .collect();
                let mut seeds: Vec<u64> = runs.iter().flat_map(|run| run.seeds()).collect();
                seeds.sort_unstable();
                assert_eq!(short(runs[0], part, &seeds), None, "{name}'s {part_name}");
                // one seed fewer would leave one short, so no pair is spare
                assert!(
                    short(runs[0], part, &seeds[..seeds.len() - 1]).is_some(),
                    "{name}'s {part_name} has spare seeds"
                );
            }
        }
        for run in judge.iter().filter(|run| run.sweep.is_some()) {
            let take = (run.group_name(), run.mix_name());
            let seeds: Vec<u64> = run.seeds().collect();
            for (part @ (part_name, ..), _) in parts {
                assert_eq!(short(run, part, &seeds), None, "{take:?}'s {part_name}");
            }
            assert!(
                (parts.iter())
                    .any(|&(part, _)| short(run, part, &seeds[..seeds.len() - 1]).is_some()),
                "{take:?} has spare seeds"
            );
        }
    }

    /// Each working-room take is one seed, in its [`working_room`], and a
    /// style's takes split across [`WORKING_ROOMS`] as evenly as they can.
    #[test]
    fn a_working_room_seed_keeps_its_room_whatever_the_floor() {
        let judge = parsed(&["--batch", "judge"]).runs();
        for (style, (name, _)) in STYLES.iter().enumerate() {
            let mut rooms: BTreeMap<String, usize> =
                WORKING_ROOMS.map(|room| (spelled(room), 0)).into();
            let takes = (judge.iter()).filter(|run| {
                run.style == style && run.sweep.is_none() && WORKING_ROOMS.contains(&run.tier)
            });
            for run in takes {
                let room = working_room(run.start);
                assert_eq!((run.seeds, run.tier), (1, room), "seed {}", run.start);
                *rooms.entry(spelled(room)).or_default() += 1;
            }
            let most = rooms.values().max().expect("a working room");
            let fewest = rooms.values().min().expect("a working room");
            assert!(most - fewest <= 1, "{name}'s rooms {rooms:?}");
        }
    }

    #[test]
    fn the_card_batch_plays_each_tonic_once_a_style_in_its_working_rooms() {
        let card = parsed(&["--batch", "card"]).runs();
        for (style, (name, _)) in STYLES.iter().enumerate() {
            let mut tonics = Vec::new();
            let mut rooms = BTreeMap::new();
            for run in card.iter().filter(|run| run.style == style) {
                let tier = run.tier;
                assert!(WORKING_ROOMS.contains(&tier), "{name} plays {tier:?}");
                *rooms.entry(spelled(tier)).or_insert(0) += 1;
                for seed in run.seeds() {
                    let tonic = run.score(seed).tonic_pc();
                    // the first seed on its tonic from where the judge's working
                    // rooms start, so the card's seeds move only with the score
                    assert!(
                        seed >= POOL_SEEDS
                            && (POOL_SEEDS..seed).all(|s| run.score(s).tonic_pc() != tonic),
                        "{name}'s seed {seed} is not the first on its tonic"
                    );
                    tonics.push(tonic);
                }
            }
            assert!(
                rooms
                    .values()
                    .all(|&n| n == tonics.len() / WORKING_ROOMS.len()),
                "{name}'s rooms {rooms:?}"
            );
            tonics.sort_unstable();
            assert_eq!(
                tonics,
                (0..audition::OCTAVE).collect::<Vec<_>>(),
                "{name}'s tonics"
            );
        }
        assert!(card.iter().all(|run| run.sweep.is_none()));
    }

    #[test]
    fn the_judge_batch_plays_every_start_of_each_of_its_sweeps() {
        let judge = parsed(&["--batch", "judge"]).runs();
        for sweep in JUDGE_SWEEPS {
            let runs: Vec<&Batch> = (judge.iter())
                .filter(|run| run.sweep == Some(sweep))
                .collect();
            assert_eq!(runs.len(), sweep.starts().len(), "{sweep:?}'s takes");
        }
        assert!(
            judge
                .iter()
                .all(|run| run.sweep.is_none_or(|s| JUDGE_SWEEPS.contains(&s)))
        );
    }

    /// The sign test's pairs must be independent
    /// (https://en.wikipedia.org/wiki/Sign_test), and one song's takes at two
    /// tiers or two starts move together.
    #[test]
    fn every_group_of_the_judge_batch_plays_a_seed_once() {
        let judge = parsed(&["--batch", "judge"]).runs();
        let mut seeds: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        for run in &judge {
            seeds
                .entry(run.group_name())
                .or_default()
                .extend(run.seeds());
        }
        for (group, mut seeds) in seeds {
            let all = seeds.len();
            seeds.sort_unstable();
            seeds.dedup();
            assert_eq!(seeds.len(), all, "{group} plays a seed twice");
        }
    }

    #[test]
    fn a_named_batch_and_a_sweep_refuse_what_they_pick_themselves() {
        for flags in [
            ["--batch", "judge", "--tier", "busy"],
            ["--batch", "judge", "--style", "sleep"],
            ["--batch", "judge", "--seeds", "3"],
            ["--batch", "judge", "--start", "2"],
            ["--batch", "judge", "--sweep", "dusk"],
            ["--batch", "judge", "--songs", "2"],
            ["--sweep", "dusk", "--style", "sleep"],
            ["--sweep", "dusk", "--tier", "busy"],
        ] {
            let [flag, value, other, its] = flags;
            for order in [flags, [other, its, flag, value]] {
                assert!(Batch::from_flags(&order).is_err(), "{order:?} parsed");
            }
        }
        parsed(&["--batch", "judge", "--engine", "whole"]);
        parsed(&[
            "--sweep", "dusk", "--seeds", "3", "--start", "2", "--songs", "4",
        ]);
    }

    /// Every take each sweep renders, with its seed.
    fn sweep_takes() -> Vec<(Sweep, Batch, u64)> {
        (Sweep::value_variants().iter())
            .flat_map(|&sweep| {
                let runs = parsed(&["--sweep", &spelled(sweep)]).runs();
                runs.into_iter()
                    .flat_map(move |run| run.seeds().map(move |seed| (sweep, run, seed)))
            })
            .collect()
    }

    /// Where in its bar a call falls moves nothing, since it latches at the
    /// bar line: a quarter of a bar earlier or later plays the same take.
    #[test]
    fn a_call_a_quarter_bar_either_way_plays_the_same_take() {
        let run = parsed(&["--sweep", "intensity"]);
        let seed = 0;
        let timeline = run.timeline(seed);
        let bars = audition::bar_frames(seed, 0, run.controls());
        let render = |p: &mut Performance, out: &mut [Frame]| p.render(out);
        let played = run.play(seed, &timeline, render);
        for shift in [-1, 1] {
            let calls = (timeline.calls.iter())
                .map(|&(at, controls)| {
                    let bar = bars
                        .iter()
                        .rposition(|&line| line <= at)
                        .expect("a bar holds the call");
                    let quarter = (bars[bar + 1] - bars[bar]) / 4;
                    (
                        at.checked_add_signed(shift * quarter as isize)
                            .expect("inside the take"),
                        controls,
                    )
                })
                .collect();
            let moved = Timeline {
                songs: timeline.songs.clone(),
                calls,
            };
            assert!(
                run.play(seed, &moved, render) == played,
                "a call moved {shift} quarter bar"
            );
        }
    }

    #[test]
    fn every_sweep_calls_in_the_middle_of_a_bar_for_every_seed() {
        for (sweep, run, seed) in sweep_takes() {
            let timeline = run.timeline(seed);
            let mut song_start = 0;
            let mut calls = timeline.calls.iter().peekable();
            for (k, &(controls, len)) in timeline.songs.iter().enumerate() {
                let bars = audition::bar_frames(seed, k as u64, controls);
                while let Some(&&(at, _)) = calls.peek()
                    && at < song_start + len
                {
                    let at = at - song_start;
                    let bar = bars
                        .iter()
                        .rposition(|&start| start <= at)
                        .expect("a call before the song's first bar");
                    let end = bars.get(bar + 1).copied().unwrap_or(len);
                    assert!(
                        bars[bar] < at,
                        "{sweep:?} seed {seed}: a call on bar {bar}'s line"
                    );
                    assert!(
                        (at - bars[bar]).abs_diff(end - at) <= 1,
                        "{sweep:?} seed {seed}: a call off bar {bar}'s middle"
                    );
                    calls.next();
                }
                song_start += len;
            }
            assert_eq!(
                calls.next(),
                None,
                "{sweep:?} seed {seed}: a call past the take"
            );
        }
    }

    #[test]
    fn every_sweep_asks_for_the_controls_it_names() {
        let [(_, day), (_, night)] = STYLES;
        let [empty, _, busy] = TIER_INTENSITIES;
        for (sweep, run, seed) in sweep_takes() {
            let timeline = run.timeline(seed);
            let asked: Vec<Controls> = timeline.calls.iter().map(|&(_, c)| c).collect();
            match sweep {
                Sweep::Intensity => {
                    assert_eq!(
                        run.controls(),
                        Controls::default().with_daylight(day).with_intensity(empty)
                    );
                    let tiers: Vec<f32> = asked.iter().map(|c| c.intensity).collect();
                    assert_eq!(tiers, [busy, empty], "seed {seed}");
                    assert!(asked.iter().all(|c| c.daylight == day), "seed {seed}");
                }
                Sweep::Dusk => {
                    assert_eq!(run.controls().daylight, day);
                    let latched: Vec<f32> =
                        timeline.songs.iter().map(|&(c, _)| c.daylight).collect();
                    assert_eq!(
                        latched,
                        [day, night],
                        "seed {seed}: a day song, then a night one"
                    );
                    let daylights: Vec<f32> = asked.iter().map(|c| c.daylight).collect();
                    assert!(
                        daylights.windows(2).all(|w| w[1] < w[0]),
                        "seed {seed}: dusk turns back"
                    );
                    assert_eq!(daylights.last(), Some(&night), "seed {seed}");
                }
                Sweep::Rain => {
                    assert_eq!(run.controls().rain, 0.0, "the rain sweep starts dry");
                    let rains: Vec<f32> = asked.iter().map(|c| c.rain).collect();
                    assert_eq!(rains, [1.0, 0.0], "seed {seed}");
                    assert!(
                        asked.iter().all(|c| c.with_rain(0.0) == run.controls()),
                        "seed {seed}: rain moved another control"
                    );
                }
                Sweep::Twilight => {
                    assert!(asked.is_empty(), "twilight holds its daylight");
                    let daylight = run.controls().daylight;
                    assert!(
                        night < daylight && daylight < day,
                        "{daylight} is no twilight"
                    );
                }
            }
        }
    }

    #[test]
    fn the_twilight_sweep_plays_one_take_in_each_style() {
        let runs = parsed(&["--sweep", "twilight"]).runs();
        let styles = runs.iter().map(|run| run.score(0).style_name());
        let [(hiphop, _), (sleep, _)] = STYLES;
        assert_eq!(styles.collect::<Vec<_>>(), [sleep, hiphop]);
    }

    #[test]
    fn songs_plays_that_many_songs_of_the_run() {
        let batch = parsed(&["--songs", "3"]);
        let c = batch.controls();
        let lens: Vec<usize> = batch
            .timeline(1)
            .songs
            .iter()
            .map(|&(_, len)| len)
            .collect();
        assert_eq!(
            lens,
            (0..3)
                .map(|k| audition::song_len(1, k, c))
                .collect::<Vec<_>>()
        );
        for flag in ["--songs", "--seeds"] {
            assert!(Batch::from_flags(&[flag, "0"]).is_err(), "{flag} 0 parsed");
        }
    }
}
