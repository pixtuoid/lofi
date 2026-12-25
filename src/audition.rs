//! Score access and per-lane stems for lofi's own tools (`tools/`, `bench/`
//! and `examples/`) to solo, mute and measure. Not a contract: any release may
//! change it.

use std::collections::VecDeque;
use std::ops::Range;

mod loudness;

pub use loudness::{channels, fold, gated_lufs, mono_lufs};
#[cfg(test)]
pub(crate) use loudness::{loudest_lufs, momentary_lufs};

pub use crate::compose::Lane;
pub use crate::compose::song::{Fault, KeyNote, WrittenSong, key_note};
pub use crate::compose::{BASS_LOW, Form, OCTAVE, Score, spans_a_form};
pub use crate::stream::master::{ROOM_LUFS, TIER_INTENSITIES};
pub use crate::stream::plate::wet as plate_wet;
pub use crate::stream::schedule::{
    Run, bar_frames, song_form, song_name, song_score, written_songs,
};
pub use crate::synth::samples_at;

use crate::style::{HIPHOP, SLEEP};

/// Each style's name, the tools' `--style` vocabulary, paired with a daylight
/// that plays it.
pub const STYLES: [(&str, f32); 2] = [(HIPHOP.name, 1.0), (SLEEP.name, 0.0)];

/// `db` decibels as an amplitude gain, as the engine converts them.
pub fn gain_of_db(db: f64) -> f64 {
    crate::dsp::gain_of_db(db)
}

use crate::dsp::SAMPLE_RATE;
use crate::perform::Probe;
use crate::stream::LANES;
use crate::stream::master::lookahead;
use crate::stream::schedule::{WetLane, song_seed, song_style, wet_lanes};
use crate::{Controls, Frame, Performance};

/// The song `text` writes in the style `controls` play, or what is wrong with
/// it.
///
/// # Errors
///
/// If a line of it doesn't read or doesn't fit the rest, a stroke may start too
/// late to sound, or it lacks a line.
pub fn read_song(text: &str, controls: Controls) -> Result<WrittenSong, Vec<Fault>> {
    WrittenSong::read(song_style(controls), text)
}

/// The song `seed` draws in the style `controls` play, as its writer is given
/// it: a file [`read_song`] reads, its notes yet to be written. It is the first
/// of `seed`'s run where the style's songs are composed, and in the key it is
/// drawn in, or moved whole onto `tonic`.
pub fn draft(seed: u64, controls: Controls, tonic: Option<KeyNote>) -> String {
    crate::compose::draft::draft(song_style(controls), song_seed(seed, 0), tonic)
}

/// A performance of `run`, from its first song.
pub fn performance(run: impl Into<Run>, controls: Controls) -> Performance {
    Performance::from_song(run, 0, controls)
}

/// Song `k` of `run`, from its first bar to the next song's, played from
/// `controls` with no earlier song ringing into it, each of `calls` made to
/// [`Performance::set_controls`] once its frame of the song has played.
///
/// # Panics
///
/// If `calls` aren't in order, or one falls at or past the song's end, which
/// would render a frame twice or another song's.
pub fn song(
    run: impl Into<Run>,
    k: u64,
    controls: Controls,
    calls: &[(usize, Controls)],
) -> Vec<Frame> {
    let run = run.into();
    assert!(calls.is_sorted_by_key(|&(at, _)| at), "calls out of order");
    // a call before the first render picks the song, as `set_controls` says
    let first = calls.iter().take_while(|&&(at, _)| at == 0).count();
    let (controls, calls) = (
        calls[..first].last().map_or(controls, |&(_, c)| c),
        &calls[first..],
    );
    let len = song_len(run.clone(), k, controls);
    assert!(
        calls.iter().all(|&(at, _)| at < len),
        "a call at or past the song's {len} frames"
    );
    let mut performance = Performance::from_song(run, k, controls);
    let mut played = Vec::new();
    for &(at, controls) in calls {
        let mut frames = vec![Frame::default(); at - played.len()];
        performance.render(&mut frames);
        played.extend(frames);
        performance.set_controls(controls);
    }
    played.extend(performance.finish_song());
    played
}

/// How many frames song `k` of `run` lasts under `controls`: where the next
/// song's first bar falls, without rendering a frame.
pub fn song_len(run: impl Into<Run>, k: u64, controls: Controls) -> usize {
    crate::stream::schedule::song_len(run, k, controls, SAMPLE_RATE)
}

/// A performance's mix as the sum it is, on the fold a spectrum reads:
/// each lane's dry sum and the plate's return, as the ceiling played them,
/// so a frame's stems sum to its fold but for the rounding each takes.
#[derive(Debug)]
pub struct Stems {
    /// Each stem of the mix the ceiling has yet to play, the lanes then the
    /// plate, starting with the silence it plays first.
    pending: VecDeque<([f64; LANES], f64)>,
    lanes: [Vec<f32>; LANES],
    plate: Vec<f32>,
}

impl Default for Stems {
    /// The stems of a performance yet to play a frame.
    fn default() -> Self {
        Self {
            pending: VecDeque::from(vec![([0.0; LANES], 0.0); lookahead(SAMPLE_RATE)]),
            lanes: std::array::from_fn(|_| Vec::new()),
            plate: Vec::new(),
        }
    }
}

impl Stems {
    /// `performance.render(out)`, each frame's stems added after the ones
    /// before.
    ///
    /// # Panics
    ///
    /// If `performance` rendered frames these stems didn't, which they would
    /// misplace.
    pub fn render(&mut self, performance: &mut Performance, out: &mut [Frame]) {
        assert_eq!(
            performance.position(),
            self.plate.len() as u64,
            "the performance rendered frames these stems didn't"
        );
        performance.render_probed(out, self);
    }

    /// Each lane's stem, in [`Lane::ALL`] order.
    pub fn lanes(&self) -> &[Vec<f32>; LANES] {
        &self.lanes
    }

    /// The plate's return.
    pub fn plate(&self) -> &[f32] {
        &self.plate
    }
}

impl Probe for Stems {
    fn step(&mut self, lanes: &[Vec<f64>; LANES], plate: &[f64]) {
        self.pending.extend(
            (plate.iter().enumerate()).map(|(i, &x)| (lanes.each_ref().map(|lane| lane[i]), x)),
        );
    }

    fn gain(&mut self, gain: f64) {
        // the ceiling plays no frame it hasn't been given
        let (lanes, plate) = self.pending.pop_front().unwrap_or_default();
        let heard = |x: f64| (x * Performance::MASTER_GAIN * gain) as f32;
        for (stem, x) in self.lanes.iter_mut().zip(lanes) {
            stem.push(heard(x));
        }
        self.plate.push(heard(plate));
    }
}

/// `buf` zero-padded to the next power of two through [`dsp`](crate::dsp)'s
/// FFT in f64, `(re, im)`: a whole take's spectrum, whose millions of bins a
/// tool sums past what f32 would keep.
pub fn transform(buf: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let n = buf.len().next_power_of_two();
    let mut re: Vec<f64> = buf.iter().map(|&v| f64::from(v)).collect();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    crate::dsp::fft(&mut re, &mut im, &crate::dsp::twiddles(n), false);
    (re, im)
}

/// Every song written for the style `controls` play, or the first of each of
/// `LIBRARY_SEEDS`' runs where a seed composes its songs.
fn library(controls: Controls) -> Vec<Run> {
    match written_songs(controls) {
        Some(songs) => songs.into_iter().map(|(_, run)| run).collect(),
        None => LIBRARY_SEEDS.map(Run::from).collect(),
    }
}

/// `read` of each of `runs`: a song a core, since each holds its own frames and
/// a library grows.
fn read_each<T: Send>(runs: &[Run], read: impl Fn(&Run) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        let reads: Vec<_> = (runs.chunks(runs.len().div_ceil(cores)))
            .map(|runs| scope.spawn(|| runs.iter().map(&read).collect::<Vec<_>>()))
            .collect();
        (reads.into_iter())
            .flat_map(|read| read.join().expect("a reading panicked"))
            .collect()
    })
}

/// The gated loudness of `run`'s first song under `controls`, in LUFS: whole,
/// since an opening is as quiet as its writer left it.
fn song_lufs(run: &Run, controls: Controls) -> f64 {
    let [left, right] = channels(&song(run.clone(), 0, controls, &[]));
    gated_lufs(&[&left, &right], SAMPLE_RATE)
}

/// How loud the median song of the style `controls` play is under them, in
/// LUFS, which each style's `level_db` is set from.
pub fn style_lufs(controls: Controls) -> f64 {
    median(read_each(&library(controls), |run| {
        song_lufs(run, controls)
    }))
}

/// The `level_db` of the style `controls` play.
pub fn held_levels(controls: Controls) -> [f64; TIER_INTENSITIES.len()] {
    song_style(controls).sound.level_db
}

/// How far each wet lane's plate return at unity reads under the lane on the
/// fold, in LU, which the plate's sends are set from: the mean of the styles'
/// medians, so neither's count of songs outweighs the other's. They are read in
/// the empty room, where a form rests none of them and no kick dips one, and a
/// song whose notes leave a lane silent reads nothing of it.
pub fn returns_under() -> Vec<(Lane, f64)> {
    let styles = STYLES.map(|(_, daylight)| {
        let controls = Controls::default()
            .with_daylight(daylight)
            .with_intensity(TIER_INTENSITIES[0]);
        let songs = read_each(&library(controls), |run| {
            // over the song's second phrase, the first its own tails ring into
            let score = song_score(run.clone(), 0, controls);
            let phrase = samples_at(score.phrase_secs(), SAMPLE_RATE);
            wet_lanes(run, controls, 2 * phrase)
                .into_iter()
                .map(|WetLane { dry, returned, .. }| {
                    mono_lufs(&dry[phrase..]) - mono_lufs(&returned[phrase..])
                })
                .collect::<Vec<f64>>()
        });
        move |lane: usize| {
            let gaps = songs.iter().map(|gaps| gaps[lane]);
            median(gaps.filter(|gap| gap.is_finite()).collect())
        }
    });
    let wet = Lane::ALL
        .into_iter()
        .filter(|&lane| plate_wet(lane).is_some());
    wet.enumerate()
        .map(|(i, lane)| {
            let sum: f64 = styles.iter().map(|median_of| median_of(i)).sum();
            (lane, sum / styles.len() as f64)
        })
        .collect()
}

/// The median of `values`, the middle two's mean when they are even.
pub fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[mid - 1], values[mid])
    } else {
        values[mid]
    }
}

/// The gated loudness `lofi_audition` renders a mix take at, its peak allowing,
/// so a blind A/B compares takes, not gain: inside LOFI-BIBLE.md §4's loudness
/// target.
pub const TARGET_LUFS: f64 = -16.0;

/// The seeds whose first songs stand for the library of a style whose songs are
/// composed.
const LIBRARY_SEEDS: Range<u64> = 0..6;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::compose::ANTICIPATION_S;
    use crate::compose::song::tests::SONG;
    use crate::dsp::bandpass;
    use crate::stream::plate;
    use crate::synth::AUDIBLE_STEP_DB;

    /// A writer hears the song they write to by its seed.
    #[test]
    fn a_composed_styles_draft_is_the_first_song_of_its_seeds_run() {
        let controls = Controls::default().with_daylight(0.0);
        for seed in 0..8 {
            let song = read_song(&draft(seed, controls, None), controls).expect("a draft reads");
            let (score, form) = (song_score(seed, 0, controls), song_form(seed, 0, controls));
            let drafted = song.strike(0);
            assert_eq!(drafted.bpm, score.bpm, "{seed}");
            assert_eq!(drafted.tonic_pc, score.tonic_pc, "{seed}");
            let on = |score: &Score| {
                let comps = score.comps.each_ref().map(|comp| comp.instrument);
                (score.lead_instrument, comps)
            };
            assert_eq!(on(&drafted), on(&score), "{seed}");
            assert_eq!(song.bars(), form.bars(), "{seed}");
        }
    }

    #[test]
    fn the_tools_name_every_style() {
        let named = STYLES.map(|(name, _)| name);
        assert_eq!(named, crate::style::STYLES.map(|style| style.name));
    }

    #[test]
    fn a_song_is_read_in_the_style_its_controls_play() {
        let night = Controls::default().with_daylight(Controls::DUSK.next_down());
        let asleep = WrittenSong::read(&crate::style::SLEEP, SONG).expect_err("it is hiphop's");
        assert_eq!(read_song(SONG, night).err(), Some(asleep));
    }

    /// A lane of a written song is silent until its first stroke's bar, and
    /// sounds in it.
    #[test]
    fn a_written_songs_lanes_enter_where_they_are_written() {
        let busy = Controls::default().with_intensity(TIER_INTENSITIES[2]);
        let song = Arc::new(read_song(SONG, busy).expect("the test song reads"));
        let run = Run::Written(song, 3);
        let bars = bar_frames(run.clone(), 0, busy);
        let mut out = vec![Frame::default(); bars[4]];
        let mut stems = Stems::default();
        stems.render(&mut performance(run, busy), &mut out);
        // the ceiling plays late, and a downbeat may be struck a hair early
        let late = lookahead(SAMPLE_RATE);
        let early = samples_at(ANTICIPATION_S, SAMPLE_RATE);
        for (lane, bar) in [
            (Lane::Pad, 0),
            (Lane::Comp, 0),
            (Lane::Sparkle, 2),
            (Lane::Drums, 2),
            (Lane::Bass, 2),
        ] {
            let stem = &stems.lanes()[lane as usize];
            let enters = stem.iter().position(|&x| x != 0.0).expect("it plays");
            let due = (bars[bar] + late).saturating_sub(early)..bars[bar + 1];
            assert!(
                due.contains(&enters),
                "{lane:?} at {enters}, not in {due:?}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "calls out of order")]
    fn a_song_refuses_calls_out_of_order() {
        let c = Controls::default();
        song(1, 0, c, &[(2000, c), (1000, c)]);
    }

    #[test]
    fn a_call_at_frame_0_picks_the_song_and_bounds_its_calls() {
        let (day, night) = (Controls::default(), Controls::default().with_daylight(0.0));
        let seed = (0..512)
            .find(|&seed| song_len(seed, 0, day) < song_len(seed, 0, night))
            .expect("a seed whose night song is the longer");
        let night_len = song_len(seed, 0, night);
        // the last of the frame-0 calls wins, as before any latch
        let late = [(0, day), (0, night), (night_len - 1, night)];
        assert_eq!(song(seed, 0, day, &late), song(seed, 0, night, &late[2..]));
    }

    #[test]
    fn a_takes_stems_sum_to_its_fold() {
        // f32's rounding, of each stem and of the frame it sums to
        let rounding = 8.0 * f64::from(f32::EPSILON);
        let busy = Controls::default().with_intensity(1.0);
        let night = busy.with_daylight(0.0);
        let frames = 20 * SAMPLE_RATE as usize;
        // in two renders, day asked for between them
        let take = |render: &mut dyn FnMut(&mut Performance, &mut [Frame])| {
            let mut performance = Performance::new(8, night);
            let mut out = vec![Frame::default(); frames];
            let (head, tail) = out.split_at_mut(frames / 2);
            render(&mut performance, head);
            performance.set_controls(busy);
            render(&mut performance, tail);
            out
        };
        let mut stems = Stems::default();
        let got = take(&mut |p, out| stems.render(p, out));
        let want = take(&mut |p, out| p.render(out));
        let first_diff =
            (got.iter().zip(&want)).position(|(a, b)| a.map(f32::to_bits) != b.map(f32::to_bits));
        assert_eq!(first_diff, None, "the stems' render played other frames");
        assert!(stems.plate().iter().any(|&x| x != 0.0), "no plate plays");
        let fold = fold(&want);
        let off = (0..frames).position(|i| {
            let sum = stems
                .lanes()
                .iter()
                .map(|stem| f64::from(stem[i]))
                .sum::<f64>()
                + f64::from(stems.plate()[i]);
            (sum - f64::from(fold[i])).abs() > rounding
        });
        assert_eq!(off, None);
    }

    #[test]
    fn a_stem_plays_as_late_as_the_ceiling_and_at_its_gain() {
        // no take turns the ceiling down soon enough to test in one
        let (late, gain) = (lookahead(SAMPLE_RATE), 0.5);
        let lanes: [Vec<f64>; LANES] = std::array::from_fn(|k| vec![k as f64 + 1.0]);
        let mut stems = Stems::default();
        stems.step(&lanes, &[2.0]);
        for _ in 0..late {
            stems.gain(1.0);
        }
        stems.gain(gain);
        let heard = |x: f64| (x * Performance::MASTER_GAIN * gain) as f32;
        let silent = |stem: &[f32]| stem[..late].iter().all(|&x| x == 0.0);
        assert!(stems.lanes().iter().all(|stem| silent(stem)) && silent(stems.plate()));
        assert_eq!(
            stems.lanes().each_ref().map(|stem| stem[late]),
            std::array::from_fn(|k| heard(k as f64 + 1.0))
        );
        assert_eq!(stems.plate()[late], heard(2.0));
    }

    /// A note of sleep's comp or lead seldom lifts the whole of its mix, as the
    /// owner heard one do: what covers a note is the rest of the mix, so another
    /// lane turned down brings it out as surely as its own turned up.
    #[test]
    fn sleeps_notes_seldom_lift_its_mix() {
        const SONGS: u64 = 3;
        const BODY_S: usize = 60;
        // what counts as lifted, in LU: by the note's lane, and over the song's
        // median (opinion)
        const LIFTED_LU: f64 = 3.0;
        // the most blocks that may be lifted, as a share: under what the mix
        // reads with the pad set back without the comp, the lead or both (the PR
        // that added this holds the readings)
        const MOST: f64 = 0.001;
        // with the bass's fundamentals in, the comp turned back up would pass
        let level = |x: &[f32]| momentary_lufs(&bandpass(x, 100.0, 20_000.0));
        let night = Controls::default().with_daylight(0.0);
        let (mut lifted, mut blocks) = (0, 0);
        for controls in TIER_INTENSITIES.map(|intensity| night.with_intensity(intensity)) {
            for seed in 0..SONGS {
                let body = bar_frames(seed, 0, controls)[song_form(seed, 0, controls).intro()];
                let mut out = vec![Frame::default(); body + BODY_S * SAMPLE_RATE as usize];
                let mut stems = Stems::default();
                stems.render(&mut Performance::new(seed, controls), &mut out);
                let mix = fold(&out[body..]);
                let mix_level = level(&mix);
                let over = median(mix_level.clone()) + LIFTED_LU;
                blocks += mix_level.len();
                for lane in [Lane::Comp, Lane::Sparkle] {
                    let stem = &stems.lanes()[lane as usize][body..];
                    let rest: Vec<f32> = mix.iter().zip(stem).map(|(m, x)| m - x).collect();
                    lifted += (mix_level.iter().zip(level(&rest)))
                        .filter(|&(&all, others)| all >= over && all - others >= LIFTED_LU)
                        .count();
                }
            }
        }
        assert!(
            lifted as f64 <= MOST * blocks as f64,
            "a note lifts sleep's mix in {lifted} of {blocks} blocks: a lane turned up, or one that covers it turned down"
        );
    }

    #[test]
    #[should_panic(expected = "rendered frames these stems didn't")]
    fn stems_refuse_a_performance_already_playing() {
        let mut performance = Performance::new(1, Controls::default());
        performance.render(&mut [Frame::default(); 1]);
        Stems::default().render(&mut performance, &mut [Frame::default(); 1]);
    }

    #[test]
    #[should_panic(expected = "a call at or past the song's")]
    fn a_song_refuses_a_call_past_its_end() {
        let c = Controls::default();
        song(1, 0, c, &[(song_len(1, 0, c), c)]);
    }

    /// The targets are the depth the judge took the plate to: a send edited
    /// alone, or a lane's writing moved under it, leaves that depth.
    #[test]
    fn every_wet_lanes_return_reads_its_target_under_its_lane() {
        let returns = returns_under();
        assert_eq!(
            returns.iter().map(|&(lane, _)| lane).collect::<Vec<_>>(),
            [Lane::Pad, Lane::Sparkle, Lane::Comp],
            "a wet lane is dry, or a dry one wet"
        );
        for (lane, gap) in returns {
            let (_, under) = plate_wet(lane).expect("a wet lane sends");
            // the gain a song's lane goes in at, not `wet`'s dB behind it
            let send = 20.0 * plate::send(lane).expect("a wet lane sends").log10();
            let read = gap - send;
            assert!(
                (read - under).abs() < AUDIBLE_STEP_DB,
                "the {}'s return reads {read:.2} LU under it, for {under}: \
                 `lofi_measure --pins` prints the send that puts it there",
                lane.name()
            );
        }
    }

    /// A part turned up or down turns its style's rooms with it, which the judge
    /// can't hear: its takes are all turned to one loudness.
    #[test]
    fn songs_play_every_room_near_its_loudness() {
        // spread over the library: a song's distance from its style's median is
        // much the same in every room, so a few tell a room that moved
        const SONGS: usize = 4;
        // the "±1.0 LU" a programme may stand off its target (EBU R 128 h,
        // <https://tech.ebu.ch/docs/r/r128.pdf>), once for a style's level and
        // once for a song off its style's median (opinion)
        const MOST_OFF_LU: f64 = 2.0;
        let mut off = Vec::new();
        for (style, daylight) in STYLES {
            let style_controls = Controls::default().with_daylight(daylight);
            for intensity in TIER_INTENSITIES {
                let room = style_controls.with_intensity(intensity);
                let runs = library(room);
                let every = runs.len().div_ceil(SONGS);
                let songs: Vec<Run> = runs.into_iter().step_by(every).collect();
                let read = read_each(&songs, |run| song_lufs(run, room));
                off.extend(
                    (read.into_iter().enumerate())
                        .filter(|(_, lufs)| (lufs - ROOM_LUFS).abs() > MOST_OFF_LU)
                        .map(|(i, lufs)| {
                            let song = i * every;
                            format!("{style}'s song {song} at intensity {intensity}: {lufs:.2}")
                        }),
                );
            }
        }
        assert!(
            off.is_empty(),
            "songs over {MOST_OFF_LU} LU from {ROOM_LUFS} LUFS: {off:#?}; \
             `lofi_measure --pins` prints the `level_db` that puts their style there"
        );
    }

    #[test]
    fn a_median_is_the_middle_value_or_the_middle_twos_mean() {
        assert_eq!(median(vec![4.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(vec![8.0, 1.0, 2.0, 4.0]), 3.0);
    }
}
