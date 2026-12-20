//! What both listening tools select and play: a batch of takes, each the first
//! song of a seed's run, heard at one of pixtuoid's office tiers through either
//! engine.

use std::f64::consts::PI;
use std::io;
use std::ops::Range;

use pixtuoid_lofi::audition::{self, Lane, Score, TIER_INTENSITIES, lane_gain, render_lane};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};

/// The `--style` vocabulary, each its record's name, paired with a daylight
/// that plays it, so the parse and the error message can't list different
/// spellings.
pub(crate) const STYLES: [(&str, f32); 2] = [("hiphop", 1.0), ("sleep", 0.0)];

/// How busy pixtuoid's office is, which picks the intensity a take plays at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Tier {
    Empty,
    /// The taste anchor, `demo_2_moderate` in `docs/phase0-ratification.md`.
    #[default]
    Moderate,
    Busy,
}

impl Tier {
    pub(crate) const ALL: [Tier; 3] = [Tier::Empty, Tier::Moderate, Tier::Busy];

    /// The `--tier` spelling.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Tier::Empty => "empty",
            Tier::Moderate => "moderate",
            Tier::Busy => "busy",
        }
    }

    /// lofi's intensity anchor for the tier.
    pub(crate) fn intensity(self) -> f32 {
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
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Engine {
    /// The lanes rendered whole as one loop each, then looped and mixed as long
    /// as the song: how pixtuoid's office played lofi before the stream, and
    /// before songs had a form.
    WholeLane,
    /// A `Performance`, which is what lofi ships, so a sound change is heard
    /// as its listeners will hear it.
    #[default]
    Stream,
}

impl Engine {
    const ALL: [Engine; 2] = [Engine::WholeLane, Engine::Stream];

    /// The `--engine` spelling.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Engine::WholeLane => "whole",
            Engine::Stream => "stream",
        }
    }
}

/// A batch `--batch` names, which picks its own styles, tiers and seeds.
#[derive(Clone, Copy)]
pub(crate) enum Named {
    /// What `ab_judge.py` scores a sound change on.
    Judge,
    /// What `study/score.sh`'s scorecard reads: each style's rooms where every
    /// lane plays, a take on each tonic. A bass held on one pitch reads all
    /// or nothing on a band row a take, so a sample short of a tonic reads its
    /// draw, not where the style's register sits (LOFI-BIBLE §3).
    Card,
}

impl Named {
    const ALL: [Named; 2] = [Named::Judge, Named::Card];

    /// The `--batch` spelling.
    fn name(self) -> &'static str {
        match self {
            Named::Judge => "judge",
            Named::Card => "card",
        }
    }
}

/// A sweep `--sweep` asks for: the controls each of its takes starts under,
/// and the calls it makes after, each heard when [`Performance::set_controls`]
/// latches it. A call sits in the middle of a bar: a latch falls at a bar
/// line, which a call on it lands on either side of by the latch's timing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Sweep {
    /// Asks for Empty, Busy over the take's middle half, then Empty again,
    /// at full day.
    Intensity,
    /// Asks for daylight from day to night across the first song, a step
    /// every bar, and night for the songs after it, [`DUSK_SONGS`] in all.
    Dusk,
    /// Daylight held at each of [`TWILIGHT`]'s, between night and day.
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
    pub(crate) const ALL: [Sweep; 4] =
        [Sweep::Intensity, Sweep::Dusk, Sweep::Twilight, Sweep::Rain];

    /// The `--sweep` spelling.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Sweep::Intensity => "intensity",
            Sweep::Dusk => "dusk",
            Sweep::Twilight => "twilight",
            Sweep::Rain => "rain",
        }
    }

    /// Each take's controls to start under, named for what the sweep holds
    /// still in it.
    fn starts(self) -> Vec<(&'static str, Controls)> {
        let (day, moderate) = (STYLES[0], Tier::Moderate);
        let at_day = Controls::default().with_daylight(day.1);
        match self {
            Sweep::Intensity => vec![(day.0, at_day.with_intensity(Tier::Empty.intensity()))],
            Sweep::Dusk | Sweep::Rain => {
                vec![(moderate.name(), at_day.with_intensity(moderate.intensity()))]
            }
            Sweep::Twilight => (TWILIGHT.iter())
                .map(|&(name, daylight)| (name, at_day.with_daylight(daylight)))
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
#[derive(Default)]
pub(crate) struct Timeline {
    pub(crate) songs: Vec<(Controls, usize)>,
    pub(crate) calls: Vec<(usize, Controls)>,
}

/// `verdict.py`'s `MIN_UNTIED`, which `test_verdict.py` reads here: the
/// untied pairs a change to one instrument alone reaches in each group that
/// plays it.
pub(crate) const JUDGE_MIN_UNTIED: usize = 7;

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
pub(crate) const SOLO_SAFE_LUFS: f64 = -29.9;

/// How long, in seconds, a take fades in and out under a raised cosine: cut
/// from a stream or a loop, it starts and ends mid-waveform, and the click
/// there differs by engine, so it could tell a blind A/B's sides apart. The
/// length is opinion.
const EDGE_FADE_S: f64 = 0.01;

/// A usage error. These tools render what the A/B gate judges, so an unusable
/// argument fails instead of rendering or measuring a DIFFERENT take than the
/// one asked for.
pub(crate) fn usage_error(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

fn parse_count(v: Option<String>, flag: &str) -> io::Result<u64> {
    let raw = v.ok_or_else(|| usage_error(format!("{flag} needs a non-negative integer")))?;
    raw.parse()
        .map_err(|_| usage_error(format!("{flag} needs a non-negative integer, got {raw:?}")))
}

/// `v`'s index in `names`, the values `flag` accepts.
pub(crate) fn parse_choice(v: Option<String>, flag: &str, names: &[&str]) -> io::Result<usize> {
    let v = v.unwrap_or_default();
    names
        .iter()
        .position(|&name| name == v)
        .ok_or_else(|| usage_error(format!("unknown {flag} {v:?}; valid: {}", names.join("|"))))
}

/// The takes a run selects: `--seeds` seeds from `--start`, each `--songs`
/// songs from the run's first, of one `--style` heard at `--tier` or under a
/// `--sweep`, through `--engine`; or the `--batch` named.
#[derive(Clone, Copy)]
pub(crate) struct Batch {
    style: usize,
    seeds: u64,
    start: u64,
    /// The `--tier` given.
    pub(crate) tier: Option<Tier>,
    pub(crate) engine: Engine,
    /// The `--batch` given.
    pub(crate) named: Option<Named>,
    /// The `--sweep` given, and which of its takes' starts this batch plays.
    pub(crate) sweep: Option<Sweep>,
    sweep_start: usize,
    /// The `--songs` given.
    pub(crate) songs: Option<u64>,
    /// Whether `--style`, `--seeds`, `--start` or `--tier` was given, which a
    /// named batch picks itself.
    picked: bool,
    /// Whether `--style` or `--tier` was given, which a sweep sets itself.
    controlled: bool,
}

/// A run's seeds when `--seeds` names none (opinion).
const DEFAULT_SEEDS: u64 = 12;

impl Default for Batch {
    fn default() -> Self {
        Self {
            style: 0,
            seeds: DEFAULT_SEEDS,
            start: 0,
            tier: None,
            engine: Engine::default(),
            named: None,
            sweep: None,
            sweep_start: 0,
            songs: None,
            picked: false,
            controlled: false,
        }
    }
}

/// Every flag [`Batch::parse_flag`] takes, in the order a tool's usage lists
/// them.
pub(crate) const FLAGS: [&str; 8] = [
    "--engine", "--style", "--seeds", "--start", "--tier", "--sweep", "--songs", "--batch",
];

/// The flags a tool takes, the batch's then its `own`, as its usage error lists
/// them.
pub(crate) fn valid_flags(own: &[&str]) -> String {
    FLAGS
        .iter()
        .chain(own)
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

impl Batch {
    /// Applies `flag` when it is one of [`FLAGS`], taking its value from
    /// `args`; `Ok(false)` leaves `flag` to the caller.
    pub(crate) fn parse_flag(
        &mut self,
        flag: &str,
        args: &mut impl Iterator<Item = String>,
    ) -> io::Result<bool> {
        // the table gates the arms, so an arm it leaves out never parses
        if !FLAGS.contains(&flag) {
            return Ok(false);
        }
        if matches!(flag, "--style" | "--seeds" | "--start" | "--tier") {
            self.picked = true;
        }
        if matches!(flag, "--style" | "--tier") {
            self.controlled = true;
        }
        match flag {
            "--style" => {
                self.style = parse_choice(args.next(), flag, &STYLES.map(|(name, _)| name))?
            }
            "--seeds" => {
                self.seeds = parse_count(args.next(), flag)?;
                if self.seeds == 0 {
                    return Err(usage_error("--seeds must be at least 1".into()));
                }
            }
            "--start" => self.start = parse_count(args.next(), flag)?,
            "--tier" => {
                self.tier =
                    Some(Tier::ALL[parse_choice(args.next(), flag, &Tier::ALL.map(Tier::name))?]);
            }
            "--engine" => {
                self.engine =
                    Engine::ALL[parse_choice(args.next(), flag, &Engine::ALL.map(Engine::name))?];
            }
            "--batch" => {
                self.named = Some(
                    Named::ALL[parse_choice(args.next(), flag, &Named::ALL.map(Named::name))?],
                );
            }
            "--sweep" => {
                self.sweep = Some(
                    Sweep::ALL[parse_choice(args.next(), flag, &Sweep::ALL.map(Sweep::name))?],
                );
            }
            "--songs" => {
                let songs = parse_count(args.next(), flag)?;
                if songs == 0 {
                    return Err(usage_error("--songs must be at least 1".into()));
                }
                self.songs = Some(songs);
            }
            _ => return Ok(false),
        }
        if self.picked && self.named.is_some() {
            return Err(usage_error(
                "--batch picks its own styles, tiers and seeds, so it takes no --style, --seeds, --start or --tier"
                    .into(),
            ));
        }
        if self.named.is_some() && (self.sweep.is_some() || self.songs.is_some()) {
            return Err(usage_error(
                "--batch plays each take's first song under fixed controls, so it takes no --sweep or --songs"
                    .into(),
            ));
        }
        if self.controlled && self.sweep.is_some() {
            return Err(usage_error(
                "--sweep sets its own controls, so it takes no --style or --tier".into(),
            ));
        }
        Ok(true)
    }

    /// The batches the run plays: one per start of its sweep, each of its
    /// named batch's, or this one, through its engine.
    pub(crate) fn runs(&self) -> Vec<Batch> {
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
                    picked: true,
                    ..*self
                };
                let tiers = (0..STYLES.len()).flat_map(|style| {
                    let empty = Batch {
                        style,
                        start: 0,
                        tier: Some(Tier::Empty),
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
                        tier: Some(working_room(start)),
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
                        picked: true,
                        seeds: 1,
                        ..*self
                    };
                    // the working rooms in turn, half the takes each, as the
                    // judge batch splits them
                    let rooms = WORKING_ROOMS.into_iter().cycle();
                    (at.tonic_seeds().into_iter().zip(rooms)).map(move |(start, tier)| Batch {
                        start,
                        tier: Some(tier),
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
    pub(crate) fn group_name(&self) -> &'static str {
        self.sweep.map_or(STYLES[self.style].0, Sweep::name)
    }

    /// The take's second name: what its sweep holds still, or else its tier.
    pub(crate) fn mix_name(&self) -> &'static str {
        self.sweep.map_or(self.tier().name(), |sweep| {
            sweep.starts()[self.sweep_start].0
        })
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

    pub(crate) fn seeds(&self) -> Range<u64> {
        self.start..self.start + self.seeds
    }

    /// The tier the batch is heard at.
    pub(crate) fn tier(&self) -> Tier {
        self.tier.unwrap_or_default()
    }

    /// What every take starts under: its sweep's start, or else the style's
    /// daylight and the tier's intensity.
    pub(crate) fn controls(&self) -> Controls {
        match self.sweep {
            Some(sweep) => sweep.starts()[self.sweep_start].1,
            None => Controls::default()
                .with_daylight(STYLES[self.style].1)
                .with_intensity(self.tier().intensity()),
        }
    }

    /// The songs a take plays.
    pub(crate) fn songs(&self) -> u64 {
        (self.songs.or(self.sweep.map(Sweep::songs))).unwrap_or(1)
    }

    /// The score of `seed`'s take's first song, the run's first, whichever
    /// engine renders it.
    pub(crate) fn score(&self, seed: u64) -> Score {
        audition::song_score(seed, 0, self.controls())
    }

    /// What `seed`'s take plays: each song under the controls asked for last
    /// before its first bar, and each call at its bar's middle frame.
    pub(crate) fn timeline(&self, seed: u64) -> Timeline {
        let songs = self.songs();
        let mut asked = self.controls();
        let mut timeline = Timeline::default();
        let mut song_start = 0;
        // each song's bars, which no control moves, so the take's are known
        // before a call is made
        let counts: Vec<usize> = (0..songs).map(|k| audition::song_bars(seed, k)).collect();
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
    pub(crate) fn perform(&self, seed: u64) -> Vec<Frame> {
        self.perform_with(seed, |performance, out| performance.render(out))
    }

    /// [`perform`](Self::perform), each stretch between its calls played by
    /// `render`.
    pub(crate) fn perform_with(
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
    pub(crate) fn whole(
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
    pub(crate) fn take(&self, seed: u64, solo: Option<Lane>) -> Vec<Frame> {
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
pub(crate) struct WholeSong {
    /// Each lane rendered whole, in [`Lane::ALL`] order.
    pub(crate) beds: [Vec<f32>; Lane::ALL.len()],
    /// Each lane's gain in the mix, and the song's length in frames.
    gains: [f32; Lane::ALL.len()],
    len: usize,
}

impl WholeSong {
    /// Each bed looping on its own length over the song, at its gain and
    /// [`Performance::MASTER_GAIN`]: the stage where the engine's own mix
    /// meets its ceiling, and the stems the mix sums.
    pub(crate) fn stems(&self) -> [Vec<f32>; Lane::ALL.len()] {
        std::array::from_fn(|i| {
            let (bed, gain) = (
                &self.beds[i],
                self.gains[i] * Performance::MASTER_GAIN as f32,
            );
            (0..self.len).map(|n| bed[n % bed.len()] * gain).collect()
        })
    }

    /// The song's mix: its stems summed in [`Lane::ALL`] order.
    pub(crate) fn mix(&self) -> Vec<f32> {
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
pub(crate) fn lane_gains(controls: Controls) -> [f32; Lane::ALL.len()] {
    Lane::ALL.map(|lane| lane_gain(lane, controls.intensity))
}

/// Song `k` of `seed`'s run as `controls` hear it: with no drums sounding, no
/// kick for a lane to duck under, as a stream song has none.
pub(crate) fn heard_score(seed: u64, k: u64, controls: Controls) -> Score {
    let score = audition::song_score(seed, k, controls);
    if lane_gain(Lane::Drums, controls.intensity) > 0.0 {
        score
    } else {
        audition::unbeaten(&score)
    }
}

/// `score`'s comp as a listing names it: the instrument it opens on, then
/// `>` and the one its form may hand it to, where that is another.
pub(crate) fn comp_names(score: &Score) -> String {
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

    /// Inverted, a take and a plate's pin would duck under kicks nobody
    /// hears, and lose the ones a room does.
    #[test]
    fn a_room_hears_its_drums_only_while_they_sound() {
        for (tier, drums_sound) in [(Tier::Empty, false), (Tier::Moderate, true)] {
            let batch = Batch {
                tier: Some(tier),
                ..Batch::default()
            };
            let controls = batch.controls();
            let score = audition::song_score(0, 0, controls);
            let expected = if drums_sound {
                score
            } else {
                audition::unbeaten(&score)
            };
            assert_eq!(heard_score(0, 0, controls), expected, "{}", tier.name());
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
                tier: Some(Tier::Empty),
                ..Batch::default()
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

    #[test]
    fn every_listed_flag_parses_and_no_other_does() {
        let values = ["whole", "sleep", "3", "2", "busy", "rain", "1", "judge"];
        for (flag, value) in FLAGS.into_iter().zip(values) {
            let mut batch = Batch::default();
            let applied = batch.parse_flag(flag, &mut std::iter::once(value.to_owned()));
            assert!(
                applied.expect("the flag parses"),
                "{flag} isn't the batch's"
            );
        }
        let mut batch = Batch::default();
        assert!(
            !batch
                .parse_flag("--out", &mut std::iter::empty())
                .expect("no value is read")
        );
    }

    /// A default batch after `flag value`.
    fn parsed(flag: &str, value: &str) -> io::Result<Batch> {
        let mut batch = Batch::default();
        let applied = batch.parse_flag(flag, &mut std::iter::once(value.to_owned()))?;
        assert!(applied, "{flag} is the batch's");
        Ok(batch)
    }

    #[test]
    fn a_sweeps_middle_half_spans_its_songs_however_many_bars_each_has() {
        let mut batch = Batch::default();
        for (flag, value) in [("--songs", "3"), ("--sweep", "intensity")] {
            let applied = batch.parse_flag(flag, &mut std::iter::once(value.to_owned()));
            assert!(applied.expect("the flag parses"), "{flag} is the batch's");
        }
        for run in batch.runs() {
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
            let counts: Vec<usize> = (0..3).map(|k| audition::song_bars(0, k)).collect();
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
            let batch = parsed("--tier", name).expect("the tier parses");
            assert_eq!(batch.controls().intensity, intensity, "{name}");
        }
        assert!(parsed("--tier", "loud").is_err());
        // the parse reads STYLES, and a take's name its score's style
        for (name, _) in STYLES {
            let batch = parsed("--style", name).expect("the style parses");
            assert_eq!(batch.score(0).style_name(), name);
        }
        assert!(parsed("--style", "day").is_err());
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
        let judge = parsed("--batch", "judge").expect("the batch parses").runs();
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
                        run.style == style && run.sweep.is_none() && rooms.contains(&run.tier())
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
        let judge = parsed("--batch", "judge").expect("the batch parses").runs();
        for (style, (name, _)) in STYLES.iter().enumerate() {
            let mut rooms: BTreeMap<&str, usize> =
                WORKING_ROOMS.iter().map(|room| (room.name(), 0)).collect();
            let takes = (judge.iter()).filter(|run| {
                run.style == style && run.sweep.is_none() && WORKING_ROOMS.contains(&run.tier())
            });
            for run in takes {
                let room = working_room(run.start);
                assert_eq!((run.seeds, run.tier()), (1, room), "seed {}", run.start);
                *rooms.entry(room.name()).or_default() += 1;
            }
            let most = rooms.values().max().expect("a working room");
            let fewest = rooms.values().min().expect("a working room");
            assert!(most - fewest <= 1, "{name}'s rooms {rooms:?}");
        }
    }

    #[test]
    fn the_card_batch_plays_each_tonic_once_a_style_in_its_working_rooms() {
        let card = parsed("--batch", "card").expect("the batch parses").runs();
        for (style, (name, _)) in STYLES.iter().enumerate() {
            let mut tonics = Vec::new();
            let mut rooms = BTreeMap::new();
            for run in card.iter().filter(|run| run.style == style) {
                let tier = run.tier.expect("a card take has its room");
                assert!(WORKING_ROOMS.contains(&tier), "{name} plays {tier:?}");
                *rooms.entry(tier.name()).or_insert(0) += 1;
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
        let judge = parsed("--batch", "judge").expect("the batch parses").runs();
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
        let judge = parsed("--batch", "judge").expect("the batch parses").runs();
        let mut seeds: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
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
    fn a_named_batch_takes_no_pick_of_its_own() {
        for pick in [
            ["--tier", "busy"],
            ["--style", "sleep"],
            ["--seeds", "3"],
            ["--start", "2"],
        ] {
            for order in [[["--batch", "judge"], pick], [pick, ["--batch", "judge"]]] {
                let mut batch = Batch::default();
                let mut args = order.concat().into_iter().map(str::to_owned);
                let mut outcome = Ok(true);
                while let Some(flag) = args.next() {
                    outcome = outcome.and_then(|_| batch.parse_flag(&flag, &mut args));
                }
                assert!(outcome.is_err(), "{order:?} parsed");
            }
        }
    }

    /// Every take each sweep renders, with its seed.
    fn sweep_takes() -> Vec<(Sweep, Batch, u64)> {
        (Sweep::ALL.iter())
            .flat_map(|&sweep| {
                let runs = parsed("--sweep", sweep.name())
                    .expect("the sweep parses")
                    .runs();
                runs.into_iter()
                    .flat_map(move |run| run.seeds().map(move |seed| (sweep, run, seed)))
            })
            .collect()
    }

    /// Where in its bar a call falls moves nothing, since it latches at the
    /// bar line: a quarter of a bar earlier or later plays the same take.
    #[test]
    fn a_call_a_quarter_bar_either_way_plays_the_same_take() {
        let run = parsed("--sweep", "intensity").expect("the sweep parses");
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
        let runs = parsed("--sweep", "twilight")
            .expect("the sweep parses")
            .runs();
        let styles = runs.iter().map(|run| run.score(0).style_name());
        let [(hiphop, _), (sleep, _)] = STYLES;
        assert_eq!(styles.collect::<Vec<_>>(), [sleep, hiphop]);
    }

    #[test]
    fn songs_plays_that_many_songs_of_the_run() {
        let batch = parsed("--songs", "3").expect("--songs parses");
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
        assert!(parsed("--songs", "0").is_err());
    }

    #[test]
    fn a_sweep_sets_its_own_controls_and_a_named_batch_its_own_songs() {
        for order in [
            [["--sweep", "dusk"], ["--style", "sleep"]],
            [["--tier", "busy"], ["--sweep", "dusk"]],
            [["--batch", "judge"], ["--sweep", "dusk"]],
            [["--songs", "2"], ["--batch", "judge"]],
        ] {
            let mut batch = Batch::default();
            let mut args = order.concat().into_iter().map(str::to_owned);
            let mut outcome = Ok(true);
            while let Some(flag) = args.next() {
                outcome = outcome.and_then(|_| batch.parse_flag(&flag, &mut args));
            }
            assert!(outcome.is_err(), "{order:?} parsed");
        }
        let mut batch = Batch::default();
        let mut args = ["--sweep", "dusk", "--seeds", "3", "--songs", "4"]
            .into_iter()
            .map(str::to_owned);
        while let Some(flag) = args.next() {
            assert!(batch.parse_flag(&flag, &mut args).is_ok(), "{flag} parsed");
        }
    }

    #[test]
    fn every_engine_name_parses_to_its_engine() {
        for (name, engine) in [("whole", Engine::WholeLane), ("stream", Engine::Stream)] {
            let batch = parsed("--engine", name);
            assert_eq!(batch.map(|b| b.engine).ok(), Some(engine), "{name}");
        }
        assert!(parsed("--engine", "both").is_err());
    }
}
