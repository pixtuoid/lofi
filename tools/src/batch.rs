//! What `lofi_audition` selects and plays, and the style flag `lofi_desk` reads
//! too: a batch's flags, and the list of takes they name, each a song written
//! for a style or the first songs of a seed's run, heard in one of pixtuoid's
//! office tiers or under a sweep; and the take of a song in a file.

use std::f64::consts::PI;
use std::sync::Arc;

use anyhow::{anyhow, ensure};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, ValueEnum};
use pixtuoid_lofi::audition::{
    self, HIPHOP, Lane, Queue, Run, Score, Stems, Style, TIER_INTENSITIES, WrittenSong,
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
    /// What `study/score.sh`'s scorecard reads: each song written for a style,
    /// in the rooms where every lane plays.
    Card,
}

/// A sweep `--sweep` asks for: the controls its takes start under, and the
/// calls it makes after, each heard when [`Performance::set_controls`]
/// latches it. A call sits in the middle of a bar: a latch falls at a bar
/// line, which a call on it lands on either side of by the latch's timing.
#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
enum Sweep {
    /// Asks for Empty, Busy over the take's middle half, then Empty again,
    /// in the hiphop style.
    Intensity,
    /// Asks for night as a day song plays, so a sleep song follows it.
    Dusk,
    /// Asks for rain over the take's middle half, dry around it, in the hiphop
    /// style and a moderate room.
    Rain,
}

/// The songs the dusk sweep spans: the day song and the sleep song after it,
/// since a song's style latches at its first bar.
const DUSK_SONGS: u64 = 2;

/// The style a sweep of the room or of the rain holds still.
const SWEPT_STYLE: &Style = &HIPHOP;

impl Sweep {
    /// The style it asks for, or `None` where it leaves it to the time of day.
    fn style(self) -> Option<&'static Style> {
        match self {
            Sweep::Intensity | Sweep::Rain => Some(SWEPT_STYLE),
            Sweep::Dusk => None,
        }
    }

    /// The controls its takes begin under, named for what the sweep holds still
    /// in them.
    fn start(self) -> (String, Controls) {
        let (held, tier) = match self {
            Sweep::Intensity => (SWEPT_STYLE.name().to_owned(), Tier::Empty),
            Sweep::Dusk | Sweep::Rain => (spelled(Tier::Moderate), Tier::Moderate),
        };
        (held, asking(self.style(), tier))
    }

    /// The songs a take spans unless `--songs` says.
    fn songs(self) -> u64 {
        match self {
            Sweep::Dusk => DUSK_SONGS,
            Sweep::Intensity | Sweep::Rain => 1,
        }
    }

    /// What the sweep asks for in the middle of bar `bar` of a take `bars`
    /// long, `now` being what it asked for last.
    fn call(self, bar: usize, bars: usize, now: Controls) -> Option<Controls> {
        match self {
            Sweep::Intensity => middle_half(bar, bars).map(|on| {
                let tier = if on { Tier::Busy } else { Tier::Empty };
                now.with_intensity(tier.intensity())
            }),
            Sweep::Rain => middle_half(bar, bars).map(|on| now.with_rain(f32::from(u8::from(on)))),
            Sweep::Dusk => (bar == 0).then(|| now.with_daylight(0.0)),
        }
    }
}

/// The controls that ask for `style`, or where `None` leave it to the time of
/// day, at `tier`'s intensity.
fn asking(style: Option<&'static Style>, tier: Tier) -> Controls {
    let day = Controls::default();
    let controls = style.map_or(day, |style| audition::in_style(day, style));
    controls.with_intensity(tier.intensity())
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

/// The rooms where every lane plays, as every lane does in the tracks' stems.
const WORKING_ROOMS: [Tier; 2] = [Tier::Moderate, Tier::Busy];

/// The one of `rooms` a batch plays the written song `name` in, by the sum of
/// its letters: a song's room is its name's alone, so a song that joins the
/// library or leaves it moves no other's and the judge still pairs them.
fn room_of<const N: usize>(name: &str, rooms: [Tier; N]) -> Tier {
    rooms[name.bytes().map(usize::from).sum::<usize>() % N]
}

/// The sweeps the judge batch plays, each a group of its own: those only a
/// listener can judge, which no closed-form test pins.
const JUDGE_SWEEPS: [Sweep; 1] = [Sweep::Rain];

/// How many frames a take fades in and out over, under a raised cosine: cut
/// from a run that plays on, it ends mid-waveform, and a click there could
/// tell a blind A/B's sides apart. The length is opinion.
const EDGE_FADE: usize = SAMPLE_RATE as usize / 100;

/// `value` as its flag spells it, which its takes' names carry too.
///
/// # Panics
///
/// If the variant is one its flag leaves out, which none here is.
fn spelled(value: impl ValueEnum) -> String {
    let named = value.to_possible_value().expect("a flag takes the variant");
    named.get_name().to_owned()
}

/// A flag's parser of a name into the one of `all` that has it.
///
/// # Panics
///
/// Never, as the parser it maps refuses any other name first.
pub fn by_name<T: Clone + Send + Sync + 'static>(
    all: impl IntoIterator<Item = (&'static str, T)>,
) -> impl TypedValueParser<Value = T> {
    let all = Vec::from_iter(all);
    PossibleValuesParser::new(all.iter().map(|&(name, _)| name)).map(move |said| {
        let mut all = all.iter();
        let (_, it) =
            (all.find(|&&(name, _)| name == said)).expect("the parser takes only the names");
        it.clone()
    })
}

/// A flag's parser of a style's name.
pub fn style() -> impl TypedValueParser<Value = &'static Style> {
    by_name(Style::ALL.iter().map(|&style| (style.name(), style)))
}

/// The flags that name a run's takes, heard at `--tier` or under a `--sweep`:
/// each song written for a `--style`, or `--seeds` seeds from `--start`, each
/// `--songs` songs from its run's first; or the `--batch` named.
#[derive(Args, Clone, Copy, Debug)]
pub struct Batch {
    #[arg(long, value_parser = style(), help = format!("The style each take plays [default: {}, or in a seed's run every style that plays by day, as in a player]", DEFAULT_STYLE.name()))]
    style: Option<&'static Style>,
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..), help = format!("How many seeds' runs to play, in place of each song written for the style [default with --start, --sweep dusk, or more than one song a take: {DEFAULT_SEEDS}]"))]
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

/// The style whose written songs play when `--style` names none.
const DEFAULT_STYLE: &Style = &HIPHOP;

/// A run's seeds when `--seeds` names none (opinion).
const DEFAULT_SEEDS: u64 = 12;

impl Batch {
    /// The takes the flags name.
    pub fn takes(&self) -> Vec<Take> {
        match (self.named, self.sweep) {
            (Some(Named::Judge), _) => judge_takes(),
            (Some(Named::Card), _) => card_takes(),
            (None, Some(sweep)) => self.over(Setting::Swept(sweep)),
            (None, None) => {
                let default = (!self.seeded()).then_some(DEFAULT_STYLE);
                let (style, tier) = (self.style.or(default), self.tier);
                self.over(Setting::Room { style, tier })
            }
        }
    }

    /// Whether `--seeds`, `--start` or `--songs` asks for seeds' runs: a written
    /// song's take lasts one song, so more than one does.
    fn seeded(&self) -> bool {
        self.seeds.is_some() || self.start.is_some() || self.songs.is_some_and(|songs| songs > 1)
    }

    /// The takes the flags name under `setting`.
    fn over(&self, setting: Setting) -> Vec<Take> {
        if !self.seeded()
            && let Some(written) = setting.written()
        {
            return written;
        }
        let songs = self.songs.unwrap_or(setting.songs());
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
            style: Some(song.style()),
            tier: self.tier,
        };
        let run = Run::Written(Arc::new(song), 0);
        Ok(Take {
            songs: self.songs.unwrap_or(setting.songs()),
            ..Take::of_song(name, run, setting)
        })
    }
}

/// The takes the judge scores: each style's in the office's rooms, then each of
/// its sweeps'.
fn judge_takes() -> Vec<Take> {
    let rooms = [Tier::Empty, Tier::Moderate, Tier::Busy];
    let in_rooms = (Style::ALL.iter()).flat_map(|style| library_takes(style, rooms));
    let sweeps = JUDGE_SWEEPS.into_iter().map(Setting::Swept);
    (in_rooms.chain(sweeps.flat_map(|sweep| sweep.written().unwrap_or_default()))).collect()
}

/// Each song written for `style`, in the one of `rooms` its name picks.
fn library_takes<const N: usize>(style: &'static Style, rooms: [Tier; N]) -> Vec<Take> {
    let take = |(name, run)| {
        let tier = room_of(name, rooms);
        let setting = Setting::Room {
            style: Some(style),
            tier,
        };
        Take::of_song(name, run, setting)
    };
    (audition::written_songs(style).into_iter())
        .map(take)
        .collect()
}

/// The takes the scorecard reads: each song written for a style, in the working
/// room its name picks.
fn card_takes() -> Vec<Take> {
    (Style::ALL.iter())
        .flat_map(|style| library_takes(style, WORKING_ROOMS))
        .collect()
}

/// What a take is heard under.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Setting {
    /// A style, or where `None` the time of day's, in one of the office's rooms.
    Room {
        style: Option<&'static Style>,
        tier: Tier,
    },
    Swept(Sweep),
}

impl Setting {
    /// What a take starts under: its sweep's start, or else what its room asks
    /// for.
    fn controls(self) -> Controls {
        match self {
            Self::Room { style, tier } => asking(style, tier),
            Self::Swept(sweep) => sweep.start().1,
        }
    }

    /// The songs a take plays unless `--songs` says.
    fn songs(self) -> u64 {
        match self {
            Self::Room { .. } => 1,
            Self::Swept(sweep) => sweep.songs(),
        }
    }

    /// The style it asks for, or `None` where it leaves it to the time of day.
    fn style(self) -> Option<&'static Style> {
        match self {
            Self::Room { style, .. } => style,
            Self::Swept(sweep) => sweep.style(),
        }
    }

    /// A take of each song written for the style it asks for, or `None` where it
    /// asks for none.
    fn written(self) -> Option<Vec<Take>> {
        let songs = audition::written_songs(self.style()?).into_iter();
        let takes = songs.map(|(name, run)| Take::of_song(name, run, self));
        Some(takes.collect())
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

    /// The songs it plays the first of.
    pub fn queue(&self) -> Queue {
        self.run.clone().into()
    }

    /// What tells it from the rest of its group: its run's seed, or its song's
    /// name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its first name: its sweep's, or else its style's, or `day` where it
    /// leaves that to the time of day.
    fn group_name(&self) -> String {
        match self.setting {
            Setting::Room { style, .. } => style.map_or("day", Style::name).to_owned(),
            Setting::Swept(sweep) => spelled(sweep),
        }
    }

    /// Its second name: what its sweep holds still, or else its tier.
    fn mix_name(&self) -> String {
        match self.setting {
            Setting::Room { tier, .. } => spelled(tier),
            Setting::Swept(sweep) => sweep.start().0,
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
            self.score().style().name(),
            self.name
        )
    }

    /// What it starts under.
    fn controls(&self) -> Controls {
        self.setting.controls()
    }

    /// Its first song's score.
    pub fn score(&self) -> Score {
        self.queue().next(self.controls()).score()
    }

    /// What it plays: each song under the controls asked for last before its
    /// first bar, and each call at its bar's middle frame.
    pub fn timeline(&self) -> Timeline {
        let mut asked = self.controls();
        let mut timeline = Timeline::default();
        let mut song_start = 0;
        // each song's bars, known before a call is made: only a sweep that asks for
        // a style reads the take's bar count, so every song keeps the first's
        // style, and a form keeps its bars with its edges dropped
        let mut queue = self.queue();
        let take_bars = (0..self.songs)
            .map(|_| queue.next(asked).form().bars())
            .sum();
        let mut bar = 0;
        let mut queue = self.queue();
        for _ in 0..self.songs {
            let song = queue.next(asked);
            let (bars, len) = (song.bar_frames(), song.frames());
            timeline.songs.push((asked, len));
            for (j, &onset) in bars.iter().enumerate() {
                let end = bars.get(j + 1).copied().unwrap_or(len);
                let call = match self.setting {
                    Setting::Room { .. } => None,
                    Setting::Swept(sweep) => sweep.call(bar, take_bars, asked),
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

    /// The take's stems, each call made at its frame.
    pub fn stems(&self) -> Stems {
        let mut stems = Stems::default();
        self.play(|performance, out| stems.render(performance, out));
        stems
    }

    /// Its [`timeline`](Self::timeline) as a `Performance` of its run plays it,
    /// each stretch between its calls played by `render`.
    fn play(&self, mut render: impl FnMut(&mut Performance, &mut [Frame])) -> Vec<Frame> {
        let timeline = self.timeline();
        let mut frames = vec![Frame::default(); timeline.songs.iter().map(|&(_, len)| len).sum()];
        let mut performance = audition::performance(self.queue(), self.controls());
        let mut done = 0;
        for (at, controls) in timeline.calls {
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
        faded(self.play(|performance, out| performance.render(out)))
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

/// `take` faded in from silence and out to it over [`EDGE_FADE`].
fn faded(mut take: Vec<Frame>) -> Vec<Frame> {
    let last = take.len() - 1;
    for i in 0..EDGE_FADE {
        let w = (0.5 * (1.0 - (PI * i as f64 / EDGE_FADE as f64).cos())) as f32;
        for at in [i, last - i] {
            take[at] = take[at].map(|v| v * w);
        }
    }
    take
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use clap::Parser;
    use pixtuoid_lofi::audition::SLEEP;

    use super::*;

    /// The fewest untied pairs that can fail a group when a change moves one
    /// group of the judge's batch, two, and so on, which split its alpha:
    /// `verdict.py`'s `min_untied`, which `test_verdict.py` holds these to.
    const JUDGE_MIN_UNTIED: [usize; 6] = [5, 6, 6, 7, 7, 7];

    #[derive(Debug, Parser)]
    struct Line {
        #[command(flatten)]
        batch: Batch,
    }

    /// The batch `flags` select.
    fn read(flags: &[&str]) -> Result<Batch, clap::Error> {
        Line::try_parse_from([&["batch"], flags].concat()).map(|line| line.batch)
    }

    /// The takes `flags` select.
    fn takes(flags: &[&str]) -> Vec<Take> {
        read(flags).expect("the flags parse").takes()
    }

    /// The names of the songs written for `style`.
    fn library(style: &'static Style) -> Vec<&'static str> {
        (audition::written_songs(style).into_iter())
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn a_written_song_is_a_take_named_for_it() {
        const SONG: &str = include_str!("../testdata/two-bars.txt");
        let batch = read(&["--tier", "busy", "--songs", "2"]).expect("flags parse");
        let take = batch.written("a-song-2", SONG).expect("a song");
        assert_eq!(take.file_name(None), "gen_hiphop_busy_hiphop_a-song-2.wav");
        assert_eq!(take.score().bpm(), 80.0);
        // two bars of four beats at 80, twice
        let frames = 2.0 * 8.0 * 60.0 / 80.0 * SAMPLE_RATE as f32;
        assert!((take.faded().len() as f32 - frames).abs() <= 2.0);

        for name in ["7", "7-up", "Song", "a song", "a_song", ""] {
            assert!(batch.written(name, SONG).is_err(), "{name:?} names a take");
        }
        let faulty = batch.written("a-song", &SONG.replace("tempo 80", "tempo 0"));
        let said = faulty.expect_err("a tempo of 0").to_string();
        assert_eq!(said, "a-song:\nline 4: not over 0: 0");

        // named for its own style, which `--style` doesn't pick
        let asleep = (SONG.replace("style hiphop", "style sleep"))
            .replace("lead kalimba", "lead vibe")
            .replace("comp guitar", "comp ep");
        let take = batch.written("a-song", &asleep).expect("a song");
        assert_eq!(take.file_name(None), "gen_sleep_busy_sleep_a-song.wav");
    }

    /// The judge batch's takes, each style's in its rooms alone.
    fn judged_in_rooms() -> impl Iterator<Item = (&'static Style, Tier, Take)> {
        let takes = takes(&["--batch", "judge"]).into_iter();
        takes.filter_map(|take| match take.setting {
            Setting::Room { style, tier } => Some((style?, tier, take)),
            Setting::Swept(_) => None,
        })
    }

    /// The judge batch's takes under each of its sweeps.
    fn judged_in_sweeps() -> Vec<Vec<Take>> {
        let swept: Vec<Take> = (takes(&["--batch", "judge"]).into_iter())
            .filter(|take| matches!(take.setting, Setting::Swept(_)))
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
            let (mut queue, mut counts) = (take.queue(), Vec::new());
            for &(controls, len) in &timeline.songs {
                let grid = queue.next(controls).bar_frames();
                counts.push(grid.len());
                bars.extend(grid.iter().map(|&at| start + at));
                start += len;
            }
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
        for &style in Style::ALL {
            let name = style.name();
            // its songs come from their files, and a seed's from what the take asks
            let written = takes(&["--style", name]);
            let seeded = takes(&["--style", name, "--seeds", "1"]);
            for take in written.iter().chain(&seeded) {
                assert_eq!(take.score().style(), style, "{}", take.name());
            }
        }
        assert!(read(&["--style", "day"]).is_err());
    }

    /// Each style's group plays all its songs, and only the working rooms play the
    /// drums. A change to one instrument splits the alpha over the groups that
    /// play it; one to the drums, over them all.
    #[test]
    fn the_judge_batch_gives_every_instrument_its_floor() {
        /// Each style's instruments that fewer of its songs play: whether a
        /// change to one of them alone is better rests on the owner's ear.
        const FEW_SONGS: [(&str, &str); 2] = [("hiphop", "nylon"), ("sleep", "nylon")];
        /// The instrument a score plays a part on, and each it can be.
        type Part = (fn(&Score) -> &'static str, fn(&Score) -> Vec<&'static str>);
        let parts: [Part; 2] = [
            (Score::lead_instrument_name, Score::playable_leads),
            (Score::comp_instrument_name, Score::playable_comps),
        ];
        let (mut groups, mut playing) = (BTreeSet::new(), BTreeSet::new());
        for take in takes(&["--batch", "judge"]) {
            let (group, score) = (take.group_name(), take.score());
            let second_comp = score.second_comp_instrument_name();
            let played =
                (parts.iter().map(|(instrument, _)| instrument(&score))).chain(second_comp);
            playing.extend(played.map(|on| (on, group.clone())));
            groups.insert(group);
        }
        let floor = |on: &str| {
            let playing_it = playing.iter().filter(|(played, _)| *played == on).count();
            // one no song plays yet is short of any floor, so it is named
            JUDGE_MIN_UNTIED[playing_it.saturating_sub(1)]
        };
        let short = |takes: &[Take], (instrument, playable): Part| -> Vec<&'static str> {
            let played: Vec<&str> = takes.iter().map(|take| instrument(&take.score())).collect();
            (playable(&takes[0].score()).into_iter())
                .filter(|on| played.iter().filter(|&play| play == on).count() < floor(on))
                .collect()
        };
        let mut few: Vec<(&str, &str)> = Vec::new();
        for &style in Style::ALL {
            let name = style.name();
            let (tiers, takes): (Vec<Tier>, Vec<Take>) = judged_in_rooms()
                .filter(|&(of, ..)| of == style)
                .map(|(_, tier, take)| (tier, take))
                .unzip();
            let heard = |tier| tiers.iter().filter(|&&of| of == tier).count();
            let working: usize = WORKING_ROOMS.map(heard).iter().sum();
            assert!(
                working >= JUDGE_MIN_UNTIED[groups.len() - 1],
                "{name}'s drums"
            );
            for &tier in Tier::value_variants() {
                assert_ne!(heard(tier), 0, "{name} never plays the {tier:?} room");
            }
            let played: Vec<&str> = takes.iter().map(Take::name).collect();
            assert_eq!(played, library(style));
            for part in parts {
                few.extend(short(&takes, part).into_iter().map(|on| (name, on)));
            }
        }
        assert_eq!(
            few, FEW_SONGS,
            "if you meant that, list what few songs play"
        );
        for takes in judged_in_sweeps() {
            // the whole library again, whose floors its style's group holds
            let played: Vec<&str> = takes.iter().map(Take::name).collect();
            assert_eq!(played, library(takes[0].score().style()));
        }
    }

    #[test]
    fn the_card_batch_plays_each_song_once_in_a_working_room() {
        let card = takes(&["--batch", "card"]);
        for &style in Style::ALL {
            let name = style.name();
            let played: Vec<&Take> = (card.iter())
                .filter(|take| take.score().style() == style)
                .collect();
            let names: Vec<&str> = played.iter().map(|take| take.name()).collect();
            assert_eq!(names, library(style), "{name}'s songs");
            let works = |take: &&Take| matches!(take.setting, Setting::Room { tier, .. } if WORKING_ROOMS.contains(&tier));
            assert!(played.iter().all(works), "{name} plays an empty room");
        }
    }

    /// The sign test's pairs must be independent
    /// (https://en.wikipedia.org/wiki/Sign_test), and one song's takes at two
    /// tiers move together.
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
            ["bossa", "busy", "bossa"],
            ["bossa", "empty", "bossa"],
            ["bossa", "moderate", "bossa"],
            ["hiphop", "busy", "hiphop"],
            ["hiphop", "empty", "hiphop"],
            ["hiphop", "moderate", "hiphop"],
            ["house", "busy", "house"],
            ["house", "empty", "house"],
            ["house", "moderate", "house"],
            ["jazzlofi", "busy", "jazzlofi"],
            ["jazzlofi", "empty", "jazzlofi"],
            ["jazzlofi", "moderate", "jazzlofi"],
            ["rain", "moderate", "hiphop"],
            ["sleep", "busy", "sleep"],
            ["sleep", "empty", "sleep"],
            ["sleep", "moderate", "sleep"],
        ];
        assert_eq!(named, want.map(|name| name.map(str::to_owned)));
    }

    #[test]
    fn a_solos_file_names_its_lane_in_place_of_its_mix() {
        let take = &takes(&["--start", "7"])[0];
        let style = take.score().style().name();
        let solo = take.file_name(Some(Lane::Pad));
        assert_eq!(
            take.file_name(None),
            format!("gen_day_moderate_{style}_007.wav")
        );
        assert_eq!(solo, format!("gen_day_pad_{style}_007.wav"));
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
                assert!(read(&order).is_err(), "{order:?} parsed");
            }
        }
        let dusk = takes(&[
            "--sweep", "dusk", "--seeds", "3", "--start", "2", "--songs", "4",
        ]);
        let played: Vec<_> = dusk.iter().map(|take| (take.name(), take.songs)).collect();
        assert_eq!(played, [("002", 4), ("003", 4), ("004", 4)]);
    }

    #[test]
    fn a_styles_takes_are_its_songs_unless_the_flags_ask_for_runs() {
        let named = |flags: &[&str]| -> Vec<String> {
            takes(flags).iter().map(|t| t.name().to_owned()).collect()
        };
        let songs = library(&HIPHOP);
        assert_eq!(named(&[]), songs);
        assert_eq!(named(&["--songs", "1"]), songs);
        assert_eq!(named(&["--start", "3", "--seeds", "2"]), ["003", "004"]);
        assert_eq!(named(&["--songs", "2", "--seeds", "1"]), ["000"]);
        let runs = named(&["--songs", "2"]);
        assert_eq!(runs.len() as u64, DEFAULT_SEEDS);
        // a sweep that asks for no style has no songs to play in their place
        assert_eq!(named(&["--sweep", "dusk", "--songs", "1"]), runs);
    }

    #[test]
    fn a_take_fades_in_from_silence_and_out_to_it() {
        let take = faded(vec![[1.0; 2]; 3 * EDGE_FADE]);
        for (i, want) in [(0, 0.0), (EDGE_FADE / 2, 0.5), (EDGE_FADE, 1.0)] {
            for at in [i, take.len() - 1 - i] {
                // half of an odd length falls a little short of halfway
                assert!((take[at][0] - want).abs() < 0.01, "{at}: {:?}", take[at]);
            }
        }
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

    #[test]
    fn every_sweep_calls_in_the_middle_of_a_bar() {
        for (sweep, take) in sweep_takes() {
            let (name, timeline) = (take.name(), take.timeline());
            let mut song_start = 0;
            let mut calls = timeline.calls.iter().peekable();
            let mut queue = take.queue();
            for &(controls, len) in &timeline.songs {
                let bars = queue.next(controls).bar_frames();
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
        let [empty, _, busy] = TIER_INTENSITIES;
        for (sweep, take) in sweep_takes() {
            let (name, timeline) = (take.name(), take.timeline());
            let asked: Vec<Controls> = timeline.calls.iter().map(|&(_, c)| c).collect();
            match sweep {
                Sweep::Intensity => {
                    let hiphop = audition::in_style(Controls::default(), &HIPHOP);
                    assert_eq!(take.controls(), hiphop.with_intensity(empty));
                    let tiers = [busy, empty].map(|tier| hiphop.with_intensity(tier));
                    assert_eq!(asked, tiers, "{name}");
                }
                Sweep::Dusk => {
                    let mut queue = take.queue();
                    let played = (timeline.songs.iter())
                        .map(|&(c, _)| queue.next(c).score().style() == &SLEEP);
                    assert_eq!(Vec::from_iter(played), [false, true], "{name}");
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
            }
        }
    }

    #[test]
    fn songs_plays_that_many_songs_of_the_run() {
        let take = &takes(&["--songs", "3", "--start", "1"])[0];
        let c = take.controls();
        let lens: Vec<usize> = (take.timeline().songs.iter())
            .map(|&(_, len)| len)
            .collect();
        let mut queue = Queue::from(1);
        assert_eq!(lens, [c; 3].map(|c| queue.next(c).frames()));
        for flag in ["--songs", "--seeds"] {
            assert!(read(&[flag, "0"]).is_err(), "{flag} 0 parsed");
        }
    }

    #[test]
    fn every_sweeps_take_ends_with_its_last_song() {
        for &sweep in Sweep::value_variants() {
            let takes = takes(&["--sweep", &spelled(sweep), "--seeds", "16"]);
            // the shortest take, since a render costs its frames
            let take = (takes.iter())
                .min_by_key(|take| {
                    let songs = take.timeline().songs;
                    songs.into_iter().map(|(_, len)| len).sum::<usize>()
                })
                .expect("takes to pick from");
            assert!(
                ends_with_its_last_song(take),
                "{sweep:?}'s take doesn't end as its last song plays alone"
            );
        }
    }

    /// Whether `take`, faded and not yet levelled, ends as its last song plays
    /// alone, past the first phrase the song before rings into and short of the
    /// fades: a song left out, one of the last song's calls, or song lengths the
    /// timeline got wrong, would end it otherwise.
    fn ends_with_its_last_song(take: &Take) -> bool {
        let (mut queue, faded, timeline) = (take.queue(), take.faded(), take.timeline());
        let (&(controls, _), before) = timeline.songs.split_last().expect("a take plays a song");
        let mut starts = 0;
        for &(controls, len) in before {
            queue.next(controls);
            starts += len;
        }
        let calls: Vec<(usize, Controls)> = (timeline.calls.iter())
            .filter(|&&(at, _)| at >= starts)
            .map(|&(at, controls)| (at - starts, controls))
            .collect();
        let alone = audition::song(queue.clone(), controls, &calls);
        let from = if before.is_empty() {
            EDGE_FADE
        } else {
            let last = queue.next(controls).score();
            audition::samples_at(last.phrase_secs(), SAMPLE_RATE)
        };
        let own = from..alone.len() - EDGE_FADE;
        faded.len() == starts + alone.len() && faded[starts..][own.clone()] == alone[own]
    }
}
