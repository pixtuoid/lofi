//! Whether somebody listening with half an ear hears a song's B section: how far
//! it stands, as it sounds, from the bars before it, beside how far those stand
//! from one another. A reader of the notes can't say: a new tune over the band
//! that played on is new on the sheet and one long section to the ear.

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

/// How many times as far as the song's own bars a B section stands that is
/// heard: it parts 45 of the first 47 written, hiphop's and sleep's, 2.3 times as
/// far or more, from the two faintest, 0.8 and 1.2.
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

/// Where a B section stands beside the bars before it.
pub(crate) struct Stands {
    /// Each stretch of the section, its bars and how far it is from the nearest
    /// stretch before the section.
    section: Vec<(RangeInclusive<usize>, Apart)>,
    /// How far the most distant of the stretches before the section is from the
    /// one nearest it.
    own: f64,
}

impl Stands {
    /// How `song`'s B section in `bars`, counted from 1, stands as a room of
    /// `controls` hears it.
    ///
    /// # Errors
    ///
    /// If the section holds no whole stretch of the song, or fewer than two lie
    /// between the song's intro and it.
    pub(crate) fn of(
        song: WrittenSong,
        controls: Controls,
        bars: RangeInclusive<usize>,
    ) -> anyhow::Result<Self> {
        let last = song.bars();
        ensure!(
            *bars.start() >= 1 && *bars.end() <= last,
            "the song has bars 1 to {last}"
        );
        let run = Run::Written(Arc::new(song), 0);
        // an intro is thin on purpose, so a section as thin would pass for it
        let intro = audition::song_form(run.clone(), 0, controls).intro();
        let before = stretches(intro + 1..=bars.start() - 1);
        let section = stretches(bars);
        ensure!(
            !section.is_empty() && before.len() >= 2,
            "a B section is {STRETCH} bars or more, {} or more after the intro",
            2 * STRETCH
        );
        let starts = audition::bar_frames(run.clone(), 0, controls);
        let mix = fold(&audition::song(run, 0, controls, &[]));
        let sound = |bars: &RangeInclusive<usize>| {
            let end = starts.get(*bars.end()).copied().unwrap_or(mix.len());
            Sound::of(&mix[starts[bars.start() - 1]..end])
        };
        let before: Vec<Sound> = before.iter().map(sound).collect();
        let section = section.into_iter().map(|bars| (sound(&bars), bars));
        Ok(Self::beside(&before, section.collect()))
    }

    /// Where `section`'s stretches stand beside the ones `before` it.
    fn beside(before: &[Sound], section: Vec<(Sound, RangeInclusive<usize>)>) -> Self {
        let own = (0..before.len()).map(|k| {
            let others = before[..k].iter().chain(&before[k + 1..]);
            nearest(&before[k], others).far()
        });
        Self {
            own: own.fold(0.0, f64::max),
            section: section
                .into_iter()
                .map(|(sound, bars)| (bars, nearest(&sound, before.iter())))
                .collect(),
        }
    }

    /// How many times as far as the song's own bars the section stands, at
    /// its furthest stretch.
    fn over(&self) -> f64 {
        let furthest = self.section.iter().map(|(_, apart)| apart.far());
        furthest.fold(0.0, f64::max) / self.own
    }
}

impl fmt::Display for Stands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bars, apart) in &self.section {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Four bars of intro on the pad alone, eight of the band, whose comp
    /// changes halfway, and four more in which the parts of `goes_on` play as
    /// the band's first four.
    fn stands(goes_on: &[&str]) -> Stands {
        const HEAD: &str = "key C major\ntempo 80\nswing none\nlead kalimba\ncomp guitar\n\
             hats 80 40\nkick-late 0\nkit kick 110, snare 100 100, hat 100 100\n\
             intro 4\noutro 0\nbars 16\n\
             pad 1: 0 C C3 E3 G3\npad 2-16 = 1\n\
             lead 5: 0 E5 | 4 G5 | 8 A5\nlead 6-12 = 5\n\
             comp 5: 0 E3 G3 | 8 E3 G3\ncomp 6-8 = 5\n\
             comp 9: 0 E3 G3 | 4 C4 | 8 E3 G3 | 12 C4\ncomp 10-12 = 9\n\
             kick 5: 0 10\nkick 6-12 = 5\nsnare 5: 4 12\nsnare 6-12 = 5\n";
        let on = goes_on.iter().map(|part| format!("{part} 13-16 = 5\n"));
        let text = HEAD.to_owned() + &on.collect::<String>();
        let song = audition::read_song(&text, Controls::default()).expect("the song reads");
        Stands::of(song, Controls::default(), 13..=16).expect("a section of the song")
    }

    #[test]
    fn a_section_is_heard_where_the_band_leaves_and_not_where_it_plays_on() {
        let on = stands(&["lead", "comp", "kick", "snare"]);
        assert!(on.over() < 1.0, "{on}");
        assert!(on.to_string().contains("\nnot heard: "), "{on}");
        // as thin as the intro, which it isn't held against
        let alone = stands(&[]);
        assert!(alone.over() > HEARD, "{alone}");
        assert!(alone.section[0].1.level_db < 0.0, "{alone}");
        let says = alone.to_string();
        assert!(says.starts_with("bars 13-16: -"), "{says}");
        assert!(says.contains("\nheard: "), "{says}");
    }

    #[test]
    fn a_section_stands_as_far_as_its_furthest_stretch() {
        let sound = |level_db| Sound {
            level_db,
            shape_db: [0.0; BANDS],
            busy_db: 1.0,
        };
        // its own bars 1 dB apart, its section 3 and then 5 from the nearest
        let section = vec![(sound(-3.0), 9..=12), (sound(6.0), 13..=16)];
        let stands = Stands::beside(&[sound(0.0), sound(1.0)], section);
        assert_eq!(stands.over(), 5.0);
    }

    #[test]
    fn each_way_two_stretches_differ_counts_by_its_own_measure() {
        let far = |level_db, sound_db, busy_pct| {
            Apart {
                level_db,
                sound_db,
                busy_pct,
            }
            .far()
        };
        assert_eq!(far(-LEVEL_DB, 0.0, 0.0), 1.0);
        assert_eq!(far(0.0, SOUND_DB, 0.0), 1.0);
        assert_eq!(far(0.0, 0.0, -BUSY_PCT), 1.0);
        assert_eq!(far(LEVEL_DB, SOUND_DB, BUSY_PCT), 3.0);
    }

    #[test]
    fn a_sounds_level_shape_and_strikes_are_told_apart() {
        let tone = |hz: f64, gain: f64| -> Vec<f32> {
            let step = TAU * hz / f64::from(SAMPLE_RATE);
            (0..SAMPLE_RATE)
                .map(|i| (gain * (step * f64::from(i)).sin()) as f32)
                .collect()
        };
        let low = Sound::of(&tone(200.0, 0.1));
        // ten times the amplitude is 20 dB, of level alone
        let louder = Sound::of(&tone(200.0, 1.0)).from(&low);
        assert!((louder.level_db - 20.0).abs() < 0.01, "{}", louder.level_db);
        let higher = Sound::of(&tone(2000.0, 0.1)).from(&low);
        assert!(higher.level_db.abs() < 0.1, "{}", higher.level_db);
        assert!(higher.sound_db > SOUND_DB, "{}", higher.sound_db);
        // struck anew every eighth of a second
        let eighth = SAMPLE_RATE as usize / 8;
        let mut struck = tone(200.0, 0.1);
        for (i, x) in struck.iter_mut().enumerate() {
            *x *= 1.0 - (i % eighth) as f32 / eighth as f32;
        }
        let struck = Sound::of(&struck).from(&low);
        assert!(struck.busy_pct > BUSY_PCT, "{}", struck.busy_pct);
    }

    #[test]
    fn a_section_too_short_or_too_early_is_no_section() {
        let text = include_str!("../../../testdata/two-bars.txt");
        let asked = |bars| {
            let song = audition::read_song(text, Controls::default()).expect("the song reads");
            Stands::of(song, Controls::default(), bars).map(|stands| stands.to_string())
        };
        for (bars, says) in [
            (0..=1, "bars 1 to 2"),
            (1..=3, "bars 1 to 2"),
            (1..=2, "4 bars or more, 8 or more after the intro"),
        ] {
            let error = asked(bars).expect_err("no section").to_string();
            assert!(error.contains(says), "{error}");
        }
    }

    #[test]
    fn stretches_are_whole_and_follow_one_another() {
        assert_eq!(stretches(5..=12), [5..=8, 9..=12]);
        assert_eq!(stretches(5..=15), [5..=8, 9..=12]);
        assert!(stretches(5..=7).is_empty());
    }
}
