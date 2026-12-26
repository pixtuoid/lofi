//! Score access and per-lane stems for lofi's own tools (`tools/`, `bench/`
//! and `examples/`) to solo, mute and measure. Not a contract: any release may
//! change it.

use std::collections::VecDeque;

mod loudness;

pub use loudness::{fold, frames_lufs, mono_lufs};
#[cfg(test)]
pub(crate) use loudness::{loudest_lufs, momentary_lufs};

pub use crate::compose::Lane;
pub use crate::compose::song::{Fault, KeyNote, WrittenSong, key_note};
pub use crate::compose::{BASS_LOW, Form, OCTAVE, Score, spans_a_form};
pub use crate::stream::master::{ROOM_LUFS, TIER_INTENSITIES};
pub use crate::stream::plate::wet as plate_wet;
pub use crate::stream::schedule::{Pick, Queue, Run, written_songs};
pub use crate::style::{HIPHOP, SLEEP, Style};
pub use crate::synth::samples_at;

/// `db` decibels as an amplitude gain, as the engine converts them.
pub fn gain_of_db(db: f64) -> f64 {
    crate::dsp::gain_of_db(db)
}

use crate::dsp::SAMPLE_RATE;
use crate::perform::Probe;
use crate::stream::LANES;
use crate::stream::master::lookahead;
use crate::stream::schedule::{WetLane, song_seed, wet_lanes};
use crate::{Controls, Frame, Performance};

/// `controls` with every song of `style`, whatever the time of day.
pub const fn in_style(controls: Controls, style: &'static Style) -> Controls {
    controls.with_style(style)
}

/// The song `seed` draws in `style`, as its writer is given it: a file
/// [`WrittenSong::read`] reads, its notes yet to be written. It is in the key it
/// is drawn in, or moved whole onto `tonic`. `None` in a style no seed draws a
/// song of.
pub fn draft(seed: u64, style: &'static Style, tonic: Option<KeyNote>) -> Option<String> {
    crate::compose::draft::draft(style, song_seed(seed, 0), tonic)
}

/// A performance of the songs `queue` gives.
pub fn performance(queue: impl Into<Queue>, controls: Controls) -> Performance {
    Performance::of(queue, controls)
}

/// The next song `queue` gives, from its first bar to the next song's, played
/// from `controls` with no earlier song ringing into it, each of `calls` made to
/// [`Performance::set_controls`] once its frame of the song has played.
///
/// # Panics
///
/// If `calls` aren't in order, or one falls at or past the song's end, which
/// would render a frame twice or another song's.
pub fn song(
    queue: impl Into<Queue>,
    controls: Controls,
    calls: &[(usize, Controls)],
) -> Vec<Frame> {
    let queue = queue.into();
    assert!(calls.is_sorted_by_key(|&(at, _)| at), "calls out of order");
    // a call before the first render picks the song, as `set_controls` says
    let first = calls.iter().take_while(|&&(at, _)| at == 0).count();
    let (controls, calls) = (
        calls[..first].last().map_or(controls, |&(_, c)| c),
        &calls[first..],
    );
    let len = queue.clone().next(controls).frames();
    assert!(
        calls.iter().all(|&(at, _)| at < len),
        "a call at or past the song's {len} frames"
    );
    let mut performance = Performance::of(queue, controls);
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

/// `buf` under [`dsp`](crate::dsp)'s Hann window, for a [`transform`] of a stretch
/// cut from a longer take.
pub fn hann(buf: &[f32]) -> Vec<f64> {
    crate::dsp::hann(buf)
}

/// `buf` zero-padded to the next power of two through [`dsp`](crate::dsp)'s
/// FFT, `(re, im)`: in f64, since a tool sums a whole take's millions of bins
/// past what f32 would keep.
pub fn transform<T: Copy + Into<f64>>(buf: &[T]) -> (Vec<f64>, Vec<f64>) {
    let n = buf.len().next_power_of_two();
    let mut re: Vec<f64> = buf.iter().map(|&v| v.into()).collect();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    crate::dsp::fft(&mut re, &mut im, &crate::dsp::twiddles(n), false);
    (re, im)
}

/// Every song written for `style`.
fn library(style: &'static Style) -> Vec<Run> {
    let songs = written_songs(style).into_iter();
    songs.map(|(_, run)| run).collect()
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
    frames_lufs(&song(run.clone(), controls, &[]))
}

/// How loud the median song of `style` is under `controls`, in LUFS, which each
/// style's `level_db` is set from.
pub fn style_lufs(style: &'static Style, controls: Controls) -> f64 {
    median(read_each(&library(style), |run| song_lufs(run, controls)))
}

/// `style`'s `level_db`.
pub fn held_levels(style: &Style) -> [f64; TIER_INTENSITIES.len()] {
    style.sound.level_db
}

/// How far each wet lane's plate return at unity reads under the lane on the
/// fold, in LU, in the median song of `style` that plays the lane in its second
/// phrase: nothing for a lane none does.
pub fn returns_under(style: &'static Style) -> Vec<(Lane, f64)> {
    median_returns(&library(style))
}

/// [`returns_under`] of `runs`' first songs, read in the empty room, where no
/// kick dips a lane.
fn median_returns(runs: &[Run]) -> Vec<(Lane, f64)> {
    let controls = Controls::default().with_intensity(TIER_INTENSITIES[0]);
    let songs = read_each(runs, |run| {
        // over the song's second phrase, the first its own tails ring into
        let song = Queue::from(run.clone()).next(controls);
        let phrase = samples_at(song.score().phrase_secs(), SAMPLE_RATE);
        let read = |wet: WetLane| {
            let [dry, returned] = [&wet.dry, &wet.returned].map(|mono| mono_lufs(&mono[phrase..]));
            // by the lane alone: a plate gone silent under one that plays is a
            // reading, infinitely far off
            dry.is_finite().then_some((wet.lane, dry - returned))
        };
        let lanes = wet_lanes(&song, 2 * phrase).into_iter();
        lanes.filter_map(read).collect::<Vec<_>>()
    });
    (Lane::ALL.into_iter())
        .filter_map(|lane| {
            let gaps = (songs.iter().flatten()).filter(|&&(read, _)| read == lane);
            let gaps: Vec<f64> = gaps.map(|&(_, gap)| gap).collect();
            (!gaps.is_empty()).then(|| (lane, median(gaps)))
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::compose::HAT_JITTER_S;
    use crate::compose::song::tests::{SONG, read, song as written};
    use crate::dsp::bandpass;
    use crate::stream::plate;
    use crate::stream::schedule::first;

    /// A lane of a written song is silent until its first stroke's bar, and
    /// sounds in it.
    #[test]
    fn a_written_songs_lanes_enter_where_they_are_written() {
        let busy = Controls::default().with_intensity(TIER_INTENSITIES[2]);
        let song = Arc::new(read(SONG));
        let run = Run::Written(song, 3);
        let bars = first(run.clone(), busy).bar_frames();
        let mut out = vec![Frame::default(); bars[4]];
        let mut stems = Stems::default();
        stems.render(&mut performance(run, busy), &mut out);
        // the ceiling plays late, and a downbeat's hat may land a hair early
        let late = lookahead(SAMPLE_RATE);
        let early = samples_at(HAT_JITTER_S / 2.0, SAMPLE_RATE);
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
        song(1, c, &[(2000, c), (1000, c)]);
    }

    #[test]
    fn a_call_at_frame_0_picks_the_song_and_bounds_its_calls() {
        let (day, night) = (Controls::default(), Controls::default().with_daylight(0.0));
        let seed = (0..512)
            .find(|&seed| first(seed, day).frames() < first(seed, night).frames())
            .expect("a seed whose night song is the longer");
        let night_len = first(seed, night).frames();
        // the last of the frame-0 calls wins, as before any latch
        let late = [(0, day), (0, night), (night_len - 1, night)];
        assert_eq!(song(seed, day, &late), song(seed, night, &late[2..]));
    }

    #[test]
    fn a_takes_stems_sum_to_its_fold() {
        // f32's rounding, of each stem and of the frame it sums to
        let rounding = 8.0 * f64::from(f32::EPSILON);
        let night = Controls::default().with_intensity(1.0).with_daylight(0.0);
        let frames = 20 * SAMPLE_RATE as usize;
        // in two renders, rain asked for between them
        let take = |render: &mut dyn FnMut(&mut Performance, &mut [Frame])| {
            let mut performance = Performance::new(8, night);
            let mut out = vec![Frame::default(); frames];
            let (head, tail) = out.split_at_mut(frames / 2);
            render(&mut performance, head);
            performance.set_controls(night.with_rain(1.0));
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
    /// lane turned down brings it out as surely as its own turned up. Read over
    /// each song written for it, in the room where its pad covers least.
    #[test]
    fn sleeps_notes_seldom_lift_its_mix() {
        const BODY_S: usize = 30;
        // what counts as lifted, in LU: by the note's lane, and over the song's
        // median (opinion)
        const LIFTED_LU: f64 = 3.0;
        // the most blocks that may be lifted, as a share: between what the songs
        // read and what they do with the pad 4 dB down, which brings back the note
        // the owner heard, or the comp 3 up (the PR that set it holds the readings)
        const MOST: f64 = 0.001;
        // with the bass's fundamentals in, the comp turned back up would pass
        let level = |x: &[f32]| momentary_lufs(&bandpass(x, 100.0, 20_000.0));
        let busy = Controls::default().with_intensity(TIER_INTENSITIES[2]);
        let songs = read_each(&library(&SLEEP), |run| {
            let song = first(run.clone(), busy);
            let body = song.bar_frames()[song.form().intro()];
            let mut out = vec![Frame::default(); body + BODY_S * SAMPLE_RATE as usize];
            let mut stems = Stems::default();
            stems.render(&mut performance(run.clone(), busy), &mut out);
            let mix = fold(&out[body..]);
            let mix_level = level(&mix);
            let over = median(mix_level.clone()) + LIFTED_LU;
            let lifted = [Lane::Comp, Lane::Sparkle].map(|lane| {
                let stem = &stems.lanes()[lane as usize][body..];
                let rest: Vec<f32> = mix.iter().zip(stem).map(|(m, x)| m - x).collect();
                (mix_level.iter().zip(level(&rest)))
                    .filter(|&(&all, others)| all >= over && all - others >= LIFTED_LU)
                    .count()
            });
            (lifted.iter().sum::<usize>(), mix_level.len())
        });
        let (lifted, blocks) =
            (songs.into_iter()).fold((0, 0), |(lifted, blocks), (l, b)| (lifted + l, blocks + b));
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
        song(1, c, &[(first(1, c).frames(), c)]);
    }

    /// The targets are the depth the judge took the plate to: a send edited
    /// alone, or a lane's writing moved under it, leaves that depth. Each style is
    /// read alone, since a mean over them hides the one that left.
    #[test]
    fn every_styles_returns_read_their_targets_under_their_lanes() {
        // the least change heard in how far a sound stands over its
        // reverberation: "2-3 dB" at ratios of 0 and 10 dB, on wideband noise
        // (Larsen et al., JASA 124(1), 2008,
        // https://doi.org/10.1121/1.2936368). That it holds for lofi's lanes is
        // opinion
        const AUDIBLE_DB: f64 = 2.0;
        let returns: Vec<_> = (Style::ALL.iter())
            .map(|&style| (style, returns_under(style)))
            .collect();
        let was_read = |lane| (returns.iter().flat_map(|(_, of)| of)).any(|&(of, _)| of == lane);
        assert_eq!(
            Vec::from_iter(Lane::ALL.into_iter().filter(|&lane| was_read(lane))),
            [Lane::Pad, Lane::Sparkle, Lane::Comp],
            "a wet lane is dry, or a dry one wet"
        );
        for (style, returns) in returns {
            for (lane, gap) in returns {
                let (_, under) = plate_wet(lane).expect("a wet lane sends");
                // the gain a song's lane goes in at, not `wet`'s dB behind it
                let send = 20.0 * plate::send(lane).expect("a wet lane sends").log10();
                let read = gap - send;
                assert!(
                    (read - under).abs() < AUDIBLE_DB,
                    "{style:?}: the {}'s return reads {read:.2} LU under it, for {under}: \
                     `lofi_measure --pins` prints the send to set, which every style shares",
                    lane.name()
                );
            }
        }
    }

    #[test]
    fn a_lanes_return_is_read_from_the_songs_that_play_it() {
        let padless = [
            ("F#m C#3 F#3 A3 | 8 Dmaj7 C#4 D3 F#3 A3", "F#m | 8 Dmaj7"),
            ("0 E E3 G#3 B3\n", "0 E\n"),
        ];
        let [full, padless] =
            [&[][..], &padless].map(|changes| Run::Written(Arc::new(written(changes)), 0));
        let pad = |runs: &[Run]| {
            let mut returns = median_returns(runs).into_iter();
            returns.find(|&(lane, _)| lane == Lane::Pad)
        };
        assert_eq!(pad(std::slice::from_ref(&padless)), None);
        let alone = pad(std::slice::from_ref(&full));
        assert!(alone.is_some(), "the pad reads nothing");
        assert_eq!(pad(&[padless, full]), alone);
    }

    /// A part turned up or down turns its style's rooms with it, which the judge
    /// can't hear: its takes are all turned to one loudness.
    #[test]
    fn every_style_plays_every_room_near_one_loudness() {
        // few, since each is played whole, and spread by lead over the library,
        // whose median their mean stands for: one lead's songs can play a room
        // softer than the rest, as most of sleep's on the archtop do the empty one
        const SONGS: usize = 8;
        // opinion: under what #300's change of a pad moved a room by, which nothing
        // noticed, and over what so few songs' mean strays from their library's
        // median, so a style at its level passes (the PR that set `SONGS` holds
        // both readings)
        const MOST_OFF_LU: f64 = 1.0;
        for &style in Style::ALL {
            let mut runs = library(style);
            runs.sort_by_cached_key(|run| {
                let song = first(run.clone(), Controls::default());
                song.score().lead_instrument_name()
            });
            for intensity in TIER_INTENSITIES {
                let room = Controls::default().with_intensity(intensity);
                let songs: [Run; SONGS] =
                    std::array::from_fn(|i| runs[i * runs.len() / SONGS].clone());
                let lufs = read_each(&songs, |run| song_lufs(run, room));
                let mean = lufs.iter().sum::<f64>() / SONGS as f64;
                assert!(
                    (mean - ROOM_LUFS).abs() <= MOST_OFF_LU,
                    "{style:?} plays {mean:.2} LUFS at intensity {intensity}, for {ROOM_LUFS} ({lufs:.2?}): \
                     `lofi_measure --pins` prints the `level_db` that puts it there"
                );
            }
        }
    }

    #[test]
    fn a_median_is_the_middle_value_or_the_middle_twos_mean() {
        assert_eq!(median(vec![4.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(vec![8.0, 1.0, 2.0, 4.0]), 3.0);
    }
}
