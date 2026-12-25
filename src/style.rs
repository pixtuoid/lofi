//! The styles lofi plays, one record each, so a style is defined in one place,
//! as jacbz/Lofi's `ProducerPreset` holds a preset's bass, harmony, arpeggio
//! and melody instruments
//! (<https://github.com/jacbz/Lofi/blob/main/client/src/producer_presets.ts>).

use std::fmt;

use crate::compose::{
    BassChances, BassStyle, CompStyle, Composer, Degree, DrumStyle, Edge, FormChances,
    GrooveChances, HarmonyChances, HatFigure, Instrument, Kit, Layer, LeadChances, LeadEntry,
    LeadStyle, PHRASE_BARS, PartSwing, Playing, SongChances, Spread, Swing,
};
use crate::synth::{ChordTone, DRIVE, Gains, PadTone, Recipe, Sound};

/// Every knob a style's songs are written and sounded with. Its
/// records are `static`s, so a style is its record: "All references and raw
/// pointers to the static refer to the same allocation"
/// (<https://doc.rust-lang.org/reference/items/static-items.html>).
pub(crate) struct Style {
    /// The playlist it learns from, which names it everywhere: a song's file
    /// says it, its `Debug` prints this in place of every knob, and the judge
    /// reads a take's corpus from it.
    pub(crate) name: &'static str,
    pub(crate) songs: Songs,
    pub(crate) playing: Playing,
    pub(crate) sound: Sound,
}

/// Where a style's songs come from, one or the other, so that no song is mixed
/// from both.
pub(crate) enum Songs {
    /// Those of `songs` whose files say the style.
    Written {
        /// What a seed draws their writer's drafts by, in a style that has drafts.
        draft: Option<SongChances>,
    },
    /// A seed, by these chances.
    Composed(Composer),
}

impl Style {
    /// What a seed draws a song or a draft of the style by, where one does.
    pub(crate) fn song_chances(&self) -> Option<&SongChances> {
        match &self.songs {
            Songs::Written { draft } => draft.as_ref(),
            Songs::Composed(composer) => Some(&composer.song),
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

/// Every style, one of which a song's file names.
pub(crate) const STYLES: [&Style; 2] = [&HIPHOP, &SLEEP];

/// Those a seed draws songs or drafts in, and what it draws them by.
#[cfg(test)]
pub(crate) fn drawn_styles() -> impl Iterator<Item = (&'static Style, &'static SongChances)> {
    (STYLES.into_iter()).filter_map(|style| Some((style, style.song_chances()?)))
}

/// Sleep's band, but for its parts' swing, each its song's, in songs written with
/// no drafts: for a test of either.
#[cfg(test)]
pub(crate) static ALL_SWING: Style = Style {
    name: "all swing",
    songs: Songs::Written { draft: None },
    playing: Playing {
        hands_swing: PartSwing::Songs,
        drums: DrumStyle {
            kick_swing: PartSwing::Songs,
            snare_swing: PartSwing::Songs,
            ..SLEEP.playing.drums
        },
        bass: BassStyle {
            swing: PartSwing::Songs,
            ..SLEEP.playing.bass
        },
        ..SLEEP.playing
    },
    ..SLEEP
};

/// The bass's lane by day, which the night's darkens.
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

/// The comp's lane by day, which the night's darkens and sets back.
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
/// That a written song's lead keeps it too is opinion.
const HANDS_SWING: PartSwing = PartSwing::Own(Swing::Eighths(0.515));

/// Opinion: the tracks' snares were measured by their lag behind the hats alone
/// (LOFI-BIBLE §2).
const SNARE_SWING: PartSwing = PartSwing::Own(Swing::Straight);

/// Opinion: the tracks' basses show no link to the swing their kicks keep, which
/// doesn't say they keep none (LOFI-BIBLE §3).
const BASS_SWING: PartSwing = PartSwing::Own(Swing::Straight);

/// A stroke on its chord's first 16th says the chord, and an answer to the lead
/// struck as hard stands over the mix where the lead rests (opinion).
const COMP_ANSWER_GAIN: f32 = 0.8;

/// The one strong 16th of a bass that leans on its bar's first (opinion).
const DOWNBEAT: &[usize] = &[0];

/// Hiphop's comps' velocities, which the guitar's string and cabinet and the
/// piano's hammer were fitted at.
const HIPHOP_COMP: Spread = Spread {
    base: 0.42,
    span: 0.30,
};

/// `--` is a ghost note: a third of hiphop's snare is inside LOFI-BIBLE §2's 25
/// to 50% of full velocity. That its other drums and sleep's softer kit take the
/// same share, and what `++` is worth, are opinion.
const MARK_GAINS: [f32; 2] = [1.0 / 3.0, 1.2];

pub(crate) static HIPHOP: Style = Style {
    name: "hiphop",
    songs: Songs::Written {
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
                    1.0, 0.02, 0.10, 0.08, 0.01, 0.01, 0.15, 0.08, 0.16, 0.09, 0.61, 0.04, 0.02,
                    0.03, 0.03, 0.11,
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
    },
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
                velocity: HIPHOP_COMP,
                dur: Some(0.9),
            },
            CompStyle {
                instrument: Instrument::Guitar,
                velocity: HIPHOP_COMP,
                dur: None,
            },
            CompStyle {
                instrument: Instrument::Piano,
                velocity: HIPHOP_COMP,
                dur: None,
            },
            CompStyle {
                instrument: Instrument::Nylon,
                velocity: HIPHOP_COMP,
                dur: None,
            },
        ],
        comp_answer_gain: COMP_ANSWER_GAIN,
        hands_swing: HANDS_SWING,
        drums: DrumStyle {
            kick_swing: PartSwing::Songs,
            snare_swing: SNARE_SWING,
            downbeat_gain: 0.82,
            kick_gain: 0.70,
            snare_gain: 0.85,
            mark_gains: MARK_GAINS,
        },
        bass: BassStyle {
            lag: Spread::between(0.035, 0.05),
            swing: BASS_SWING,
            strong: DOWNBEAT,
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
        grade_ends: [&SLEEP.sound, &HIPHOP.sound],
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
                out: 0.5369,
            },
        },
        comp: COMP,
        bass: BASS,
        drums: Recipe {
            cutoff_hz: 6500.0,
            drive: 2.2,
            gains: Gains {
                into_tape: 0.5398,
                out: 1.3303,
            },
        },
        pop_peak_db: -41.5,
        level_db: [-0.1, 2.8, 1.6],
    },
};

pub(crate) static SLEEP: Style = Style {
    name: "sleep",
    songs: Songs::Composed(Composer {
        song: SongChances {
            lead_instruments: &[(Instrument::Vibraphone, 35), (Instrument::EpVel, 65)],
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
                    1.0, 0.0, 0.06, 0.08, 0.0, 0.0, 0.15, 0.01, 0.06, 0.0, 0.53, 0.02, 0.0, 0.06,
                    0.10, 0.10,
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
        },
        lead: LeadChances {
            rest_p: 0.25,
            // under LOFI-BIBLE R10, the sleepy register, but over the comp's
            // single tones, so the lead stays the top line
            note_p: 0.35,
        },
        comp_p: 0.15,
        bass: BassChances {
            on_kick_p: Spread::between(0.0, 0.8),
            off_kick_p: Spread::between(0.0, 0.1),
            tone_p: 0.2,
        },
    }),
    playing: Playing {
        lead: LeadStyle {
            // the span of the style's frozen take's lead, which LOFI-BIBLE R7's
            // judging held
            lo: 60,
            hi: 79,
            velocity: Spread {
                base: 0.25,
                span: 0.12,
            },
            dur: 2.2,
            instruments: &[Instrument::Vibraphone, Instrument::EpVel],
        },
        comp: &[CompStyle {
            instrument: Instrument::EpVel,
            velocity: Spread {
                base: 0.35,
                span: 0.25,
            },
            dur: Some(1.1),
        }],
        comp_answer_gain: COMP_ANSWER_GAIN,
        hands_swing: HANDS_SWING,
        drums: DrumStyle {
            kick_swing: PartSwing::Own(Swing::Straight),
            snare_swing: SNARE_SWING,
            // a kit under hiphop's, by LOFI-BIBLE §3's sleepy snare
            downbeat_gain: 0.5,
            kick_gain: 0.38,
            snare_gain: 0.43,
            mark_gains: MARK_GAINS,
        },
        bass: BassStyle {
            lag: Spread::between(0.05, 0.07),
            swing: BASS_SWING,
            strong: DOWNBEAT,
        },
        // by its playlist's upper quartile until its parts fill a slower bar
        // (LOFI-BIBLE §2)
        bpm: Spread::between(73.0, 77.0),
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
        grade_ends: [&SLEEP.sound, &HIPHOP.sound],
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
                out: 0.4403,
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
        pop_peak_db: -53.5,
        level_db: [2.0, 4.6, 4.4],
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_prints_its_name() {
        for style in STYLES {
            assert_eq!(format!("{style:?}"), style.name);
        }
    }
}
