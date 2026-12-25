//! What both listening tools select and play: a batch's flags, and the list of
//! takes they name, each a song written for a style or the first songs of a
//! seed's run, heard in one of pixtuoid's office tiers or under a sweep; and the
//! take of a song in a file, which `lofi_audition` plays.

use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::ops::Range;
use std::sync::Arc;

use anyhow::{anyhow, ensure};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, Command, FromArgMatches, ValueEnum};
use pixtuoid_lofi::audition::{
    self, Lane, Run, STYLES, Score, Stems, TIER_INTENSITIES, WrittenSong,
};
use pixtuoid_lofi::dsp::SAMPLE_RATE;
use pixtuoid_lofi::{Controls, Frame, Performance};

/// How busy pixtuoid's office is, which picks the intensity a take plays at.
#[derive(Clone, Copy, Debug, Default, PartialEq, ValueEnum)]
enum Tier {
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

/// A batch `--batch` names, which picks its own styles, tiers and songs.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum Named {
    /// What `ab_judge.py` scores a sound change on.
    Judge,
    /// What `study/score.sh`'s scorecard reads, in the rooms where every lane
    /// plays: each song written for a style, or a composed style's first on each
    /// tonic. A song's key sets where its bass's few roots fall among the band
    /// rows, so a sample short of a tonic reads its draw, not where the style's
    /// register sits.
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
    /// Daylight held between night and day, a start in each style.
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
    /// Each of its starts: the controls its takes begin under, named for what
    /// the sweep holds still in them.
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

/// The one of `rooms` a batch plays the written song `name` in, by the sum of
/// its letters: a song's room is its name's alone, so a song that joins the
/// library or leaves it moves no other's and the judge still pairs them.
fn room_of<const N: usize>(name: &str, rooms: [Tier; N]) -> Tier {
    rooms[name.bytes().map(usize::from).sum::<usize>() % N]
}

/// The working room the judge batch's `seed`, from [`POOL_SEEDS`], plays in,
/// the rooms taking turns: a seed's room is its seed's alone, never the floor's
/// size, since the judge pairs takes by name, and a pool's change that moved a
/// seed's room would leave its takes unpaired.
fn working_room(seed: u64) -> Tier {
    WORKING_ROOMS[(seed - POOL_SEEDS) as usize % WORKING_ROOMS.len()]
}

/// The sweeps the judge batch plays, each a group of its own: those only a
/// listener can judge, which no closed-form test pins.
const JUDGE_SWEEPS: [Sweep; 2] = [Sweep::Twilight, Sweep::Rain];

/// How long, in seconds, a take fades in and out under a raised cosine: cut
/// from a run that plays on, it ends mid-waveform, and a click there could
/// tell a blind A/B's sides apart. The length is opinion.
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

/// The place in [`STYLES`] of the style `song` says.
///
/// # Panics
///
/// Never, as a song's style is one of them.
pub fn style_of(song: &WrittenSong) -> usize {
    let style = (STYLES.iter()).position(|&(name, _)| name == song.style_name());
    style.expect("a song's style is one of STYLES")
}

/// The flags that name a run's takes, of one `--style` heard at `--tier` or
/// under a `--sweep`: each song written for it, or `--seeds` seeds from
/// `--start`, each `--songs` songs from its run's first; or the `--batch` named.
#[derive(Args, Clone, Copy, Debug)]
pub struct Batch {
    /// The style each take plays
    #[arg(long, default_value = STYLES[0].0, value_parser = index_in(STYLES.map(|(name, _)| name)))]
    style: usize,
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..), help = format!("How many seeds' runs to play, in place of each song written for the style [default where seeds pick the takes: {DEFAULT_SEEDS}]"))]
    seeds: Option<u64>,
    /// The first seed, in place of each song written for the style
    #[arg(long, value_name = "SEED")]
    start: Option<u64>,
    /// How busy the office is
    #[arg(long, value_enum, default_value_t)]
    tier: Tier,
    /// Controls that move as each take plays
    #[arg(long, value_enum, conflicts_with_all = ["style", "tier"])]
    sweep: Option<Sweep>,
    /// How many songs each take plays; more than one plays seeds' runs in place
    /// of each song written for the style [default: the sweep's, or 1]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
    songs: Option<u64>,
    /// A set of takes that picks its own styles, tiers and songs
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

    /// The takes the flags name.
    pub fn takes(&self) -> Vec<Take> {
        match (self.named, self.sweep) {
            (Some(Named::Judge), _) => judge_takes(),
            (Some(Named::Card), _) => card_takes(),
            (None, Some(sweep)) => (Setting::starts_of(sweep))
                .flat_map(|setting| self.over(setting))
                .collect(),
            (None, None) => {
                let (style, tier) = (self.style, self.tier);
                self.over(Setting::Room { style, tier })
            }
        }
    }

    /// The takes the flags name under `setting`: a written song's lasts one song,
    /// so more ask for seeds' runs.
    fn over(&self, setting: Setting) -> Vec<Take> {
        let songs = self.songs.unwrap_or(setting.songs());
        let seeded = self.seeds.is_some() || self.start.is_some();
        if !seeded
            && songs == 1
            && let Some(written) = setting.written()
        {
            return written;
        }
        let start = self.start.unwrap_or(0);
        (start..start + self.seeds.unwrap_or(DEFAULT_SEEDS))
            .map(|seed| Take {
                songs,
                ..Take::new(seed, setting)
            })
            .collect()
    }

    /// The take of the song `text` writes, heard at `--tier` as many times as
    /// `--songs` asks, and named `name`.
    ///
    /// # Errors
    ///
    /// If a take can't be named so, or `text` is no song.
    pub fn written(&self, name: &str, text: &str) -> anyhow::Result<Take> {
        ensure!(
            name.starts_with(|c: char| c.is_ascii_lowercase())
                && (name.chars()).all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-')),
            "a song is named in a-z, 0-9 and -, a letter first, as no seed's take is: {name}"
        );
        let song = WrittenSong::read(text).map_err(|faults| {
            let faults: Vec<String> = faults.iter().map(ToString::to_string).collect();
            anyhow!("{name}:\n{}", faults.join("\n"))
        })?;
        let setting = Setting::Room {
            style: style_of(&song),
            tier: self.tier,
        };
        let run = Run::Written(Arc::new(song), 0);
        Ok(Take {
            songs: self.songs.unwrap_or(setting.songs()),
            ..Take::of_song(name, run, setting)
        })
    }
}

/// The takes the judge scores: each style's in the office's rooms, then each
/// start of its sweeps'.
fn judge_takes() -> Vec<Take> {
    let rooms = (0..STYLES.len()).flat_map(room_takes);
    let sweeps = (JUDGE_SWEEPS.into_iter()).flat_map(|sweep| {
        (0..sweep.starts().len()).flat_map(move |sweep_start| swept_takes(sweep, sweep_start))
    });
    rooms.chain(sweeps).collect()
}

/// The judge batch's takes of `style` in the office's rooms.
fn room_takes(style: usize) -> Vec<Take> {
    let room = |tier| Setting::Room { style, tier };
    let empty = room(Tier::Empty);
    if let Some(written) = library_takes(style, [Tier::Empty, Tier::Moderate, Tier::Busy]) {
        return written;
    }
    // the lead's floor is counted at empty, where no beat covers it
    let lead = empty.floor_seeds(0, Score::lead_instrument_name);
    // the comp's is in the working rooms, where it is louder, and its
    // JUDGE_MIN_UNTIED seeds or more there also carry a change to any lane
    // empty mutes. They start at POOL_SEEDS, past the songs the lead's floor is
    // counted over, so the style's group holds each seed once: not at the
    // lead's floor's end, which a lead's weight moves, renaming them all
    let comp = empty.floor_seeds(POOL_SEEDS, Score::comp_instrument_name);
    (lead.map(|seed| Take::new(seed, empty)))
        .chain(comp.map(|seed| Take::new(seed, room(working_room(seed)))))
        .collect()
}

/// Each song written for `style`, in the one of `rooms` its name picks, or
/// `None` where a seed composes them.
fn library_takes<const N: usize>(style: usize, rooms: [Tier; N]) -> Option<Vec<Take>> {
    let mut takes = Setting::Room {
        style,
        tier: rooms[0],
    }
    .written()?;
    for take in &mut takes {
        let tier = room_of(&take.name, rooms);
        take.setting = Setting::Room { style, tier };
    }
    Some(takes)
}

/// The judge batch's takes under `sweep` from one of its starts, by its place
/// among them, whose daylight picks the style: each song written for it.
fn swept_takes(sweep: Sweep, sweep_start: usize) -> Vec<Take> {
    let setting = Setting::Swept { sweep, sweep_start };
    if let Some(written) = setting.written() {
        return written;
    }
    // these takes play their style's lead and comp, so they cover the larger of
    // the two floors, from a first seed no pool's weights move: a floor's change
    // adds or drops takes at their end alone, renaming none, and as a floor
    // never passes POOL_SEEDS the group holds each seed once
    let first = sweep_start as u64 * POOL_SEEDS;
    let floor = |part| setting.floor_seeds(first, part).end;
    let end = floor(Score::lead_instrument_name).max(floor(Score::comp_instrument_name));
    (first..end).map(|seed| Take::new(seed, setting)).collect()
}

/// The takes the scorecard reads: each song written for a style, in the working
/// room its name picks; or a composed style's on every tonic, the working rooms
/// in turn, half the takes each, as the judge batch splits them.
fn card_takes() -> Vec<Take> {
    let of = |style| {
        if let Some(written) = library_takes(style, WORKING_ROOMS) {
            return written;
        }
        let rooms = WORKING_ROOMS.map(|tier| Setting::Room { style, tier });
        let seeds = rooms[0].tonic_seeds().into_iter();
        (seeds.zip(rooms.into_iter().cycle()))
            .map(|(seed, room)| Take::new(seed, room))
            .collect()
    };
    (0..STYLES.len()).flat_map(of).collect()
}

/// What a take is heard under.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Setting {
    /// One of [`STYLES`], by its place there, in one of the office's rooms.
    Room { style: usize, tier: Tier },
    /// A sweep, from one of its starts, by its place among them.
    Swept { sweep: Sweep, sweep_start: usize },
}

impl Setting {
    /// `sweep` from each of its starts.
    fn starts_of(sweep: Sweep) -> impl Iterator<Item = Self> {
        (0..sweep.starts().len()).map(move |sweep_start| Self::Swept { sweep, sweep_start })
    }

    /// What a take starts under: its sweep's start, or else the style's
    /// daylight and the tier's intensity.
    fn controls(self) -> Controls {
        match self {
            Self::Room { style, tier } => Controls::default()
                .with_daylight(STYLES[style].1)
                .with_intensity(tier.intensity()),
            Self::Swept { sweep, sweep_start } => sweep.starts()[sweep_start].1,
        }
    }

    /// The songs a take plays unless `--songs` says.
    fn songs(self) -> u64 {
        match self {
            Self::Room { .. } => 1,
            Self::Swept { sweep, .. } => sweep.songs(),
        }
    }

    /// A take of each song written for the style it plays, or `None` where a seed
    /// composes them.
    fn written(self) -> Option<Vec<Take>> {
        let songs = audition::written_songs(self.controls())?;
        let take = |(name, run)| Take::of_song(name, run, self);
        Some(songs.into_iter().map(take).collect())
    }

    /// The first song of `seed`'s run, as it plays here.
    fn score(self, seed: u64) -> Score {
        audition::song_score(seed, 0, self.controls())
    }

    /// The fewest seeds from `start` that give every instrument of a part,
    /// which `instrument` reads off a score, [`JUDGE_MIN_UNTIED`] takes: every
    /// one the setting's style draws over the [`POOL_SEEDS`] songs from there.
    fn floor_seeds(self, start: u64, instrument: fn(&Score) -> &'static str) -> Range<u64> {
        let drawn: Vec<&str> = (start..start + POOL_SEEDS)
            .map(|seed| instrument(&self.score(seed)))
            .collect();
        let floor = |n: usize| {
            (drawn.iter())
                .all(|v| drawn[..n].iter().filter(|&w| w == v).count() >= JUDGE_MIN_UNTIED)
        };
        let seeds = (1..=drawn.len())
            .find(|&n| floor(n))
            .expect("the pool's songs give every instrument the floor");
        start..start + seeds as u64
    }

    /// The first seed on each tonic, in seed order, over the [`POOL_SEEDS`]
    /// songs from seed [`POOL_SEEDS`], where the judge batch's working rooms
    /// start. A tonic the style plays in none of them has no seed here.
    fn tonic_seeds(self) -> Vec<u64> {
        let mut heard = BTreeSet::new();
        (POOL_SEEDS..2 * POOL_SEEDS)
            .filter(|&seed| heard.insert(self.score(seed).tonic_pc()))
            .collect()
    }
}

/// One take: the first songs of a run, under a setting.
#[derive(Clone, Debug)]
pub struct Take {
    run: Run,
    /// Its run's seed, in three digits or more, or its song's name.
    name: String,
    setting: Setting,
    songs: u64,
}

impl Take {
    /// `seed`'s take under `setting`, as many songs as it plays.
    fn new(seed: u64, setting: Setting) -> Self {
        Self {
            run: Run::Seed(seed),
            name: format!("{seed:03}"),
            setting,
            songs: setting.songs(),
        }
    }

    /// The written song `name`'s take under `setting`, as `run` plays it.
    fn of_song(name: &str, run: Run, setting: Setting) -> Self {
        Self {
            run,
            name: name.to_owned(),
            setting,
            songs: 1,
        }
    }

    /// The run it plays.
    pub fn run(&self) -> Run {
        self.run.clone()
    }

    /// What tells it from the rest of its group: its run's seed, or its song's
    /// name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The songs it plays.
    pub fn songs(&self) -> u64 {
        self.songs
    }

    /// Its first name: its sweep's, or else its style's.
    pub fn group_name(&self) -> String {
        match self.setting {
            Setting::Room { style, .. } => STYLES[style].0.to_owned(),
            Setting::Swept { sweep, .. } => spelled(sweep),
        }
    }

    /// Its second name: what its sweep holds still, or else its tier.
    pub fn mix_name(&self) -> String {
        match self.setting {
            Setting::Room { tier, .. } => spelled(tier),
            Setting::Swept { sweep, sweep_start } => sweep.starts().swap_remove(sweep_start).0,
        }
    }

    /// The file it is written to, with `solo` as that lane alone: named for
    /// its group, its mix or its lane, the style its first song plays, whose
    /// corpus the judge reads it against, and its own name, as
    /// `validate_batch.py`'s `NAME` reads it.
    pub fn file_name(&self, solo: Option<Lane>) -> String {
        let mix = solo.map_or_else(|| self.mix_name(), |lane| lane.name().to_owned());
        format!(
            "gen_{}_{mix}_{}_{}.wav",
            self.group_name(),
            self.score().style_name(),
            self.name
        )
    }

    /// What it starts under.
    pub fn controls(&self) -> Controls {
        self.setting.controls()
    }

    /// The song of its run that it plays `k`th under `controls`: a written one's
    /// name, or its own where a seed composes it.
    pub fn song_name(&self, k: u64, controls: Controls) -> &str {
        match self.run {
            Run::Seed(seed) => audition::song_name(seed, k, controls).unwrap_or(&self.name),
            Run::Written(..) => &self.name,
        }
    }

    /// Its first song's score.
    pub fn score(&self) -> Score {
        audition::song_score(self.run(), 0, self.controls())
    }

    /// What it plays: each song under the controls asked for last before its
    /// first bar, and each call at its bar's middle frame.
    pub fn timeline(&self) -> Timeline {
        let mut asked = self.controls();
        let mut timeline = Timeline::default();
        let mut song_start = 0;
        // each song's bars, known before a call is made: only a sweep that never
        // moves the daylight reads the take's bar count, so every song keeps the
        // first's style, and a beatless form keeps its bars
        let counts: Vec<usize> = (0..self.songs)
            .map(|k| audition::song_form(self.run(), k, asked).bars())
            .collect();
        let take_bars = counts.iter().sum();
        let mut bar = 0;
        for k in 0..self.songs {
            let bars = audition::bar_frames(self.run(), k, asked);
            let len = audition::song_len(self.run(), k, asked);
            timeline.songs.push((asked, len));
            for (j, &onset) in bars.iter().enumerate() {
                let end = bars.get(j + 1).copied().unwrap_or(len);
                let call = match self.setting {
                    Setting::Room { .. } => None,
                    Setting::Swept { sweep, .. } => sweep.call(bar, counts[0], take_bars, asked),
                };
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

    /// The take as a `Performance` plays it, each call made at its frame.
    pub fn perform(&self) -> Vec<Frame> {
        self.play(&self.timeline(), |performance, out| performance.render(out))
    }

    /// Its stems, as [`perform`](Self::perform) plays it.
    pub fn stems(&self) -> Stems {
        let mut stems = Stems::default();
        self.play(&self.timeline(), |performance, out| {
            stems.render(performance, out);
        });
        stems
    }

    /// `timeline` as a `Performance` of the take's run plays it, each stretch
    /// between its calls played by `render`.
    fn play(
        &self,
        timeline: &Timeline,
        mut render: impl FnMut(&mut Performance, &mut [Frame]),
    ) -> Vec<Frame> {
        let mut frames = vec![Frame::default(); timeline.songs.iter().map(|&(_, len)| len).sum()];
        let mut performance = audition::performance(self.run(), self.controls());
        let mut done = 0;
        for &(at, controls) in &timeline.calls {
            render(&mut performance, &mut frames[done..at]);
            performance.set_controls(controls);
            done = at;
        }
        render(&mut performance, &mut frames[done..]);
        frames
    }

    /// The take as `lofi_audition` writes it before it levels it, faded at its
    /// edges.
    pub fn faded(&self) -> Vec<Frame> {
        faded(self.perform())
    }
}

/// A lane's `stem` as `lofi_audition --solo` writes it before it levels it:
/// dry and centred, faded as the take is.
pub fn solo(stem: &[f32]) -> Vec<Frame> {
    faded(stem.iter().map(|&x| [x; 2]).collect())
}

/// `score`'s comp as a listing names it: its first comp's instrument, then `>`
/// and its second's, where that is another.
pub fn comp_names(score: &Score) -> String {
    let first = score.comp_instrument_name();
    match score.second_comp_instrument_name() {
        Some(second) => format!("{first}>{second}"),
        None => first.to_owned(),
    }
}

/// `take` faded in from silence and out to it over [`EDGE_FADE_S`].
fn faded(mut take: Vec<Frame>) -> Vec<Frame> {
    let n = (EDGE_FADE_S * f64::from(SAMPLE_RATE)) as usize;
    let last = take.len() - 1;
    for i in 0..n {
        let w = (0.5 * (1.0 - (PI * i as f64 / n as f64).cos())) as f32;
        for at in [i, last - i] {
            take[at] = take[at].map(|v| v * w);
        }
    }
    take
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// The takes `flags` select.
    fn takes(flags: &[&str]) -> Vec<Take> {
        Batch::from_flags(flags).expect("the flags parse").takes()
    }

    /// The seed whose run `take` plays, a take of a style a seed composes.
    fn seed_of(take: &Take) -> u64 {
        match take.run {
            Run::Seed(seed) => seed,
            Run::Written(..) => panic!("{} is written", take.name),
        }
    }

    /// The names of the songs written for the style `take` plays, or `None` where
    /// a seed composes them.
    fn library(take: &Take) -> Option<Vec<&'static str>> {
        let songs = audition::written_songs(take.controls())?;
        Some(songs.into_iter().map(|(name, _)| name).collect())
    }

    #[test]
    fn a_written_song_is_a_take_named_for_it() {
        const SONG: &str = include_str!("../testdata/two-bars.txt");
        let batch = Batch::from_flags(&["--tier", "busy", "--songs", "2"]).expect("flags parse");
        let take = batch.written("a-song-2", SONG).expect("a song");
        assert_eq!(take.file_name(None), "gen_hiphop_busy_hiphop_a-song-2.wav");
        assert_eq!(take.score().bpm(), 80.0);
        // two bars of four beats at 80, twice
        let frames = 2.0 * 8.0 * 60.0 / 80.0 * SAMPLE_RATE as f32;
        assert!((take.perform().len() as f32 - frames).abs() <= 2.0);

        for name in ["7", "7-up", "Song", "a song", "a_song", ""] {
            assert!(batch.written(name, SONG).is_err(), "{name:?} names a take");
        }
        let faulty = batch.written("a-song", &SONG.replace("tempo 80", "tempo 0"));
        let said = faulty.expect_err("a tempo of 0").to_string();
        assert_eq!(said, "a-song:\nline 4: not over 0: 0");

        // heard at its own style's daylight, which `--style` doesn't pick
        let asleep = (SONG.replace("style hiphop", "style sleep"))
            .replace("lead kalimba", "lead vibe")
            .replace("comp guitar", "comp ep");
        let take = batch.written("a-song", &asleep).expect("a song");
        assert_eq!(take.file_name(None), "gen_sleep_busy_sleep_a-song.wav");
        assert_eq!(take.controls().daylight, STYLES[1].1);
    }

    /// The judge batch's takes, each style's in its rooms alone.
    fn judged_in_rooms() -> impl Iterator<Item = (usize, Tier, Take)> {
        let takes = takes(&["--batch", "judge"]).into_iter();
        takes.filter_map(|take| match take.setting {
            Setting::Room { style, tier } => Some((style, tier, take)),
            Setting::Swept { .. } => None,
        })
    }

    /// The judge batch's takes under each start of its sweeps.
    fn judged_in_sweeps() -> Vec<Vec<Take>> {
        let swept: Vec<Take> = (takes(&["--batch", "judge"]).into_iter())
            .filter(|take| matches!(take.setting, Setting::Swept { .. }))
            .collect();
        (swept.chunk_by(|a, b| a.setting == b.setting))
            .map(<[Take]>::to_vec)
            .collect()
    }

    #[test]
    fn a_sweeps_middle_half_spans_its_songs_however_many_bars_each_has() {
        for take in takes(&["--songs", "3", "--sweep", "intensity", "--seeds", "1"]) {
            let timeline = take.timeline();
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
                .map(|k| audition::song_form(0, k, take.controls()).bars())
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
            for take in takes(&["--tier", name]) {
                assert_eq!(take.controls().intensity, intensity, "{name}");
            }
        }
        // the parse reads STYLES, and a take's name its score's style
        for (name, _) in STYLES {
            for take in takes(&["--style", name]) {
                assert_eq!(take.score().style_name(), name);
            }
        }
        assert!(Batch::from_flags(&["--style", "day"]).is_err());
    }

    /// A composed style's lead's floor is counted at empty and its comp's in the
    /// working rooms; a sweep's takes play both, over as many seeds as the part
    /// that needs more. A written style's group plays every song, so its floors
    /// are the library's, and its drums' are the songs a working room plays.
    #[test]
    fn the_judge_batch_gives_every_instrument_its_floor_and_no_more() {
        /// Each written style's instruments that fewer of its songs play: whether
        /// a change to one of them alone is better rests on the owner's ear.
        const FEW_SONGS: [(&str, &str); 1] = [("hiphop", "nylon")];
        /// A part's name, the instrument a score plays it on, and each it can be.
        type Part = (
            &'static str,
            fn(&Score) -> &'static str,
            fn(&Score) -> Vec<&'static str>,
        );
        /// The instruments of `part` that fewer than [`JUDGE_MIN_UNTIED`] of
        /// `takes` play: each it can be, so one that none of them plays is short.
        fn short(takes: &[Take], (_, instrument, playable): Part) -> Vec<&'static str> {
            let played: Vec<&str> = takes.iter().map(|take| instrument(&take.score())).collect();
            (playable(&takes[0].score()).into_iter())
                .filter(|v| played.iter().filter(|&w| w == v).count() < JUDGE_MIN_UNTIED)
                .collect()
        }
        let parts: [(Part, &[Tier]); 2] = [
            (
                ("lead", Score::lead_instrument_name, Score::playable_leads),
                &[Tier::Empty],
            ),
            (
                ("comp", Score::comp_instrument_name, Score::playable_comps),
                &WORKING_ROOMS,
            ),
        ];
        let mut few: Vec<(&str, &str)> = Vec::new();
        for (style, (name, _)) in STYLES.iter().enumerate() {
            let group: Vec<(Tier, Take)> = judged_in_rooms()
                .filter(|&(of, ..)| of == style)
                .map(|(_, tier, take)| (tier, take))
                .collect();
            if let Some(songs) = library(&group[0].1) {
                let heard = |tier| group.iter().filter(|&&(of, _)| of == tier).count();
                let working: usize = WORKING_ROOMS.map(heard).iter().sum();
                assert!(working >= JUDGE_MIN_UNTIED, "{name}'s drums");
                for &tier in Tier::value_variants() {
                    assert_ne!(heard(tier), 0, "{name} never plays the {tier:?} room");
                }
                let takes: Vec<Take> = group.into_iter().map(|(_, take)| take).collect();
                assert_eq!(takes.iter().map(Take::name).collect::<Vec<_>>(), songs);
                for (part, _) in parts {
                    few.extend(short(&takes, part).into_iter().map(|on| (*name, on)));
                }
                continue;
            }
            for (part @ (part_name, ..), rooms) in parts {
                let mut takes: Vec<Take> = judged_in_rooms()
                    .filter(|(of, tier, _)| *of == style && rooms.contains(tier))
                    .map(|(.., take)| take)
                    .collect();
                takes.sort_unstable_by_key(seed_of);
                assert_eq!(short(&takes, part), [""; 0], "{name}'s {part_name}");
                // one seed fewer would leave one short, so no pair is spare
                assert!(
                    !short(&takes[..takes.len() - 1], part).is_empty(),
                    "{name}'s {part_name} has spare seeds"
                );
            }
        }
        assert_eq!(
            few, FEW_SONGS,
            "if you meant that, list what few songs play"
        );
        for takes in judged_in_sweeps() {
            let setting = takes[0].setting;
            // the whole library again, whose floors its style's group holds
            if let Some(songs) = library(&takes[0]) {
                assert_eq!(takes.iter().map(Take::name).collect::<Vec<_>>(), songs);
                continue;
            }
            for (part @ (part_name, ..), _) in parts {
                assert_eq!(short(&takes, part), [""; 0], "{setting:?}'s {part_name}");
            }
            let one_fewer = &takes[..takes.len() - 1];
            assert!(
                (parts.iter()).any(|&(part, _)| !short(one_fewer, part).is_empty()),
                "{setting:?} has spare seeds"
            );
        }
    }

    /// Each working-room take plays in its seed's [`working_room`], and a
    /// style's takes split across [`WORKING_ROOMS`] as evenly as they can.
    #[test]
    fn a_working_room_seed_keeps_its_room_whatever_the_floor() {
        for (style, (name, _)) in STYLES.iter().enumerate() {
            let mut rooms: BTreeMap<String, usize> =
                WORKING_ROOMS.map(|room| (spelled(room), 0)).into();
            for (of, tier, take) in judged_in_rooms() {
                if of == style && tier != Tier::Empty && library(&take).is_none() {
                    assert_eq!(tier, working_room(seed_of(&take)), "seed {}", take.name);
                    *rooms.entry(spelled(tier)).or_default() += 1;
                }
            }
            let most = rooms.values().max().expect("a working room");
            let fewest = rooms.values().min().expect("a working room");
            assert!(most - fewest <= 1, "{name}'s rooms {rooms:?}");
        }
    }

    #[test]
    fn the_card_batch_plays_each_song_or_each_tonic_once_in_the_working_rooms() {
        let card = takes(&["--batch", "card"]);
        for (style, (name, _)) in STYLES.iter().enumerate() {
            let of_style = |take: &&Take| take.score().style_name() == *name;
            let played: Vec<&Take> = card.iter().filter(of_style).collect();
            if let Some(songs) = library(played[0]) {
                let names: Vec<&str> = played.iter().map(|take| take.name()).collect();
                assert_eq!(names, songs, "{name}'s songs");
                let works = |take: &&Take| matches!(take.setting, Setting::Room { tier, .. } if WORKING_ROOMS.contains(&tier));
                assert!(played.iter().all(works), "{name} plays an empty room");
                continue;
            }
            let mut tonics = Vec::new();
            let mut rooms = BTreeMap::new();
            for take in &card {
                let Setting::Room { style: of, tier } = take.setting else {
                    panic!("the card plays {:?}", take.setting);
                };
                if of != style {
                    continue;
                }
                assert!(WORKING_ROOMS.contains(&tier), "{name} plays {tier:?}");
                *rooms.entry(spelled(tier)).or_insert(0) += 1;
                let tonic = take.score().tonic_pc();
                // the first seed on its tonic from where the judge's working
                // rooms start, so the card's seeds move only with the score
                assert!(
                    seed_of(take) >= POOL_SEEDS
                        && (POOL_SEEDS..seed_of(take)).all(|seed| take
                            .setting
                            .score(seed)
                            .tonic_pc()
                            != tonic),
                    "{name}'s seed {} is not the first on its tonic",
                    take.name
                );
                tonics.push(tonic);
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
    }

    #[test]
    fn the_judge_batch_plays_every_start_of_each_of_its_sweeps() {
        let played: Vec<Setting> = (judged_in_sweeps().iter())
            .map(|takes| takes[0].setting)
            .collect();
        let want: Vec<Setting> = (JUDGE_SWEEPS.into_iter())
            .flat_map(Setting::starts_of)
            .collect();
        assert_eq!(played, want);
    }

    /// The sign test's pairs must be independent
    /// (https://en.wikipedia.org/wiki/Sign_test), and one song's takes at two
    /// tiers or two starts move together.
    #[test]
    fn every_group_of_the_judge_batch_plays_a_song_once() {
        let mut heard = BTreeSet::new();
        for take in takes(&["--batch", "judge"]) {
            let (group, name) = (take.group_name(), take.name().to_owned());
            assert!(
                heard.insert((group.clone(), name.clone())),
                "{group} plays {name} twice"
            );
        }
    }

    #[test]
    fn the_judge_batch_names_each_take_by_its_group_mix_style_and_song() {
        // `ab_judge.py` groups a take by its name's first word, reads it
        // against its style's corpus, and pairs it by the whole name
        let mut named: Vec<[String; 3]> = (takes(&["--batch", "judge"]).iter())
            .map(|take| {
                let name = take.file_name(None);
                let [group, mix, style, song] = (name.strip_prefix("gen_"))
                    .and_then(|n| n.strip_suffix(".wav"))
                    .map(|n| n.splitn(4, '_').collect::<Vec<_>>())
                    .and_then(|parts| parts.try_into().ok())
                    .expect("gen_GROUP_MIX_STYLE_SONG.wav");
                assert_eq!(song, take.name(), "{name}");
                [group, mix, style].map(str::to_owned)
            })
            .collect();
        named.sort();
        named.dedup();
        let want = [
            ["hiphop", "busy", "hiphop"],
            ["hiphop", "empty", "hiphop"],
            ["hiphop", "moderate", "hiphop"],
            ["rain", "moderate", "hiphop"],
            ["sleep", "busy", "sleep"],
            ["sleep", "empty", "sleep"],
            ["sleep", "moderate", "sleep"],
            ["twilight", "quarter", "sleep"],
            ["twilight", "threequarters", "hiphop"],
        ];
        assert_eq!(named, want.map(|name| name.map(str::to_owned)));
    }

    #[test]
    fn a_solos_file_names_its_lane_in_place_of_its_mix() {
        let take = &takes(&["--start", "7"])[0];
        assert_eq!(take.file_name(None), "gen_hiphop_moderate_hiphop_007.wav");
        assert_eq!(
            take.file_name(Some(Lane::Pad)),
            "gen_hiphop_pad_hiphop_007.wav"
        );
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
        let dusk = takes(&[
            "--sweep", "dusk", "--seeds", "3", "--start", "2", "--songs", "4",
        ]);
        let played: Vec<_> = dusk
            .iter()
            .map(|take| (seed_of(take), take.songs))
            .collect();
        assert_eq!(played, [(2, 4), (3, 4), (4, 4)]);
    }

    #[test]
    fn a_written_styles_takes_are_its_songs_unless_the_flags_ask_for_runs() {
        let named = |flags: &[&str]| -> Vec<String> {
            takes(flags).iter().map(|t| t.name().to_owned()).collect()
        };
        let songs = library(&takes(&[])[0]).expect("hiphop's songs are written");
        assert_eq!(named(&[]), songs);
        assert_eq!(named(&["--songs", "1"]), songs);
        assert_eq!(named(&["--start", "3", "--seeds", "2"]), ["003", "004"]);
        assert_eq!(named(&["--songs", "2", "--seeds", "1"]), ["000"]);
        assert_eq!(named(&["--songs", "2"]).len() as u64, DEFAULT_SEEDS);
    }

    /// Every take each sweep renders.
    fn sweep_takes() -> Vec<(Sweep, Take)> {
        (Sweep::value_variants().iter())
            .flat_map(|&sweep| {
                let takes = takes(&["--sweep", &spelled(sweep)]);
                takes.into_iter().map(move |take| (sweep, take))
            })
            .collect()
    }

    /// Where in its bar a call falls moves nothing, since it latches at the
    /// bar line: a quarter of a bar earlier or later plays the same take.
    #[test]
    fn a_call_a_quarter_bar_either_way_plays_the_same_take() {
        let take = &takes(&["--sweep", "intensity"])[0];
        let timeline = take.timeline();
        let bars = audition::bar_frames(take.run(), 0, take.controls());
        let render = |p: &mut Performance, out: &mut [Frame]| p.render(out);
        let played = take.play(&timeline, render);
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
                take.play(&moved, render) == played,
                "a call moved {shift} quarter bar"
            );
        }
    }

    #[test]
    fn every_sweep_calls_in_the_middle_of_a_bar() {
        for (sweep, take) in sweep_takes() {
            let (name, timeline) = (take.name(), take.timeline());
            let mut song_start = 0;
            let mut calls = timeline.calls.iter().peekable();
            for (k, &(controls, len)) in timeline.songs.iter().enumerate() {
                let bars = audition::bar_frames(take.run(), k as u64, controls);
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
                        "{sweep:?} {name}: a call on bar {bar}'s line"
                    );
                    assert!(
                        (at - bars[bar]).abs_diff(end - at) <= 1,
                        "{sweep:?} {name}: a call off bar {bar}'s middle"
                    );
                    calls.next();
                }
                song_start += len;
            }
            assert_eq!(calls.next(), None, "{sweep:?} {name}: a call past the take");
        }
    }

    #[test]
    fn every_sweep_asks_for_the_controls_it_names() {
        let [(_, day), (_, night)] = STYLES;
        let [empty, _, busy] = TIER_INTENSITIES;
        for (sweep, take) in sweep_takes() {
            let (name, timeline) = (take.name(), take.timeline());
            let asked: Vec<Controls> = timeline.calls.iter().map(|&(_, c)| c).collect();
            match sweep {
                Sweep::Intensity => {
                    assert_eq!(
                        take.controls(),
                        Controls::default().with_daylight(day).with_intensity(empty)
                    );
                    let tiers: Vec<f32> = asked.iter().map(|c| c.intensity).collect();
                    assert_eq!(tiers, [busy, empty], "{name}");
                    assert!(asked.iter().all(|c| c.daylight == day), "{name}");
                }
                Sweep::Dusk => {
                    assert_eq!(take.controls().daylight, day);
                    let latched: Vec<f32> =
                        timeline.songs.iter().map(|&(c, _)| c.daylight).collect();
                    assert_eq!(
                        latched,
                        [day, night],
                        "{name}: a day song, then a night one"
                    );
                    let daylights: Vec<f32> = asked.iter().map(|c| c.daylight).collect();
                    assert!(
                        daylights.windows(2).all(|w| w[1] < w[0]),
                        "{name}: dusk turns back"
                    );
                    assert_eq!(daylights.last(), Some(&night), "{name}");
                }
                Sweep::Rain => {
                    assert_eq!(take.controls().rain, 0.0, "the rain sweep starts dry");
                    let rains: Vec<f32> = asked.iter().map(|c| c.rain).collect();
                    assert_eq!(rains, [1.0, 0.0], "{name}");
                    assert!(
                        asked.iter().all(|c| c.with_rain(0.0) == take.controls()),
                        "{name}: rain moved another control"
                    );
                }
                Sweep::Twilight => {
                    assert!(asked.is_empty(), "twilight holds its daylight");
                    let daylight = take.controls().daylight;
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
        let takes = takes(&["--sweep", "twilight", "--seeds", "1"]);
        let styles = takes.iter().map(|take| take.score().style_name());
        let [(hiphop, _), (sleep, _)] = STYLES;
        assert_eq!(styles.collect::<Vec<_>>(), [sleep, hiphop]);
    }

    #[test]
    fn songs_plays_that_many_songs_of_the_run() {
        let take = &takes(&["--songs", "3", "--start", "1"])[0];
        let c = take.controls();
        let lens: Vec<usize> = (take.timeline().songs.iter())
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
