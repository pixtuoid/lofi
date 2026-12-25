//! A run's songs, one after another: each note struck into its lane's ring
//! as the render reaches its onset, and each song played through chains of
//! its own, which ring on past its last bar until they rest.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use super::lanes::{Automation, Chain, Duck, Sweep};
use super::master::{lane_gain, resting_gain};
use super::plate::{self, Plate};
use super::rain::{self, RAIN_RAMP_BARS};
use super::ramp::{Ramp, Shape};
use super::shifter::Shifter;
use super::widener::Widener;
use super::{BLOCK, LANES};
use crate::Controls;
use crate::compose::{
    ANTICIPATION_S, Chair, Composer, Edge, Form, Lane, Layer, Score, arrange, compose, kicks, song,
};
use crate::dsp::{NoiseStream, SAMPLE_RATE, splitmix_draw};
use crate::songs::{SONGS, SongFile, written_in};
use crate::style::{HIPHOP, SLEEP, Songs, Style};
use crate::synth::{Part, WowFlutter, bar_onset, crackle_pop, part, samples_at};

/// How long, in beats, a lane's level takes to reach the one a latch asks
/// for: no longer than a beat, which gated lanes fade over at most. Opinion.
const LEVEL_RAMP_BEATS: f32 = 1.0;

/// How long, in bars, a lane's colour takes to grade to the daylight a latch
/// asks for. Opinion.
const GRADE_RAMP_BARS: f32 = 1.0;

/// Song `k`'s seed, which composes or strikes its score and seeds its noise: any song is
/// reached without composing the ones before it.
pub(crate) fn song_seed(seed: u64, k: u64) -> u64 {
    splitmix_draw(seed, k + 1)
}

/// `songs` as `seed` shuffles them: sorted by a random number each
/// (<https://en.wikipedia.org/wiki/Fisher%E2%80%93Yates_shuffle#Sorting>), drawn
/// from the seed and the song's name alone, so a song that joins the list, of any
/// style, swaps no two others.
fn shuffled(seed: u64, songs: &[SongFile]) -> Vec<&SongFile> {
    let drawn = |song: &&SongFile| {
        (song.name.bytes()).fold(seed, |drawn, letter| {
            splitmix_draw(drawn, u64::from(letter))
        })
    };
    let mut songs: Vec<&SongFile> = songs.iter().collect();
    songs.sort_by_cached_key(drawn);
    songs
}

/// The song `file` holds.
fn read_listed(file: &SongFile) -> Arc<song::WrittenSong> {
    let song = song::WrittenSong::read(file.text);
    Arc::new(song.expect("a test reads every song listed"))
}

/// Every song written for the style `controls` play, by name, each as a run of
/// it alone, or `None` in a style whose songs are composed.
pub fn written_songs(controls: Controls) -> Option<Vec<(&'static str, Run)>> {
    let style = song_style(controls);
    let run = |file: &'static SongFile| (file.name, Run::Written(read_listed(file), 0));
    match style.songs {
        Songs::Written { .. } => Some(written_in(style).into_iter().map(run).collect()),
        Songs::Composed(_) => None,
    }
}

/// Where a performance's songs come from.
#[derive(Clone, Debug)]
pub enum Run {
    /// Those a seed picks from its style's library, or composes.
    Seed(u64),
    /// One written song, over and over, struck each time as the seed draws.
    Written(Arc<song::WrittenSong>, u64),
}

impl From<u64> for Run {
    fn from(seed: u64) -> Self {
        Self::Seed(seed)
    }
}

impl Run {
    /// Song `k`'s seed.
    fn song_seed(&self, k: u64) -> u64 {
        match *self {
            Self::Seed(seed) | Self::Written(_, seed) => song_seed(seed, k),
        }
    }
}

/// The songs of a run, each picked as it starts: which one it is hangs on the
/// style played then, and on the songs played before it.
#[derive(Clone, Debug)]
pub struct Queue {
    run: Run,
    /// How many songs it has given.
    given: u64,
    /// Every song listed, the one heard longest ago first, so a style comes back
    /// to its songs where it left them, whatever played in between. They keep the
    /// seed's order from one round to the next: a new one could open on the song
    /// the last one closed on.
    songs: Vec<&'static SongFile>,
}

impl From<Run> for Queue {
    fn from(run: Run) -> Self {
        let songs = match run {
            Run::Seed(seed) => shuffled(seed, SONGS),
            Run::Written(..) => Vec::new(),
        };
        Self {
            run,
            given: 0,
            songs,
        }
    }
}

impl From<u64> for Queue {
    fn from(seed: u64) -> Self {
        Run::from(seed).into()
    }
}

impl Queue {
    /// The next song, whose first bar latches `controls`.
    pub fn next(&mut self, controls: Controls) -> Pick {
        let seed = self.run.song_seed(self.given);
        self.given += 1;
        let style = song_style(controls);
        let (name, source) = match (&self.run, &style.songs) {
            (Run::Written(song, _), _) => (None, Source::Written(Arc::clone(song))),
            (Run::Seed(_), Songs::Written { .. }) => {
                let file = self.longest_unheard(style);
                (Some(file.name), Source::Written(read_listed(file)))
            }
            (Run::Seed(_), Songs::Composed(composer)) => (None, Source::Composed(style, composer)),
        };
        Pick {
            name,
            source,
            seed,
            controls,
        }
    }

    /// The song written in `style` that was heard longest ago, which now is the
    /// last heard.
    fn longest_unheard(&mut self, style: &'static Style) -> &'static SongFile {
        let at = (self.songs.iter()).position(|song| song.style() == Some(style));
        let song = (self.songs).remove(at.expect("a test finds each written style a song"));
        self.songs.push(song);
        song
    }
}

/// A song a [`Queue`] gives, yet to be struck or composed.
#[derive(Debug)]
pub struct Pick {
    name: Option<&'static str>,
    source: Source,
    /// The song's own seed.
    seed: u64,
    /// What its first bar latches.
    controls: Controls,
}

impl Pick {
    /// The listed song's name, or `None` for one a seed composes or a run was
    /// handed.
    pub fn name(&self) -> Option<&'static str> {
        self.name
    }

    /// The score it plays.
    pub fn score(&self) -> Score {
        self.source.score(self.seed)
    }

    /// The form it plays: the one it draws in its style or is written in, or with
    /// no beat at its first bar's intensity that form's `beatless` one.
    pub fn form(&self) -> Form {
        let form = self.source.form(self.seed);
        let sound = &self.source.style().sound;
        if lane_gain(sound, Lane::Drums, self.controls.intensity) > 0.0 {
            form
        } else {
            form.beatless()
        }
    }

    fn window(&self) -> Window {
        Window::new(&self.score(), &self.form(), SAMPLE_RATE)
    }

    /// The frame each of its bars starts on, at [`SAMPLE_RATE`]: its own bar grid.
    pub fn bar_frames(&self) -> Vec<usize> {
        self.window().bars
    }

    /// How many frames it lasts at [`SAMPLE_RATE`]: where the next song's first
    /// bar falls.
    pub fn frames(&self) -> usize {
        self.window().len
    }
}

/// What a song's notes and form are taken from.
#[derive(Debug)]
enum Source {
    Written(Arc<song::WrittenSong>),
    Composed(&'static Style, &'static Composer),
}

impl Source {
    /// The score as the song seeded `seed` strikes or composes it.
    fn score(&self, seed: u64) -> Score {
        match self {
            Self::Written(song) => song.strike(seed),
            Self::Composed(style, composer) => compose(style, composer, seed),
        }
    }

    /// The style it is written or composed in.
    fn style(&self) -> &'static Style {
        match self {
            Self::Written(song) => song.style(),
            Self::Composed(style, _) => style,
        }
    }

    /// The form it is written in, or the song seeded `seed` draws in its style.
    fn form(&self, seed: u64) -> Form {
        match self {
            Self::Written(song) => song.form().clone(),
            Self::Composed(_, composer) => arrange(seed, &composer.song.form),
        }
    }
}

/// The style a seed's song plays under `controls`, which its first bar latches,
/// and a seed is drafted in.
pub(crate) fn song_style(controls: Controls) -> &'static Style {
    if controls.daylight < Controls::DUSK {
        &SLEEP
    } else {
        &HIPHOP
    }
}

/// Each bar's first frame in the song `score` plays as `form` at `sr`, and
/// the song's length.
#[cfg(test)]
pub(crate) fn bars_and_len(score: &Score, form: &Form, sr: u32) -> (Vec<usize>, usize) {
    let window = Window::new(score, form, sr);
    (window.bars, window.len)
}

/// A lane the plate hears, and the mid of its return to it at unity.
pub(crate) struct WetLane {
    pub(crate) lane: Lane,
    pub(crate) dry: Vec<f32>,
    pub(crate) returned: Vec<f32>,
}

/// Each lane `pick` sends the plate, over the song's first `frames` frames, and
/// its return: the song's own plate, dipping under its kicks as it does playing,
/// with the lane alone sending. The plate is linear, so the returns at their
/// sends sum to the song's. A return's side cancels on the fold the tools read.
pub(crate) fn wet_lanes(pick: &Pick, frames: usize) -> Vec<WetLane> {
    let mut song = Song::new(pick, SAMPLE_RATE);
    let mut lanes: Vec<(PlateReturn, WetLane)> = (Lane::ALL.into_iter())
        .filter(|&lane| plate::send(lane).is_some())
        .map(|lane| {
            let alone = Song::new(pick, SAMPLE_RATE).plate_return;
            let wet_lane = WetLane {
                lane,
                dry: Vec::with_capacity(frames),
                returned: Vec::with_capacity(frames),
            };
            (alone, wet_lane)
        })
        .collect();
    let (mut buses, mut scratch) = (Buses::new(), Scratch::new());
    let mut wet = [Vec::new(), Vec::new()];
    while song.played < frames {
        let (from, n) = (song.played, BLOCK.min(frames - song.played));
        buses.reset(n);
        song.play(&mut buses, &mut scratch, n);
        for (
            alone,
            WetLane {
                lane,
                dry,
                returned,
            },
        ) in &mut lanes
        {
            let sum = &buses.sums[*lane as usize];
            alone.process(sum, from, song.present[Lane::Drums as usize], &mut wet);
            dry.extend(sum.iter().map(|&x| x as f32));
            let [left, right] = &wet;
            returned.extend(left.iter().zip(right).map(|(l, r)| l.midpoint(*r) as f32));
        }
    }
    lanes.into_iter().map(|(_, wet_lane)| wet_lane).collect()
}

/// The stretch of its loop's endless tiling a song plays: from the bar its form
/// starts on, as many bars as its form has.
struct Window {
    /// Where the song starts in the tiling, and the tiling's loop length.
    start: usize,
    loop_len: usize,
    /// Each bar's first frame in the song, and the song's length.
    bars: Vec<usize>,
    len: usize,
    /// How far before its line a bar latches.
    anticipation: usize,
    /// The frames the form's intro, body and outro span, and its dip's bar.
    parts: [Range<usize>; 3],
    dip: Option<Range<usize>>,
}

impl Window {
    fn new(score: &Score, form: &Form, sr: u32) -> Self {
        let bar_s = score.bar_s();
        let loop_len = samples_at(score.loop_secs(), sr);
        let tile = |bar: usize| {
            let bar = form.starts_on() + bar;
            (bar / score.loop_bars) * loop_len + bar_onset(bar % score.loop_bars, bar_s, sr)
        };
        let start = tile(0);
        // a bar's line in the song, the end of the song past its last bar
        let at = |bar: usize| tile(bar) - start;
        let span = |bars: Range<usize>| at(bars.start)..at(bars.end);
        Self {
            start,
            loop_len,
            bars: (0..form.bars()).map(at).collect(),
            len: at(form.bars()),
            anticipation: samples_at(ANTICIPATION_S, sr),
            parts: form.parts().map(span),
            dip: form.dip().map(|bar| span(bar..bar + 1)),
        }
    }

    /// The frame bar `bar` starts on, or the song's end past its last bar.
    fn line(&self, bar: usize) -> usize {
        self.bars.get(bar).copied().unwrap_or(self.len)
    }

    /// The frame bar `bar` latches on.
    fn latch(&self, bar: usize) -> usize {
        self.latch_of(self.line(bar))
    }

    /// The frame a bar starting on `line` latches on: the line less the
    /// anticipation, from the song's first frame on.
    fn latch_of(&self, line: usize) -> usize {
        line.saturating_sub(self.anticipation)
    }

    /// Each of `onsets`, frames in the loop, in every loop the window spans:
    /// `(frame in the song, bar, index into onsets)` for each in the song. A
    /// note belongs to the bar whose latch frame is the last at or before it,
    /// as a latch hears it; one anticipating the song's first bar plays on its
    /// first frame, as `compose` clamps a downbeat hat to its loop's start.
    fn tile(&self, onsets: &[usize]) -> Vec<(usize, usize, usize)> {
        let laps = (self.start + self.len).div_ceil(self.loop_len);
        let mut tiled = Vec::new();
        for lap in 0..laps {
            for (i, &at) in onsets.iter().enumerate() {
                let Some(frame) = (lap * self.loop_len + at + self.anticipation)
                    .checked_sub(self.start)
                    .map(|late| late.saturating_sub(self.anticipation))
                else {
                    continue;
                };
                // the song's end line is the next song's first latch
                if frame >= self.latch(self.bars.len()) {
                    continue;
                }
                let bar = self
                    .bars
                    .partition_point(|&line| self.latch_of(line) <= frame)
                    - 1;
                tiled.push((frame, bar, i));
            }
        }
        tiled.sort_unstable();
        tiled
    }
}

/// A step's working buffers, sized to [`BLOCK`] once when the schedule is
/// made, as CLAP's `activate` is where "the plugin may allocate memory and
/// prepare everything needed for the process call"
/// (<https://github.com/free-audio/clap/blob/main/include/clap/plugin.h>):
/// songs play one step after another, so one serves them all.
pub(crate) struct Scratch {
    /// A lane's frames over a step, its gains, and its chain's own work.
    lane: Vec<f64>,
    gains: Vec<f64>,
    work: Vec<f64>,
    /// The music lanes' edge gain on each frame where an edge ramps.
    edged: Vec<f64>,
    /// The plate's send and its stereo return.
    send: Vec<f64>,
    wet: [Vec<f64>; 2],
    /// The widened lanes' sum, and the song's side before it turns.
    spread: Vec<f64>,
    unturned: Vec<f64>,
}

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

impl Scratch {
    pub(crate) fn new() -> Self {
        let block = || Vec::with_capacity(BLOCK);
        Self {
            lane: block(),
            gains: block(),
            work: block(),
            edged: block(),
            send: block(),
            wet: [block(), block()],
            spread: block(),
            unturned: block(),
        }
    }
}

/// What a step plays into, its frames long: each lane's sum, the plates'
/// mid and the songs' side, sized to [`BLOCK`] once as [`Scratch`] is.
struct Buses {
    sums: [Vec<f64>; LANES],
    plates: Vec<f64>,
    side: Vec<f64>,
}

impl Buses {
    fn new() -> Self {
        let block = || Vec::with_capacity(BLOCK);
        Self {
            sums: std::array::from_fn(|_| block()),
            plates: block(),
            side: block(),
        }
    }

    /// Every bus `n` frames of silence, for a step to play into.
    fn reset(&mut self, n: usize) {
        let mid_and_side = [&mut self.plates, &mut self.side];
        for bus in self.sums.iter_mut().chain(mid_and_side) {
            bus.clear();
            bus.resize(n, 0.0);
        }
    }
}

/// The songs of a run, played one after another.
pub(crate) struct Schedule {
    /// The songs yet to start.
    queue: Queue,
    sr: u32,
    /// The song playing; `None` before the first.
    song: Option<Song>,
    /// Songs past their last bar whose chains still sound.
    fading: Vec<Song>,
    /// What the step just played played into.
    buses: Buses,
    scratch: Scratch,
    /// The form every song plays instead of its own, for a test of a
    /// mechanism a form would mute.
    #[cfg(test)]
    form: Option<Form>,
}

impl Schedule {
    /// A schedule at `sr` of the songs `queue` gives.
    pub(crate) fn new(queue: impl Into<Queue>, sr: u32) -> Self {
        Self {
            queue: queue.into(),
            sr,
            song: None,
            fading: Vec::new(),
            buses: Buses::new(),
            scratch: Scratch::new(),
            #[cfg(test)]
            form: None,
        }
    }

    /// The schedule with every song playing `form` instead of its own.
    #[cfg(test)]
    pub(crate) fn with_form(mut self, form: Form) -> Self {
        self.form = Some(form);
        self
    }

    /// A schedule whose every song plays [`Form::plain`], for a test of a
    /// mechanism a form would mute.
    #[cfg(test)]
    pub(crate) fn plain(queue: impl Into<Queue>, sr: u32) -> Self {
        Self::new(queue, sr).with_form(Form::plain())
    }

    /// The next song, as it plays under `controls`, its first bar latching them.
    fn next_song(&mut self, controls: Controls) -> Song {
        let pick = self.queue.next(controls);
        let form = pick.form();
        #[cfg(test)]
        let form = self.form.clone().unwrap_or(form);
        Song::with_form(&pick, form, self.sr)
    }

    /// Frames left in the playing song: 0 when the next song's first bar is
    /// due.
    pub(crate) fn song_left(&self) -> usize {
        self.song
            .as_ref()
            .map_or(0, |song| song.window.len - song.played)
    }

    /// The score of the song playing.
    #[cfg(test)]
    pub(crate) fn playing(&self) -> Option<&Score> {
        self.song.as_ref().map(|song| &song.score)
    }

    /// Plays the next step under `controls`, the ones asked for last: the
    /// next song started if its first bar is due and the playing song's next
    /// bar latched if this is its latch frame, then at most `max` frames,
    /// [`BLOCK`] and the frames to the next latch, as CLAP's process loop
    /// handles "every events that happrens at the frame "i"" and then
    /// processes "every samples until the next event"
    /// (<https://github.com/free-audio/clap/blob/main/src/plugin-template.c>).
    /// Returns the frames it played, whose sums [`sums`](Self::sums),
    /// [`returned`](Self::returned) and [`side`](Self::side) read.
    pub(crate) fn step(&mut self, controls: Controls, max: usize) -> usize {
        self.start_if_due(controls);
        self.latch_due(controls);
        let n = max.min(BLOCK).min(self.until_latch());
        self.play(n);
        n
    }

    /// Starts the next song under `controls` if its first bar is due.
    pub(crate) fn start_if_due(&mut self, controls: Controls) {
        if self.song_left() == 0 {
            self.start_song(controls);
        }
    }

    /// Starts the next song, under `controls`, which its first bar latches.
    fn start_song(&mut self, controls: Controls) {
        let song = self.next_song(controls);
        self.start(song);
    }

    /// Starts the next song, under `controls`, with every lane at its
    /// gain in `levels` for good, and present where that gain sounds.
    #[cfg(test)]
    pub(crate) fn start_song_at(&mut self, controls: Controls, levels: [f64; LANES]) {
        let song = self.next_song(controls).at_levels(levels);
        self.start(song);
    }

    fn start(&mut self, song: Song) {
        let mut ended = self.song.replace(song);
        if let Some(ended) = &mut ended {
            ended.freeze();
        }
        self.fading.extend(ended);
    }

    /// Frames until the playing song's next latch frame or its end, whichever
    /// comes first: as far as one step may play.
    fn until_latch(&self) -> usize {
        self.song.as_ref().map_or(0, |song| {
            let next = song.next_latch().unwrap_or(song.window.len);
            next.min(song.window.len) - song.played
        })
    }

    /// Latches `controls` for the playing song's next bar if this is its latch
    /// frame.
    fn latch_due(&mut self, controls: Controls) {
        if let Some(song) = &mut self.song
            && song.next_latch() == Some(song.played)
        {
            song.latch(controls);
        }
    }

    /// Plays the next `n` frames, at most [`BLOCK`] and
    /// [`song_left`](Self::song_left), and returns each lane's sum over them,
    /// each song's at its level.
    pub(crate) fn play(&mut self, n: usize) -> &[Vec<f64>; LANES] {
        debug_assert!(n <= BLOCK && n <= self.song_left());
        self.buses.reset(n);
        for song in self.song.iter_mut().chain(&mut self.fading) {
            song.play(&mut self.buses, &mut self.scratch, n);
        }
        // a song at rest adds only zeros, so dropping it moves no frame
        self.fading.retain(|song| !song.at_rest());
        &self.buses.sums
    }

    /// Each lane's sum over the step [`play`](Self::play) played last.
    pub(crate) fn sums(&self) -> &[Vec<f64>; LANES] {
        &self.buses.sums
    }

    /// The plates' mid over the step [`play`](Self::play) played last,
    /// beside its lanes' sums; their side plays in [`side`](Self::side).
    pub(crate) fn returned(&self) -> &[f64] {
        &self.buses.plates
    }

    /// The songs' side over the step [`play`](Self::play) played last, which
    /// the mix adds to the left channel and takes from the right.
    pub(crate) fn side(&self) -> &[f64] {
        &self.buses.side
    }
}

/// One song, played from its first bar.
struct Song {
    score: Score,
    /// The stretch of the loop's tiling the song plays.
    window: Window,
    sr: u32,
    /// Frames played so far.
    played: usize,
    /// Each lane's notes.
    cues: [Cues; LANES],
    /// Each lane's notes summed from the next frame on.
    rings: [Ring; LANES],
    chains: [Chain; LANES],
    crackle: Crackle,
    /// How many bars have latched.
    latched: usize,
    /// How long a level ramps and a colour grades, in frames.
    level_ramp: usize,
    grade_ramp: usize,
    /// Whether each lane plays the notes struck in the latched bar.
    present: [bool; LANES],
    /// Each lane's gain into the mix, whose ramps all end within the song,
    /// so its tails ring on at the level it ended on.
    levels: [Ramp; LANES],
    /// The daylight, the rain, the sweep and the tape's wow and flutter the
    /// chains play under, and how long rain takes to arrive, in frames.
    automation: Automation,
    rain_ramp: usize,
    plate_return: PlateReturn,
    /// The song's widener, which rings out with its tails.
    widener: Widener,
    /// The song's side's shifter, which rings out with its tails.
    shifter: Shifter,
    /// The music lanes' level through the intro's edge and the outro's, each
    /// held at 1 where its edge is plain.
    edges: [Ramp; 2],
}

/// The music lanes' gain through `edges` on frame `n`.
fn edge_at(edges: &[Ramp; 2], n: usize) -> f64 {
    edges[0].at(n) * edges[1].at(n)
}

/// A song's plate, which rings out with its tails, and its return's
/// sidechain, as its lanes'.
struct PlateReturn {
    plate: Plate,
    duck: Duck,
}

impl PlateReturn {
    /// The return to `sent`, the song's frames from `from` on, into `wet`,
    /// dipping under each kick it reaches, sounded where `drums_present`.
    fn process(&mut self, sent: &[f64], from: usize, drums_present: bool, wet: &mut [Vec<f64>; 2]) {
        self.plate.process(sent, wet);
        let end = from + sent.len();
        // the return dips with its lanes, or its tail fills the dip back in
        self.duck.reach(end, drums_present);
        for (i, n) in (from..end).enumerate() {
            let gain = self.duck.gain(n);
            wet[0][i] *= gain;
            wet[1][i] *= gain;
        }
    }
}

/// Whether a form's edges move `lane`: the lanes it arranges do, and the
/// crackle plays through.
fn fades(lane: Lane) -> bool {
    Layer::of(lane).is_some()
}

/// The level of `form`'s music lanes through its edges in `window`: a fade
/// rises from silence across the intro, or falls to it across the outro,
/// linear in level as the playlists' are (LOFI-BIBLE R11).
fn edges(form: &Form, window: &Window) -> [Ramp; 2] {
    let [intro, _, outro] = window.parts.clone();
    let mut entry = Ramp::held(1.0, Shape::Linear);
    if form.intro_edge() == Some(Edge::Fade) {
        entry = Ramp::held(0.0, Shape::Linear);
        entry.toward(intro.start, 1.0, intro.len());
    }
    let mut exit = Ramp::held(1.0, Shape::Linear);
    if form.outro_edge() == Some(Edge::Fade) {
        exit.toward(outro.start, 0.0, outro.len());
    }
    [entry, exit]
}

/// `form`'s low-pass automation in `window`, if it has one: a filtered intro
/// opening to the body's first line, a dip shutting over `ramp` frames from
/// its bar's line and opening over as many from the next, and a filtered
/// outro shutting to the song's end.
fn sweep(form: &Form, window: &Window, ramp: usize) -> Option<Sweep> {
    let [intro, _, outro] = window.parts.clone();
    let mut points = Vec::new();
    if form.intro_edge() == Some(Edge::Filter) {
        points.extend([(intro.start, 0.0), (intro.end, 1.0)]);
    }
    if let Some(Range {
        start: line,
        end: next,
    }) = window.dip.clone()
    {
        points.extend([
            (line, 1.0),
            (line + ramp, 0.0),
            (next, 0.0),
            (next + ramp, 1.0),
        ]);
    }
    if form.outro_edge() == Some(Edge::Filter) {
        points.extend([(outro.start, 1.0), (outro.end, 0.0)]);
    }
    (!points.is_empty()).then(|| Sweep::new(points))
}

impl Song {
    /// `pick` at `sr`.
    fn new(pick: &Pick, sr: u32) -> Self {
        Self::with_form(pick, pick.form(), sr)
    }

    /// [`new`](Self::new) with the song playing `form` instead of its own.
    fn with_form(pick: &Pick, form: Form, sr: u32) -> Self {
        Self::of(pick.score(), form, pick.seed, pick.controls, sr)
    }

    /// `score` played as `form` at `sr`, as the song seeded `seed`, which
    /// seeds its noise, its first bar latching `controls`.
    fn of(score: Score, form: Form, seed: u64, controls: Controls, sr: u32) -> Self {
        let window = Window::new(&score, &form, sr);
        let mut noise = NoiseStream::new(seed);
        let cues = Lane::ALL.map(|lane| Cues::new(&score, &form, lane, &window, noise.fork(), sr));
        // forked after every lane's, so it moves none of their draws
        let crackle = Crackle::new(noise.fork(), sr);
        // the lanes duck under each kick the form strikes, since the duck is
        // the groove's
        let onsets: Vec<usize> = (kicks(&score.drums).into_iter())
            .map(|at| samples_at(at, sr))
            .collect();
        let kicks: Vec<usize> = (window.tile(&onsets).into_iter())
            .filter(|&(_, bar, _)| form.plays(bar).strikes(Lane::Drums))
            .map(|(at, ..)| at)
            .collect();
        let level_ramp = samples_at(LEVEL_RAMP_BEATS * score.beat_s(), sr);
        // the tape's wow draws after the cues and the crackle, so it moves none
        // of their draws
        let automation = Automation::new(
            controls,
            sweep(&form, &window, level_ramp),
            WowFlutter::new(&mut noise),
        );
        let chains = Lane::ALL.map(|lane| Chain::new(&score, lane, &kicks, &automation, sr));
        let present =
            Lane::ALL.map(|lane| lane_gain(&score.style.sound, lane, controls.intensity) > 0.0);
        let levels = Lane::ALL.map(|lane| {
            let resting = resting_gain(&score.style.sound, lane, controls.intensity);
            Ramp::held(f64::from(resting), Shape::Db)
        });
        Self {
            edges: edges(&form, &window),
            latched: 1,
            level_ramp,
            grade_ramp: samples_at(GRADE_RAMP_BARS * score.bar_s(), sr),
            automation,
            rain_ramp: samples_at(RAIN_RAMP_BARS * score.bar_s(), sr),
            widener: Widener::new(sr),
            shifter: Shifter::new(sr),
            plate_return: PlateReturn {
                plate: Plate::new(sr),
                duck: Duck::new(&kicks, sr),
            },
            score,
            window,
            sr,
            played: 0,
            cues,
            rings: Default::default(),
            chains,
            crackle,
            present,
            levels,
        }
    }

    /// The song with every lane at its gain in `levels` for good, and present
    /// where that gain sounds.
    #[cfg(test)]
    fn at_levels(mut self, levels: [f64; LANES]) -> Self {
        self.present = levels.map(|level| level > 0.0);
        self.levels = levels.map(|level| Ramp::held(level, Shape::Db));
        self.latched = self.window.bars.len();
        self
    }

    /// The frame the next bar latches on. The first bar latched when the song
    /// started.
    fn next_latch(&self) -> Option<usize> {
        (self.latched < self.window.bars.len()).then(|| self.window.latch(self.latched))
    }

    /// Latches `controls` for the next bar, on its latch frame: each lane
    /// present where its gain is above 0 and ramping to it, or else holding
    /// its level, and each chain grading to the daylight.
    fn latch(&mut self, controls: Controls) {
        let at = self.played;
        for ((lane, present), level) in Lane::ALL
            .iter()
            .zip(&mut self.present)
            .zip(&mut self.levels)
        {
            let gain = f64::from(lane_gain(
                &self.score.style.sound,
                *lane,
                controls.intensity,
            ));
            *present = gain > 0.0;
            if *present {
                level.toward(at, gain, self.level_ramp);
            } else {
                level.hold(at);
            }
        }
        (self.automation).latch(at, controls, self.grade_ramp, self.rain_ramp);
        self.latched += 1;
    }

    /// Holds every ramp where it is, at the song's end: a fading song's tails
    /// latch nothing, and rain's ramp can outlast the last bar.
    fn freeze(&mut self) {
        let at = self.played;
        for level in &mut self.levels {
            level.hold(at);
        }
        self.automation.freeze(at);
    }

    /// The music lanes' edge gain over the `n` frames from `from`: held, or
    /// each frame's in `edged`, computed once for every music lane.
    fn edge_over(&self, from: usize, n: usize, edged: &mut Vec<f64>) -> Option<f64> {
        let (edges, end) = (self.edges, from + n);
        let flat = (edges.iter())
            .all(|edge| edge.flat_over(from, end))
            .then(|| edge_at(&edges, from));
        edged.clear();
        if flat.is_none() {
            edged.extend((from..end).map(|at| edge_at(&edges, at)));
        }
        flat
    }

    /// Lane `i`'s gain into the mix on each of `out`'s frames from `from`:
    /// its intensity's level, rain's on it and, on a music lane, the edges'
    /// ([`edge_over`](Self::edge_over)'s `edge` or `edged` over the same
    /// frames), multiplied in that order, once where all three hold.
    fn gain_over(
        &self,
        i: usize,
        from: usize,
        (edge, edged): (Option<f64>, &[f64]),
        out: &mut [f64],
    ) {
        let lane = Lane::ALL[i];
        let (level, rain) = (&self.levels[i], self.automation.rain());
        let wet = (rain.end() <= from).then(|| rain::level(lane, rain.to()));
        let edge = if fades(lane) { edge } else { Some(1.0) };
        match (level.end() <= from, wet, edge) {
            (true, Some(wet), Some(edge)) => out.fill(level.to() * wet * edge),
            _ => {
                for (k, (gain, at)) in out.iter_mut().zip(from..).enumerate() {
                    let wet = wet.unwrap_or_else(|| rain::level(lane, rain.at(at)));
                    let edge = edge.unwrap_or_else(|| edged[k]);
                    *gain = level.at(at) * wet * edge;
                }
            }
        }
    }

    /// Lane `i`'s gain into the mix on frame `n`, as [`play`](Self::play)
    /// takes it: one frame's edge is [`edge_over`](Self::edge_over)'s,
    /// held or not.
    #[cfg(test)]
    fn gain(&self, i: usize, n: usize) -> f64 {
        let mut gain = [0.0];
        self.gain_over(i, n, (Some(edge_at(&self.edges, n)), &[]), &mut gain);
        gain[0]
    }

    /// Strikes each note whose onset falls in the next `n` frames, then adds
    /// those frames of each lane, through its chain and at its gain, into
    /// `sums`, its plate's mid into `plates` and its side, the widened lanes'
    /// and the plate's, turned, into `side`, working in `scratch`.
    fn play(&mut self, buses: &mut Buses, scratch: &mut Scratch, n: usize) {
        let Buses { sums, plates, side } = buses;
        let Scratch {
            lane: buf,
            gains,
            work,
            edged,
            send: sent,
            wet,
            spread,
            unturned,
        } = scratch;
        let end = self.played + n;
        for sum in [&mut *sent, &mut *spread, &mut *unturned] {
            sum.clear();
            sum.resize(n, 0.0);
        }
        let rain = *self.automation.rain();
        let hit = |at: usize| rain::hit(rain.at(at));
        let unity = |_: usize| 1.0;
        let edge = self.edge_over(self.played, n, edged);
        for (i, lane) in Lane::ALL.into_iter().enumerate() {
            let parts = Chair::ALL.map(|chair| part(&self.score, lane, chair));
            let voice: &dyn Fn(usize) -> f32 = match parts[Chair::First as usize] {
                Part::Hits { .. } => &hit,
                _ => &unity,
            };
            let (ring, present) = (&mut self.rings[i], self.present[i]);
            let cues = &mut self.cues[i];
            cues.strike(
                &parts,
                self.played,
                end,
                ring,
                present.then_some(voice),
                self.sr,
            );
            if let Part::Crackle { pop_peak_db } = parts[Chair::First as usize] {
                (self.crackle).strike(
                    pop_peak_db,
                    self.played,
                    end.min(self.window.len),
                    ring,
                    present,
                    self.sr,
                );
            }
            buf.resize(n, 0.0);
            ring.take(buf);
            let drums_present = self.present[Lane::Drums as usize];
            (self.chains[i]).process(buf, self.played, &self.automation, drums_present, work);
            // the lane at its gain, once: what both its sum and its send hear
            gains.resize(n, 0.0);
            self.gain_over(i, self.played, (edge, edged), gains);
            for (x, gain) in buf.iter_mut().zip(gains.iter()) {
                *x *= gain;
            }
            for (s, x) in sums[i].iter_mut().zip(buf.iter()) {
                *s += x;
            }
            if let Some(send) = plate::send(lane) {
                for (s, x) in sent.iter_mut().zip(buf.iter()) {
                    *s += send * x;
                }
            }
            self.widener.spread(lane, buf, spread);
        }
        // the side dips with its lanes: its widener rings far shorter than
        // the duck's release, so unlike the plate's tail it fills no dip in
        self.widener.process(spread, unturned);
        self.plate_return
            .process(sent, self.played, self.present[Lane::Drums as usize], wet);
        let [left, right] = &*wet;
        let mid_and_side = plates.iter_mut().zip(unturned.iter_mut());
        for ((mid, s), (l, r)) in mid_and_side.zip(left.iter().zip(right)) {
            *mid += l.midpoint(*r);
            *s += (l - r) / 2.0;
        }
        self.shifter.process(unturned);
        for (s, x) in side.iter_mut().zip(unturned.iter()) {
            *s += x;
        }
        self.played = end;
    }

    /// Whether the song has played out: past its last bar, every tail taken
    /// and every chain, its plate, its widener and its shifter at rest, so
    /// all it can add is silence.
    fn at_rest(&self) -> bool {
        self.played >= self.window.len
            && self.rings.iter().all(|ring| ring.0.is_empty())
            && self.chains.iter().all(Chain::at_rest)
            && self.plate_return.plate.at_rest()
            && self.widener.at_rest()
            && self.shifter.at_rest()
    }
}

/// One note of a lane's song.
#[derive(Clone, Copy)]
struct Cue {
    /// Its onset in the song.
    at: usize,
    /// The chair its bar is in, whose part holds it.
    chair: Chair,
    /// Its index into that part's events.
    event: usize,
    /// Whether the form strikes its lane in its bar: it is muted where not.
    sounds: bool,
}

/// A lane's notes over one song, in the order they sound: the order its
/// noise is drawn in, whatever the chunking.
struct Cues {
    /// Each bar's notes, from the part of the chair its bar is in, by onset.
    order: Vec<Cue>,
    /// Notes struck so far.
    struck: usize,
    /// The lane's draws of the song's noise.
    noise: NoiseStream,
}

impl Cues {
    fn new(
        score: &Score,
        form: &Form,
        lane: Lane,
        window: &Window,
        noise: NoiseStream,
        sr: u32,
    ) -> Self {
        let mut order: Vec<Cue> = (Chair::ALL.into_iter())
            .flat_map(|chair| {
                let tiled = window.tile(&part(score, lane, chair).onsets(sr));
                (tiled.into_iter()).filter_map(move |(at, bar, event)| {
                    let plays = form.plays(bar);
                    (plays.chair() == chair).then(|| Cue {
                        at,
                        chair,
                        event,
                        sounds: plays.strikes(lane),
                    })
                })
            })
            .collect();
        // a bar's notes are one chair's, so no two chairs' share an onset
        order.sort_by_key(|cue| (cue.at, cue.event));
        Self {
            order,
            struck: 0,
            noise,
        }
    }

    /// Strikes into `ring`, which starts at frame `from`, each note whose
    /// onset is before `to`, as `parts` plays it in its chair, at the gain
    /// `voice` gives its onset, or silent if there is no `voice` or the note
    /// is muted: the lane is absent. A silent hit still draws its noise, so no
    /// later hit's draws move; no other note draws any, so it needs no
    /// synthesis.
    fn strike(
        &mut self,
        parts: &[Part<'_>; Chair::ALL.len()],
        from: usize,
        to: usize,
        ring: &mut Ring,
        voice: Option<&dyn Fn(usize) -> f32>,
        sr: u32,
    ) {
        while let Some(&Cue {
            at,
            chair,
            event,
            sounds,
        }) = self.order.get(self.struck)
            && at < to
        {
            let voice = voice.filter(|_| sounds);
            let part = &parts[chair as usize];
            if voice.is_some() || matches!(part, Part::Hits { .. }) {
                let (snippet, gain) = part.note(event, &mut self.noise, sr);
                if let Some(voice) = voice {
                    ring.add(at - from, &snippet, gain * voice(at));
                }
            }
            self.struck += 1;
        }
    }
}

/// How often the vinyl's crackle pops a second, on average, as the ticks in the
/// hiphop references' bare openings do (LOFI-BIBLE.md §3, Texture).
const CRACKLE_POPS_PER_SEC: f32 = 4.6;

/// The texture's vinyl crackle over one song: pops at Poisson times, drawn
/// from a stream of their own, so when a step strikes a pop moves no other
/// draw.
struct Crackle {
    rng: NoiseStream,
    /// The next pop's onset in the song.
    next: usize,
}

impl Crackle {
    fn new(mut rng: NoiseStream, sr: u32) -> Self {
        let next = Self::gap(&mut rng, sr);
        Self { rng, next }
    }

    /// Frames to the next pop: exponential, the distribution of "the distance
    /// between events in a Poisson point process", drawn by its quantile
    /// function −ln(1 − p)/λ (<https://en.wikipedia.org/wiki/Exponential_distribution>).
    fn gap(rng: &mut NoiseStream, sr: u32) -> usize {
        let secs = -f64::from(1.0 - rng.unit()).ln() / f64::from(CRACKLE_POPS_PER_SEC);
        (secs * f64::from(sr)) as usize
    }

    /// Strikes into `ring`, which starts at frame `from`, each pop before
    /// `to`, its peak drawn about `pop_peak_db`, silent unless its lane is
    /// `present`, which draws the same.
    fn strike(
        &mut self,
        pop_peak_db: f64,
        from: usize,
        to: usize,
        ring: &mut Ring,
        present: bool,
        sr: u32,
    ) {
        while self.next < to {
            let pop = crackle_pop(&mut self.rng, pop_peak_db, sr);
            if present {
                ring.add(self.next - from, &pop, 1.0);
            }
            self.next += Self::gap(&mut self.rng, sr);
        }
    }
}

/// One lane's notes summed from the next frame to play on.
#[derive(Default)]
struct Ring(VecDeque<f32>);

impl Ring {
    /// Mixes `snippet` in at `gain`, `offset` frames on.
    fn add(&mut self, offset: usize, snippet: &[f32], gain: f32) {
        let end = offset + snippet.len();
        if self.0.len() < end {
            self.0.resize(end, 0.0);
        }
        for (slot, &s) in self.0.range_mut(offset..end).zip(snippet) {
            *slot += s * gain;
        }
    }

    /// Moves the next `out.len()` frames into `out`: silence past the last
    /// tail.
    fn take(&mut self, out: &mut [f64]) {
        let n = out.len().min(self.0.len());
        for (o, s) in out.iter_mut().zip(self.0.drain(..n)) {
            *o = f64::from(s);
        }
        out[n..].fill(0.0);
    }
}

/// Every lane at full level.
#[cfg(test)]
pub(crate) const UNITY: [f64; LANES] = [1.0; LANES];

/// The controls a `style` song is chosen under, at the end of the daylight its
/// songs start in.
#[cfg(test)]
pub(crate) fn controls_of(style: &Style) -> Controls {
    let (_, daylight) = (crate::audition::STYLES.into_iter())
        .find(|&(name, _)| name == style.name)
        .expect("a daylight plays every style");
    Controls::default().with_daylight(daylight)
}

/// The first song `queue` gives under `controls`.
#[cfg(test)]
pub(crate) fn first(queue: impl Into<Queue>, controls: Controls) -> Pick {
    queue.into().next(controls)
}

/// The next songs `queue` gives, each started under its own of `asked`.
#[cfg(test)]
pub(crate) fn picks<const N: usize>(queue: impl Into<Queue>, asked: [Controls; N]) -> [Pick; N] {
    let mut queue = queue.into();
    asked.map(|c| queue.next(c))
}

/// `song`'s lanes from its first frame to `to`, each at its own level.
#[cfg(test)]
fn play_to(song: &mut Song, to: usize) -> [Vec<f64>; LANES] {
    let (mut lanes, mut buses, mut buf): ([Vec<f64>; LANES], _, _) =
        (Default::default(), Buses::new(), Scratch::new());
    while song.played < to {
        let n = BLOCK.min(to - song.played);
        buses.reset(n);
        song.play(&mut buses, &mut buf, n);
        for (lane, sum) in lanes.iter_mut().zip(&buses.sums) {
            lane.extend_from_slice(sum);
        }
    }
    lanes
}

/// `score`'s `lane` over its first `frames`, as a song plays it alone: from
/// rest at full level through a plain form, no kick ducking it.
#[cfg(test)]
pub(crate) fn lane_alone(score: &Score, lane: Lane, frames: usize) -> Vec<f32> {
    let controls = controls_of(score.style);
    let levels = Lane::ALL.map(|its| f64::from(u8::from(its == lane)));
    let mut song =
        Song::of(score.clone(), Form::plain(), 0, controls, SAMPLE_RATE).at_levels(levels);
    let stem = &play_to(&mut song, frames)[lane as usize];
    stem.iter().map(|&x| x as f32).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::compose::song::tests::{song, test_score};
    use crate::compose::{Instrument, PHRASE_BARS, assert_golden, spans_a_form};
    use crate::stream::lanes::SIDECHAIN_ATTACK_S;
    use crate::stream::lanes::{COEFF_BLOCK, FILTERED_HZ};
    use crate::stream::master::TIER_INTENSITIES;
    use crate::synth::AUDIBLE_STEP_DB;

    /// The first song `queue` gives under `c` at `sr`, playing [`Form::plain`].
    fn plain_song(queue: impl Into<Queue>, c: Controls, sr: u32) -> Song {
        Song::with_form(&first(queue, c), Form::plain(), sr)
    }

    /// `lane`'s gain in a song that starts under `controls`.
    fn gain_under(lane: Lane, controls: Controls) -> f32 {
        lane_gain(&song_style(controls).sound, lane, controls.intensity)
    }

    /// The frame each bar of [`plain_song`] starts on at [`SAMPLE_RATE`].
    fn plain_bars(queue: impl Into<Queue>, c: Controls) -> Vec<usize> {
        plain_song(queue, c, SAMPLE_RATE).window.bars
    }

    /// A phrase of the playing song at `sr`, in frames.
    fn phrase_len(run: &Schedule, sr: u32) -> usize {
        samples_at(run.playing().expect("a song plays").phrase_secs(), sr)
    }

    /// The lanes' sum on frame `k` of `sums`, each at its plate send, summed in
    /// `Lane::ALL` order, as a song sums them.
    fn sent(sums: &[Vec<f64>; LANES], k: usize) -> f64 {
        (Lane::ALL.iter().zip(sums))
            .filter_map(|(&lane, sum)| plate::send(lane).map(|g| g * sum[k]))
            .fold(0.0, |s, x| s + x)
    }

    /// The widened lanes' sum over a block of `sums`, as `widener` spreads
    /// each.
    fn widened(widener: &mut Widener, sums: &[Vec<f64>; LANES]) -> Vec<f64> {
        let mut spread = vec![0.0; sums[0].len()];
        for (lane, sum) in Lane::ALL.into_iter().zip(sums) {
            widener.spread(lane, sum, &mut spread);
        }
        spread
    }

    #[test]
    fn a_song_that_starts_with_no_beat_plays_its_body_whole_and_moves_no_edge() {
        let empty = Controls::default().with_intensity(TIER_INTENSITIES[0]);
        assert_eq!(gain_under(Lane::Drums, empty), 0.0);
        let (mut intro_edges, mut outro_edges, mut dips, mut thinned) = (0, 0, 0, 0);
        let by_day_and_night = |seed| [1.0, 0.0].map(|daylight| (seed, daylight));
        for (seed, daylight) in (0..512).flat_map(by_day_and_night) {
            let [drawn, beatless] =
                [Controls::default(), empty].map(|c| first(seed, c.with_daylight(daylight)).form());
            let at = |what: &str| format!("seed {seed}: {what}: {drawn} / {beatless}");
            intro_edges += usize::from(drawn.intro_edge().is_some());
            outro_edges += usize::from(drawn.outro_edge().is_some());
            dips += usize::from(drawn.dip().is_some());
            let [_, body, outro] = drawn.parts();
            assert_eq!(beatless.parts(), drawn.parts(), "{}", at("parts"));
            assert_eq!(
                (beatless.intro_edge(), beatless.outro_edge(), beatless.dip()),
                (None, None, None),
                "{}",
                at("an edge")
            );
            thinned += usize::from(body.clone().any(|bar| !drawn.plays(bar).whole()));
            for bar in body {
                let (drawn, beatless) = (drawn.plays(bar), beatless.plays(bar));
                assert!(beatless.whole(), "{}", at("the body"));
                assert_eq!(
                    beatless.chair(),
                    drawn.chair(),
                    "{}",
                    at("the comp's chair")
                );
            }
            for bar in outro {
                assert_eq!(beatless.plays(bar), drawn.plays(bar), "{}", at("the outro"));
            }
        }
        // the seeds draw every edge and a thinned body, so each clear is proven
        assert!(
            [intro_edges, outro_edges, dips, thinned]
                .iter()
                .all(|&n| n > 0),
            "{intro_edges} edged intros, {outro_edges} edged outros, {dips} dips, {thinned} thinned bodies"
        );
    }

    #[test]
    fn the_crackle_is_the_one_lane_no_layer_tape_or_widener_plays() {
        // the form's layers, the voices' parts, the chains and the widener
        // each name the crackle, and a sweep or an edge handed to it would be
        // lost
        for daylight in [0.0, 1.0] {
            let c = Controls::default().with_daylight(daylight);
            let song = Song::new(&first(1, c), SAMPLE_RATE);
            for (lane, chain) in Lane::ALL.iter().zip(&song.chains) {
                let crackle =
                    matches!(part(&song.score, *lane, Chair::First), Part::Crackle { .. });
                assert_eq!(fades(*lane), !crackle, "{lane:?} at daylight {daylight}");
                let chain = matches!(chain, Chain::Crackle { .. });
                assert_eq!(chain, crackle, "{lane:?}'s chain");
                let mut spread = [0.0];
                Widener::new(SAMPLE_RATE).spread(*lane, &[1.0], &mut spread);
                assert_eq!(spread == [0.0], crackle, "{lane:?}'s side");
            }
        }
    }

    /// A song's score and its form come from one style, sleep's below dusk and
    /// hiphop's from it.
    #[test]
    fn a_song_is_of_the_night_below_dusk_and_of_the_day_from_it() {
        let seed = 1;
        let at = |daylight| Controls::default().with_daylight(daylight);
        let (day, night) = (at(Controls::DUSK), at(Controls::DUSK.next_down()));
        for (controls, style) in [(day, &HIPHOP), (night, &SLEEP)] {
            assert_eq!(first(seed, controls).score().style, style);
        }
        let chances = SLEEP.song_chances().expect("a seed draws sleep's songs");
        let composed = arrange(song_seed(seed, 0), &chances.form);
        assert_eq!(first(seed, night).form(), composed);
        let written = first(seed, day);
        assert_eq!(
            written.form().bars(),
            written.score().loop_bars,
            "a written song's form is its own"
        );
    }

    /// Songs for a shuffle, which reads no more of one than its name: all of it,
    /// as only names that share their letters show.
    const FIVE: [SongFile; 5] = {
        const fn song(name: &'static str) -> SongFile {
            SongFile { name, text: "" }
        }
        [song("aa"), song("ab"), song("ba"), song("bb"), song("abc")]
    };

    /// The names of `songs` as `seed` shuffles them.
    fn names(seed: u64, songs: &[SongFile]) -> Vec<&'static str> {
        (shuffled(seed, songs).into_iter())
            .map(|song| song.name)
            .collect()
    }

    /// A style's songs come round in one order, each heard once before any comes
    /// back, and seeds part in that order. Songs of another style between them move
    /// none: the office plays one style by day and another by night.
    #[test]
    fn a_style_comes_back_to_its_songs_where_it_left_them() {
        const DAY_SONGS: usize = 10;
        const NIGHT_SONGS: usize = 12;
        let day = Controls::default();
        let night = day.with_daylight(0.0);
        let n = written_in(&HIPHOP).len();
        let heard = |seed: u64, night_songs: usize| -> Vec<&str> {
            let mut queue = Queue::from(seed);
            let mut heard = Vec::new();
            while heard.len() < 3 * n {
                if heard.len().is_multiple_of(DAY_SONGS) {
                    for _ in 0..night_songs {
                        assert_eq!(queue.next(night).name(), None, "sleep's is composed");
                    }
                }
                heard.push(queue.next(day).name().expect("hiphop's is listed"));
            }
            heard
        };
        for seed in 0..64 {
            let songs = heard(seed, NIGHT_SONGS);
            let round: BTreeSet<&str> = songs[..n].iter().copied().collect();
            assert_eq!(round.len(), n, "seed {seed} repeats a song: {songs:?}");
            for later in songs.chunks(n) {
                assert_eq!(later, &songs[..n], "seed {seed}'s next round");
            }
            assert_eq!(songs, heard(seed, 0), "seed {seed} without its nights");
        }
        assert_ne!(heard(0, 0), heard(1, 0));
    }

    /// Songs join the list release after release, of one style or another.
    #[test]
    fn a_song_that_joins_the_list_swaps_no_two_others() {
        for seed in 0..64 {
            for joins in FIVE {
                let mut with = names(seed, &FIVE);
                with.retain(|&name| name != joins.name);
                let mut rest = Vec::from(FIVE);
                rest.retain(|song| song.name != joins.name);
                assert_eq!(with, names(seed, &rest), "seed {seed}, {joins:?} joins");
            }
        }
    }

    #[test]
    fn a_seed_shuffles_a_library_as_it_did() {
        let orders = [0, 1].map(|seed| names(seed, &FIVE).join(" "));
        assert_eq!(orders, ["ba abc ab aa bb", "bb abc ba ab aa"]);
    }

    /// Each place of the order holds each song as often as any other: a listener
    /// who starts a run hears any song of the library first.
    #[test]
    fn an_order_favours_no_song() {
        const SEEDS: u64 = 4000;
        const N: usize = FIVE.len();
        let mut counts = [[0u32; N]; N];
        for seed in 0..SEEDS {
            let order = names(seed, &FIVE);
            for (song, counts) in FIVE.iter().zip(&mut counts) {
                let place = order.iter().position(|&name| name == song.name);
                counts[place.expect("a shuffle loses no song")] += 1;
            }
        }
        let (mean, p) = (SEEDS as f64 / N as f64, 1.0 / N as f64);
        // five standard deviations of a fair draw's count (opinion)
        let most = 5.0 * (mean * (1.0 - p)).sqrt();
        let off = |&count: &u32| (f64::from(count) - mean).abs() > most;
        assert!(!counts.iter().flatten().any(off), "{counts:?}");
    }

    /// [`SONG`] over and over.
    fn written(seed: u64) -> Run {
        written_with(&[], seed)
    }

    /// The song [`song`] reads, over and over.
    fn written_with(changes: &[(&str, &str)], seed: u64) -> Run {
        Run::Written(Arc::new(song(changes)), seed)
    }

    #[test]
    fn a_written_song_returns_the_same_song_struck_afresh() {
        let c = Controls::default();
        let [first, again] = picks(written(5), [c; 2]).map(|pick| pick.score());
        assert_ne!(first.sparkle, again.sparkle);
        let midis = |score: &Score| -> Vec<u8> { score.sparkle.iter().map(|n| n.midi).collect() };
        assert_eq!(midis(&first), midis(&again));
        let bars = first.loop_bars as f32;
        assert_eq!(
            super::first(written(5), c).frames(),
            samples_at(bars * first.bar_s(), SAMPLE_RATE)
        );
    }

    /// The daylight grades its tone alone.
    #[test]
    fn a_written_song_plays_the_style_it_was_read_in_by_night_too() {
        let night = Controls::default().with_daylight(Controls::DUSK.next_down());
        assert_eq!(first(written(5), night).score().style, &HIPHOP);
    }

    #[test]
    fn a_written_song_with_no_beat_moves_no_edge() {
        let form = |tier| {
            let c = Controls::default().with_intensity(TIER_INTENSITIES[tier]);
            first(written(5), c).form()
        };
        let (empty, busy) = (form(0), form(2));
        assert!(busy.edged() && !empty.edged());
        assert_eq!(empty.parts(), busy.parts());
    }

    #[test]
    fn each_song_of_a_run_is_composed_anew() {
        let night = Controls::default().with_daylight(0.0);
        let [scores, others] = [1, 2].map(|seed| -> Vec<Score> {
            let mut queue = Queue::from(seed);
            (0..8).map(|_| queue.next(night).score()).collect()
        });
        for (k, (a, other)) in scores.iter().zip(&others).enumerate() {
            assert!(!scores[k + 1..].contains(a), "song {k} recurs");
            assert!(a != other, "seeds 1 and 2 share song {k}");
        }
    }

    /// Each lane of `run` from frame 0 to `to`, starting under `start` and each of
    /// `calls` made once its frame has played, latched as a `Performance` latches
    /// them; and the schedule it played.
    fn latched(
        run: impl Into<Queue>,
        start: Controls,
        calls: &[(usize, Controls)],
        to: usize,
    ) -> (Schedule, [Vec<f64>; LANES]) {
        let mut schedule = Schedule::plain(run, SAMPLE_RATE);
        let mut lanes: [Vec<f64>; LANES] = Default::default();
        let (mut asked, mut calls, mut at) = (start, calls.iter().peekable(), 0);
        while at < to {
            while let Some(&&(call, c)) = calls.peek()
                && call == at
            {
                asked = c;
                calls.next();
            }
            let next_call = calls.peek().map_or(to, |&&(call, _)| call);
            let n = schedule.step(asked, (next_call - at).min(to - at));
            for (lane, sum) in lanes.iter_mut().zip(schedule.sums()) {
                lane.extend_from_slice(sum);
            }
            at += n;
        }
        (schedule, lanes)
    }

    fn energy(buf: &[f64]) -> f64 {
        buf.iter().map(|x| x * x).sum()
    }

    /// The drums' index in [`Lane::ALL`].
    fn drums() -> usize {
        Lane::ALL
            .iter()
            .position(|&lane| lane == Lane::Drums)
            .expect("a drums lane")
    }

    /// Each song is on a tape of its own: at the same time into two songs of a
    /// run, or of two runs, the head reads at two places.
    #[test]
    fn each_song_bends_by_a_wow_of_its_own() {
        // opinion: a time inside every song
        const T: f64 = 10.3;
        let c = Controls::default();
        let mut later = Queue::from(5);
        later.next(c);
        let lags = [5.into(), later, 6.into()]
            .map(|queue| plain_song(queue, c, SAMPLE_RATE).automation.lag_s(T));
        for (i, a) in lags.iter().enumerate() {
            assert!(
                lags[i + 1..].iter().all(|b| a != b),
                "two songs read alike: {lags:?}"
            );
        }
    }

    #[test]
    fn a_song_starts_at_its_intensitys_gains() {
        for intensity in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let c = Controls::default().with_intensity(intensity);
            let song = plain_song(3, c, SAMPLE_RATE);
            for ((lane, present), level) in Lane::ALL.iter().zip(song.present).zip(&song.levels) {
                let gain = f64::from(gain_under(*lane, c));
                // an absent lane rests at a level it plays at, `resting_gain`'s
                assert_eq!(present, gain > 0.0, "{lane:?} at {intensity}");
                if present {
                    assert_eq!(level.at(0), gain, "{lane:?} at {intensity}");
                }
            }
        }
    }

    #[test]
    fn a_composed_songs_drums_strike_a_kick_on_every_bars_first_beat() {
        let mut missing = Vec::new();
        for seed in 0..64 {
            let score = first(seed, Controls::default().with_daylight(0.0)).score();
            let kicks: Vec<f32> = score.kicks().collect();
            for bar in 0..score.loop_bars {
                let line = bar as f32 * score.bar_s();
                // within a thirty-second of the line, or anticipating it
                let first = (line - ANTICIPATION_S)..(line + score.beat_s() / 8.0);
                if !kicks.iter().any(|at| first.contains(at)) {
                    missing.push(format!("seed {seed}: bar {bar}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "bars with no first-beat kick: {missing:#?}"
        );
    }

    #[test]
    fn a_silent_hit_draws_the_noise_it_would_have_played() {
        let [mut empty, mut moderate] = [0.0, 0.5].map(|intensity| {
            plain_song(
                written(7),
                Controls::default().with_intensity(intensity),
                SAMPLE_RATE,
            )
        });
        let to = empty.window.bars[6];
        let mut struck = empty.cues[drums()].order.iter().map(|cue| cue.at);
        assert!(struck.any(|at| at < to), "no hit to silence");
        let (mut buses, mut buf) = (Buses::new(), Scratch::new());
        for song in [&mut empty, &mut moderate] {
            while song.played < to {
                song.play(&mut buses, &mut buf, BLOCK.min(to - song.played));
            }
        }
        assert!(!empty.present[drums()] && moderate.present[drums()]);
        let [a, b] = [&mut empty, &mut moderate].map(|song| song.cues[drums()].noise.unit());
        assert_eq!(a, b, "a silent hit moved the drums' later draws");
    }

    #[test]
    fn a_lane_enters_on_its_first_note_after_the_line_at_six_db_or_more() {
        let empty = Controls::default().with_intensity(0.0);
        let moderate = empty.with_intensity(0.5);
        let bars = plain_bars(written(2), empty);
        let beat = samples_at(first(written(2), empty).score().beat_s(), SAMPLE_RATE);
        let anticipation = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (before, line) = (bars[4], bars[5]);
        // anywhere in the bar before, up to the line's own latch frame
        for call in [before, before.midpoint(line), line - anticipation] {
            let (_, lanes) = latched(written(2), empty, &[(call, moderate)], line + beat);
            let drums = &lanes[drums()];
            let (was, now) = (energy(&drums[line - beat..line]), energy(&drums[line..]));
            assert!(
                now > 0.0 && now >= 4.0 * was,
                "called at {call}: {was} then {now}"
            );
        }
    }

    #[test]
    fn a_levels_ramp_lands_on_its_target_one_beat_from_its_latch() {
        let (seed, moderate) = (4, Controls::default());
        let busy = moderate.with_intensity(1.0);
        let bars = plain_bars(seed, moderate);
        let latch = bars[3] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (run, _) = latched(seed, moderate, &[(bars[2], busy)], latch + 1);
        let song = run.song.as_ref().expect("a song plays");
        let gain = |n: usize| song.gain(drums(), n);
        let beat = samples_at(song.score.beat_s(), SAMPLE_RATE);
        let [from, to] = [moderate, busy].map(|c| f64::from(gain_under(Lane::Drums, c)));
        assert_eq!(gain(latch), from);
        assert!(gain(latch + beat - 1) < to, "the ramp ends early");
        assert_eq!(gain(latch + beat), to);
    }

    #[test]
    fn a_daylight_latch_grades_each_graded_lane_over_a_bar() {
        let (seed, day) = (4, Controls::default());
        let bars = plain_bars(seed, day);
        let latch = bars[3] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (run, _) = latched(seed, day, &[(bars[2], day.with_daylight(0.6))], latch + 1);
        let song = run.song.as_ref().expect("a song plays");
        let bar = samples_at(song.score.bar_s(), SAMPLE_RATE);
        assert_eq!(song.automation.graded_until(), latch + bar);
        let grading: Vec<bool> = song.chains.iter().map(Chain::grades).collect();
        let want = Lane::ALL.map(|lane| ![Lane::Pad, Lane::Texture].contains(&lane));
        assert_eq!(grading, want);
    }

    /// The daylight picks the next song's style, never the playing one's
    /// levels.
    #[test]
    fn a_song_dusk_or_dawn_falls_in_keeps_its_own_styles_levels() {
        let (seed, day) = (4, Controls::default());
        let night = day.with_daylight(0.0);
        for (own, turned) in [(day, night), (night, day)] {
            let bars = plain_bars(seed, own);
            let latch = bars[3] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
            let (run, _) = latched(seed, own, &[(bars[2], turned)], latch + 1);
            let song = run.song.as_ref().expect("a song plays");
            assert_eq!(
                Lane::ALL.map(|lane| f64::from(gain_under(lane, own))),
                std::array::from_fn(|i| song.levels[i].at(bars[5])),
                "a song that started under {own:?}"
            );
        }
    }

    #[test]
    fn the_last_bars_grade_and_level_ramps_end_within_the_song() {
        for seed in 0..8 {
            for start in [Controls::default(), Controls::default().with_daylight(0.0)] {
                let into = start.with_daylight(0.4).with_intensity(1.0);
                let mut song = plain_song(seed, start, SAMPLE_RATE);
                // a latch reads the frame it falls on, never what has sounded
                while let Some(at) = song.next_latch() {
                    song.played = at;
                    let last = song.latched + 1 == song.window.bars.len();
                    song.latch(if last { into } else { start });
                }
                let ends = [song.automation.graded_until()].into_iter();
                let ends = ends.chain(song.levels.iter().map(Ramp::end));
                assert!(
                    ends.clone().all(|end| end <= song.window.len),
                    "seed {seed} from {start:?}: ramps end at {:?}, past {}",
                    ends.collect::<Vec<_>>(),
                    song.window.len
                );
            }
        }
    }

    #[test]
    fn rain_leaves_the_score_its_tempo_and_its_bars_alone() {
        for seed in 0..8 {
            for c in [Controls::default(), Controls::default().with_daylight(0.0)] {
                let wet = c.with_rain(1.0);
                assert_eq!(
                    first(seed, wet).score(),
                    first(seed, c).score(),
                    "seed {seed}"
                );
                assert_eq!(plain_bars(seed, wet), plain_bars(seed, c), "seed {seed}");
            }
        }
    }

    #[test]
    fn a_rain_latch_turns_the_sparkle_down_and_the_pad_up_over_its_ramp() {
        let (seed, empty) = (3, Controls::default().with_intensity(0.0));
        let bars = plain_bars(seed, empty);
        let latch = bars[3] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (run, _) = latched(seed, empty, &[(bars[2], empty.with_rain(1.0))], latch + 1);
        let song = run.song.as_ref().expect("a song plays");
        let ramp = samples_at(RAIN_RAMP_BARS * song.score.bar_s(), SAMPLE_RATE);
        for (i, lane) in Lane::ALL.iter().enumerate() {
            let level = song.levels[i].at(latch);
            assert_eq!(song.gain(i, latch), level, "{lane:?} at the latch");
            let wet = level * rain::level(*lane, 1.0);
            assert_eq!(song.gain(i, latch + ramp), wet, "{lane:?} a ramp on");
            if wet != level {
                assert!(
                    song.gain(i, latch + ramp - 1) != wet,
                    "{lane:?} lands early"
                );
            }
        }
    }

    #[test]
    fn a_rain_latch_darkens_the_sparkle_comp_and_drums_over_its_ramp() {
        let (seed, c) = (3, Controls::default());
        let bars = plain_bars(seed, c);
        let latch = bars[3] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
        // past the later bars' latches, which ask for the same rain
        let (run, _) = latched(seed, c, &[(bars[2], c.with_rain(1.0))], bars[7]);
        let song = run.song.as_ref().expect("a song plays");
        let ramp = samples_at(RAIN_RAMP_BARS * song.score.bar_s(), SAMPLE_RATE);
        assert_eq!(
            song.automation.rain().end(),
            latch + ramp,
            "a later latch restarted rain"
        );
        for (lane, chain) in Lane::ALL.iter().zip(&song.chains) {
            assert_eq!(chain.darkens(), rain::DARKENED.contains(lane), "{lane:?}");
        }
    }

    #[test]
    fn the_pads_rain_level_plays_on_the_lane_it_mixes() {
        // the pad's tone takes no rain, so its lane is its dry one, louder
        let pad = Lane::ALL
            .iter()
            .position(|&lane| lane == Lane::Pad)
            .expect("a pad lane");
        let c = Controls::default();
        let to = plain_bars(written(1), c)[2];
        let [(_, dry), (_, wet)] =
            [0.0, 1.0].map(|rain| latched(written(1), c.with_rain(rain), &[], to));
        let louder = rain::level(Lane::Pad, 1.0);
        assert!(dry[pad].iter().any(|&x| x != 0.0));
        let off = (dry[pad].iter().zip(&wet[pad]))
            .position(|(&d, &w)| (w - d * louder).abs() > 1e-12 * d.abs().max(1e-12));
        assert_eq!(off, None, "the pad's wet lane isn't its dry one, louder");
    }

    #[test]
    fn rain_softens_each_drum_hit_as_it_strikes() {
        // a composed song's drums strike its first frames
        let (seed, night) = (6, Controls::default().with_daylight(0.0));
        let [mut dry, mut wet] =
            [0.0, 1.0].map(|rain| plain_song(seed, night.with_rain(rain), SAMPLE_RATE));
        let (mut buses, mut buf) = (Buses::new(), Scratch::new());
        for song in [&mut dry, &mut wet] {
            song.play(&mut buses, &mut buf, BLOCK);
        }
        let [dry, wet] =
            [&dry, &wet].map(|song| song.rings[drums()].0.iter().copied().collect::<Vec<f32>>());
        assert!(dry.iter().any(|&s| s != 0.0), "no hit rang");
        // within f32's rounding of the sums the ring holds
        let loudest = dry.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let off = (dry.iter().zip(&wet))
            .find(|&(&d, &w)| (w - d * rain::hit(1.0)).abs() > 1e-6 * loudest);
        assert_eq!(off, None, "a wet hit isn't the dry one, softened");
    }

    #[test]
    fn a_fading_songs_rain_holds_where_it_ended() {
        let (seed, c) = (2, Controls::default().with_intensity(0.0));
        let bars = plain_bars(seed, c);
        let len = audition_len(seed, c);
        let last = bars[bars.len() - 1] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (run, _) = latched(seed, c, &[(last, c.with_rain(1.0))], len + 1);
        let fading = run.fading.first().expect("song 0 fades");
        let sparkle = Lane::ALL
            .iter()
            .position(|&lane| lane == Lane::Sparkle)
            .expect("a sparkle lane");
        let held = fading.gain(sparkle, len);
        assert!(
            held < fading.levels[sparkle].at(len),
            "the rain didn't start"
        );
        assert!(
            [len + 1, len + 10_000]
                .iter()
                .all(|&n| fading.gain(sparkle, n) == held)
        );
        assert_eq!(
            fading.automation.rain().end(),
            len,
            "the tilts' rain kept ramping"
        );
    }

    /// Song 0's length under `c`.
    fn audition_len(seed: u64, c: Controls) -> usize {
        plain_song(seed, c, SAMPLE_RATE).window.len
    }

    #[test]
    fn a_latch_that_asks_for_nothing_new_leaves_every_ramp_settled() {
        for c in [
            Controls::default(),
            Controls::default().with_daylight(0.25).with_rain(0.6),
            Controls::default().with_intensity(0.0),
        ] {
            let bars = plain_bars(1, c);
            let latch = bars[5] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
            let (run, _) = latched(1, c, &[], latch + 1);
            let song = run.song.as_ref().expect("a song plays");
            let ends: Vec<usize> = (song.levels.iter().map(Ramp::end))
                .chain([song.automation.rain().end(), song.automation.graded_until()])
                .collect();
            assert!(
                ends.iter().all(|&end| end < latch),
                "{c:?}: ramps restarted, ending {ends:?}"
            );
        }
    }

    #[test]
    fn a_dropped_lane_holds_its_level_and_rings_out_what_it_struck() {
        let busy = Controls::default().with_intensity(1.0);
        let empty = busy.with_intensity(0.0);
        let anticipation = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let bars = plain_bars(written(0), busy);
        let (_, kept) = latched(written(0), busy, &[], bars[bars.len() - 1]);
        let onsets: Vec<usize> = (plain_song(written(0), busy, SAMPLE_RATE).cues[drums()].order)
            .iter()
            .map(|cue| cue.at)
            .collect();
        // a bar whose latch a hit of the bar before still rings over, alone
        // until the bar's own first hit, the bar before not the song's first,
        // whose latch is the song's own controls
        let (bar, first) = (2..bars.len() - 2)
            .find_map(|bar| {
                let latch = bars[bar] - anticipation;
                let first = onsets.iter().copied().find(|&at| at >= latch)?;
                (energy(&kept[drums()][latch..first]) > 0.0).then_some((bar, first))
            })
            .expect("a bar a hit rings into");
        let latch = bars[bar] - anticipation;
        let to = bars[bar + 2];
        let (run, dropped) = latched(written(0), busy, &[(bars[bar - 1], empty)], to);
        let level = &run.song.as_ref().expect("a song plays").levels[drums()];
        let held = f64::from(gain_under(Lane::Drums, busy));
        assert!([latch, latch + 1, to].iter().all(|&n| level.at(n) == held));
        assert_eq!(
            &dropped[drums()][latch..first],
            &kept[drums()][latch..first],
            "the tails rang at another level"
        );
        // and nothing struck after the drop sounds, once those tails are out
        assert_eq!(energy(&dropped[drums()][bars[bar + 1]..to]), 0.0);
    }

    #[test]
    fn every_onset_a_bar_anticipates_lies_at_or_after_its_latch_frame() {
        let anticipation = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (day, night) = (Controls::default(), Controls::default().with_daylight(0.0));
        let mut early = Vec::new();
        for seed in 0..64 {
            for (run, c) in [(written(seed), day), (seed.into(), night)] {
                let song = Song::new(&first(run, c), SAMPLE_RATE);
                // nearer a bar line than any onset the bar before plays late,
                // which a library's song may strum or swing up to
                let window = samples_at(song.score.beat_s() / 8.0, SAMPLE_RATE);
                for (lane, cues) in Lane::ALL.iter().zip(&song.cues) {
                    for &Cue { at, .. } in &cues.order {
                        // the song's end line too, the next song's first
                        let line = song
                            .window
                            .bars
                            .iter()
                            .chain([&song.window.len])
                            .find(|&&bar| bar > at);
                        if let Some(&line) = line
                            && line - at < window
                            && line - at > anticipation
                        {
                            early.push(format!(
                                "seed {seed} {:?} {lane:?}: {} frames early",
                                c.daylight,
                                line - at
                            ));
                        }
                    }
                }
            }
        }
        assert!(
            early.is_empty(),
            "onsets before their bar's latch frame: {early:#?}"
        );
    }

    #[test]
    fn a_composed_songs_pad_strikes_a_chord_on_every_bar() {
        let pad = Lane::ALL.iter().position(|&lane| lane == Lane::Pad);
        let night = Controls::default().with_daylight(0.0);
        for seed in [1, 2] {
            let song = Song::new(&first(seed, night), SAMPLE_RATE).at_levels(UNITY);
            // a bar split between chords strikes one inside it too
            let strikes: BTreeSet<usize> = pad
                .map(|i| song.cues[i].order.iter().map(|cue| cue.at).collect())
                .unwrap_or_default();
            for (bar, at) in first(seed, night).bar_frames().into_iter().enumerate() {
                assert!(strikes.contains(&at), "seed {seed}: no chord on bar {bar}");
            }
        }
    }

    #[test]
    fn a_run_plays_each_songs_score() {
        for c in [Controls::default(), Controls::default().with_daylight(0.0)] {
            let (mut run, mut queue) = (Schedule::new(6, SAMPLE_RATE), Queue::from(6));
            for k in 0..3 {
                run.start_song_at(c, UNITY);
                let played = run.song.as_ref().map(|song| &song.score);
                assert_eq!(played, Some(&queue.next(c).score()), "song {k} at {c:?}");
            }
        }
    }

    #[test]
    fn the_plate_answers_the_pads_first_chord_only_after_its_pre_delay() {
        // the pad strikes on the song's first frame, before any other wet lane
        let c = Controls::default();
        let (mut run, mut plate) = (Schedule::plain(written(2), SAMPLE_RATE), Vec::new());
        run.start_song(c);
        let phrase = phrase_len(&run, SAMPLE_RATE);
        while plate.len() < phrase {
            run.play(BLOCK);
            plate.extend_from_slice(run.returned());
        }
        let first = plate.iter().position(|&x| x != 0.0);
        let earliest = samples_at(super::plate::PLATE_PREDELAY_S, SAMPLE_RATE);
        assert!(
            first.is_some_and(|f| f >= earliest),
            "the plate answered at {first:?}, before {earliest}"
        );
    }

    #[test]
    fn the_side_is_the_widened_lanes_and_the_plates_side_turned() {
        let (c, sr) = (Controls::default(), SAMPLE_RATE);
        let mut run = Schedule::plain(written(2), sr);
        run.start_song_at(c, UNITY);
        let phrase = phrase_len(&run, sr);
        // the same song's parts, unplayed
        let mut parts = plain_song(written(2), c, sr);
        let (mut spread, mut send, mut side) = (Vec::new(), Vec::new(), Vec::new());
        while side.len() < phrase {
            run.play(BLOCK.min(phrase - side.len()));
            spread.extend(widened(&mut parts.widener, run.sums()));
            send.extend((0..run.side().len()).map(|k| sent(run.sums(), k)));
            side.extend_from_slice(run.side());
        }
        let (mut want, mut wet) = (vec![0.0; phrase], [Vec::new(), Vec::new()]);
        parts.widener.process(&spread, &mut want);
        parts.plate_return.process(&send, 0, true, &mut wet);
        let mut plate_peak = 0.0f64;
        for (s, (l, r)) in want.iter_mut().zip(wet[0].iter().zip(&wet[1])) {
            let plate = (l - r) / 2.0;
            plate_peak = plate_peak.max(plate.abs());
            *s += plate;
        }
        assert!(
            spread.iter().any(|&x| x != 0.0) && plate_peak > 0.0,
            "no lane plays wide or no plate answers, so nothing proves the side"
        );
        parts.shifter.process(&mut want);
        let diff = (side.iter().zip(&want)).position(|(g, w)| g.to_bits() != w.to_bits());
        assert_eq!(diff, None, "the first frame of the side that differs");
    }

    #[test]
    fn a_run_is_its_songs_each_played_alone() {
        let (c, sr) = (Controls::default().with_daylight(0.0), SAMPLE_RATE);
        // a seed whose two songs mute and edge, as only a composed one's form
        // does both, so their tails cross the join through a form
        let seed = (0..64)
            .find(|&seed| spans_a_form(&picks(seed, [c; 2]).map(|pick| pick.form())).is_ok())
            .expect("a seed's songs span a form");
        // levels that differ in every lane, so a tail heard at the next
        // song's levels shows
        let levels = [UNITY, [0.5; LANES]];
        let mut run = Schedule::new(seed, sr);
        let picks = picks(seed, [c; 2]);
        let mut first = Song::new(&picks[0], sr).at_levels(levels[0]);
        let mut second = Song::new(&picks[1], sr).at_levels(levels[1]);
        let (mut alone, mut buf) = (Buses::new(), Scratch::new());
        // through song 1's first phrase, past every tail of song 0
        let span = first.window.len + samples_at(second.score.phrase_secs(), sr);
        let mut at = 0;
        let mut levels = levels.into_iter();
        while at < span {
            if run.song_left() == 0 {
                run.start_song_at(c, levels.next().expect("two songs start"));
            }
            let n = run.song_left().min(BLOCK);
            alone.reset(n);
            // as the run sums them: the playing song, then the fading one,
            // which plays here past its rest rather than being dropped
            if at >= first.window.len {
                second.play(&mut alone, &mut buf, n);
            }
            first.play(&mut alone, &mut buf, n);
            run.play(n);
            let diff =
                (run.side().iter().zip(&alone.side)).position(|(g, w)| g.to_bits() != w.to_bits());
            assert_eq!(
                diff.map(|i| at + i),
                None,
                "the side: the first frame that differs"
            );
            let diff = (run.returned().iter().zip(&alone.plates))
                .position(|(g, w)| g.to_bits() != w.to_bits());
            assert_eq!(
                diff.map(|i| at + i),
                None,
                "the plates: the first frame that differs"
            );
            for ((lane, got), want) in Lane::ALL.iter().zip(run.sums()).zip(&alone.sums) {
                let diff = got
                    .iter()
                    .zip(want)
                    .position(|(g, w)| g.to_bits() != w.to_bits());
                assert_eq!(
                    diff.map(|i| at + i),
                    None,
                    "{lane:?}: the first frame that differs"
                );
            }
            at += n;
        }
        assert!(
            run.fading.is_empty(),
            "song 0 never rested, so the run keeps playing its chains"
        );
    }

    /// Every bar frame and every cue of the test song's first two rounds, and of
    /// the first two songs seeds 0..4 compose, played plain, so a window that
    /// moves a note moves this. The frames are exact-rounded f32 products, so
    /// they hold on every platform.
    #[test]
    fn a_plain_form_plays_every_cue_where_it_did() {
        const PLAIN_FRAMES_GOLDEN: u64 = 0xcadf_f0c6_5fe1_bf8f;
        let mut words: Vec<u64> = Vec::new();
        for run in [written(0)].into_iter().chain((0..4).map(Run::from)) {
            let mut queue = Queue::from(run);
            for _ in 0..2 {
                let night = Controls::default().with_daylight(0.0);
                let song = Song::with_form(&queue.next(night), Form::plain(), SAMPLE_RATE);
                words.push(song.window.len as u64);
                words.extend(song.window.bars.iter().map(|&b| b as u64));
                for cues in &song.cues {
                    words.push(cues.order.len() as u64);
                    for &Cue { at, event, .. } in &cues.order {
                        words.extend([at as u64, event as u64]);
                    }
                }
            }
        }
        assert_golden(words, PLAIN_FRAMES_GOLDEN);
    }

    /// The index of `lane` in [`Lane::ALL`].
    fn index(lane: Lane) -> usize {
        Lane::ALL.iter().position(|&l| l == lane).expect("a lane")
    }

    #[test]
    fn a_muted_note_strikes_nothing_and_its_tail_rings_on() {
        // a composed bass rings over its bar lines, which a written one may not
        let (seed, c) = (3, Controls::default().with_daylight(0.0));
        let mut whole = plain_song(seed, c, SAMPLE_RATE).at_levels(UNITY);
        let bass = index(Lane::Bass);
        let lines = &whole.window.bars;
        // a bar the last one's bass rings into, so muting it can't cut that
        // tail
        let bar = (1..lines.len() - 1)
            .find(|&bar| {
                (whole.cues[bass].order.iter()).any(|&Cue { at, event, .. }| {
                    let ring = samples_at(whole.score.bass[event].dur, SAMPLE_RATE);
                    at < lines[bar] && at + ring > lines[bar]
                })
            })
            .expect("a bass note rings over a bar line");
        let mut form = Form::plain();
        form.plays_mut(bar).set(Layer::Bass, false);
        let mut muted = Song::with_form(&first(seed, c), form, SAMPLE_RATE).at_levels(UNITY);
        let anticipation = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (latch, next) = (
            muted.window.bars[bar] - anticipation,
            muted.window.bars[bar + 1] - anticipation,
        );
        let in_bar: Vec<(usize, bool)> = (muted.cues[bass].order.iter())
            .filter(|cue| (latch..next).contains(&cue.at))
            .map(|cue| (cue.at, !cue.sounds))
            .collect();
        assert!(
            !in_bar.is_empty() && in_bar.iter().all(|&(_, m)| m),
            "bar {bar}'s notes: {in_bar:?}"
        );
        let first = in_bar[0].0;
        let to = muted.window.bars[bar + 1];
        let [got, want] = [&mut muted, &mut whole].map(|song| play_to(song, to)[bass].clone());
        assert_eq!(got[..first], want[..first], "the bar before moved");
        let beat = samples_at(muted.score.beat_s(), SAMPLE_RATE);
        assert!(
            energy(&got[muted.window.bars[bar]..muted.window.bars[bar] + beat]) > 0.0,
            "the last bar's tail was cut"
        );
        assert!(
            energy(&got[first..to]) < energy(&want[first..to]),
            "the muted bar still struck"
        );
    }

    /// A bar the form hands on strikes its song's second comp, its notes on
    /// its instrument, and moves nothing before the first handed bar: with the
    /// comp muted before the hand-off, the handed bars sound as in a song whose
    /// two comps are both its second.
    #[test]
    fn a_handed_bar_strikes_its_songs_second_comp() {
        let (seed, c) = (3, Controls::default());
        // two comps that both play in every bar, as no one song's do, the second
        // every other note of the first on another instrument
        let mut score = test_score(&SLEEP);
        let mut nth = 0..;
        score.comps[1]
            .notes
            .retain(|_| nth.next().is_some_and(|n| n % 2 == 0));
        score.comps[1].instrument = Instrument::Guitar;
        let song_of = |score: &Score, form| {
            Song::of(score.clone(), form, seed, c, SAMPLE_RATE).at_levels(UNITY)
        };
        let comp = index(Lane::Comp);
        let mut form = Form::plain();
        let handed = 8..16;
        for bar in handed.clone() {
            form.plays_mut(bar).set_chair(Chair::Second);
        }
        let mut song = song_of(&score, form);
        let anticipation = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let bars = song.window.bars.clone();
        let (latch, next) = (
            bars[handed.start] - anticipation,
            bars[handed.end] - anticipation,
        );
        let in_span = |at: usize| (latch..next).contains(&at);
        let cues = &song.cues[comp].order;
        for cue in cues {
            let want = if in_span(cue.at) {
                Chair::Second
            } else {
                Chair::First
            };
            assert_eq!(cue.chair, want, "the comp note at {}", cue.at);
        }
        // the span strikes the second comp's notes, not the first's
        let span_of = |chair| -> Vec<usize> {
            let onsets = part(&song.score, Lane::Comp, chair).onsets(SAMPLE_RATE);
            (song.window.tile(&onsets).into_iter())
                .map(|(at, _, _)| at)
                .filter(|&at| in_span(at))
                .collect()
        };
        let struck: Vec<usize> = (cues.iter().map(|cue| cue.at))
            .filter(|&at| in_span(at))
            .collect();
        assert!(!struck.is_empty(), "no comp note in the handed bars");
        assert_eq!(struck, span_of(Chair::Second), "the span's notes");
        assert_ne!(
            struck,
            span_of(Chair::First),
            "the span struck the first comp's notes"
        );
        let mut whole = song_of(&score, Form::plain());
        let [got, want] = [&mut song, &mut whole].map(|song| play_to(song, next)[comp].clone());
        assert_eq!(
            got[..latch],
            want[..latch],
            "a bar before the hand-off moved"
        );
        // muted before the hand-off, so no first comp's note rings into it
        let comp_from_hand_off = |chair| {
            let mut form = Form::plain();
            for bar in 0..handed.end {
                let plays = form.plays_mut(bar);
                plays.set(Layer::Comp, handed.contains(&bar));
                plays.set_chair(if handed.contains(&bar) {
                    chair
                } else {
                    Chair::First
                });
            }
            form
        };
        let mut second_only = score.clone();
        second_only.comps = Chair::ALL.map(|_| score.comps[Chair::Second as usize].clone());
        let [mut handed_off, mut seconds] = [(score, Chair::Second), (second_only, Chair::First)]
            .map(|(score, chair)| song_of(&score, comp_from_hand_off(chair)));
        let [got, want] =
            [&mut handed_off, &mut seconds].map(|song| play_to(song, next)[comp].clone());
        assert!(
            want[latch..].iter().any(|&x| x != 0.0),
            "the second comp is silent"
        );
        assert_eq!(got, want, "the handed bars played another comp");
    }

    #[test]
    fn a_muted_hit_still_draws_its_noise() {
        let c = Controls::default();
        let mut form = Form::plain();
        for bar in 4..8 {
            form.plays_mut(bar).set(Layer::Drums, false);
        }
        let mut muted = Song::with_form(&first(written(7), c), form, SAMPLE_RATE).at_levels(UNITY);
        let mut whole = plain_song(written(7), c, SAMPLE_RATE).at_levels(UNITY);
        let bars = &whole.window.bars;
        let (out, to) = (bars[4]..bars[8], bars[8]);
        let mut struck = whole.cues[drums()].order.iter().map(|cue| cue.at);
        assert!(struck.any(|at| out.contains(&at)), "no hit to mute");
        play_to(&mut muted, to);
        play_to(&mut whole, to);
        let [a, b] = [&mut muted, &mut whole].map(|song| song.cues[drums()].noise.unit());
        assert_eq!(a, b, "a muted hit moved the drums' later draws");
    }

    #[test]
    fn a_lane_plays_where_the_form_and_the_intensity_both_let_it() {
        let empty = Controls::default().with_intensity(0.0);
        let moderate = empty.with_intensity(0.5);
        let mut form = Form::plain();
        for bar in 0..4 {
            form.plays_mut(bar).set(Layer::Drums, false);
        }
        let bars = plain_bars(written(2), empty);
        let anticipation = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        // asked inside the muted bars, latched at bar 3's line, heard from 4's
        let (call, entry) = (bars[2].midpoint(bars[3]), bars[4] - anticipation);
        let mut run = Schedule::new(written(2), SAMPLE_RATE).with_form(form);
        let mut heard = Vec::new();
        let mut asked = empty;
        while heard.len() < bars[6] {
            let at = heard.len();
            if at == call {
                asked = moderate;
            }
            let next_call = if at < call { call } else { bars[6] };
            run.step(asked, (next_call - at).min(bars[6] - at));
            heard.extend_from_slice(&run.sums()[drums()]);
        }
        assert_eq!(
            energy(&heard[..entry]),
            0.0,
            "the drums struck in a muted bar"
        );
        assert!(energy(&heard[entry..]) > 0.0, "the drums never entered");
        let song = run.song.as_ref().expect("a song plays");
        assert_eq!(
            song.levels[drums()].at(bars[4]),
            f64::from(gain_under(Lane::Drums, moderate)),
            "the drums entered at a stale level"
        );
    }

    #[test]
    fn a_score_as_long_as_its_song_plays_each_note_once() {
        let c = Controls::default();
        let song = Song::new(&first(written(0), c), SAMPLE_RATE);
        let (score, bars) = (&song.score, first(written(0), c).form().bars());
        assert_eq!(score.loop_bars, bars);
        let lines: Vec<usize> = (0..bars)
            .map(|bar| bar_onset(bar, score.bar_s(), SAMPLE_RATE))
            .collect();
        assert_eq!(song.window.bars, lines);
        let len = samples_at(bars as f32 * score.bar_s(), SAMPLE_RATE);
        assert_eq!(song.window.len, len);
        for (lane, cues) in Lane::ALL.into_iter().zip(&song.cues) {
            let mut written: Vec<usize> = (Chair::ALL.into_iter())
                .take(if lane == Lane::Comp { 2 } else { 1 })
                .flat_map(|chair| part(score, lane, chair).onsets(SAMPLE_RATE))
                .collect();
            written.sort_unstable();
            let played: Vec<usize> = cues.order.iter().map(|cue| cue.at).collect();
            assert_eq!(played, written, "{lane:?}");
        }
    }

    #[test]
    fn a_song_starts_on_the_bar_its_form_names() {
        let mut inside = 0;
        // a composed song's pad plays every bar, and a written one starts on its
        // first
        let c = Controls::default().with_daylight(0.0);
        for seed in 0..32 {
            let (song, form) = (
                Song::new(&first(seed, c), SAMPLE_RATE),
                first(seed, c).form(),
            );
            let first = song.cues[index(Lane::Pad)].order[0];
            let chord_at = song.score.chords[first.event].at;
            let bar = (chord_at / song.score.bar_s()).round() as usize;
            assert_eq!((first.at, bar), (0, form.starts_on()), "seed {seed}");
            inside += usize::from(form.starts_on() > 0);
        }
        assert!(inside > 0, "no song starts inside its loop");
    }

    #[test]
    fn a_note_past_the_last_line_never_plays() {
        let anticipation = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let mut ending_mid_loop = 0;
        for seed in 0..32 {
            for c in [Controls::default(), Controls::default().with_daylight(0.0)] {
                let (song, form) = (
                    Song::new(&first(seed, c), SAMPLE_RATE),
                    first(seed, c).form(),
                );
                let ends = form.starts_on() + form.bars();
                ending_mid_loop += usize::from(!ends.is_multiple_of(song.score.loop_bars));
                for (lane, cues) in Lane::ALL.iter().zip(&song.cues) {
                    let late =
                        (cues.order.iter()).find(|cue| cue.at + anticipation >= song.window.len);
                    assert!(
                        late.is_none(),
                        "seed {seed} {lane:?}: a note of the next bar"
                    );
                }
            }
        }
        assert!(
            ending_mid_loop > 0,
            "no song ends mid-loop: the end proves nothing"
        );
    }

    #[test]
    fn a_rest_ducks_no_lane() {
        let (seed, night) = (4, Controls::default().with_daylight(0.0));
        let mut form = Form::plain();
        let (from, to) = (20, 24);
        for bar in from..to {
            form.plays_mut(bar).set(Layer::Drums, false);
        }
        let mut rested = Song::with_form(&first(seed, night), form, SAMPLE_RATE).at_levels(UNITY);
        let mut whole = plain_song(seed, night, SAMPLE_RATE).at_levels(UNITY);
        let end = rested.window.bars[to];
        let [got, want] = [&mut rested, &mut whole].map(|song| play_to(song, end).clone());
        let start = rested.window.bars[from];
        for lane in [Lane::Pad, Lane::Bass] {
            let (got, want) = (&got[index(lane)], &want[index(lane)]);
            // the lane before the rest, past any kick's release, plays alike
            assert_eq!(got[..start / 2], want[..start / 2], "{lane:?}");
            assert!(
                energy(&got[start..end]) > energy(&want[start..end]),
                "{lane:?} ducked under kicks the rest never struck"
            );
        }
    }

    /// The plate's return dips with its lanes, its mid and its side, or its
    /// tail fills their dip back in: a kick off the bar line, against the
    /// plate at the same frames with the drums absent, the widened lanes' side
    /// taken out, so the plate's is the side left.
    #[test]
    fn the_plate_return_dips_under_a_kick() {
        let sr = SAMPLE_RATE;
        let play = |levels: [f64; LANES]| {
            let mut song = plain_song(written(0), Controls::default(), sr).at_levels(levels);
            let bar = samples_at(song.score.bar_s(), sr);
            let kick = (song.score.kicks())
                .map(|at| samples_at(at, sr))
                .find(|&kick| kick > bar && kick % bar > bar / 4)
                .expect("a kick off the bar line");
            let end = kick + samples_at(0.05, sr);
            let (mut mid, mut side, mut spread) = (Vec::new(), Vec::new(), Vec::new());
            let (mut buses, mut buf) = (Buses::new(), Scratch::new());
            let mut widener = Widener::new(sr);
            while mid.len() < end {
                let n = BLOCK.min(end - mid.len());
                buses.reset(n);
                song.play(&mut buses, &mut buf, n);
                mid.extend_from_slice(&buses.plates);
                side.extend_from_slice(&buses.side);
                spread.extend(widened(&mut widener, &buses.sums));
            }
            let mut lanes = vec![0.0; spread.len()];
            widener.process(&spread, &mut lanes);
            Shifter::new(sr).process(&mut lanes);
            for (s, lanes) in side.iter_mut().zip(lanes) {
                *s -= lanes;
            }
            ([mid, side], kick)
        };
        let (ducked, kick) = play(UNITY);
        let mut unbeaten = UNITY;
        unbeaten[index(Lane::Drums)] = 0.0;
        let (free, _) = play(unbeaten);
        let at = kick + samples_at(SIDECHAIN_ATTACK_S, sr);
        let window = samples_at(0.03, sr);
        for (part, (ducked, free)) in ["mid", "side"].into_iter().zip(ducked.iter().zip(&free)) {
            let dip = (energy(&ducked[at..at + window]) / energy(&free[at..at + window])).sqrt();
            assert!(dip < 0.75, "the plate's {part} must dip: {dip:.3}");
        }
    }

    /// What lofi's tools take for a lane and its plate return at unity is the
    /// song's own, in the room the tools read it in: each lane as the song plays
    /// it, and their returns at their sends summing to the song's plate.
    #[test]
    fn the_wet_lanes_returns_at_their_sends_sum_to_the_songs_plate() {
        let sr = SAMPLE_RATE;
        let quiet = Controls::default().with_intensity(TIER_INTENSITIES[0]);
        for (run, c) in [
            (written(0), quiet),
            (0.into(), quiet.with_daylight(0.0)),
            (1.into(), quiet.with_daylight(0.0)),
        ] {
            let mut song = Song::new(&first(run.clone(), c), sr);
            let to = (2 * samples_at(song.score.phrase_secs(), sr)).min(song.window.len);
            let (mut lanes, mut plate): ([Vec<f64>; LANES], Vec<f64>) = Default::default();
            let (mut buses, mut scratch) = (Buses::new(), Scratch::new());
            while song.played < to {
                let n = BLOCK.min(to - song.played);
                buses.reset(n);
                song.play(&mut buses, &mut scratch, n);
                for (all, step) in lanes.iter_mut().zip(&buses.sums) {
                    all.extend_from_slice(step);
                }
                plate.extend_from_slice(&buses.plates);
            }
            let peak = plate.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
            assert!(peak > 0.0, "{run:?}: a plate that sounds");
            let mut summed = vec![0.0; to];
            for WetLane {
                lane,
                dry,
                returned,
            } in wet_lanes(&first(run.clone(), c), to)
            {
                let send = plate::send(lane).expect("a wet lane sends");
                let played: Vec<f32> = lanes[index(lane)].iter().map(|&x| x as f32).collect();
                assert_eq!(dry, played, "{run:?}: {} as the song plays it", lane.name());
                for (sum, x) in summed.iter_mut().zip(returned) {
                    *sum += send * f64::from(x);
                }
            }
            // each return the tools hear is rounded to f32
            for (n, (s, t)) in plate.iter().zip(&summed).enumerate() {
                assert!(
                    (s - t).abs() < 1e-5 * peak,
                    "{run:?}, frame {n}: the song's plate {s}, the returns' {t}"
                );
            }
        }
    }

    /// A kick more than a beat from every chord's start, where the pad's
    /// attack would mask the dip.
    #[test]
    fn a_sidechained_lane_dips_under_a_kick() {
        let sr = SAMPLE_RATE;
        let night = Controls::default().with_daylight(0.0);
        let mut song = plain_song(0, night, sr).at_levels(UNITY);
        let pad = index(Lane::Pad);
        let beat = samples_at(song.score.beat_s(), sr);
        let chords: Vec<usize> = (song.score.chords.iter())
            .map(|chord| samples_at(chord.at, sr))
            .collect();
        let (window, phrase) = (
            samples_at(0.03, sr),
            samples_at(song.score.phrase_secs(), sr),
        );
        let kicks: Vec<usize> = (song.score.kicks())
            .map(|at| samples_at(at, sr))
            .filter(|&kick| kick < phrase && chords.iter().all(|&at| kick.abs_diff(at) > beat))
            .collect();
        assert!(!kicks.is_empty());
        let end = kicks[kicks.len() - 1] + 2 * window;
        let played = play_to(&mut song, end)[pad].clone();
        let (before, after): (f64, f64) = kicks
            .iter()
            .map(|&kick| {
                (
                    energy(&played[kick - window..kick]),
                    energy(&played[kick + window..kick + 2 * window]),
                )
            })
            .fold((0.0, 0.0), |sum, (a, b)| (sum.0 + a, sum.1 + b));
        let dip = (after / before).sqrt();
        assert!(dip < 0.75, "the pad must dip under a kick: {dip:.3}");
    }

    #[test]
    fn an_absent_beat_ducks_no_lane() {
        let (seed, empty) = (
            4,
            Controls::default().with_daylight(0.0).with_intensity(0.0),
        );
        assert_eq!(gain_under(Lane::Drums, empty), 0.0);
        let mut unbeaten = Form::plain();
        for bar in 0..PHRASE_BARS {
            unbeaten.plays_mut(bar).set(Layer::Drums, false);
        }
        let mut songs = [Form::plain(), unbeaten]
            .map(|form| Song::with_form(&first(seed, empty), form, SAMPLE_RATE));
        let end = songs[0].window.bars[PHRASE_BARS];
        let [got, want] = songs.each_mut().map(|song| play_to(song, end).clone());
        for lane in [Lane::Pad, Lane::Bass] {
            assert!(
                got[index(lane)] == want[index(lane)],
                "{lane:?} ducked under kicks no drum sounded"
            );
        }
    }

    /// The test song with an intro that fades in, as its outro fades out.
    fn faded_both_ends() -> Run {
        written_with(&[("intro 2 filter", "intro 2 fade")], 0)
    }

    #[test]
    fn an_edge_fades_between_silence_and_the_body_in_even_steps_of_level() {
        let c = Controls::default();
        let song = Song::new(&first(faded_both_ends(), c), SAMPLE_RATE);
        let form = first(faded_both_ends(), c).form();
        let (body, outro) = (
            song.window.bars[form.intro()],
            song.window.bars[form.intro() + form.body()],
        );
        for (i, lane) in Lane::ALL.iter().enumerate() {
            let full = song.gain(i, body);
            let at = |n: usize| song.gain(i, n) / full;
            if *lane == Lane::Texture {
                assert!(
                    [0, body, outro, song.window.len]
                        .iter()
                        .all(|&n| at(n) == 1.0),
                    "the crackle faded"
                );
                continue;
            }
            for (edge, at_start, at_end) in
                [(0..body, 0.0, 1.0), (outro..song.window.len, 1.0, 0.0)]
            {
                for quarter in 0..=4 {
                    let x = f64::from(quarter) / 4.0;
                    let n = edge.start + (x * edge.len() as f64).round() as usize;
                    let want = at_start + (at_end - at_start) * x;
                    // a frame's step is under 1e-5 of the whole
                    assert!(
                        (at(n) - want).abs() < 1e-5,
                        "{lane:?} at {n}: {} for {want}",
                        at(n)
                    );
                }
            }
        }
    }

    /// Each lane's tuned tone corner after each step from `song`'s first
    /// frame to `to`, at most a [`COEFF_BLOCK`] long, with the frame it ended
    /// on, latching `c` at every latch frame it reaches, as a `Performance`
    /// asked for `c` does.
    fn corners(song: &mut Song, to: usize, c: Controls) -> Vec<(usize, [Option<f32>; LANES])> {
        let (mut buses, mut buf) = (Buses::new(), Scratch::new());
        let mut out = Vec::new();
        while song.played < to {
            if song.next_latch() == Some(song.played) {
                song.latch(c);
            }
            let next = song.next_latch().unwrap_or(to).min(to);
            let n = COEFF_BLOCK.min(next - song.played);
            buses.reset(n);
            song.play(&mut buses, &mut buf, n);
            out.push((song.played, song.chains.each_ref().map(Chain::tuned_hz)));
        }
        out
    }

    /// Lane `i`'s corner over the step of `path` that plays frame `n`.
    fn corner_at(path: &[(usize, [Option<f32>; LANES])], n: usize, i: usize) -> f32 {
        let step = path
            .iter()
            .find(|&&(end, _)| end > n)
            .expect("a step plays the frame");
        step.1[i].expect("a tape tunes")
    }

    /// The test song, whose intro is filtered, its twin with a plain one, both
    /// latching as a `Performance` does, and the frame the body starts on.
    fn filtered_and_open(c: Controls) -> (Song, Song, usize) {
        let form = first(written(0), c).form();
        assert_eq!(form.intro_edge(), Some(Edge::Filter));
        let open = form.clone().with_edges(None, form.outro_edge());
        let filtered = Song::new(&first(written(0), c), SAMPLE_RATE);
        let body = filtered.window.line(form.intro());
        (
            filtered,
            Song::with_form(&first(written(0), c), open, SAMPLE_RATE),
            body,
        )
    }

    #[test]
    fn a_filtered_intro_opens_to_the_lanes_own_corner() {
        let c = Controls::default();
        let (mut filtered, mut open, body) = filtered_and_open(c);
        let to = body + BLOCK;
        let (got, want) = (corners(&mut filtered, to, c), corners(&mut open, to, c));
        for (i, lane) in Lane::ALL
            .iter()
            .enumerate()
            .filter(|(_, l)| **l != Lane::Texture)
        {
            let own = corner_at(&want, 0, i);
            let path: Vec<f32> = got
                .iter()
                .map(|&(_, c)| c[i].expect("a tape tunes"))
                .collect();
            assert_eq!(
                path[0],
                FILTERED_HZ.min(own),
                "{lane:?} opens from elsewhere"
            );
            assert!(path.is_sorted(), "{lane:?} closes somewhere in the intro");
            assert_eq!(
                path[path.len() - 1],
                own,
                "{lane:?} never reaches its own corner"
            );
        }
    }

    #[test]
    fn a_filtered_outro_shuts_the_music_lanes_evenly_to_the_songs_end() {
        let c = Controls::default();
        let filtered = written_with(&[("outro 2 fade", "outro 2 filter")], 0);
        let mut song = Song::new(&first(filtered, c), SAMPLE_RATE);
        let [_, _, outro] = song.window.parts.clone();
        let path = corners(&mut song, outro.end + COEFF_BLOCK, c);
        for (i, lane) in Lane::ALL
            .iter()
            .enumerate()
            .filter(|(_, l)| **l != Lane::Texture)
        {
            let octaves = |n: usize| f64::from(corner_at(&path, n, i) / FILTERED_HZ).log2();
            // a step may run on into the outro, so one that ends before it
            let own = octaves(outro.start - COEFF_BLOCK);
            assert!(own > 0.0, "{lane:?} has nothing to shut");
            for quarter in 0..=4 {
                let got = octaves(outro.start + outro.len() * quarter / 4);
                let want = own * (4 - quarter) as f64 / 4.0;
                assert!(
                    (got - want).abs() < 1e-3,
                    "{lane:?} {quarter}/4 through: {got} octaves open, not {want}"
                );
            }
        }
    }

    #[test]
    fn a_sweep_and_a_grade_take_the_lower_corner() {
        // a day song graded brighter from its first latch on, across its
        // filtered intro, and a night one whose bass sits under the sweep's
        // corner
        let day = Controls::default().with_daylight(0.6);
        let night = Controls::default().with_daylight(0.0);
        for (c, asked) in [(day, day.with_daylight(1.0)), (night, night)] {
            let (mut filtered, mut open, body) = filtered_and_open(c);
            let to = body + BLOCK;
            let (got, want) = (
                corners(&mut filtered, to, asked),
                corners(&mut open, to, asked),
            );
            for (i, lane) in Lane::ALL
                .iter()
                .enumerate()
                .filter(|(_, l)| **l != Lane::Texture)
            {
                if asked != c && filtered.chains[i].grades() {
                    let moved = filtered.automation.graded_until() > 0;
                    assert!(moved, "{lane:?}'s grade never moved");
                }
                for &(end, g) in &got {
                    let (g, w) = (g[i].expect("a tape"), corner_at(&want, end - 1, i));
                    assert!(g <= w, "{c:?} {lane:?} by {end}: {g} over its own {w}");
                    if w <= FILTERED_HZ {
                        assert_eq!(g, w, "{lane:?} under the sweep moved");
                    }
                }
            }
        }
    }

    #[test]
    fn the_dip_closes_and_reopens_within_a_beat() {
        let c = Controls::default();
        let mut song = Song::new(&first(written(0), c), SAMPLE_RATE);
        let dip = first(written(0), c).form().dip().expect("a dip");
        let beat = samples_at(song.score.beat_s(), SAMPLE_RATE);
        let (line, next) = (song.window.bars[dip], song.window.bars[dip + 1]);
        let comp = index(Lane::Comp);
        let path = corners(&mut song, next + beat + 2 * COEFF_BLOCK, c);
        let own = corner_at(&path, line - COEFF_BLOCK, comp);
        assert_eq!(
            corner_at(&path, line + beat + COEFF_BLOCK, comp),
            FILTERED_HZ,
            "the dip never closed"
        );
        assert_eq!(
            corner_at(&path, next + beat + COEFF_BLOCK, comp),
            own,
            "the dip never reopened"
        );
    }

    #[test]
    fn every_lane_plays_through_the_edges_but_the_crackle() {
        let c = Controls::default();
        let mut faded = Song::new(&first(faded_both_ends(), c), SAMPLE_RATE).at_levels(UNITY);
        let plain = first(faded_both_ends(), c).form().with_edges(None, None);
        let mut twin =
            Song::with_form(&first(faded_both_ends(), c), plain, SAMPLE_RATE).at_levels(UNITY);
        let edges = faded.edges;
        let len = faded.window.len;
        let [got, want] = [&mut faded, &mut twin].map(|song| play_to(song, len));
        for (i, lane) in Lane::ALL.iter().enumerate() {
            // the crackle by name, not by `fades`, so one that fades shows
            let edge = |n: usize| {
                if *lane == Lane::Texture {
                    1.0
                } else {
                    edge_at(&edges, n)
                }
            };
            let off = (got[i].iter().zip(&want[i]).enumerate())
                .position(|(n, (g, w))| g.to_bits() != (w * edge(n)).to_bits());
            assert_eq!(off, None, "{lane:?} plays off its edges' gain");
        }
    }

    #[test]
    fn a_fade_out_leaves_its_tails_silent() {
        let c = Controls::default();
        let form = first(written(0), c).form();
        assert_eq!(form.outro_edge(), Some(Edge::Fade));
        let mut faded = Song::new(&first(written(0), c), SAMPLE_RATE).at_levels(UNITY);
        let plain_exit = form.clone().with_edges(form.intro_edge(), None);
        let mut twin =
            Song::with_form(&first(written(0), c), plain_exit, SAMPLE_RATE).at_levels(UNITY);
        let (len, tail) = (faded.window.len, SAMPLE_RATE as usize);
        let [got, want] = [&mut faded, &mut twin].map(|song| play_to(song, len + tail));
        let mut ringing = 0;
        for (i, lane) in Lane::ALL
            .iter()
            .enumerate()
            .filter(|(_, l)| **l != Lane::Texture)
        {
            let (got, want) = (&got[i][len..], &want[i][len..]);
            // a lane whose last note died before the end rings nothing past it
            ringing += usize::from(energy(want) > 0.0);
            assert_eq!(energy(got), 0.0, "{lane:?}'s tail sounds past the fade");
        }
        assert!(ringing > 0, "no lane rings a tail to fade");
    }

    /// `secs` of a `style` song's crackle at `sr` through its chain: the gap
    /// before each pop, in seconds, and the pops end to end.
    fn crackle_over(style: &'static Style, secs: f32, sr: u32) -> (Vec<f64>, Vec<f32>) {
        let pop_peak_db = style.sound.pop_peak_db;
        let mut crackle = Crackle::new(NoiseStream::new(5), sr);
        let (mut gaps, mut last, mut pops) = (Vec::new(), 0, Vec::new());
        while crackle.next < samples_at(secs, sr) {
            gaps.push((crackle.next - last) as f64 / f64::from(sr));
            last = crackle.next;
            let mut ring = Ring::default();
            crackle.strike(pop_peak_db, last, last + 1, &mut ring, true, sr);
            let mut pop = vec![0.0; ring.0.len()];
            ring.take(&mut pop);
            pops.append(&mut pop);
        }
        let wow_flutter = WowFlutter::new(&mut NoiseStream::new(0));
        let automation = Automation::new(Controls::default(), None, wow_flutter);
        let score = test_score(style);
        let mut chain = Chain::new(&score, Lane::Texture, &[], &automation, sr);
        chain.process(&mut pops, 0, &automation, false, &mut Vec::new());
        (gaps, pops.iter().map(|&v| v as f32).collect())
    }

    #[test]
    fn crackle_pops_at_its_rate_at_poisson_times() {
        let secs = 3600.0;
        // a second rate, so a gap, a pop or a chain that counts
        // `SAMPLE_RATE`'s frames misses it
        let [ratified, at] = [SAMPLE_RATE, 96_000].map(|sr| {
            let (gaps, pops) = crackle_over(&HIPHOP, secs, sr);
            // a Poisson count's standard deviation is the square root of its mean
            let want = f64::from(CRACKLE_POPS_PER_SEC * secs);
            let count = gaps.len() as f64;
            assert!(
                (count - want).abs() < 4.0 * want.sqrt(),
                "{count} pops in an hour at {sr} Hz vs {want}"
            );
            // an exponential's standard deviation is its mean; a grid's is 0
            let mean = gaps.iter().sum::<f64>() / count;
            let sd = (gaps.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / count).sqrt();
            assert!((sd / mean - 1.0).abs() < 0.15, "gaps vary by {}", sd / mean);
            // the pops' power over every third octave, which averages more of
            // their draws than any one band does
            let power: f64 = third_octaves(&pops, sr)
                .iter()
                .map(|db| 10f64.powf(db / 10.0))
                .sum();
            10.0 * power.log10()
        });
        assert!(
            (at - ratified).abs() < 0.5,
            "an hour's pops play at {at:.2} dB at 96 kHz, {ratified:.2} dB at {SAMPLE_RATE} Hz"
        );
    }

    /// The crackle's level in each style, which a mix is balanced on: its mean
    /// power over an hour, since the loudest few pops hold most of a phrase's.
    #[test]
    fn the_crackle_plays_at_its_level() {
        let secs = 3600.0;
        for (style, level_db) in [(&HIPHOP, -59.2), (&SLEEP, -71.2)] {
            let (_, pops) = crackle_over(style, secs, SAMPLE_RATE);
            let energy: f64 = pops.iter().map(|&v| f64::from(v).powi(2)).sum();
            let got = 10.0 * (energy / f64::from(secs * SAMPLE_RATE as f32)).log10();
            assert!(
                (got - level_db).abs() < AUDIBLE_STEP_DB,
                "{style:?}: an hour's pops play at {got:.2} dB, for {level_db}"
            );
        }
    }

    /// A song strikes its pops at its own style's level: songs seeded alike
    /// draw the same pops, so they part by their styles' levels alone.
    #[test]
    fn a_song_crackles_at_its_styles_level() {
        let sr = SAMPLE_RATE;
        let mut alone = [0.0; LANES];
        alone[index(Lane::Texture)] = 1.0;
        let over_its_level = crate::style::STYLES.map(|style| {
            let score = test_score(style);
            let mut song =
                Song::of(score, Form::plain(), 5, Controls::default(), sr).at_levels(alone);
            let played = play_to(&mut song, samples_at(10.0, sr));
            10.0 * energy(&played[index(Lane::Texture)]).log10() - style.sound.pop_peak_db
        });
        for db in over_its_level {
            assert!(
                (db - over_its_level[0]).abs() < 1e-3,
                "the styles' pops stand {over_its_level:.3?} dB over their levels"
            );
        }
    }

    /// `score` played plain at `sr`: each lane's first phrase.
    fn lanes_at(score: &Score, sr: u32) -> [Vec<f32>; LANES] {
        let controls = controls_of(score.style);
        let phrase = samples_at(score.phrase_secs(), sr);
        let mut song = Song::of(score.clone(), Form::plain(), 0, controls, sr).at_levels(UNITY);
        (play_to(&mut song, phrase).each_ref()).map(|sum| sum.iter().map(|&v| v as f32).collect())
    }

    /// `buf`'s mean square at `sr` in each third octave from 25 Hz to 4 kHz,
    /// in dB, which a sound keeps however it is sampled.
    fn third_octaves(buf: &[f32], sr: u32) -> Vec<f64> {
        let n = buf.len().next_power_of_two();
        let (mut re, mut im) = (buf.to_vec(), vec![0.0; n]);
        re.resize(n, 0.0);
        crate::dsp::fft(&mut re, &mut im, &crate::dsp::twiddles(n), false);
        let hz_per_bin = f64::from(sr) / n as f64;
        let edge = 2f64.powf(1.0 / 6.0);
        (0..=22)
            .map(|k| {
                let centre = 25.0 * 2f64.powf(f64::from(k) / 3.0);
                let bins = (centre / edge / hz_per_bin).ceil() as usize
                    ..=(centre * edge / hz_per_bin) as usize;
                let power: f64 = (re[bins.clone()].iter().zip(&im[bins]))
                    .map(|(&r, &i)| f64::from(r).powi(2) + f64::from(i).powi(2))
                    .sum();
                // Parseval's, the mirrored half included
                10.0 * (2.0 * power / (n * buf.len()) as f64).log10()
            })
            .collect()
    }

    /// `buf`'s mean square at `sr` over each 50 ms, in dB.
    fn envelope(buf: &[f32], sr: u32) -> Vec<f64> {
        let window = samples_at(0.05, sr);
        (buf.chunks_exact(window))
            .map(|w| {
                10.0 * (w.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>() / window as f64)
                    .log10()
            })
            .collect()
    }

    /// [`test_score`]'s score in `style` on each instrument its lead and its comps
    /// can play, in as few scores as the more of the two has instruments.
    fn scores_on_every_instrument(style: &'static Style) -> Vec<Score> {
        let leads = style.playing.lead.instruments.iter().copied();
        let comps = style.playing.comp.iter().map(|comp| comp.instrument);
        let scores = leads.len().max(comps.len());
        (leads.cycle().zip(comps.cycle()).take(scores))
            .map(|(lead_instrument, comp)| {
                let mut score = Score {
                    lead_instrument,
                    ..test_score(style)
                };
                score.comps[Chair::First as usize].instrument = comp;
                score
            })
            .collect()
    }

    #[test]
    fn a_song_at_96_khz_plays_as_it_does_at_the_ratified_rate() {
        const RATE: u32 = 96_000;
        // per lane in `Lane::ALL` order, how far a third octave, and the
        // envelope at its 90th percentile, may stray between the rates: just
        // past what they stray by, the drums' noise being drawn apart and the
        // comp's guitar straying the most of the voices
        // (`a_note_at_96_khz_is_as_loud_as_at_the_ratified_rate`) (opinion);
        // none for the crackle, whose loudest few pops hold most of a phrase's
        // power, too few to average the noise each rate draws apart, and which
        // `crackle_pops_at_its_rate_at_poisson_times` holds over an hour
        const STRAY_DB: [Option<(f64, f64)>; LANES] = [
            Some((0.5, 0.08)),
            Some((1.0, 0.2)),
            Some((0.5, 0.25)),
            Some((2.0, 1.6)),
            None,
            Some((0.5, 0.05)),
        ];
        // a band or a window this far under the lane's loudest is left out,
        // too quiet to compare (opinion)
        const FLOOR_DB: f64 = 30.0;
        let loudest = |levels: &[f64]| levels.iter().copied().fold(f64::MIN, f64::max);
        let mut off = Vec::new();
        for score in (crate::style::STYLES.into_iter()).flat_map(scores_on_every_instrument) {
            let on = [score.lead_instrument, score.comps[0].instrument];
            let [ratified, at] = [SAMPLE_RATE, RATE].map(|sr| lanes_at(&score, sr));
            let lanes = Lane::ALL.iter().zip(ratified.iter().zip(&at)).zip(STRAY_DB);
            for ((lane, (ratified, at)), stray_db) in lanes {
                let Some((band_db, envelope_db)) = stray_db else {
                    continue;
                };
                let (want, got) = (
                    third_octaves(ratified, SAMPLE_RATE),
                    third_octaves(at, RATE),
                );
                let top = loudest(&want);
                for (k, (w, g)) in want.iter().zip(&got).enumerate() {
                    // a NaN level would compare under any bound
                    let gap = (g - w).abs();
                    if *w > top - FLOOR_DB && (!gap.is_finite() || gap > band_db) {
                        off.push(format!(
                            "{on:?} {lane:?}, third octave {k}: {g:.2} vs {w:.2} dB"
                        ));
                    }
                }
                let (want, got) = (envelope(ratified, SAMPLE_RATE), envelope(at, RATE));
                let top = loudest(&want);
                let mut strays: Vec<f64> = (want.iter().zip(&got))
                    .filter(|(w, _)| **w > top - FLOOR_DB)
                    .map(|(w, g)| (g - w).abs())
                    .collect();
                strays.sort_by(f64::total_cmp);
                let stray = strays[(strays.len() - 1) * 9 / 10];
                if !stray.is_finite() || stray > envelope_db {
                    off.push(format!(
                        "{on:?} {lane:?}: the envelope strays {stray:.2} dB"
                    ));
                }
            }
        }
        assert!(
            off.is_empty(),
            "the song plays apart at {RATE} Hz: {off:#?}"
        );
    }
}
