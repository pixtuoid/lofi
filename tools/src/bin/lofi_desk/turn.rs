//! Whether somebody listening with half an ear hears a song turn: how far its
//! turn stands, as it sounds, from the bars before it, beside how far those
//! stand from one another. A reader of the notes can't say: a new tune over the
//! band that played on is new on the sheet and one long section to the ear.

use std::array;
use std::f64::consts::TAU;
use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use anyhow::ensure;
use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, Run, WrittenSong, fold};
use pixtuoid_lofi::dsp::SAMPLE_RATE;

/// How many bars are heard as one: a phrase of the tune.
const STRETCH: usize = 4;

/// How many times as far as the song's own bars a turn stands that is heard:
/// it parts 25 of hiphop's first 27 written turns, 2.3 times as far or more,
/// from the two faintest, 0.8 and 1.2.
const HEARD: f64 = 2.0;

/// The frames one spectrum is read over, and from one to the next.
const WINDOW: usize = 4096;
const HOP: usize = WINDOW / 4;

/// The bands a stretch's sound is read in, evenly spaced in pitch between two
/// frequencies: from under the bass's lowest note to over the hat (opinion).
const BANDS: usize = 24;
const SPAN_HZ: [f64; 2] = [60.0, 10_000.0];

/// The level, the sound and the busyness that count as much as one another
/// (opinion): 2 dB louder is as far as a spectrum 1 dB apart band for band, or
/// as a fifth more struck.
const LEVEL_DB: f64 = 2.0;
const SOUND_DB: f64 = 1.0;
const BUSY_PCT: f64 = 20.0;

/// How a stretch of a song sounds.
struct Sound {
    level_db: f64,
    /// Each band's level over the bands' mean, which leaves the level out.
    shape_db: [f64; BANDS],
    /// How much a band rises from one spectrum to the next, in the mean: what
    /// is struck in it.
    busy_db: f64,
}

impl Sound {
    fn of(heard: &[f32]) -> Self {
        let hann: Vec<f32> = (0..WINDOW)
            .map(|i| (0.5 - 0.5 * (TAU * i as f64 / WINDOW as f64).cos()) as f32)
            .collect();
        let spectra: Vec<[f64; BANDS]> = heard
            .windows(WINDOW)
            .step_by(HOP)
            .map(|frames| {
                let windowed: Vec<f32> = frames.iter().zip(&hann).map(|(x, w)| x * w).collect();
                bands(&windowed)
            })
            .collect();
        let count = spectra.len() as f64;
        let mean = |band: usize| spectra.iter().map(|s| s[band]).sum::<f64>() / count;
        let means: [f64; BANDS] = array::from_fn(mean);
        let shape_db = means.map(db);
        let middle = shape_db.iter().sum::<f64>() / BANDS as f64;
        let rises = spectra.windows(2).flat_map(|pair| {
            let (from, to) = (&pair[0], &pair[1]);
            from.iter().zip(to).map(|(a, b)| (db(*b) - db(*a)).max(0.0))
        });
        Self {
            level_db: db(means.iter().sum()),
            shape_db: shape_db.map(|band| band - middle),
            busy_db: rises.sum::<f64>() / ((count - 1.0) * BANDS as f64),
        }
    }

    /// How far this is from `other`.
    fn from(&self, other: &Self) -> Apart {
        let bands = self.shape_db.iter().zip(&other.shape_db);
        Apart {
            level_db: self.level_db - other.level_db,
            sound_db: bands.map(|(a, b)| (a - b).abs()).sum::<f64>() / BANDS as f64,
            busy_pct: 100.0 * (self.busy_db / other.busy_db - 1.0),
        }
    }
}

/// How far one stretch is from another, in each way it can be.
struct Apart {
    level_db: f64,
    sound_db: f64,
    busy_pct: f64,
}

impl Apart {
    fn far(&self) -> f64 {
        self.level_db.abs() / LEVEL_DB + self.sound_db / SOUND_DB + self.busy_pct.abs() / BUSY_PCT
    }
}

/// Where a turn stands beside the bars before it.
pub(crate) struct Stands {
    /// Each stretch of the turn, its bars and how far it is from the nearest
    /// stretch before the turn.
    turn: Vec<(RangeInclusive<usize>, Apart)>,
    /// How far the most distant of the stretches before the turn is from the
    /// one nearest it.
    own: f64,
}

impl Stands {
    /// How `song`'s `turn`, bars counted from 1, stands as a room of `controls`
    /// hears it.
    ///
    /// # Errors
    ///
    /// If the turn is no whole stretches of the song, or fewer than two lie
    /// between the song's intro and it.
    pub(crate) fn of(
        song: WrittenSong,
        controls: Controls,
        turn: RangeInclusive<usize>,
    ) -> anyhow::Result<Self> {
        let last = song.bars();
        ensure!(
            *turn.start() >= 1 && *turn.end() <= last,
            "the song has bars 1 to {last}"
        );
        let run = Run::Written(Arc::new(song), 0);
        // an intro is thin on purpose, so a turn as thin would pass for it
        let intro = audition::song_form(run.clone(), 0, controls).intro();
        let before = stretches(intro + 1..=turn.start() - 1);
        let turn = stretches(turn);
        ensure!(
            !turn.is_empty() && before.len() >= 2,
            "a turn is {STRETCH} bars or more, {} or more after the intro",
            2 * STRETCH
        );
        let starts = audition::bar_frames(run.clone(), 0, controls);
        let mix = fold(&audition::song(run, 0, controls, &[]));
        let sound = |bars: &RangeInclusive<usize>| {
            let end = starts.get(*bars.end()).copied().unwrap_or(mix.len());
            Sound::of(&mix[starts[bars.start() - 1]..end])
        };
        let before: Vec<Sound> = before.iter().map(sound).collect();
        let turn = turn.into_iter().map(|bars| (sound(&bars), bars));
        Ok(Self::beside(&before, turn.collect()))
    }

    /// Where `turn`'s stretches stand beside the ones `before` it.
    fn beside(before: &[Sound], turn: Vec<(Sound, RangeInclusive<usize>)>) -> Self {
        let own = (0..before.len()).map(|k| {
            let others = before[..k].iter().chain(&before[k + 1..]);
            nearest(&before[k], others).far()
        });
        Self {
            own: own.fold(0.0, f64::max),
            turn: turn
                .into_iter()
                .map(|(sound, bars)| (bars, nearest(&sound, before.iter())))
                .collect(),
        }
    }

    /// How many times as far as the song's own bars the turn stands, at its
    /// furthest stretch.
    fn over(&self) -> f64 {
        let furthest = self.turn.iter().map(|(_, apart)| apart.far());
        furthest.fold(0.0, f64::max) / self.own
    }
}

impl fmt::Display for Stands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bars, apart) in &self.turn {
            writeln!(
                f,
                "bars {}-{}: {:+.1} dB, sound {:.1} dB apart, {:+.0}% struck",
                bars.start(),
                bars.end(),
                apart.level_db,
                apart.sound_db,
                apart.busy_pct
            )?;
        }
        let over = self.over();
        let heard = if over < HEARD { "not heard" } else { "heard" };
        writeln!(
            f,
            "{heard}: {over:.1} times as far as the song's own bars stand, and {HEARD} is heard"
        )
    }
}

/// The whole stretches of `bars`, from their first.
fn stretches(bars: RangeInclusive<usize>) -> Vec<RangeInclusive<usize>> {
    let end = *bars.end();
    bars.step_by(STRETCH)
        .map(|first| first..=first + STRETCH - 1)
        .filter(|stretch| *stretch.end() <= end)
        .collect()
}

/// How far `sound` is from the nearest of `others`.
///
/// # Panics
///
/// If there are none.
fn nearest<'a>(sound: &Sound, others: impl Iterator<Item = &'a Sound>) -> Apart {
    others
        .map(|other| sound.from(other))
        .min_by(|a, b| a.far().total_cmp(&b.far()))
        .expect("a stretch to be near")
}

/// Each band's power in one windowed run of frames.
fn bands(windowed: &[f32]) -> [f64; BANDS] {
    /// Under any band a song sounds in, so an empty one has a level.
    const FLOOR: f64 = 1e-9;
    let (re, im) = audition::transform(windowed);
    let hz_per_bin = f64::from(SAMPLE_RATE) / re.len() as f64;
    let [lo, hi] = SPAN_HZ;
    let edge = |band: usize| lo * (hi / lo).powf(band as f64 / BANDS as f64);
    array::from_fn(|band| {
        let bins = |hz: f64| (hz / hz_per_bin).ceil() as usize;
        let power = (bins(edge(band))..bins(edge(band + 1))).map(|k| re[k].powi(2) + im[k].powi(2));
        power.sum::<f64>() + FLOOR
    })
}

fn db(power: f64) -> f64 {
    10.0 * power.log10()
}
