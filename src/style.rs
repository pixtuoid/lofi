//! The styles lofi plays, one record each, so a style is defined in one place,
//! as jacbz/Lofi's `ProducerPreset` holds a preset's bass, harmony, arpeggio
//! and melody instruments
//! (<https://github.com/jacbz/Lofi/blob/main/client/src/producer_presets.ts>).

use std::fmt;

use crate::Controls;
use crate::compose::{
    BassStyle, CompStyle, Degree, DrumStyle, Edge, FormChances, GrooveChances, HarmonyChances,
    HatFigure, Instrument, Kit, Lane, Layer, LeadEntry, LeadStyle, Looseness, PHRASE_BARS,
    PartSwing, Playing, SIXTEENTH_SOFTER, STEPS_PER_BEAT, SongChances, Spread, Swing,
    VOICING_FLOOR,
};
use crate::synth::{BassVoice, ChordTone, DRIVE, Dipped, Gains, PadTone, Recipe, Sound};

/// Every knob a style's songs are written and sounded with. Its
/// records are `static`s, so a style is its record: "All references and raw
/// pointers to the static refer to the same allocation"
/// (<https://doc.rust-lang.org/reference/items/static-items.html>).
pub struct Style {
    /// The playlist it learns from, which names it everywhere: a song's file
    /// says it, its `Debug` prints this in place of every knob, and the judge
    /// reads a take's corpus from it.
    pub(crate) name: &'static str,
    pub(crate) time_of_day: TimeOfDay,
    /// What a seed draws its writers' drafts by, in a style that has drafts.
    pub(crate) draft: Option<SongChances>,
    pub(crate) playing: Playing,
    pub(crate) sound: Sound,
}

/// When a style plays, shuffled together with every other of its time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeOfDay {
    Day,
    Night,
}

impl TimeOfDay {
    fn of(daylight: f32) -> Self {
        if daylight < Controls::DUSK {
            Self::Night
        } else {
            Self::Day
        }
    }
}

impl Style {
    /// Every style, one of which a song's file names.
    pub const ALL: &'static [&'static Self] = &[&HIPHOP, &SLEEP, &BOSSA, &JAZZ, &HOUSE];

    /// Its name.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Whether a song of it may start under `controls`: one of the style they ask
    /// for, or of any their time of day plays.
    pub(crate) fn plays(&'static self, controls: Controls) -> bool {
        match controls.style {
            Some(asked) => self == asked,
            None => self.time_of_day == TimeOfDay::of(controls.daylight),
        }
    }
}

impl PartialEq for Style {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl fmt::Debug for Style {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

/// Those a seed draws drafts in, and what it draws them by.
#[cfg(test)]
pub(crate) fn drawn_styles() -> impl Iterator<Item = (&'static Style, &'static SongChances)> {
    (Style::ALL.iter()).filter_map(|&style| Some((style, style.draft.as_ref()?)))
}

/// Hiphop's band, but for keys that roll a chord slower than any style's, in songs
/// written with no drafts: for a test of the roll.
#[cfg(test)]
pub(crate) static SLOW_ROLL: Style = Style {
    name: "slow roll",
    draft: None,
    playing: Playing {
        roll: Spread::between(0.03, 0.04),
        ..HIPHOP.playing
    },
    ..HIPHOP
};

/// Sleep's band, but for its parts' swing, each its song's, in songs written with
/// no drafts: for a test of either.
#[cfg(test)]
pub(crate) static ALL_SWING: Style = Style {
    name: "all swing",
    draft: None,
    playing: Playing {
        comp_swing: PartSwing::Song,
        drums: DrumStyle {
            kick_swing: PartSwing::Song,
            snare_swing: PartSwing::Song,
            ..SLEEP.playing.drums
        },
        bass: BassStyle {
            swing: PartSwing::Song,
            ..SLEEP.playing.bass
        },
        ..SLEEP.playing
    },
    ..SLEEP
};

/// Hiphop's record, in songs written with no drafts, but for how its lanes
/// sound, which the tests of those play: its chords and lead dip one depth under
/// a kick and its bass another, and the chords and lead play at one width, all
/// three figures no style's.
#[cfg(test)]
pub(crate) static UNEVEN_LANES: Style = Style {
    draft: None,
    sound: Sound {
        duck_db: Dipped {
            melodic: 10.0,
            bass: 15.0,
        },
        melodic_side_db: -2.0,
        ..HIPHOP.sound
    },
    ..HIPHOP
};

/// Every lane but the crackle, which is the record's own noise.
const MUSIC: &[Lane] = &[
    Lane::Pad,
    Lane::Sparkle,
    Lane::Comp,
    Lane::Drums,
    Lane::Bass,
];

/// How far the stems of hiphop's playlist dip (LOFI-BIBLE.md §2). That sleep's
/// and jazz lofi's lanes dip as far is opinion.
const DUCK_DB: Dipped<f32> = Dipped {
    melodic: 6.0,
    bass: 6.0,
};

/// Hiphop's piano and guitar stems' median, as the PR that set it measured them
/// on Logic Pro's stem split, their width as much in the 30 ms after an onset as
/// in the tail. Opinion: the pad and the lead, which the split gives no stem of
/// their own, play as wide, and sleep's three and jazz lofi's as hiphop's.
const MELODIC_SIDE_DB: f64 = -6.85;

/// Hiphop's bass recipe, which every other style's starts from.
const BASS: Recipe = Recipe {
    cutoff_hz: 900.0,
    // barely, since the voice sounds the hiphop playlist's basses' harmonics
    // itself: the shared drive's tanh wrote a 3rd over them
    // (`the_bass_lanes_tape_adds_little_third`)
    drive: 0.3,
    gains: Gains {
        into_tape: 1.1600,
        // turned down (opinion) to hold the bass's share of the mix's loudness
        // when its window rose to G1, by the measurement in that change (#37),
        // and kept down as the window came down (`compose`'s `BASS_LOW`)
        out: 0.6561,
    },
};

/// Hiphop's comp recipe, which every other style's starts from.
const COMP: Recipe = Recipe {
    cutoff_hz: 2400.0,
    drive: DRIVE,
    gains: Gains {
        into_tape: 0.5689,
        out: 0.7984,
    },
};

/// The median of hiphop's tracks' comps, apart from the drums', since over those
/// tracks the two show no link, and sleep's are too few to tell (LOFI-BIBLE §2).
/// That the lead keeps it too is opinion.
const COMP_SWING: PartSwing = PartSwing::Own(Swing::Eighths(0.515));

/// The roll of a chord a hand plays, a voice to the next, in seconds.
const HANDS_ROLL: Spread = Spread {
    base: 0.012,
    span: 0.008,
};

/// Opinion: the tracks' snares were measured by their lag behind the hats alone
/// (LOFI-BIBLE §2).
const SNARE_SWING: PartSwing = PartSwing::Own(Swing::Straight);

/// Opinion: the tracks' basses show no link to the swing their kicks keep, which
/// doesn't say they keep none (LOFI-BIBLE §3).
const BASS_SWING: PartSwing = PartSwing::Own(Swing::Straight);

/// A stroke on its chord's first 16th says the chord, and an answer to the lead
/// struck as hard stands over the mix where the lead rests (opinion).
const COMP_ANSWER_GAIN: f32 = 0.8;

/// A#4 (opinion, the song writers').
const COMP_HI: u8 = 70;

/// F2 (opinion, the song writers').
const BASS_HI: u8 = 41;

/// The one strong 16th of a bass that leans on its bar's first (opinion).
const DOWNBEAT: &[usize] = &[0];

/// The velocities the guitar's string and cabinet and the piano's hammer were
/// fitted at, which every comp of hiphop's is struck at and sleep's nylon.
const FITTED_COMP: Spread = Spread {
    base: 0.42,
    span: 0.30,
};

/// The nylon-string guitar's part in hiphop and in sleep, whose writers may pick
/// it, and in bossa but for its velocities.
const NYLON: CompStyle = CompStyle {
    instrument: Instrument::Nylon,
    velocity: FITTED_COMP,
    dur: None,
};

/// Hiphop's playlist's hats and sleep's sit about as far under their snares
/// (LOFI-BIBLE §2), so one range serves both. The range is opinion: it keeps the hats
/// near the share of the kit their voice was fitted at.
const HAT_OVER_SNARE: Spread = Spread::between(0.24, 0.88);

/// A shaker's hand that shakes as hard as the middle of a style's `hats` strikes
/// its hats: no measure says how a playlist's shakers sit beside them (opinion).
const fn shaken_as(hats: Spread) -> [f32; STEPS_PER_BEAT] {
    let eighth = hats.base + hats.span / 2.0;
    let odd = eighth * SIXTEENTH_SOFTER;
    [eighth, odd, eighth, odd]
}

/// `--` is a ghost note: a third of hiphop's snare is inside LOFI-BIBLE §2's 25
/// to 50% of full velocity. That its other drums and the other styles' kits, but
/// house's, take the same share, and what `++` is worth, are opinion.
const MARK_GAINS: [f32; 2] = [1.0 / 3.0, 1.2];

/// Hip-hop beats.
pub static HIPHOP: Style = Style {
    name: "hiphop",
    time_of_day: TimeOfDay::Day,
    draft: Some(SongChances {
        lead_instruments: &[
            (Instrument::Pluck, 35),
            (Instrument::Kalimba, 25),
            (Instrument::EpVel, 40),
        ],
        // each instrument's mean share of its playlist's typical tracks'
        // melodic stems, the EP's that of the stem Logic Pro's split puts it
        // in (the PR that added the guitar holds their stems' split)
        comp_instruments: &[
            (Instrument::EpVel, 29),
            (Instrument::Guitar, 39),
            (Instrument::Piano, 32),
        ],
        harmony: HarmonyChances {
            major_share: 0.8,
            split_share: 0.4,
            triad_p: |degree| match degree {
                Degree::C => 0.72,
                Degree::Dm => 0.20,
                Degree::Em => 0.47,
                Degree::F => 0.29,
                Degree::G => 0.74,
                Degree::Am => 0.42,
            },
        },
        drums: GrooveChances {
            half_time_p: 0.1,
            kick_p: [
                1.0, 0.02, 0.10, 0.08, 0.01, 0.01, 0.15, 0.08, 0.16, 0.09, 0.61, 0.04, 0.02, 0.03,
                0.03, 0.11,
            ],
            hat_figures: &[
                (HatFigure::Quarters, 11),
                (HatFigure::OffEighths, 4),
                (HatFigure::Eighths, 64),
                (HatFigure::Sixteenths, 21),
            ],
            swung_p: 0.49,
            open_hat_p: 0.17,
        },
        form: FormChances {
            // its playlist's tracks, counted (LOFI-BIBLE R11)
            phrases: &[(3, 17), (4, 28), (5, 34), (6, 29)],
            intro_edges: &[(None, 67), (Some(Edge::Fade), 27), (Some(Edge::Filter), 10)],
            // but the 4 tracks whose kit and bass rest at different times
            rests: &[
                (&[Layer::Drums, Layer::Bass], 38),
                (&[Layer::Bass], 21),
                (&[Layer::Drums], 12),
                (&[], 33),
            ],
            // an intro may open on a "melodic fragment" (Fields-Meyer 2025,
            // p.140), practitioners bring in "one element at a time for four
            // or eight bar phrases"
            // (<https://www.native-instruments.com/blogs/blog/lo-fi-hip-hop-beats>),
            // and LOFI-BIBLE R11's lead stems enter on a phrase's line, most
            // often a phrase after the beat (opinion)
            lead_entries: &[
                (LeadEntry::Intro, 1),
                (LeadEntry::Body(0), 1),
                (LeadEntry::Body(PHRASE_BARS / 2), 1),
                (LeadEntry::Body(PHRASE_BARS), 2),
            ],
            // most of LOFI-BIBLE R11's lead stems play less of the body than a
            // late entry alone leaves, so most songs rest it too (opinion)
            lead_rest_p: 0.75,
        },
    }),
    playing: Playing {
        lead: LeadStyle {
            // F4 to D6 (opinion, the song writers')
            lo: 65,
            hi: 86,
            velocity: Spread {
                base: 0.34,
                span: 0.10,
            },
            dur: 2.0,
            instruments: &[Instrument::Pluck, Instrument::Kalimba, Instrument::EpVel],
        },
        comp: &[
            CompStyle {
                instrument: Instrument::EpVel,
                velocity: FITTED_COMP,
                dur: Some(0.9),
            },
            CompStyle {
                instrument: Instrument::Guitar,
                velocity: FITTED_COMP,
                dur: None,
            },
            CompStyle {
                instrument: Instrument::Piano,
                velocity: FITTED_COMP,
                dur: None,
            },
            NYLON,
        ],
        roll: HANDS_ROLL,
        pad_lo: VOICING_FLOOR,
        comp_hi: COMP_HI,
        comp_answer_gain: COMP_ANSWER_GAIN,
        comp_swing: COMP_SWING,
        drums: DrumStyle {
            kick_swing: PartSwing::Song,
            snare_swing: SNARE_SWING,
            downbeat_gain: 0.82,
            kick_gain: 0.70,
            snare_gain: 0.85,
            hats_over_snare: HAT_OVER_SNARE,
            shaker_over_snare: shaken_as(HAT_OVER_SNARE),
            mark_gains: MARK_GAINS,
            looseness: Looseness::HAND,
        },
        bass: BassStyle {
            lag: Spread::between(0.035, 0.05),
            swing: BASS_SWING,
            strong: DOWNBEAT,
            hi: BASS_HI,
        },
        // an even spread whose quartiles are about its playlist's
        bpm: Spread::between(62.0, 85.0),
        // each span ends where our kit, read as its playlist's tracks are,
        // reads their P25 and P75 (the PR that set the spans holds the
        // measures), but for the hats' band, whose highest draw keeps its
        // center under the drums' low-pass, as
        // `a_hat_sounds_under_the_drums_chain` holds the written songs'
        kit: Kit {
            kick_fall: Spread::between(1.06, 1.43),
            snare_fall: Spread::between(0.63, 1.34),
            snare_band: Spread::between(0.73, 1.1),
            hat_fall: Spread::between(0.95, 1.71),
            hat_band: Spread::between(0.84, 1.65),
        },
    },
    sound: Sound {
        pad: PadTone {
            cutoff_hz: 2600.0,
            swell_hz: 0.22,
            swell_depth: 0.05,
            gains: Gains {
                into_tape: 0.1376,
                out: 0.7424,
            },
            // at Moderate by the owner's ear: louder, it fills the gaps the
            // beat leaves; Busy keeps sleep's ratio to it, which is opinion
            tier_gains: [0.75, 0.225, 0.20],
        },
        chord: ChordTone {
            ring_s: 0.9,
            attack_s: 0.25,
            attack_step_s: 0.08,
            release_s: 1.2,
            h2: 0.30,
            h3: 0.08,
        },
        sparkle: Recipe {
            cutoff_hz: 3200.0,
            drive: DRIVE,
            gains: Gains {
                into_tape: 1.0414,
                out: 0.6590,
            },
        },
        comp: COMP,
        bass_voice: BassVoice::Electric,
        bass: BASS,
        drums: Recipe {
            cutoff_hz: 6500.0,
            drive: 2.2,
            gains: Gains {
                into_tape: 0.5398,
                out: 1.3303,
            },
        },
        lead_gains_db: &[],
        filtered: MUSIC,
        duck_db: DUCK_DB,
        melodic_side_db: MELODIC_SIDE_DB,
        pop_peak_db: -41.5,
        level_db: [-0.4, 2.7, 1.7],
    },
};

/// Soft and slow.
pub static SLEEP: Style = Style {
    name: "sleep",
    time_of_day: TimeOfDay::Night,
    draft: Some(SongChances {
        // what sings the tune on the 24 of its playlist's tracks that readers
        // found one in: an electric guitar on 14, keys on 8, and on 2 a pluck and
        // a synth, which the vibraphone stands for (opinion)
        lead_instruments: &[
            (Instrument::Vibraphone, 2),
            (Instrument::EpVel, 8),
            (Instrument::Archtop, 14),
        ],
        comp_instruments: &[(Instrument::EpVel, 1)],
        harmony: HarmonyChances {
            major_share: 0.42,
            split_share: 0.2,
            // the reader misses too many of its playlist's 7ths to give a
            // share (LOFI-BIBLE R1)
            triad_p: |_| 0.0,
        },
        drums: GrooveChances {
            half_time_p: 0.15,
            kick_p: [
                1.0, 0.0, 0.06, 0.08, 0.0, 0.0, 0.15, 0.01, 0.06, 0.0, 0.53, 0.02, 0.0, 0.06, 0.10,
                0.10,
            ],
            hat_figures: &[
                (HatFigure::Quarters, 24),
                (HatFigure::OffEighths, 8),
                (HatFigure::Eighths, 62),
                (HatFigure::Sixteenths, 6),
            ],
            swung_p: 0.78,
            open_hat_p: 0.0,
        },
        form: FormChances {
            // its playlist's tracks, counted (LOFI-BIBLE R11)
            phrases: &[(3, 24), (4, 13), (5, 10), (6, 1)],
            intro_edges: &[(None, 17), (Some(Edge::Fade), 26), (Some(Edge::Filter), 3)],
            // but the 2 tracks whose kit and bass rest at different times
            rests: &[
                (&[Layer::Drums, Layer::Bass], 23),
                (&[Layer::Drums], 5),
                (&[], 18),
            ],
            // the lead plays wherever its keys play: the lead-stem read behind
            // hiphop's can't read this playlist's (LOFI-BIBLE R11), and the
            // judge scores this lead ahead of one with hiphop's lead entries
            // and lead rests (the PR that set these two holds the run)
            lead_entries: &[(LeadEntry::Intro, 1)],
            lead_rest_p: 0.0,
        },
    }),
    playing: Playing {
        lead: LeadStyle {
            // C4 to D6 (LOFI-BIBLE R7)
            lo: 60,
            hi: 86,
            velocity: Spread {
                base: 0.25,
                span: 0.12,
            },
            dur: 2.2,
            instruments: &[
                Instrument::Vibraphone,
                Instrument::EpVel,
                Instrument::Archtop,
            ],
        },
        comp: &[
            CompStyle {
                instrument: Instrument::EpVel,
                velocity: Spread {
                    base: 0.35,
                    span: 0.25,
                },
                dur: Some(1.1),
            },
            NYLON,
        ],
        roll: HANDS_ROLL,
        pad_lo: VOICING_FLOOR,
        comp_hi: COMP_HI,
        comp_answer_gain: COMP_ANSWER_GAIN,
        comp_swing: COMP_SWING,
        drums: DrumStyle {
            kick_swing: PartSwing::Own(Swing::Straight),
            snare_swing: SNARE_SWING,
            // a kit under hiphop's, by LOFI-BIBLE §3's sleepy snare
            downbeat_gain: 0.5,
            kick_gain: 0.38,
            snare_gain: 0.43,
            hats_over_snare: HAT_OVER_SNARE,
            shaker_over_snare: shaken_as(HAT_OVER_SNARE),
            mark_gains: MARK_GAINS,
            looseness: Looseness::HAND,
        },
        bass: BassStyle {
            lag: Spread::between(0.05, 0.07),
            swing: BASS_SWING,
            strong: DOWNBEAT,
            hi: BASS_HI,
        },
        // an even spread whose quartiles are about its playlist's
        bpm: Spread::between(56.0, 76.0),
        // set as hiphop's are
        kit: Kit {
            kick_fall: Spread::between(1.3, 1.61),
            snare_fall: Spread::between(0.57, 0.98),
            snare_band: Spread::between(0.76, 1.18),
            hat_fall: Spread::between(0.76, 1.52),
            hat_band: Spread::between(0.82, 1.65),
        },
    },
    sound: Sound {
        pad: PadTone {
            cutoff_hz: 2200.0,
            swell_hz: 0.15,
            swell_depth: 0.04,
            gains: Gains {
                into_tape: 0.1639,
                out: 0.4942,
            },
            // the fall from Empty is set on hiphop's playlist and not read on
            // sleep's: what holds the pad to sleep's is `gains.out`
            tier_gains: [0.75, 0.45, 0.40],
        },
        chord: ChordTone {
            ring_s: 1.2,
            attack_s: 0.5,
            attack_step_s: 0.1,
            release_s: 1.8,
            h2: 0.22,
            h3: 0.05,
        },
        sparkle: Recipe {
            cutoff_hz: 2800.0,
            drive: DRIVE,
            gains: Gains {
                into_tape: 1.1510,
                out: 0.4839,
            },
        },
        comp: Recipe {
            cutoff_hz: 2000.0,
            gains: Gains {
                // back with the pad, which covers its notes, as the lead is
                // (`sleeps_notes_seldom_lift_its_mix`)
                out: 0.5652,
                ..COMP.gains
            },
            ..COMP
        },
        bass_voice: BassVoice::Electric,
        bass: Recipe {
            cutoff_hz: 700.0,
            ..BASS
        },
        drums: Recipe {
            cutoff_hz: 6000.0,
            drive: 2.0,
            gains: Gains {
                into_tape: 0.9768,
                out: 0.9123,
            },
        },
        lead_gains_db: &[],
        filtered: MUSIC,
        duck_db: DUCK_DB,
        melodic_side_db: MELODIC_SIDE_DB,
        pop_peak_db: -53.5,
        level_db: [2.1, 4.2, 3.7],
    },
};

/// The loud and the soft of the shaker's hand on the first beat of a bar in the
/// take of "Written By Hand" the owner liked, its first 16th as hard as the
/// middle of its hats, as [`shaken_as`] has it.
const BOSSA_SHAKEN: [f32; STEPS_PER_BEAT] = {
    let loud = shaken_as(HAT_OVER_SNARE)[0];
    [loud, 0.38 * loud, 0.62 * loud, 0.45 * loud]
};

pub(crate) static BOSSA: Style = Style {
    name: "bossa",
    time_of_day: TimeOfDay::Day,
    draft: None,
    playing: Playing {
        lead: LeadStyle {
            // C4 to D6 (opinion, the song writers')
            lo: 60,
            hi: 86,
            velocity: Spread {
                base: 0.50,
                span: 0.16,
            },
            dur: 2.0,
            instruments: &[
                Instrument::Saxophone,
                Instrument::Vibraphone,
                Instrument::EpVel,
            ],
        },
        comp: &[
            CompStyle {
                // about the strokes of the take of "Written By Hand" the owner
                // liked
                velocity: Spread {
                    base: 0.42,
                    span: 0.18,
                },
                ..NYLON
            },
            CompStyle {
                instrument: Instrument::Piano,
                // struck harder than the guitar, so that the comp's lane is as
                // loud on either
                velocity: Spread {
                    base: 0.50,
                    span: 0.21,
                },
                dur: None,
            },
        ],
        // straight, as its songs are: "the rhythmic flow consists of evenly
        // spaced subdivisions" (Jovino Santos Neto, "Ginga", p. 1:
        // https://web.uvic.ca/~aschloss/course_mat/MU320/Global%20Rhtyhm%20and%20Human%20Consciousness/ARTICLES%20AND%20REFS%20FOR%20320/Brazilian_groove_ginga.pdf)
        comp_swing: PartSwing::Song,
        roll: HANDS_ROLL,
        pad_lo: VOICING_FLOOR,
        // E5, a guitar's 12th fret, over which its body is in the hand's way
        // (opinion)
        comp_hi: 76,
        // its comp plays one figure through a chord, no stroke of it an answer
        // to the lead (opinion)
        comp_answer_gain: 1.0,
        drums: DrumStyle {
            kick_swing: PartSwing::Song,
            snare_swing: PartSwing::Song,
            downbeat_gain: 0.82,
            kick_gain: 0.70,
            // nearer the kick than hiphop's, as its playlist's snares are
            snare_gain: 0.78,
            // as hiphop's (opinion): each of its songs says one level within it
            hats_over_snare: HAT_OVER_SNARE,
            mark_gains: MARK_GAINS,
            shaker_over_snare: BOSSA_SHAKEN,
            looseness: Looseness::HAND,
        },
        bass: BassStyle {
            // closer behind the kick than hiphop's, since the two strike as one
            // (opinion)
            lag: Spread::between(0.010, 0.018),
            swing: PartSwing::Song,
            // both ones (opinion): a bar here is two of the 2/4 bars bossa nova
            // is written in ("Ginga", p. 2, which accents their second beat)
            strong: &[0, 8],
            // G2, its highest string open (opinion, the song writers')
            hi: 43,
        },
        // from its playlist's slowest track to its fastest, since each of its
        // songs takes a track's tempo
        bpm: Spread::between(64.0, 91.0),
        // set as hiphop's are, but for the hats' upper ends, which stop where
        // hiphop's do: no longer hat has been heard, and
        // `a_hat_sounds_under_the_drums_chain` holds the written songs' bands
        // under every style's drums' corner
        kit: Kit {
            kick_fall: Spread::between(1.18, 1.61),
            snare_fall: Spread::between(0.56, 1.12),
            snare_band: Spread::between(0.93, 1.18),
            hat_fall: Spread::between(1.33, HIPHOP.playing.kit.hat_fall.hi()),
            hat_band: Spread::between(1.36, HIPHOP.playing.kit.hat_band.hi()),
        },
    },
    sound: Sound {
        // none of its songs gives the pad a note
        pad: HIPHOP.sound.pad,
        chord: HIPHOP.sound.chord,
        // the lead's corner and the comp's are those of the take of "Written By
        // Hand" the owner liked
        sparkle: Recipe {
            cutoff_hz: 1100.0,
            gains: Gains {
                out: 0.8248,
                ..HIPHOP.sound.sparkle.gains
            },
            ..HIPHOP.sound.sparkle
        },
        comp: Recipe {
            cutoff_hz: 3000.0,
            gains: Gains {
                out: 0.7538,
                ..COMP.gains
            },
            ..COMP
        },
        bass_voice: BassVoice::Double,
        bass: Recipe {
            gains: Gains {
                out: 0.5333,
                ..BASS.gains
            },
            ..BASS
        },
        drums: Recipe {
            gains: Gains {
                out: 1.2852,
                ..HIPHOP.sound.drums.gains
            },
            ..HIPHOP.sound.drums
        },
        lead_gains_db: &[],
        filtered: MUSIC,
        // shallower than hiphop's: no measure says how far its tracks' kicks
        // press their chords down (opinion)
        duck_db: Dipped {
            melodic: 2.0,
            bass: 2.0,
        },
        // by how much narrower its playlist's `other` stems read than hiphop's
        melodic_side_db: MELODIC_SIDE_DB - 2.64,
        // its playlist's ticks read as far under their tracks as hiphop's
        pop_peak_db: HIPHOP.sound.pop_peak_db,
        level_db: [3.5, 2.1, 0.8],
    },
};

/// Jazz lofi's comps' velocities, about the strokes of the take of "Last Desk
/// Lamp" the owner liked.
const JAZZ_COMP: Spread = Spread {
    base: 0.34,
    span: 0.14,
};

/// How hard the take of "Last Desk Lamp" the owner liked strikes its snare.
const JAZZ_SNARE: f32 = 0.44;

/// Hiphop's hats, over a snare struck softer than hiphop's.
const JAZZ_HATS: Spread = {
    let softer = HIPHOP.playing.drums.snare_gain / JAZZ_SNARE;
    Spread::between(HAT_OVER_SNARE.base * softer, HAT_OVER_SNARE.hi() * softer)
};

pub(crate) static JAZZ: Style = Style {
    name: "jazzlofi",
    time_of_day: TimeOfDay::Day,
    draft: None,
    playing: Playing {
        lead: LeadStyle {
            // E3 to C6: a tenor's low notes to a pianist's right hand (opinion,
            // the song writers')
            lo: 52,
            hi: 84,
            // opinion
            velocity: Spread {
                base: 0.46,
                span: 0.20,
            },
            dur: 2.0,
            instruments: &[Instrument::Saxophone, Instrument::Piano],
        },
        comp: &[
            CompStyle {
                instrument: Instrument::Piano,
                velocity: JAZZ_COMP,
                dur: None,
            },
            CompStyle {
                instrument: Instrument::Guitar,
                velocity: JAZZ_COMP,
                dur: None,
            },
        ],
        // one swing for the whole band, as its songs' hats have it (opinion)
        comp_swing: PartSwing::Song,
        roll: HANDS_ROLL,
        // none of its songs gives the pad a note
        pad_lo: VOICING_FLOOR,
        // D#5, where a pianist's left hand still lies under a saxophone
        // (opinion, the song writers')
        comp_hi: 75,
        // its writers mark which strokes are soft
        comp_answer_gain: 1.0,
        drums: DrumStyle {
            kick_swing: PartSwing::Song,
            snare_swing: PartSwing::Song,
            // the kick as the take of "Last Desk Lamp" the owner liked strikes it
            downbeat_gain: 0.74,
            kick_gain: 0.63,
            snare_gain: JAZZ_SNARE,
            hats_over_snare: JAZZ_HATS,
            mark_gains: MARK_GAINS,
            shaker_over_snare: shaken_as(JAZZ_HATS),
            looseness: Looseness::HAND,
        },
        bass: BassStyle {
            // as in the take of "Last Desk Lamp" the owner liked
            lag: Spread::between(0.018, 0.032),
            swing: PartSwing::Song,
            strong: DOWNBEAT,
            // F3, the highest note its voice is fitted to: a bass that has the
            // tune lies where a small speaker still says it (opinion)
            hi: 53,
        },
        // its playlist's 5th to 95th percentile over 74 tracks, since each of its
        // songs takes one track's
        bpm: Spread::between(60.0, 84.0),
        // the falls of the kick and the snare are opinion: with them its songs'
        // die away inside its playlist's quartiles. The other spans end where
        // our kit, read as its playlist's tracks are, reads their P25 and P75,
        // but for the hats' upper ends, which stop where hiphop's do: no longer
        // hat has been heard, and `a_hat_sounds_under_the_drums_chain` holds the
        // written songs' bands under every style's drums' corner
        kit: Kit {
            kick_fall: Spread::between(1.17, 1.66),
            snare_fall: Spread::between(0.80, 1.06),
            snare_band: Spread::between(0.77, 1.13),
            hat_fall: Spread::between(1.14, HIPHOP.playing.kit.hat_fall.hi()),
            hat_band: Spread::between(1.01, HIPHOP.playing.kit.hat_band.hi()),
        },
    },
    sound: Sound {
        // none of its songs gives the pad a note
        pad: HIPHOP.sound.pad,
        chord: HIPHOP.sound.chord,
        // each lane's corner, and the drums' drive, are those of the take of
        // "Last Desk Lamp" the owner liked
        sparkle: Recipe {
            cutoff_hz: 1050.0,
            gains: Gains {
                out: 0.6901,
                ..HIPHOP.sound.sparkle.gains
            },
            ..HIPHOP.sound.sparkle
        },
        comp: Recipe {
            cutoff_hz: 3000.0,
            gains: Gains {
                out: 0.9577,
                ..COMP.gains
            },
            ..COMP
        },
        bass_voice: BassVoice::Double,
        // driven as little as hiphop's: the double bass is fitted to stems too,
        // harmonics and all
        bass: Recipe {
            cutoff_hz: 1400.0,
            gains: Gains {
                out: 0.4301,
                ..BASS.gains
            },
            ..BASS
        },
        drums: Recipe {
            cutoff_hz: 16000.0,
            drive: 2.4,
            gains: Gains {
                out: 1.0243,
                ..HIPHOP.sound.drums.gains
            },
        },
        // the piano's level was set in hiphop's comps' lane, and this lead's, cut
        // lower, takes more off it than off a saxophone
        // (`a_styles_leads_sound_a_line_as_loud`)
        lead_gains_db: &[(Instrument::Piano, 3.8)],
        filtered: MUSIC,
        duck_db: DUCK_DB,
        melodic_side_db: MELODIC_SIDE_DB,
        // its playlist's ticks read nearer their tracks than hiphop's, by less
        // than the reading can tell from none
        pop_peak_db: HIPHOP.sound.pop_peak_db,
        level_db: [4.4, 4.6, 3.4],
    },
};

/// Lofi house's comps' velocities, about the strokes of the take of "House
/// Written By Hand" the owner accepted.
const HOUSE_COMP: Spread = Spread {
    base: 0.29,
    span: 0.28,
};

/// Lofi house's lanes under a kick: its playlist's chords and leads, and its
/// bass, fall by about as much (the PR that set these holds the measures).
const HOUSE_DUCK_DB: Dipped<f32> = Dipped {
    melodic: 13.0,
    bass: 17.0,
};

/// Lofi house's chords, struck nearly together, a chord of four over in 9 to
/// 21 ms, as in the take of "House Written By Hand" the owner accepted.
const HOUSE_ROLL: Spread = Spread {
    base: 0.003,
    span: 0.004,
};

/// Every 16th of a bar, each as strong as the last.
const EVERY_16TH: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// Lofi house's soft snares before a phrase's line, as in the take of "House
/// Written By Hand" the owner accepted, and a drum's accent, which no song of it
/// writes.
const HOUSE_MARKS: [f32; 2] = [0.44, MARK_GAINS[1]];

/// Lofi house's shaker, loudest between the beats, as in the take of "House
/// Written By Hand" the owner accepted.
const HOUSE_SHAKEN: [f32; STEPS_PER_BEAT] = [2.4, 1.5, 4.9, 2.2];

pub(crate) static HOUSE: Style = Style {
    name: "house",
    time_of_day: TimeOfDay::Day,
    draft: None,
    playing: Playing {
        lead: LeadStyle {
            // F4 to D6 (opinion, the song writers')
            lo: 65,
            hi: 86,
            // opinion
            velocity: Spread {
                base: 0.37,
                span: 0.10,
            },
            dur: 2.0,
            instruments: &[Instrument::EpVel, Instrument::Vibraphone, Instrument::Pluck],
        },
        comp: &[
            CompStyle {
                instrument: Instrument::Piano,
                velocity: HOUSE_COMP,
                dur: None,
            },
            CompStyle {
                instrument: Instrument::EpVel,
                velocity: HOUSE_COMP,
                dur: Some(0.9),
            },
        ],
        // F2 (opinion, the song writers')
        pad_lo: 41,
        comp_hi: COMP_HI,
        comp_answer_gain: 1.0,
        comp_swing: PartSwing::Song,
        roll: HOUSE_ROLL,
        drums: DrumStyle {
            kick_swing: PartSwing::Song,
            snare_swing: PartSwing::Song,
            downbeat_gain: 0.85,
            kick_gain: 0.85,
            snare_gain: 0.46,
            // round 1.43, the hats of the take of "House Written By Hand" the owner
            // accepted
            hats_over_snare: Spread::between(1.2, 1.65),
            mark_gains: HOUSE_MARKS,
            shaker_over_snare: HOUSE_SHAKEN,
            looseness: Looseness::MACHINE,
        },
        bass: BassStyle {
            // on its kick, or where its swing puts it, as a machine plays (opinion)
            lag: Spread::between(0.0, 0.0),
            swing: PartSwing::Song,
            strong: EVERY_16TH,
            hi: BASS_HI,
        },
        // wider than its playlist's quartiles, 120 and 122 (opinion)
        bpm: Spread::between(116.0, 124.0),
        // the kick and the hats as their voices were fitted or longer, all else as
        // fitted (opinion)
        kit: Kit {
            kick_fall: Spread::between(1.0, 1.5),
            snare_fall: Spread::between(1.0, 1.0),
            snare_band: Spread::between(1.0, 1.0),
            hat_fall: Spread::between(1.0, 1.7),
            hat_band: Spread::between(1.0, 1.0),
        },
    },
    sound: Sound {
        pad: PadTone {
            gains: Gains {
                out: 0.3636,
                ..HIPHOP.sound.pad.gains
            },
            // `gains.out` was fitted to house's playlist on takes at these
            tier_gains: [0.75, 0.45, 0.40],
            ..HIPHOP.sound.pad
        },
        // its times are the pad's in the take of "House Written By Hand" the owner
        // accepted
        chord: ChordTone {
            ring_s: 0.5,
            attack_s: 0.20,
            attack_step_s: 0.04,
            release_s: 0.7,
            ..HIPHOP.sound.chord
        },
        sparkle: Recipe {
            gains: Gains {
                out: 0.6021,
                ..HIPHOP.sound.sparkle.gains
            },
            ..HIPHOP.sound.sparkle
        },
        comp: Recipe {
            gains: Gains {
                out: 0.4702,
                ..COMP.gains
            },
            ..COMP
        },
        bass_voice: BassVoice::Synth,
        bass: Recipe {
            gains: Gains {
                out: 0.4469,
                ..BASS.gains
            },
            ..BASS
        },
        drums: Recipe {
            gains: Gains {
                out: 0.9931,
                ..HIPHOP.sound.drums.gains
            },
            ..HIPHOP.sound.drums
        },
        lead_gains_db: &[],
        filtered: &[Lane::Pad, Lane::Comp],
        duck_db: HOUSE_DUCK_DB,
        // by about how much wider its playlist's `other` stems read than hiphop's
        // at the medians, on the card's split: Logic's, which hiphop's is read off,
        // was never run on these tracks
        melodic_side_db: MELODIC_SIDE_DB + 3.45,
        // as far under a take as hiphop's in the rooms with drums, where `level_db`
        // is .8 over hiphop's on average: its playlist's ticks read nearer their
        // tracks, by less than the reading can tell from none
        pop_peak_db: HIPHOP.sound.pop_peak_db - 0.8,
        level_db: [3.7, 3.6, 2.4],
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_prints_its_name() {
        for &style in Style::ALL {
            assert_eq!(format!("{style:?}"), style.name);
        }
    }

    #[test]
    fn a_hand_shaken_as_its_hats_leans_on_the_beat_as_hard_as_their_middle() {
        let bossa = &BOSSA.playing.drums;
        for (whose, hats, hand) in [
            ("shaken_as", HAT_OVER_SNARE, shaken_as(HAT_OVER_SNARE)),
            ("bossa", bossa.hats_over_snare, bossa.shaker_over_snare),
        ] {
            let middle = f32::midpoint(hats.base, hats.hi());
            let [first, second, third, fourth] = hand;
            assert!(
                (first - middle).abs() < 1e-6,
                "{whose}: {first} for {middle}"
            );
            assert!(
                second < first && third <= first && fourth < first,
                "{whose}: a hand that doesn't lean on the beat: {hand:?}"
            );
        }
    }
}
