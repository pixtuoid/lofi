//! Whether somebody listening with half an ear hears a song's B section: how far
//! it stands, as it sounds, from the bars before it, beside how far those stand
//! from one another. A reader of the notes can't say: a new tune over the band
//! that played on is new on the sheet and one long section to the ear (opinion).

use std::array;
use std::fmt;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use anyhow::ensure;
use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, Queue, Run, WrittenSong, fold};
use pixtuoid_lofi_tools::spectrum::Spectrum;

use crate::within;

/// How many bars are heard as one: no more than the shortest B section the
/// `write-songs` skill deals, or that one is refused.
const STRETCH: usize = 4;
/// The fewest stretches between the intro and a B section: each is held
/// against the nearest other, so one alone has none.
const FEWEST_BEFORE: usize = 2;

/// What `b-section` answers, for `--help`.
pub(crate) fn help() -> String {
    format!(
        "Say whether a song's B section is heard: how far each {STRETCH} bars of it stand from the \
         {STRETCH} before it, after the intro, that sound most like them. It takes a section of \
         {STRETCH} bars or more, {} or more after the intro. A tune that an instrument of another \
         kind takes over in the same register is heard and reads low (opinion)",
        FEWEST_BEFORE * STRETCH
    )
}

/// How many times as far as the song's own bars a B section stands that is
/// heard (opinion). #353, which set it, holds the songs it parts.
const HEARD: f64 = 2.0;

/// The frames one spectrum is read over, and from one to the next.
const WINDOW: usize = 4096;
const HOP: usize = WINDOW / 4;

/// The bands a stretch's shape is read in, evenly spaced in pitch between two
/// frequencies: from over the bass's lowest notes, since read from under them
/// [`HEARD`] parts the songs less clearly, to over the hat (opinion).
const BANDS: usize = 24;
const SPAN_HZ: [f64; 2] = [60.0, 10_000.0];

/// How much level, how much shape band for band and how much more or less struck
/// count as much as one another (opinion).
const LEVEL_DB: f64 = 2.0;
const SHAPE_DB: f64 = 1.0;
const STRUCK_PCT: f64 = 20.0;

/// How a stretch of a song sounds.
struct Sound {
    level_db: f64,
    /// Each band's level over the bands' mean, which leaves the level out.
    shape_db: [f64; BANDS],
    /// How much a band rises from one spectrum to the next, in the mean: what
    /// is struck in it.
    struck_db: f64,
}

impl Sound {
    fn of(heard: &[f32]) -> Self {
        let spectra: Vec<[f64; BANDS]> = heard.windows(WINDOW).step_by(HOP).map(bands).collect();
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
            struck_db: rises.sum::<f64>() / ((count - 1.0) * BANDS as f64),
        }
    }

    /// How far this is from `other`.
    fn apart_from(&self, other: &Self) -> Apart {
        let bands = self.shape_db.iter().zip(&other.shape_db);
        Apart {
            level_db: self.level_db - other.level_db,
            shape_db: bands.map(|(a, b)| (a - b).abs()).sum::<f64>() / BANDS as f64,
            struck_pct: 100.0 * (self.struck_db / other.struck_db - 1.0),
        }
    }
}

/// How far one stretch is from another, in each way it can be.
struct Apart {
    level_db: f64,
    shape_db: f64,
    struck_pct: f64,
}

impl Apart {
    fn far(&self) -> f64 {
        self.level_db.abs() / LEVEL_DB
            + self.shape_db / SHAPE_DB
            + self.struck_pct.abs() / STRUCK_PCT
    }
}

/// Where a B section stands beside the bars before it.
pub(crate) struct Contrast {
    /// Each stretch of the section, its bars and how far it is from the stretch
    /// before the section that sounds most like it.
    section: Vec<(RangeInclusive<usize>, Apart)>,
    /// How far the most distant of the stretches before the section is from the
    /// one that sounds most like it.
    own: f64,
}

impl Contrast {
    /// How `song`'s B section in `bars`, counted from 1, stands.
    ///
    /// # Errors
    ///
    /// If the song hasn't all of `bars`, they hold no whole stretch, or fewer than
    /// [`FEWEST_BEFORE`] lie between the song's intro and them.
    pub(crate) fn of(song: WrittenSong, bars: RangeInclusive<usize>) -> anyhow::Result<Self> {
        within(&song, &bars)?;
        let controls = Controls::default();
        let run = Run::Written(Arc::new(song), 0);
        // an intro is thin on purpose, so a section as thin would pass for it
        let pick = Queue::from(run.clone()).next(controls);
        let intro = pick.form().intro();
        let before = stretches(intro + 1..=bars.start() - 1);
        let section = stretches(bars);
        ensure!(
            !section.is_empty() && before.len() >= FEWEST_BEFORE,
            "a B section is {STRETCH} bars or more, {} or more after the intro",
            FEWEST_BEFORE * STRETCH
        );
        let starts = pick.bar_frames();
        let mix = fold(&audition::song(run, controls, &[]));
        let sound =
            |bars: &RangeInclusive<usize>| Sound::of(&mix[frames_of(bars, &starts, mix.len())]);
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
    fn ratio(&self) -> f64 {
        let furthest = self.section.iter().map(|(_, apart)| apart.far());
        furthest.fold(0.0, f64::max) / self.own
    }
}

impl fmt::Display for Contrast {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bars, apart) in &self.section {
            writeln!(
                f,
                "bars {}-{}: {:+.1} dB, shape {:.1} dB apart, {:+.0}% struck",
                bars.start(),
                bars.end(),
                apart.level_db,
                apart.shape_db,
                apart.struck_pct
            )?;
        }
        // to the tenth it is printed to, so the verdict never contradicts it
        let ratio = (10.0 * self.ratio()).round() / 10.0;
        let heard = if ratio < HEARD { "not heard" } else { "heard" };
        writeln!(
            f,
            "{heard}: {ratio:.1} times as far as the song's own bars stand, and {HEARD} is heard"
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

/// The frames `bars`, counted from 1, take of a song `len` frames long, whose
/// bars start on `starts`.
fn frames_of(bars: &RangeInclusive<usize>, starts: &[usize], len: usize) -> Range<usize> {
    starts[bars.start() - 1]..starts.get(*bars.end()).copied().unwrap_or(len)
}

/// How far `sound` is from the one of `others` that sounds most like it.
///
/// # Panics
///
/// If there are none.
fn nearest<'a>(sound: &Sound, others: impl Iterator<Item = &'a Sound>) -> Apart {
    others
        .map(|other| sound.apart_from(other))
        .min_by(|a, b| a.far().total_cmp(&b.far()))
        .expect("a stretch to be near")
}

/// Each band's power in one run of frames.
fn bands(frames: &[f32]) -> [f64; BANDS] {
    /// Under any band a song sounds in, so an empty one has a level.
    const FLOOR: f64 = 1e-9;
    let spectrum = Spectrum::of(&audition::hann(frames));
    let [lo, hi] = SPAN_HZ;
    let edge = |band: usize| lo * (hi / lo).powf(band as f64 / BANDS as f64);
    array::from_fn(|band| spectrum.power(edge(band), edge(band + 1)) + FLOOR)
}

fn db(power: f64) -> f64 {
    10.0 * power.log10()
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use pixtuoid_lofi::dsp::SAMPLE_RATE;

    use super::*;

    /// A song of four bars of intro on the pad alone, eight of the band, whose comp
    /// changes halfway, and four more in which the parts of `goes_on` play as the
    /// band's first four.
    fn song(goes_on: &[&str]) -> WrittenSong {
        const REST: &str = "style hiphop\nkey C major\ntempo 80\nswing none\nlead ep\ncomp ep\n\
             hats 80 40\nkick-late 0\nkit kick 110, snare 100 100, hat 100 100\n\
             intro 4\noutro 0\nbars 16\n\
             pad 1: 0 C C3 E3 G3\npad 2-16 = 1\n\
             lead 5: 0 E5 | 4 G5 | 8 A5\nlead 6-12 = 5\n\
             comp 5: 0 E3 G3 | 8 E3 G3\ncomp 6-8 = 5\n\
             comp 9: 0 E3 G3 | 4 C4 | 8 E3 G3 | 12 C4\ncomp 10-12 = 9\n\
             kick 5: 0 10\nkick 6-12 = 5\nsnare 5: 4 12\nsnare 6-12 = 5\n";
        let on = goes_on.iter().map(|part| format!("{part} 13-16 = 5\n"));
        let text = REST.to_owned() + &on.collect::<String>();
        WrittenSong::read(&text).expect("the song reads")
    }

    /// Bars `bars` of [`song`]'s.
    fn asked(goes_on: &[&str], bars: RangeInclusive<usize>) -> anyhow::Result<Contrast> {
        Contrast::of(song(goes_on), bars)
    }

    /// The last four of [`asked`]'s bars.
    fn contrast(goes_on: &[&str]) -> Contrast {
        asked(goes_on, 13..=16).expect("a section of the song")
    }

    #[test]
    fn a_section_is_heard_where_the_band_leaves_and_not_where_it_plays_on() {
        let on = contrast(&["lead", "comp", "kick", "snare"]);
        assert!(on.ratio() < 1.0, "{on}");
        assert!(on.to_string().contains("\nnot heard: "), "{on}");
        // as thin as the intro, which it isn't held against
        let alone = contrast(&[]);
        assert!(alone.ratio() > HEARD, "{alone}");
        assert!(alone.section[0].1.level_db < 0.0, "{alone}");
        let says = alone.to_string();
        assert!(says.starts_with("bars 13-16: -"), "{says}");
        assert!(says.contains("\nheard: "), "{says}");
    }

    #[test]
    fn a_stretch_takes_its_own_bars_frames() {
        let starts = [0, 10, 25, 45];
        assert_eq!(frames_of(&(1..=2), &starts, 70), 0..25);
        assert_eq!(frames_of(&(2..=3), &starts, 70), 10..45);
        assert_eq!(frames_of(&(3..=4), &starts, 70), 25..70);
    }

    #[test]
    fn a_section_and_the_bars_before_it_stand_as_far_as_their_furthest_stretch() {
        let sound = |level_db| Sound {
            level_db,
            shape_db: [0.0; BANDS],
            struck_db: 1.0,
        };
        // its own bars 1, 1 and 2 dB from the nearest, its section 3 and then 10
        let before = [sound(0.0), sound(1.0), sound(3.0)];
        let section = vec![(sound(-3.0), 13..=16), (sound(13.0), 17..=20)];
        let contrast = Contrast::beside(&before, section);
        assert_eq!(contrast.ratio(), 5.0);
    }

    /// Just under [`HEARD`] and just under what still rounds to it.
    #[test]
    fn a_verdict_never_contradicts_the_number_beside_it() {
        let sound = |level_db| Sound {
            level_db,
            shape_db: [0.0; BANDS],
            struck_db: 1.0,
        };
        for (away, says) in [
            (HEARD - 0.04, "\nheard: 2.0 times"),
            (HEARD - 0.06, "\nnot heard: 1.9 times"),
        ] {
            let section = vec![(sound(1.0 + away), 9..=12)];
            let contrast = Contrast::beside(&[sound(0.0), sound(1.0)], section).to_string();
            assert!(contrast.contains(says), "{contrast}");
        }
    }

    #[test]
    fn each_way_two_stretches_differ_counts_by_its_own_measure() {
        let far = |level_db, shape_db, struck_pct| {
            Apart {
                level_db,
                shape_db,
                struck_pct,
            }
            .far()
        };
        assert_eq!(far(-LEVEL_DB, 0.0, 0.0), 1.0);
        assert_eq!(far(0.0, SHAPE_DB, 0.0), 1.0);
        assert_eq!(far(0.0, 0.0, -STRUCK_PCT), 1.0);
        assert_eq!(far(LEVEL_DB, SHAPE_DB, STRUCK_PCT), 3.0);
    }

    #[test]
    fn a_sounds_level_shape_and_strikes_are_told_apart() {
        let tone = |hz: f64, gain: f64| -> Vec<f32> {
            let step = TAU * hz / f64::from(SAMPLE_RATE);
            (0..SAMPLE_RATE)
                .map(|i| (gain * (step * f64::from(i)).sin()) as f32)
                .collect()
        };
        // a saw sounds in every band, where a tone leaves most to the floor
        let saw = |gain: f64| -> Vec<f32> {
            let step = 50.0 / f64::from(SAMPLE_RATE);
            (0..SAMPLE_RATE)
                .map(|i| (gain * (step * f64::from(i)).fract()) as f32)
                .collect()
        };
        // ten times the amplitude is 20 dB, of level alone
        let louder = Sound::of(&saw(1.0)).apart_from(&Sound::of(&saw(0.1)));
        assert!((louder.level_db - 20.0).abs() < 0.01, "{}", louder.level_db);
        assert!(louder.shape_db < 0.1, "{}", louder.shape_db);
        assert!(louder.struck_pct.abs() < 1.0, "{}", louder.struck_pct);
        let low = Sound::of(&tone(200.0, 0.1));
        let higher = Sound::of(&tone(8000.0, 0.1)).apart_from(&low);
        assert!(higher.level_db.abs() < 0.1, "{}", higher.level_db);
        assert!(higher.shape_db > SHAPE_DB, "{}", higher.shape_db);
        // struck anew every eighth of a second
        let eighth = SAMPLE_RATE as usize / 8;
        let mut struck = tone(200.0, 0.1);
        for (i, x) in struck.iter_mut().enumerate() {
            *x *= 1.0 - (i % eighth) as f32 / eighth as f32;
        }
        let struck = Sound::of(&struck).apart_from(&low);
        assert!(struck.struck_pct > STRUCK_PCT, "{}", struck.struck_pct);
    }

    #[test]
    fn two_shapes_are_as_far_apart_as_their_bands_in_the_mean() {
        let sound = |shape_db| Sound {
            level_db: 0.0,
            shape_db,
            struck_db: 1.0,
        };
        let mut one_band = [0.0; BANDS];
        one_band[0] = BANDS as f64;
        let apart = sound(one_band).apart_from(&sound([0.0; BANDS]));
        assert_eq!(apart.shape_db, 1.0);
    }

    /// A song's last stretch takes in what rings past its last bar.
    #[test]
    fn a_stretch_sounds_the_same_however_long_it_goes_on() {
        // a beat of whole hops, so that each is read alike
        let beat = 8 * HOP;
        let struck = |beats: usize| {
            let frames = (0..WINDOW + beats * beat).map(|i| {
                let at = (i % beat) as f64 / beat as f64;
                ((1.0 - at) * (TAU * 40.0 * at).sin()) as f32
            });
            Sound::of(&frames.collect::<Vec<_>>())
        };
        let longer = struck(8).apart_from(&struck(2));
        assert!(longer.level_db.abs() < 1.0, "{}", longer.level_db);
        assert!(longer.struck_pct.abs() < 1.0, "{}", longer.struck_pct);
    }

    #[test]
    fn a_strike_out_of_silence_is_no_endless_rise() {
        let mut frames = vec![0.0; 2 * WINDOW];
        frames.extend([0.1, -0.1].repeat(WINDOW));
        let struck_db = Sound::of(&frames).struck_db;
        assert!(struck_db.is_finite(), "{struck_db}");
    }

    #[test]
    fn a_section_too_short_or_too_early_is_no_section() {
        let few = "4 bars or more, 8 or more after the intro";
        for (bars, says) in [
            (0..=4, "bars 1 to 16"),
            (13..=17, "bars 1 to 16"),
            (13..=15, few),
            // one stretch lies before it, with none to stand near
            (12..=15, few),
        ] {
            let refused = asked(&[], bars.clone()).err();
            let error = refused.expect("no section").to_string();
            assert!(error.contains(says), "{bars:?}: {error}");
        }
    }

    #[test]
    fn stretches_are_whole_and_follow_one_another() {
        assert_eq!(stretches(5..=12), [5..=8, 9..=12]);
        assert_eq!(stretches(5..=15), [5..=8, 9..=12]);
        assert!(stretches(5..=7).is_empty());
    }
}
