//! A run's songs, one after another: each note struck into its lane's ring
//! as the render reaches its onset, and each song played through chains of
//! its own, which ring on past its last bar until they rest.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use super::lanes::{Automation, Chain, Duck, Sweep};
use super::master::lane_gain;
use super::plate::{self, Plate};
use super::rain::{self, RAIN_RAMP_BARS};
use super::ramp::{Ramp, Shape};
use super::shifter::Shifter;
use super::widener::Widener;
use super::{BLOCK, LANES};
use crate::Controls;
#[cfg(test)]
use crate::compose::spans_a_form;
use crate::compose::{
    ANTICIPATION_S, Chair, FilterPoint, Form, Lane, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR, Score,
    kicks, song,
};
use crate::dsp::{NoiseStream, SAMPLE_RATE, splitmix_draw};
use crate::songs::{SONGS, SongFile, written_in};
use crate::style::Style;
use crate::synth::{Dipped, Part, WowFlutter, bar_onset, crackle_pop, part, samples_at};

/// How long, in beats, the level of a lane that plays on takes to reach the one
/// a latch asks for. Opinion.
const LEVEL_RAMP_BEATS: f32 = 1.0;

/// Song `k`'s seed, which strikes its score and seeds its noise, whatever played
/// before it.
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

/// Every song written for `style`, by name, each as a run of it alone.
pub fn written_songs(style: &'static Style) -> Vec<(&'static str, Run)> {
    let run = |file: &'static SongFile| (file.name, Run::Written(read_listed(file), 0));
    written_in(style).into_iter().map(run).collect()
}

/// Where a performance's songs come from.
#[derive(Clone, Debug)]
pub enum Run {
    /// Those a seed picks among the songs listed.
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
/// controls then, and on the songs played before it.
#[derive(Clone, Debug)]
pub struct Queue {
    run: Run,
    /// How many songs it has given.
    given: u64,
    /// Every song listed, the one heard longest ago first, so a day comes back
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
        let (name, song) = match &self.run {
            Run::Written(song, _) => (None, Arc::clone(song)),
            Run::Seed(_) => {
                let file = self.longest_unheard(controls);
                (Some(file.name), read_listed(file))
            }
        };
        Pick {
            name,
            song,
            seed,
            controls,
        }
    }

    /// The song listed that `controls` play and that was heard longest ago, which
    /// now is the last heard.
    fn longest_unheard(&mut self, controls: Controls) -> &'static SongFile {
        let plays = |song: &&SongFile| song.style().is_some_and(|style| style.plays(controls));
        let at = self.songs.iter().position(plays);
        let song = (self.songs).remove(at.expect("a test finds each time of day and style a song"));
        self.songs.push(song);
        song
    }
}

/// A song a [`Queue`] gives, yet to be struck.
#[derive(Debug)]
pub struct Pick {
    name: Option<&'static str>,
    song: Arc<song::WrittenSong>,
    /// The song's own seed.
    seed: u64,
    /// What its first bar latches.
    controls: Controls,
}

impl Pick {
    /// The listed song's name, or `None` for one a run was handed.
    pub fn name(&self) -> Option<&'static str> {
        self.name
    }

    /// The score it plays.
    pub fn score(&self) -> Score {
        self.song.strike(self.seed)
    }

    /// The form it plays: the one it is written in, with no fade and no filter
    /// where its first bar's intensity plays no beat. There either thins a band
    /// already without its kit, and the judge's Empty takes heard either over an
    /// end as worse (the figures are in the PR that made this rule, #30).
    pub fn form(&self) -> Form {
        let form = self.song.form().clone();
        let sound = &self.song.style().sound;
        if lane_gain(sound, Lane::Drums, self.controls.intensity) > 0.0 {
            form
        } else {
            form.unedged()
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

/// A lane the plate hears, and the mid of its return to it at unity.
pub(crate) struct WetLane {
    pub(crate) lane: Lane,
    pub(crate) dry: Vec<f32>,
    pub(crate) returned: Vec<f32>,
}

/// Each lane `pick` sends the plate, over the song's first `frames` frames, and
/// its return, on a plate of its own that no kick dips: the tools read it in the
/// empty room, where none sounds. The plate is linear, so there the returns at
/// their sends sum to the song's. A return's side cancels on the fold they read.
pub(crate) fn wet_lanes(pick: &Pick, frames: usize) -> Vec<WetLane> {
    let mut song = Song::new(pick, SAMPLE_RATE);
    let mut lanes: Vec<(Plate, WetLane)> = (Lane::ALL.into_iter())
        .filter(|&lane| plate::send(lane).is_some())
        .map(|lane| {
            let alone = Plate::new(SAMPLE_RATE);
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
        let n = BLOCK.min(frames - song.played);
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
            alone.process(sum, &mut wet);
            dry.extend(sum.iter().map(|&x| x as f32));
            let [left, right] = &wet;
            returned.extend(left.iter().zip(right).map(|(l, r)| l.midpoint(*r) as f32));
        }
    }
    lanes.into_iter().map(|(_, wet_lane)| wet_lane).collect()
}

/// Where a song's bars and its form's parts fall, in frames.
struct Window {
    /// Each bar's first frame in the song, and the song's length.
    bars: Vec<usize>,
    len: usize,
    /// How far before its line a bar latches.
    anticipation: usize,
    /// The frames the form's intro, body and outro span.
    parts: [Range<usize>; 3],
}

impl Window {
    fn new(score: &Score, form: &Form, sr: u32) -> Self {
        let len = samples_at(score.secs(), sr);
        // a bar's line, the end of the song past its last bar
        let at = |bar: usize| {
            if bar < form.bars() {
                bar_onset(bar, score.bar_s(), sr)
            } else {
                len
            }
        };
        let span = |bars: Range<usize>| at(bars.start)..at(bars.end);
        Self {
            bars: (0..form.bars()).map(at).collect(),
            len,
            anticipation: samples_at(ANTICIPATION_S, sr),
            parts: form.parts().map(span),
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

    /// The bar a note on frame `at` belongs to: the one whose latch frame is the
    /// last at or before it, as a latch hears it.
    fn bar_of(&self, at: usize) -> usize {
        self.bars.partition_point(|&line| self.latch_of(line) <= at) - 1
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
    /// How far behind the song its tape's head reads on each frame.
    lags: Vec<f64>,
    /// The gain on each frame of each lane a kick moves.
    dips: Dipped<Vec<f64>>,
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
            lags: block(),
            dips: Dipped {
                melodic: block(),
                bass: block(),
            },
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
    /// Whether every song plays its form unedged, for a test of a mechanism a
    /// fade or a filter would move.
    #[cfg(test)]
    unedged: bool,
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
            unedged: false,
        }
    }

    /// A schedule whose every song plays its form [`unedged`](Form::unedged), for
    /// a test of a mechanism a fade or a filter would move.
    #[cfg(test)]
    pub(crate) fn unedged(queue: impl Into<Queue>, sr: u32) -> Self {
        Self {
            unedged: true,
            ..Self::new(queue, sr)
        }
    }

    /// The next song, as it plays under `controls`, its first bar latching them.
    fn next_song(&mut self, controls: Controls) -> Song {
        let pick = self.queue.next(controls);
        let form = pick.form();
        #[cfg(test)]
        let form = if self.unedged { form.unedged() } else { form };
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
    /// Where its bars and its form's parts fall.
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
    /// How long a level ramps, in frames.
    level_ramp: usize,
    /// Whether each lane plays the notes struck in the latched bar.
    present: [bool; LANES],
    /// Each lane's gain into the mix, whose ramps all end within the song,
    /// so its tails ring on at the level it ended on.
    levels: [Ramp; LANES],
    /// The rain, the sweep and the tape's wow and flutter the chains play
    /// under, and how long rain takes to arrive, in frames.
    automation: Automation,
    rain_ramp: usize,
    duck: Duck,
    /// The song's plate, which rings out with its tails.
    plate: Plate,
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

/// `plate`'s return to `sent` into `wet`, dipping as the lanes it hears do, or
/// its tail fills their dip back in.
fn return_dipped(
    plate: &mut Plate,
    sent: &[f64],
    dips: &Dipped<Vec<f64>>,
    wet: &mut [Vec<f64>; 2],
) {
    plate.process(sent, wet);
    for channel in wet {
        scale(channel, &dips.melodic);
    }
}

/// Multiplies each frame of `buf` by the gain at its index.
fn scale(buf: &mut [f64], gains: &[f64]) {
    for (x, gain) in buf.iter_mut().zip(gains) {
        *x *= gain;
    }
}

/// Whether a form's fades move `lane`: they do every lane but the crackle, which
/// plays through each, one song into the next.
fn fades(lane: Lane) -> bool {
    lane != Lane::Texture
}

/// The level of `form`'s music lanes through its edges in `window`: a fade
/// rises from silence across the intro, or falls to it across the outro,
/// linear in level as the playlists' are (LOFI-BIBLE R11).
fn edges(form: &Form, window: &Window) -> [Ramp; 2] {
    let [intro, _, outro] = window.parts.clone();
    let mut entry = Ramp::held(1.0, Shape::Linear);
    if form.fades_in() {
        entry = Ramp::held(0.0, Shape::Linear);
        entry.toward(intro.start, 1.0, intro.len());
    }
    let mut exit = Ramp::held(1.0, Shape::Linear);
    if form.fades_out() {
        exit.toward(outro.start, 0.0, outro.len());
    }
    [entry, exit]
}

/// `form`'s filter in `window`, whose beats last `beat_s`, if it has one.
fn sweep(form: &Form, window: &Window, beat_s: f32, sr: u32) -> Option<Sweep> {
    let points = form
        .filter()
        .iter()
        .map(|&FilterPoint { step, corner_hz }| {
            let line = window.line(step / SIXTEENTHS_PER_BAR);
            let into = (step % SIXTEENTHS_PER_BAR) as f32 * SIXTEENTH_BEATS;
            (line + samples_at(into * beat_s, sr), corner_hz)
        });
    let points: Vec<_> = points.collect();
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
        let kicks = (kicks(&score.drums).into_iter()).map(|at| samples_at(at, sr));
        let duck = Duck::new(kicks, score.style.sound.duck_db, sr);
        let level_ramp = samples_at(LEVEL_RAMP_BEATS * score.beat_s(), sr);
        // the tape's wow draws after the cues and the crackle, so it moves none
        // of their draws
        let automation = Automation::new(
            controls.rain,
            sweep(&form, &window, score.beat_s(), sr),
            WowFlutter::new(&mut noise),
        );
        let chains = Lane::ALL.map(|lane| Chain::new(&score, lane, sr));
        let gains = (Lane::ALL)
            .map(|lane| f64::from(lane_gain(&score.style.sound, lane, controls.intensity)));
        Self {
            edges: edges(&form, &window),
            latched: 1,
            level_ramp,
            automation,
            rain_ramp: samples_at(RAIN_RAMP_BARS * score.bar_s(), sr),
            widener: Widener::new(score.style.sound.melodic_side_db, sr),
            shifter: Shifter::new(sr),
            duck,
            plate: Plate::new(sr),
            score,
            window,
            sr,
            played: 0,
            cues,
            rings: Default::default(),
            chains,
            crackle,
            present: gains.map(|gain| gain > 0.0),
            levels: gains.map(|gain| Ramp::held(gain, Shape::Db)),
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

    /// Latches `controls` for the next bar, on its latch frame: a lane whose gain
    /// is 0 is absent and holds its level, one that enters is at its gain at
    /// once, one that plays on ramps to it, and the rain ramps to theirs.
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
            let enters = !*present;
            *present = gain > 0.0;
            if *present {
                // nothing of it still rings: only the drums sit a room out, for a
                // bar or more, and no hit lasts one
                let ramp = if enters { 0 } else { self.level_ramp };
                level.toward(at, gain, ramp);
            } else {
                level.hold(at);
            }
        }
        (self.automation).latch(at, controls.rain, self.rain_ramp);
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
    /// those frames of each lane, through its chain, dipped under the kicks and
    /// at its gain, into `sums`, its plate's mid into `plates` and its side, the
    /// widened lanes' and the plate's, turned, into `side`, working in `scratch`.
    fn play(&mut self, buses: &mut Buses, scratch: &mut Scratch, n: usize) {
        let Buses { sums, plates, side } = buses;
        let Scratch {
            lane: buf,
            gains,
            work,
            lags,
            dips,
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
        self.automation.lags(self.played, n, self.sr, lags);
        (self.duck).over(self.played, n, self.present[Lane::Drums as usize], dips);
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
            (self.chains[i]).process(buf, self.played, &self.automation, lags, work);
            if let Some(dips) = dips.of(lane) {
                scale(buf, dips);
            }
            // the lane at its gain, once: what both its sum and its send hear
            gains.resize(n, 0.0);
            self.gain_over(i, self.played, (edge, edged), gains);
            scale(buf, gains);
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
        return_dipped(&mut self.plate, sent, dips, wet);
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
            && self.plate.at_rest()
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
                let onsets = part(score, lane, chair).onsets(sr);
                (onsets.into_iter().enumerate())
                    .filter(move |&(_, at)| form.chair(window.bar_of(at)) == chair)
                    .map(move |(event, at)| Cue { at, chair, event })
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
    /// `voice` gives its onset, or silent if there is no `voice`: the lane is
    /// absent. A silent hit still draws its noise, so no later hit's draws move;
    /// no other note draws any, so it needs no synthesis.
    fn strike(
        &mut self,
        parts: &[Part<'_>; Chair::ALL.len()],
        from: usize,
        to: usize,
        ring: &mut Ring,
        voice: Option<&dyn Fn(usize) -> f32>,
        sr: u32,
    ) {
        while let Some(&Cue { at, chair, event }) = self.order.get(self.struck)
            && at < to
        {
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
const UNITY: [f64; LANES] = [1.0; LANES];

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

/// Whether `picks` span a form, so an invariance proven over them is proven over
/// one.
#[cfg(test)]
fn span_a_form(picks: &[Pick]) -> Result<(), String> {
    let forms: Vec<Form> = picks.iter().map(Pick::form).collect();
    spans_a_form(&forms)
}

/// The seed whose `picks` span a form in the fewest frames: a fixture chosen by
/// the property its proof needs, so a song added or changed re-picks it.
#[cfg(test)]
pub(crate) fn spanning_seed<P: AsRef<[Pick]>>(picks: impl Fn(u64) -> P) -> u64 {
    (0..64)
        .map(|seed| (seed, picks(seed)))
        .filter(|(_, picks)| span_a_form(picks.as_ref()).is_ok())
        .min_by_key(|(_, picks)| picks.as_ref().iter().map(Pick::frames).sum::<usize>())
        .expect("a seed's songs span a form")
        .0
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
/// rest at full level, no edge moving it and no kick ducking it.
#[cfg(test)]
pub(crate) fn lane_alone(score: &Score, lane: Lane, frames: usize) -> Vec<f32> {
    let levels = Lane::ALL.map(|its| f64::from(u8::from(its == lane)));
    let form = Form::plain(score.bars);
    let mut song =
        Song::of(score.clone(), form, 0, Controls::default(), SAMPLE_RATE).at_levels(levels);
    let stem = &play_to(&mut song, frames)[lane as usize];
    stem.iter().map(|&x| x as f32).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::compose::song::tests::{DIPS, OPENS, song, test_score};
    use crate::compose::{DrumKind, HAT_JITTER_S, Hit, Instrument, assert_golden};
    use crate::dsp::gain_of_db;
    use crate::stream::lanes::{COEFF_BLOCK, SIDECHAIN_ATTACK_S};
    use crate::stream::master::TIER_INTENSITIES;
    use crate::style::{HIPHOP, SLEEP, TimeOfDay, UNEVEN_LANES};
    use crate::synth::AUDIBLE_STEP_DB;

    /// The first song `queue` gives under `c` at `sr`, its form
    /// [`unedged`](Form::unedged).
    fn unedged_song(queue: impl Into<Queue>, c: Controls, sr: u32) -> Song {
        let pick = first(queue, c);
        let form = pick.form().unedged();
        Song::with_form(&pick, form, sr)
    }

    /// `lane`'s gain in `song` where a bar of it latches `controls`.
    fn gain_under(song: &Song, lane: Lane, controls: Controls) -> f64 {
        f64::from(lane_gain(&song.score.style.sound, lane, controls.intensity))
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
    fn the_crackle_is_the_one_lane_no_edge_tape_or_widener_plays() {
        // the edges, the voices' parts, the chains and the widener each name the
        // crackle, and a sweep handed to it would be lost
        for &style in Style::ALL {
            let c = Controls::default().with_style(style);
            let song = Song::new(&first(1, c), SAMPLE_RATE);
            for (lane, chain) in Lane::ALL.iter().zip(&song.chains) {
                let crackle =
                    matches!(part(&song.score, *lane, Chair::First), Part::Crackle { .. });
                assert_eq!(fades(*lane), !crackle, "{style:?}: {lane:?}");
                let chain = matches!(chain, Chain::Crackle { .. });
                assert_eq!(chain, crackle, "{lane:?}'s chain");
                let filtered = song.score.style.sound.filtered.contains(lane);
                // which of the others it moves is its style's choice
                assert!(!(filtered && crackle), "{style:?}'s filter");
                let mut spread = [0.0];
                let width = song.score.style.sound.melodic_side_db;
                Widener::new(width, SAMPLE_RATE).spread(*lane, &[1.0], &mut spread);
                assert_eq!(spread == [0.0], crackle, "{lane:?}'s side");
            }
        }
    }

    /// A round is every song of the time of day's styles and no other: night's below
    /// dusk, day's from it.
    #[test]
    fn a_time_of_day_plays_every_song_of_its_styles_and_no_other() {
        let at = |daylight| Controls::default().with_daylight(daylight);
        let (day, night) = (at(Controls::DUSK), at(Controls::DUSK.next_down()));
        for (controls, time_of_day) in [(day, TimeOfDay::Day), (night, TimeOfDay::Night)] {
            let its = || (Style::ALL.iter()).filter(|style| style.time_of_day == time_of_day);
            let listed: BTreeSet<&str> = (its())
                .flat_map(|style| written_in(style))
                .map(|song| song.name)
                .collect();
            let mut queue = Queue::from(1);
            let round = Vec::from_iter((0..listed.len()).map(|_| queue.next(controls)));
            let heard: BTreeSet<&str> = round.iter().filter_map(Pick::name).collect();
            assert!(!listed.is_empty(), "{time_of_day:?} plays nothing");
            assert_eq!(heard, listed, "{time_of_day:?}");
        }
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

    /// The day's songs come round in one order, each heard once before any comes
    /// back, and seeds part in that order. The night's between them move none.
    #[test]
    fn a_day_comes_back_to_its_songs_where_the_last_one_left_them() {
        const DAY_SONGS: usize = 10;
        const NIGHT_SONGS: usize = 12;
        let day = Controls::default();
        let night = day.with_daylight(0.0);
        let of_day = Style::ALL
            .iter()
            .filter(|style| style.time_of_day == TimeOfDay::Day);
        let n = of_day.flat_map(|style| written_in(style)).count();
        let heard = |seed: u64, night_songs: usize| -> Vec<&str> {
            let mut queue = Queue::from(seed);
            let mut heard = Vec::new();
            while heard.len() < 3 * n {
                if heard.len().is_multiple_of(DAY_SONGS) {
                    for _ in 0..night_songs {
                        queue.next(night);
                    }
                }
                heard.push(queue.next(day).name().expect("the day's are listed"));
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
        assert_eq!(
            super::first(written(5), c).frames(),
            samples_at(first.secs(), SAMPLE_RATE)
        );
    }

    #[test]
    fn a_written_song_plays_the_style_it_was_read_in_by_night_too() {
        let night = Controls::default().with_daylight(Controls::DUSK.next_down());
        assert_eq!(first(written(5), night).score().style, &HIPHOP);
    }

    #[test]
    fn a_written_song_with_no_beat_has_no_fade_or_filter() {
        let form = |tier| {
            let c = Controls::default().with_intensity(TIER_INTENSITIES[tier]);
            first(written(5), c).form()
        };
        let (empty, busy) = (form(0), form(2));
        assert!(busy.edged() && !empty.edged());
        assert_eq!(empty.parts(), busy.parts());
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
        let mut schedule = Schedule::unedged(run, SAMPLE_RATE);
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
        const AT_S: f32 = 10.3;
        let c = Controls::default();
        let mut later = Queue::from(5);
        later.next(c);
        let lags = [5.into(), later, 6.into()].map(|queue| {
            let (song, mut lags) = (unedged_song(queue, c, SAMPLE_RATE), Vec::new());
            (song.automation).lags(samples_at(AT_S, SAMPLE_RATE), 1, SAMPLE_RATE, &mut lags);
            lags
        });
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
            let song = unedged_song(3, c, SAMPLE_RATE);
            for ((lane, present), level) in Lane::ALL.iter().zip(song.present).zip(&song.levels) {
                let gain = gain_under(&song, *lane, c);
                assert_eq!(present, gain > 0.0, "{lane:?} at {intensity}");
                assert_eq!(level.at(0), gain, "{lane:?} at {intensity}");
            }
        }
    }

    #[test]
    fn a_silent_hit_draws_the_noise_it_would_have_played() {
        let [mut empty, mut moderate] = [0.0, 0.5].map(|intensity| {
            unedged_song(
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
        let bars = first(written(2), empty).bar_frames();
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

    /// From an empty room, and from one the drums have just left. Only they sit a
    /// room out: a lane whose notes ring on longer than a bar would click as it
    /// came back.
    #[test]
    fn a_lane_enters_at_the_gain_of_the_room_it_enters() {
        let room =
            |style, intensity| (Controls::default().with_style(style)).with_intensity(intensity);
        for &style in Style::ALL {
            let sits_out = |lane| {
                TIER_INTENSITIES
                    .map(|tier| lane_gain(&style.sound, lane, tier))
                    .contains(&0.0)
            };
            let mut sitting = Lane::ALL.into_iter().filter(|&lane| sits_out(lane));
            assert!(sitting.all(|lane| lane == Lane::Drums), "{style:?}");
            for before in [0.0, 0.5] {
                for intensity in [0.1, 0.5, 1.0] {
                    let c = room(style, intensity);
                    let mut song = unedged_song(4, room(style, before), SAMPLE_RATE);
                    for asked in [room(style, 0.0), c] {
                        song.played = song.next_latch().expect("a bar to latch");
                        song.latch(asked);
                    }
                    assert_eq!(
                        song.gain(drums(), song.played),
                        gain_under(&song, Lane::Drums, c),
                        "{style:?}, {before} to 0 to {intensity}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_levels_ramp_lands_on_its_target_one_beat_from_its_latch() {
        let (seed, moderate) = (4, Controls::default());
        let busy = moderate.with_intensity(1.0);
        let bars = first(seed, moderate).bar_frames();
        let latch = bars[3] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
        let (run, _) = latched(seed, moderate, &[(bars[2], busy)], latch + 1);
        let song = run.song.as_ref().expect("a song plays");
        let gain = |n: usize| song.gain(drums(), n);
        let beat = samples_at(song.score.beat_s(), SAMPLE_RATE);
        let [from, to] = [moderate, busy].map(|c| gain_under(song, Lane::Drums, c));
        assert_eq!(gain(latch), from);
        assert!(gain(latch + beat - 1) < to, "the ramp ends early");
        assert_eq!(gain(latch + beat), to);
    }

    #[test]
    fn the_last_bars_level_ramps_end_within_the_song() {
        for seed in 0..8 {
            for &style in Style::ALL {
                let start = Controls::default().with_style(style);
                let into = start.with_intensity(1.0);
                let mut song = unedged_song(seed, start, SAMPLE_RATE);
                // a latch reads the frame it falls on, never what has sounded
                while let Some(at) = song.next_latch() {
                    song.played = at;
                    let last = song.latched + 1 == song.window.bars.len();
                    song.latch(if last { into } else { start });
                }
                let ends = song.levels.iter().map(Ramp::end);
                assert!(
                    ends.clone().all(|end| end <= song.window.len),
                    "{style:?} {seed}: ramps end at {:?}, past {}",
                    ends.collect::<Vec<_>>(),
                    song.window.len
                );
            }
        }
    }

    #[test]
    fn rain_leaves_the_score_its_tempo_and_its_bars_alone() {
        for seed in 0..8 {
            for &style in Style::ALL {
                let c = Controls::default().with_style(style);
                let wet = c.with_rain(1.0);
                assert_eq!(
                    first(seed, wet).score(),
                    first(seed, c).score(),
                    "{style:?} {seed}"
                );
                let [wet, c] = [wet, c].map(|c| first(seed, c).bar_frames());
                assert_eq!(wet, c, "{style:?} {seed}");
            }
        }
    }

    #[test]
    fn a_rain_latch_turns_the_sparkle_down_and_the_pad_up_over_its_ramp() {
        let (seed, empty) = (3, Controls::default().with_intensity(0.0));
        let bars = first(seed, empty).bar_frames();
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
        let bars = first(seed, c).bar_frames();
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
        let to = first(written(1), c).bar_frames()[2];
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
        let kick_first = written_with(&[("kick 3: 0 10", "kick 1: 0\nkick 3: 0 10")], 6);
        let c = Controls::default();
        let [mut dry, mut wet] =
            [0.0, 1.0].map(|rain| unedged_song(kick_first.clone(), c.with_rain(rain), SAMPLE_RATE));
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
        let bars = first(seed, c).bar_frames();
        let len = first(seed, c).frames();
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

    #[test]
    fn a_latch_that_asks_for_nothing_new_leaves_every_ramp_settled() {
        for c in [
            Controls::default(),
            Controls::default().with_daylight(0.25).with_rain(0.6),
            Controls::default().with_intensity(0.0),
        ] {
            let bars = first(1, c).bar_frames();
            let latch = bars[5] - samples_at(ANTICIPATION_S, SAMPLE_RATE);
            let (run, _) = latched(1, c, &[], latch + 1);
            let song = run.song.as_ref().expect("a song plays");
            let ends: Vec<usize> = (song.levels.iter().map(Ramp::end))
                .chain([song.automation.rain().end()])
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
        let bars = first(written(0), busy).bar_frames();
        let (_, kept) = latched(written(0), busy, &[], bars[bars.len() - 1]);
        let onsets: Vec<usize> = (unedged_song(written(0), busy, SAMPLE_RATE).cues[drums()].order)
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
        let song = run.song.as_ref().expect("a song plays");
        let level = &song.levels[drums()];
        let held = gain_under(song, Lane::Drums, busy);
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
        let mut early = Vec::new();
        for seed in 0..64 {
            let song = Song::new(&first(written(seed), Controls::default()), SAMPLE_RATE);
            // nearer a bar line than any onset the bar before plays late, which
            // another song may strum or swing up to
            let window = samples_at(song.score.beat_s() / 8.0, SAMPLE_RATE);
            for (lane, cues) in Lane::ALL.iter().zip(&song.cues) {
                for &Cue { at, .. } in &cues.order {
                    // the song's end line too, the next song's first
                    let mut lines = song.window.bars.iter().chain([&song.window.len]);
                    if let Some(&line) = lines.find(|&&line| line > at)
                        && line - at < window
                        && line - at > anticipation
                    {
                        early.push(format!("seed {seed} {lane:?}: {} frames early", line - at));
                    }
                }
            }
        }
        assert!(
            early.is_empty(),
            "onsets before their bar's latch frame: {early:#?}"
        );
    }

    /// A drum struck on a bar's line, however early, plays in the bar it opens
    /// and not in the one before, where the listener may have the drums out.
    #[test]
    fn a_drum_on_a_bars_line_plays_in_the_bar_it_opens() {
        const BAR: usize = 4;
        let written = song(&[]);
        for kind in DrumKind::ALL {
            let mut score = written.strike(0);
            score.drums = vec![Hit {
                at: BAR as f32 * score.bar_s() - HAT_JITTER_S / 2.0,
                kind,
                gain: 1.0,
            }];
            let window = Window::new(&score, written.form(), SAMPLE_RATE);
            let onsets = part(&score, Lane::Drums, Chair::First).onsets(SAMPLE_RATE);
            let bars: Vec<usize> = onsets.iter().map(|&at| window.bar_of(at)).collect();
            assert_eq!(bars, [BAR], "{kind:?}");
        }
    }

    #[test]
    fn a_run_plays_each_songs_score() {
        for &style in Style::ALL {
            let c = Controls::default().with_style(style);
            let (mut run, mut queue) = (Schedule::new(6, SAMPLE_RATE), Queue::from(6));
            for k in 0..3 {
                run.start_song_at(c, UNITY);
                let played = run.song.as_ref().map(|song| &song.score);
                assert_eq!(
                    played,
                    Some(&queue.next(c).score()),
                    "song {k} of {style:?}"
                );
            }
        }
    }

    #[test]
    fn the_side_is_the_widened_lanes_and_the_plates_side_turned() {
        let (c, sr) = (Controls::default(), SAMPLE_RATE);
        let mut run = Schedule::unedged(written(2), sr);
        run.start_song_at(c, UNITY);
        let phrase = phrase_len(&run, sr);
        // the same song's parts, unplayed
        let mut parts = unedged_song(written(2), c, sr);
        let (mut spread, mut send, mut side) = (Vec::new(), Vec::new(), Vec::new());
        while side.len() < phrase {
            run.play(BLOCK.min(phrase - side.len()));
            spread.extend(widened(&mut parts.widener, run.sums()));
            send.extend((0..run.side().len()).map(|k| sent(run.sums(), k)));
            side.extend_from_slice(run.side());
        }
        let mut want = vec![0.0; phrase];
        parts.widener.process(&spread, &mut want);
        let Scratch {
            mut dips, mut wet, ..
        } = Scratch::new();
        parts.duck.over(0, phrase, true, &mut dips);
        return_dipped(&mut parts.plate, &send, &dips, &mut wet);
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
        let (c, sr) = (Controls::default(), SAMPLE_RATE);
        // a song that hands its comp on, opens under its filter, and ends at its
        // full level, so its tails cross the join into the next one's opening
        let twice = written_with(&[("outro 2 fade", "outro 2")], 0);
        let picks = picks(twice.clone(), [c; 2]);
        span_a_form(&picks[..1]).unwrap();
        // levels that differ in every lane, so a tail heard at the next
        // song's levels shows
        let levels = [UNITY, [0.5; LANES]];
        let mut run = Schedule::new(twice, sr);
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

    /// Every bar frame and every cue of the test song's first two rounds, so a
    /// window that moves a note moves this. The frames are exact-rounded f32
    /// products, so they hold on every platform.
    #[test]
    fn a_song_plays_every_cue_where_it_did() {
        const FRAMES_GOLDEN: u64 = 0x566e_2c1a_e686_e2e9;
        let mut words: Vec<u64> = Vec::new();
        for pick in picks(written(0), [Controls::default(); 2]) {
            let song = Song::new(&pick, SAMPLE_RATE);
            words.push(song.window.len as u64);
            words.extend(song.window.bars.iter().map(|&b| b as u64));
            for cues in &song.cues {
                words.push(cues.order.len() as u64);
                for &Cue { at, event, .. } in &cues.order {
                    words.extend([at as u64, event as u64]);
                }
            }
        }
        assert_golden(words, FRAMES_GOLDEN);
    }

    /// The index of `lane` in [`Lane::ALL`].
    fn index(lane: Lane) -> usize {
        Lane::ALL.iter().position(|&l| l == lane).expect("a lane")
    }

    /// A bar the form hands on strikes its song's second comp, its notes on
    /// its instrument, and moves nothing before the first handed bar: with no comp
    /// before the hand-off, the handed bars sound as in a song whose first comp
    /// plays the second's notes there.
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
        let handed = 6..10;
        let mut hands = Form::plain(score.bars);
        hands.seat(Chair::Second, handed.clone());
        let mut song = song_of(&score, hands.clone());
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
            onsets.into_iter().filter(|&at| in_span(at)).collect()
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
        let mut whole = song_of(&score, Form::plain(score.bars));
        let [got, want] = [&mut song, &mut whole].map(|song| play_to(song, next)[comp].clone());
        assert_eq!(
            got[..latch],
            want[..latch],
            "a bar before the hand-off moved"
        );
        // no first comp's note rings into the hand-off
        let [first, second] = [Chair::First, Chair::Second].map(|chair| chair as usize);
        score.comps[first].notes.clear();
        let mut handed_off = song_of(&score, hands);
        score.comps[first] = score.comps[second].clone();
        let from_s = handed.start as f32 * score.bar_s() - ANTICIPATION_S;
        score.comps[first].notes.retain(|note| note.at >= from_s);
        let mut seconds = song_of(&score, Form::plain(score.bars));
        let [got, want] =
            [&mut handed_off, &mut seconds].map(|song| play_to(song, next)[comp].clone());
        assert!(
            want[latch..].iter().any(|&x| x != 0.0),
            "the second comp is silent"
        );
        assert_eq!(got, want, "the handed bars played another comp");
    }

    #[test]
    fn a_song_plays_each_of_its_notes_once() {
        let c = Controls::default();
        let song = Song::new(&first(written(0), c), SAMPLE_RATE);
        let (score, bars) = (&song.score, first(written(0), c).form().bars());
        assert_eq!(score.bars, bars);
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

    /// The plate's return dips with its lanes, its mid and its side, or its
    /// tail fills their dip back in: a kick off the bar line, against the
    /// plate at the same frames with the drums absent, the widened lanes' side
    /// taken out, so the plate's is the side left.
    #[test]
    fn the_plate_return_dips_under_a_kick() {
        let sr = SAMPLE_RATE;
        let play = |levels: [f64; LANES]| {
            let mut song = unedged_song(written(0), Controls::default(), sr).at_levels(levels);
            let bar = samples_at(song.score.bar_s(), sr);
            let kick = (song.score.kicks())
                .map(|at| samples_at(at, sr))
                .find(|&kick| kick > bar && kick % bar > bar / 4)
                .expect("a kick off the bar line");
            let end = kick + samples_at(0.05, sr);
            let (mut mid, mut side, mut spread) = (Vec::new(), Vec::new(), Vec::new());
            let (mut buses, mut buf) = (Buses::new(), Scratch::new());
            let mut widener = Widener::new(song.score.style.sound.melodic_side_db, sr);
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

    /// The test song in [`UNEVEN_LANES`].
    fn uneven_song() -> Song {
        let score = test_score(&UNEVEN_LANES);
        let form = Form::plain(score.bars);
        Song::of(score, form, 0, Controls::default(), SAMPLE_RATE)
    }

    /// The frames each kick of `song`'s first phrase has its lanes lowest on.
    fn bottoms(song: &Song) -> Vec<usize> {
        let phrase_s = song.score.phrase_secs();
        let kicks = song.score.kicks().take_while(|&at| at < phrase_s);
        kicks
            .map(|at| samples_at(at, SAMPLE_RATE) + samples_at(SIDECHAIN_ATTACK_S, SAMPLE_RATE))
            .collect()
    }

    /// The level of each lane but the drums, which make the dip, at a kick's
    /// bottom is its level with no beat, down by what its style's record says.
    #[test]
    fn a_lane_dips_as_far_as_its_record_says() {
        let bottoms = bottoms(&uneven_song());
        let to = bottoms.last().expect("a kick") + 1;
        let mut unbeaten = UNITY;
        unbeaten[index(Lane::Drums)] = 0.0;
        let [ducked, free] =
            [UNITY, unbeaten].map(|levels| play_to(&mut uneven_song().at_levels(levels), to));
        let depths = UNEVEN_LANES.sound.duck_db;
        for (lane, db) in [
            (Lane::Pad, depths.melodic),
            (Lane::Sparkle, depths.melodic),
            (Lane::Comp, depths.melodic),
            (Lane::Bass, depths.bass),
            (Lane::Texture, 0.0),
        ] {
            let floor = gain_of_db(f64::from(-db));
            let (ducked, free) = (&ducked[index(lane)], &free[index(lane)]);
            let sounding = || bottoms.iter().filter(|&&n| free[n] != 0.0);
            assert!(sounding().next().is_some(), "{lane:?} is silent at each");
            for &n in sounding() {
                assert_eq!(ducked[n], free[n] * floor, "{lane:?} at frame {n}");
            }
        }
    }

    /// The plate's return dips as far as every lane it hears, or a lane's tail
    /// would fill its dip back in.
    #[test]
    fn the_plates_return_dips_as_far_as_its_lanes() {
        let mut song = uneven_song().at_levels(UNITY);
        let to = bottoms(&song).last().expect("a kick") + 1;
        let (mut buses, mut buf) = (Buses::new(), Scratch::new());
        let (mut plate, mut free) = (Plate::new(SAMPLE_RATE), [Vec::new(), Vec::new()]);
        while song.played < to {
            let n = BLOCK.min(to - song.played);
            buses.reset(n);
            song.play(&mut buses, &mut buf, n);
            plate.process(&buf.send, &mut free);
        }
        let [ducked, free] =
            [buf.wet, free].map(|wet| wet.map(|channel| channel[channel.len() - 1]));
        assert!(free.iter().all(|&x| x != 0.0), "the plate is silent there");
        for lane in Lane::ALL {
            if plate::send(lane).is_some() {
                let db = UNEVEN_LANES.sound.duck_db.of(lane).expect("a dip");
                let floor = gain_of_db(f64::from(-db));
                assert_eq!(ducked, free.map(|x| x * floor), "{lane:?}");
            }
        }
    }

    #[test]
    fn a_song_plays_its_chords_as_wide_as_its_style_says() {
        let mut song = uneven_song();
        let mut spread = [0.0];
        song.widener.spread(Lane::Pad, &[1.0], &mut spread);
        let side_db = UNEVEN_LANES.sound.melodic_side_db;
        assert_eq!(spread, [gain_of_db(side_db)]);
    }

    /// A kick more than a beat from every chord's start, where the pad's
    /// attack would mask the dip.
    #[test]
    fn a_sidechained_lane_dips_under_a_kick() {
        let sr = SAMPLE_RATE;
        let mut song = unedged_song(written(0), Controls::default(), sr).at_levels(UNITY);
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
        let empty = Controls::default().with_intensity(0.0);
        assert_eq!(lane_gain(&HIPHOP.sound, Lane::Drums, empty.intensity), 0.0);
        let beaten = test_score(&HIPHOP);
        assert!(beaten.kicks().next().is_some(), "no kick to duck under");
        let mut unbeaten = beaten.clone();
        unbeaten.drums.clear();
        let mut songs = [beaten, unbeaten].map(|score| {
            let form = Form::plain(score.bars);
            Song::of(score, form, 0, empty, SAMPLE_RATE)
        });
        let end = songs[0].window.len;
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
        written_with(&[("intro 2\n", "intro 2 fade\n"), (OPENS, "")], 0)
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
    /// on.
    fn corners(song: &mut Song, to: usize) -> Vec<(usize, [Option<f32>; LANES])> {
        let (mut buses, mut buf) = (Buses::new(), Scratch::new());
        let mut out = Vec::new();
        while song.played < to {
            let n = COEFF_BLOCK.min(to - song.played);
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

    /// The corner the test song's filter shuts to.
    const SHUT_HZ: f32 = 800.0;

    #[test]
    fn a_filter_opens_to_each_lanes_own_corner() {
        let c = Controls::default();
        let form = first(written(0), c).form();
        assert_eq!(form.filter()[0].corner_hz, Some(SHUT_HZ));
        let mut song = Song::new(&first(written(0), c), SAMPLE_RATE);
        let own = song.chains.each_ref().map(Chain::tuned_hz);
        let body = song.window.line(form.intro());
        let got = corners(&mut song, body + BLOCK);
        for (i, lane) in Lane::ALL
            .iter()
            .enumerate()
            .filter(|(_, l)| **l != Lane::Texture)
        {
            let own = own[i].expect("a tape tunes");
            let path: Vec<f32> = got
                .iter()
                .map(|&(_, c)| c[i].expect("a tape tunes"))
                .collect();
            assert_eq!(path[0], SHUT_HZ.min(own), "{lane:?} opens from elsewhere");
            assert!(path.is_sorted(), "{lane:?} closes somewhere in the intro");
            assert_eq!(
                path[path.len() - 1],
                own,
                "{lane:?} never reaches its own corner"
            );
        }
    }

    #[test]
    fn a_filter_shuts_the_music_lanes_evenly_to_the_songs_end() {
        let c = Controls::default();
        // lower than the corner every other filter here shuts to
        let shut_hz = 450.0;
        let points = format!("filter 11: 0 open\nfilter 13: 0 {shut_hz}\n");
        let filtered = written_with(&[(DIPS, &points)], 0);
        let mut song = Song::new(&first(filtered, c), SAMPLE_RATE);
        let [_, _, outro] = song.window.parts.clone();
        let path = corners(&mut song, outro.end + COEFF_BLOCK);
        for (i, lane) in Lane::ALL
            .iter()
            .enumerate()
            .filter(|(_, l)| **l != Lane::Texture)
        {
            let octaves = |n: usize| f64::from(corner_at(&path, n, i) / shut_hz).log2();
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
    fn a_filter_reaches_each_point_on_its_sixteenth() {
        let c = Controls::default();
        // no point on a beat, so one rounded to its beat would show
        let dips = "filter 4: 1 open | 6 800\nfilter 5: 1 800 | 6 open\n";
        let points = [(OPENS, ""), (DIPS, dips)];
        let mut song = Song::new(&first(written_with(&points, 0), c), SAMPLE_RATE);
        let on = |bar: usize, step: usize| {
            let into = step as f32 * SIXTEENTH_BEATS * song.score.beat_s();
            song.window.bars[bar - 1] + samples_at(into, SAMPLE_RATE)
        };
        let [shuts, opens] = [4, 5].map(|bar| on(bar, 1)..on(bar, 6));
        let comp = index(Lane::Comp);
        let path = corners(&mut song, opens.end + 2 * COEFF_BLOCK);
        let own = corner_at(&path, shuts.start - COEFF_BLOCK, comp);
        // halfway to a point the corner is half its octaves down, short of the
        // block it is read once over: one that moved early would be past it
        let shut = f64::from(own / SHUT_HZ).log2();
        let a_block = shut * COEFF_BLOCK as f64 / shuts.len() as f64;
        for halfway in [&shuts, &opens].map(|way| way.start.midpoint(way.end)) {
            let down = f64::from(own / corner_at(&path, halfway, comp)).log2();
            assert!(
                (down - shut / 2.0).abs() <= a_block,
                "{down} octaves down of {shut} at frame {halfway}"
            );
        }
        assert_eq!(
            corner_at(&path, shuts.end + COEFF_BLOCK, comp),
            SHUT_HZ,
            "the filter never shut"
        );
        assert_eq!(
            corner_at(&path, opens.end + COEFF_BLOCK, comp),
            own,
            "the filter never opened again"
        );
    }

    #[test]
    fn every_lane_plays_through_the_edges_but_the_crackle() {
        let c = Controls::default();
        let mut faded = Song::new(&first(faded_both_ends(), c), SAMPLE_RATE).at_levels(UNITY);
        let ends = [(OPENS, ""), ("outro 2 fade", "outro 2")];
        let mut twin = Song::new(&first(written_with(&ends, 0), c), SAMPLE_RATE).at_levels(UNITY);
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
        assert!(form.fades_out());
        let mut faded = Song::new(&first(written(0), c), SAMPLE_RATE).at_levels(UNITY);
        let unfaded = written_with(&[("outro 2 fade", "outro 2")], 0);
        let mut twin = Song::new(&first(unfaded, c), SAMPLE_RATE).at_levels(UNITY);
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
        let automation = Automation::new(0.0, None, wow_flutter);
        let score = test_score(style);
        let mut chain = Chain::new(&score, Lane::Texture, sr);
        chain.process(&mut pops, 0, &automation, &[], &mut Vec::new());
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
        let levels_db: [f64; Style::ALL.len()] = [-59.2, -71.2, -59.2, -59.2];
        for (&style, level_db) in Style::ALL.iter().zip(levels_db) {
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
        let over_its_level = Vec::from_iter(Style::ALL.iter().map(|&style| {
            let score = test_score(style);
            let form = Form::plain(score.bars);
            let mut song = Song::of(score, form, 5, Controls::default(), sr).at_levels(alone);
            let played = play_to(&mut song, samples_at(10.0, sr));
            10.0 * energy(&played[index(Lane::Texture)]).log10() - style.sound.pop_peak_db
        }));
        for &db in &over_its_level {
            assert!(
                (db - over_its_level[0]).abs() < 1e-3,
                "the styles' pops stand {over_its_level:.3?} dB over their levels"
            );
        }
    }

    /// `score` played plain at `sr`: each lane's first phrase.
    fn lanes_at(score: &Score, sr: u32) -> [Vec<f32>; LANES] {
        let phrase = samples_at(score.phrase_secs(), sr);
        let form = Form::plain(score.bars);
        let mut song = Song::of(score.clone(), form, 0, Controls::default(), sr).at_levels(UNITY);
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
        // envelope at its 90th percentile, may stray between the rates (opinion):
        // the drums' noise is drawn apart, and the comp's guitar strays the most
        // of the voices (`a_note_at_96_khz_is_as_loud_as_at_the_ratified_rate`);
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
        for score in (Style::ALL.iter().copied()).flat_map(scores_on_every_instrument) {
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
