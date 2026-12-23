//! The styles lofi plays, one record each, so a style is defined in one place,
//! as jacbz/Lofi's `ProducerPreset` holds a preset's bass, harmony, arpeggio
//! and melody instruments
//! (<https://github.com/jacbz/Lofi/blob/main/client/src/producer_presets.ts>).

use std::fmt;

use crate::compose::{
    BassPart, CompPart, Density, DrumPart, Edge, FormStyle, GuitarPart, HarmonyStyle, HatFigure,
    Instrument, KeysPart, Kit, Lane, Layer, LeadEntry, LeadStyle, PHRASE_BARS, PianoPart, Spread,
    Voicing, Writing,
};
use crate::synth::{Bed, ChordTone, DRIVE, PadTone, Recipe, Sound};

/// Every knob a style's songs are written, sounded and staged with. Its
/// records are `static`s, so a style is its record: "All references and raw
/// pointers to the static refer to the same allocation"
/// (<https://doc.rust-lang.org/reference/items/static-items.html>).
pub(crate) struct Style {
    /// The playlist it learns from, which names it everywhere: its `Debug`
    /// prints this in place of every knob, and the judge reads a take's
    /// corpus from it.
    pub(crate) name: &'static str,
    pub(crate) writing: Writing,
    pub(crate) sound: Sound,
    /// Each lane's fixed gains `[in, out]` in the stream, in [`Lane::ALL`]
    /// order, standing in for the whole-lane render's peak normalizations:
    /// `in` for its first `normalize`, which sets the level into the drive
    /// (the texture's, into the duck), and `out` for the product of the rest.
    /// A gain sets its lane's level in the stream, so it moves as a sound
    /// change the judge scores; `lofi_measure --pins` prints each beside the
    /// median of its normalizations over `audition::STAGING_SEEDS`, and how
    /// far apart they sit. That gap is judged too (#45): a change both engines
    /// play scales each gain by its median's move, and one only the whole lane
    /// plays leaves it, or a tool's fix would move the stream's level.
    pub(crate) staging: [[f64; 2]; Lane::ALL.len()],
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

/// Every style, which the tests sweep.
#[cfg(test)]
pub(crate) const STYLES: [&Style; 2] = [&HIPHOP, &SLEEP];

/// The bass's lane by day, which the night's darkens.
const BASS: Recipe = Recipe {
    cutoff_hz: 900.0,
    // barely, since the voice sounds the hiphop playlist's basses' harmonics
    // itself: the shared drive's tanh wrote a 3rd over them
    // (`the_bass_lanes_tape_adds_little_third`)
    drive: 0.3,
    peak: 0.886,
};

/// Hiphop's keys part, on the EP.
const HIPHOP_KEYS: KeysPart = KeysPart {
    instrument: Instrument::EpVel,
    density: Density::Drawn(Spread::between(0.28, 0.38)),
    velocity: Spread {
        base: 0.42,
        span: 0.30,
    },
    voicing: Voicing::Shell,
    dur: 0.9,
};

pub(crate) static HIPHOP: Style = Style {
    name: "hiphop",
    writing: Writing {
        harmony: HarmonyStyle { major_share: 0.8 },
        // what LOFI-BIBLE's measured tempo leaves of the middle 80% of its
        // playlist's, 61-86
        bpm: Spread::between(68.0, 86.0),
        lead: LeadStyle {
            lo: 65,
            hi: 81,
            rest_p: None,
            note_p: 0.45,
            velocity: Spread {
                base: 0.34,
                span: 0.10,
            },
            dur: 2.0,
            instruments: &[
                (Instrument::Pluck, 35),
                (Instrument::Kalimba, 25),
                (Instrument::EpVel, 40),
            ],
        },
        // each instrument's mean share of its playlist's typical tracks'
        // melodic stems, the EP's that of the stem Logic Pro's split puts it
        // in (the PR that added the guitar holds their stems' split)
        comp: &[
            (CompPart::Keys(HIPHOP_KEYS), 29),
            (
                CompPart::Guitar(GuitarPart {
                    // opinion: the references' guitar stems don't show how
                    // many strum (the PR that wrote the guitar's part holds
                    // what was tried)
                    strum_share: 0.5,
                    // each chance's span fitted to the onsets a second of
                    // the references' guitar stems (the same PR)
                    strums: Spread::between(0.6, 0.9),
                    picks: Spread::between(0.4, 1.0),
                    // the keys' velocities, which the guitar's string and
                    // cabinet were fitted at
                    velocity: HIPHOP_KEYS.velocity,
                }),
                39,
            ),
            (
                CompPart::Piano(PianoPart {
                    // fitted to the strikes a beat of the references' piano
                    // stems, theirs and the part's read by one transcriber
                    // (the PR that added the piano holds their measures)
                    fills: Spread::between(0.15, 0.55),
                    // the keys' velocities, which the piano's hammer was
                    // fitted at
                    velocity: HIPHOP_KEYS.velocity,
                }),
                32,
            ),
        ],
        drums: DrumPart {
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
            kick_swings: true,
            open_hat_p: 0.17,
            downbeat_gain: 0.82,
            kick_gain: 0.70,
            snare_gain: 0.85,
        },
        bass: BassPart {
            on_kick_p: Spread::between(0.0, 0.6),
            off_kick_p: Spread::between(0.0, 0.2),
            tone_p: 0.3,
            // brings its lines to its tracks' share (LOFI-BIBLE §3), which counts
            // only the chords of two notes or more, and any chord tone that
            // falls where a pickup would
            pickup_p: 0.05,
            lag: Spread::between(0.035, 0.05),
        },
        // each factor's span is as wide, assuming its scorecard row scales
        // with it, as the row's P25 to P75, and the voices are fitted so the
        // songs' median piece sits at the tracks' (the PRs that set the spans
        // and the voices hold the measures)
        kit: Some(Kit {
            kick_fall: Spread::between(1.0, 1.57),
            snare_fall: Spread::between(0.77, 1.36),
            snare_band: Spread::between(0.68, 1.27),
            hat_fall: Spread::between(0.63, 1.08),
            hat_band: Spread::between(0.41, 1.32),
        }),
        form: FormStyle {
            // its playlist's tracks, counted (LOFI-BIBLE R11)
            phrases: &[(3, 17), (4, 28), (5, 34), (6, 29)],
            entries: &[(None, 67), (Some(Edge::Fade), 27), (Some(Edge::Filter), 10)],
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
    },
    sound: Sound {
        pad: PadTone {
            cutoff_hz: 2600.0,
            swell_hz: 0.22,
            swell_depth: 0.05,
            peak: 0.7,
        },
        chord: ChordTone {
            ring_s: 0.9,
            attack_s: 0.25,
            attack_step_s: 0.08,
            release_s: 1.2,
            h2: 0.30,
            h3: 0.08,
            gain: 1.0,
        },
        sparkle: Recipe {
            cutoff_hz: 3200.0,
            drive: DRIVE,
            peak: 0.6,
        },
        comp: Recipe {
            cutoff_hz: 2400.0,
            drive: DRIVE,
            peak: 0.8,
        },
        bass: BASS,
        drums: Recipe {
            cutoff_hz: 6500.0,
            drive: 2.2,
            peak: 0.861,
        },
        bed: Bed::Free,
    },
    staging: [
        [0.1376, 0.7424],
        [1.0414, 0.5369],
        [0.5689, 0.7984],
        [0.5398, 0.5610],
        [3.2154, 0.5857],
        [1.1600, 0.7798],
    ],
};

pub(crate) static SLEEP: Style = Style {
    name: "sleep",
    writing: Writing {
        harmony: HarmonyStyle { major_share: 0.42 },
        // what LOFI-BIBLE's measured tempo leaves of the middle 80% of its
        // playlist's, 58-81
        bpm: Spread::between(68.0, 81.0),
        lead: LeadStyle {
            lo: 60,
            hi: 79,
            rest_p: Some(0.25),
            // under R10, the sleepy register, but over the comp's single tones,
            // so the lead stays the top line
            note_p: 0.35,
            velocity: Spread {
                base: 0.25,
                span: 0.12,
            },
            dur: 2.2,
            instruments: &[(Instrument::Vibraphone, 35), (Instrument::EpVel, 65)],
        },
        comp: &[(
            CompPart::Keys(KeysPart {
                instrument: Instrument::EpVel,
                density: Density::Fixed(0.15),
                velocity: Spread {
                    base: 0.35,
                    span: 0.25,
                },
                voicing: Voicing::Single,
                dur: 1.1,
            }),
            1,
        )],
        drums: DrumPart {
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
            kick_swings: false,
            open_hat_p: 0.0,
            // a kit under hiphop's, by LOFI-BIBLE §3's sleepy snare
            downbeat_gain: 0.5,
            kick_gain: 0.38,
            snare_gain: 0.43,
        },
        bass: BassPart {
            on_kick_p: Spread::between(0.0, 0.8),
            off_kick_p: Spread::between(0.0, 0.1),
            tone_p: 0.2,
            // its tracks seldom pick up (LOFI-BIBLE §3), and its chord tones
            // alone sometimes fall where a pickup would
            pickup_p: 0.0,
            lag: Spread::between(0.05, 0.07),
        },
        // the voices' own kit: no spread is fitted to its tracks' kit yet
        kit: None,
        // the lead plays wherever its keys play: the lead-stem read behind
        // hiphop's can't read this playlist's (LOFI-BIBLE R11), and the judge
        // scores this lead ahead of hiphop's entries and rests (the PR that
        // set these holds the run)
        form: FormStyle {
            // its playlist's tracks, counted (LOFI-BIBLE R11)
            phrases: &[(3, 24), (4, 13), (5, 10), (6, 1)],
            entries: &[(None, 17), (Some(Edge::Fade), 26), (Some(Edge::Filter), 3)],
            rests: &[
                (&[Layer::Drums, Layer::Bass], 23),
                (&[Layer::Drums], 5),
                (&[], 18),
            ],
            lead_entries: &[(LeadEntry::Intro, 1)],
            lead_rest_p: 0.0,
        },
    },
    sound: Sound {
        pad: PadTone {
            cutoff_hz: 2200.0,
            swell_hz: 0.15,
            swell_depth: 0.04,
            peak: 0.75,
        },
        chord: ChordTone {
            ring_s: 1.2,
            attack_s: 0.5,
            attack_step_s: 0.1,
            release_s: 1.8,
            h2: 0.22,
            h3: 0.05,
            gain: 0.8,
        },
        sparkle: Recipe {
            cutoff_hz: 2800.0,
            drive: DRIVE,
            peak: 0.5,
        },
        comp: Recipe {
            cutoff_hz: 2000.0,
            drive: DRIVE,
            peak: 0.7,
        },
        bass: Recipe {
            cutoff_hz: 700.0,
            ..BASS
        },
        drums: Recipe {
            cutoff_hz: 6000.0,
            drive: 2.0,
            peak: 0.781,
        },
        bed: Bed::Breathing,
    },
    staging: [
        [0.2049, 0.7833],
        [1.1510, 0.5543],
        [1.0453, 0.6983],
        [0.9768, 0.5434],
        [3.0836, 0.6021],
        [1.1590, 0.7793],
    ],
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
