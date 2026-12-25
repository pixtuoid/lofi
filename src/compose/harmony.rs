//! The harmony a seed draws: a short loop of its key's chords, a bar each or, in
//! some songs, two to some of its bars. A song's chords on a degree are all triads
//! or all carry their 7th, by the degree's chance in its style. A [`Chord`] is
//! its symbol alone: each part voices it for its own hands.

use std::ops::Range;

use super::{
    GEN_LOOP_BARS, HeldChord, OCTAVE, SIXTEENTHS_PER_BAR, chance, in_octave_from, nth, pick,
};
use crate::dsp::NoiseStream;

/// The chances a seed draws a song's harmony by in a style.
#[derive(Debug)]
pub(crate) struct HarmonyChances {
    /// The share of songs drawn over [`MAJOR_LOOPS`], the rest over
    /// [`MINOR_LOOPS`].
    pub(crate) major_share: f32,
    /// The share of songs whose loop changes chord inside a bar, as its
    /// playlist's do (LOFI-BIBLE R3).
    pub(crate) split_share: f32,
    /// The chance a song's chords on a degree are triads, without their 7th:
    /// the degree's share in its playlist, the 7ths its reader misses put
    /// back, or 0 where they leave it unknown (LOFI-BIBLE R1).
    pub(crate) triad_p: fn(Degree) -> f32,
}

/// Intervals above a root, in semitones.
pub(super) const MINOR_THIRD: u8 = 3;
pub(super) const MAJOR_THIRD: u8 = 4;
pub(super) const FIFTH: u8 = 7;
pub(super) const MAJOR_SEVENTH: u8 = 11;

/// The lowest note each interval, in semitones up to a major tenth, sounds
/// clear from as its lower note, 0 where none is set: Hoffmann's chart of low
/// interval limits (<https://robin-hoffmann.com/dfsb/low-interval-limits/>).
/// The 9 semitones are its major 6th's: its diminished 7th sits a semitone
/// higher.
const LOW_INTERVAL_LIMITS: [u8; 17] = [
    0, 52, 51, 48, 46, 46, 46, 34, 43, 41, 41, 41, 0, 40, 39, 36, 34,
];

/// Whether two voices sound muddy together: the lower one under its
/// interval's floor in [`LOW_INTERVAL_LIMITS`].
pub(super) fn muddy(a: u8, b: u8) -> bool {
    let (lo, hi) = (a.min(b), a.max(b));
    (LOW_INTERVAL_LIMITS.get(usize::from(hi - lo))).is_some_and(|&floor| lo < floor)
}

/// The lowest a chord's root sits: as low as a minor third sounds clear.
/// Every key folds into the octave above it, so a key moves no chord's
/// register.
pub(super) const VOICING_FLOOR: u8 = LOW_INTERVAL_LIMITS[MINOR_THIRD as usize];

/// What a chord's symbol says after its root, and the notes it names
/// (<https://en.wikipedia.org/wiki/Chord_notation>).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Quality {
    pub(super) suffix: &'static str,
    /// In semitones over the root, lowest first: the root, the third or the
    /// fourth in its place, the fifth and any sixth or seventh, then, past the
    /// octave, the ninth and the thirteenth it adds.
    intervals: &'static [u8],
}

static MAJOR: Quality = Quality {
    suffix: "",
    intervals: &[0, 4, 7],
};
static MINOR: Quality = Quality {
    suffix: "m",
    intervals: &[0, 3, 7],
};
static MAJ7: Quality = Quality {
    suffix: "maj7",
    intervals: &[0, 4, 7, 11],
};
static MIN7: Quality = Quality {
    suffix: "m7",
    intervals: &[0, 3, 7, 10],
};
static DOMINANT: Quality = Quality {
    suffix: "7",
    intervals: &[0, 4, 7, 10],
};

/// Every quality a chord is written with: those the loops draw, then those a
/// writer alone names.
#[rustfmt::skip] // a quality a line
static QUALITIES: [&Quality; 17] = [
    &MAJOR,
    &MINOR,
    &MAJ7,
    &MIN7,
    &DOMINANT,
    &Quality { suffix: "mmaj7", intervals: &[0, 3, 7, 11] },
    &Quality { suffix: "6",     intervals: &[0, 4, 7, 9] },
    &Quality { suffix: "m6",    intervals: &[0, 3, 7, 9] },
    &Quality { suffix: "6/9",   intervals: &[0, 4, 7, 9, 14] },
    &Quality { suffix: "maj9",  intervals: &[0, 4, 7, 11, 14] },
    &Quality { suffix: "m9",    intervals: &[0, 3, 7, 10, 14] },
    &Quality { suffix: "9",     intervals: &[0, 4, 7, 10, 14] },
    // without the 11th a 13 implies, which clashes with the third (the page above)
    &Quality { suffix: "13",    intervals: &[0, 4, 7, 10, 14, 21] },
    &Quality { suffix: "7b9",   intervals: &[0, 4, 7, 10, 13] },
    &Quality { suffix: "9sus4", intervals: &[0, 5, 7, 10, 14] },
    &Quality { suffix: "m7b5",  intervals: &[0, 3, 6, 10] },
    &Quality { suffix: "dim7",  intervals: &[0, 3, 6, 9] },
];

/// A chord as its symbol names it, by its root's pitch class and its quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Chord {
    pub(super) root_pc: u8,
    pub(super) quality: &'static Quality,
}

impl Chord {
    /// The chord a symbol names by its root's pitch class and what it says
    /// after it, or none where that is no quality of [`QUALITIES`].
    pub(super) fn named(root_pc: u8, suffix: &str) -> Option<Self> {
        let quality = QUALITIES.into_iter().find(|q| q.suffix == suffix)?;
        Some(Self { root_pc, quality })
    }

    /// The chord in root position from [`VOICING_FLOOR`], lowest first
    /// (LOFI-BIBLE R8).
    pub(super) fn notes(&self) -> Vec<u8> {
        let root = in_octave_from(VOICING_FLOOR, self.root_pc);
        let intervals = self.quality.intervals.iter();
        intervals.map(|interval| root + interval).collect()
    }

    /// Its notes' pitch classes, in [`notes`](Self::notes)' order.
    pub(super) fn pcs(&self) -> Vec<u8> {
        self.notes().into_iter().map(|n| n % OCTAVE).collect()
    }

    /// The pitch class that says major, minor or suspended.
    pub(super) fn third_or_fourth(&self) -> u8 {
        (self.root_pc + self.quality.intervals[1]) % OCTAVE
    }

    /// Whether `midi` is a note its symbol names.
    pub(super) fn names(&self, midi: u8) -> bool {
        self.pcs().contains(&(midi % OCTAVE))
    }

    /// Whether `midi` is a ninth or thirteenth its symbol adds.
    pub(super) fn adds(&self, midi: u8) -> bool {
        let over = self.over_root(midi);
        let mut added = (self.quality.intervals.iter()).filter(|&&interval| interval > OCTAVE);
        added.any(|interval| interval % OCTAVE == over)
    }

    /// Whether `midi` stands a semitone over one of its notes, in any octave,
    /// and its symbol doesn't add it: an avoid note
    /// (<https://en.wikipedia.org/wiki/Avoid_note>). Nothing rubs on a ninth or
    /// a thirteenth (opinion): what stands over a m9's and a 13's is their own
    /// third and seventh.
    pub(super) fn rubs(&self, midi: u8) -> bool {
        let over = self.over_root(midi);
        let mut within = (self.quality.intervals.iter()).filter(|&&interval| interval < OCTAVE);
        within.any(|interval| (interval + 1) % OCTAVE == over) && !self.adds(midi)
    }

    fn over_root(&self, midi: u8) -> u8 {
        (midi + OCTAVE - self.root_pc) % OCTAVE
    }
}

/// The chords of a key the loops move between, each named as it is in C, or
/// in A minor: the loops name no key, so a song draws one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Degree {
    C,
    Dm,
    Em,
    F,
    G,
    Am,
}

impl Degree {
    pub(super) const ALL: [Self; 6] = [Self::C, Self::Dm, Self::Em, Self::F, Self::G, Self::Am];

    /// The degree's root's pitch class in `key`, its major tonic's.
    const fn root_pc(self, key: u8) -> u8 {
        let in_c = match self {
            Self::C => 0,
            Self::Dm => 2,
            Self::Em => 4,
            Self::F => 5,
            Self::G => 7,
            Self::Am => 9,
        };
        (in_c + key) % OCTAVE
    }

    /// The degree's chord in `key`, a `triad` or with its key's 7th.
    pub(super) fn chord(self, key: u8, triad: bool) -> Chord {
        let (three, seventh) = match self {
            Self::C | Self::F => (&MAJOR, &MAJ7),
            Self::G => (&MAJOR, &DOMINANT),
            Self::Dm | Self::Em | Self::Am => (&MINOR, &MIN7),
        };
        Chord {
            root_pc: self.root_pc(key),
            quality: if triad { three } else { seventh },
        }
    }
}

/// Every chord a seed can draw: each degree in every key, a triad and with
/// its 7th.
#[cfg(test)]
pub(super) fn chords() -> impl Iterator<Item = Chord> {
    Degree::ALL.into_iter().flat_map(|degree| {
        (0..OCTAVE).flat_map(move |key| [true, false].map(|triad| degree.chord(key, triad)))
    })
}

use Degree::{Am, C, Dm, Em, F, G};

/// A loop's bars, each the chords that share it evenly.
type Loop = &'static [&'static [Degree]];

/// The major loops, those of a pace (whole bars or split) as likely as each
/// other: their lengths and roots hold the shares LOFI-BIBLE R3 measures.
#[rustfmt::skip] // a loop a line
const MAJOR_LOOPS: [Loop; 24] = [
    &[&[C], &[F]],
    &[&[C], &[Am]],
    &[&[C], &[C], &[F], &[F]],
    &[&[F], &[G], &[C], &[Am]],
    &[&[C], &[Am], &[F], &[G]],
    &[&[C], &[G], &[Am], &[F]],
    &[&[C], &[Dm], &[F], &[C]],
    &[&[Dm], &[F], &[C], &[C]],
    &[&[C], &[Em], &[F], &[C]],
    &[&[F], &[C], &[Am], &[C]],
    &[&[F], &[Em], &[Dm], &[C]],
    &[&[C], &[F], &[C], &[F], &[Am], &[F], &[G], &[G]],
    &[&[C], &[Dm], &[F], &[C], &[C], &[Em], &[F], &[G]],
    &[&[F], &[C], &[F], &[C], &[Dm], &[F], &[G], &[G]],
    &[&[C], &[C], &[F], &[F], &[Dm], &[Dm], &[G], &[G]],
    &[&[C], &[F], &[Dm], &[F], &[C], &[F], &[Em], &[F]],
    &[&[F], &[Am, G]],
    &[&[G, C], &[F]],
    &[&[C], &[F], &[G, Am], &[F]],
    &[&[C], &[Am], &[Dm], &[F, G]],
    &[&[C], &[Em, Dm], &[C], &[G, Am]],
    &[&[F, C], &[Dm], &[F, C], &[G]],
    &[&[C], &[F], &[C], &[F, G], &[Am], &[F], &[C], &[Dm, G]],
    &[&[C], &[Am], &[F], &[F, G], &[C], &[Am, Em], &[F], &[F, C]],
];

/// The minor loops, on the same chords with A the home they turn on, by the
/// same rule as [`MAJOR_LOOPS`].
#[rustfmt::skip] // a loop a line
const MINOR_LOOPS: [Loop; 24] = [
    &[&[Am], &[F]],
    &[&[Am], &[Dm]],
    &[&[Am], &[Am], &[F], &[F]],
    &[&[Am], &[F], &[Dm], &[Am]],
    &[&[Am], &[Dm], &[F], &[Am]],
    &[&[Am], &[F], &[G], &[Am]],
    &[&[Am], &[C], &[F], &[G]],
    &[&[Am], &[Dm], &[F], &[G]],
    &[&[Am], &[Em], &[F], &[Dm]],
    &[&[F], &[G], &[Am], &[Am]],
    &[&[F], &[Em], &[Dm], &[Am]],
    &[&[Am], &[F], &[Am], &[F], &[Dm], &[F], &[G], &[G]],
    &[&[Am], &[Dm], &[F], &[Am], &[Am], &[Dm], &[Em], &[Em]],
    &[&[Am], &[F], &[Dm], &[Am], &[F], &[C], &[G], &[Em]],
    &[&[Am], &[Am], &[F], &[F], &[Dm], &[Dm], &[Em], &[Em]],
    &[&[Am, G], &[F]],
    &[&[Am, C], &[Dm]],
    &[&[F], &[Am, G], &[F], &[Am, C]],
    &[&[Am, G], &[Dm], &[F], &[Am]],
    &[&[Am, G], &[F, Em], &[Dm, G], &[Am]],
    &[&[F, G], &[Am], &[F], &[Am]],
    &[&[F], &[F, G], &[Am], &[Am, C]],
    &[&[Am], &[F, G], &[Am], &[F, Em], &[Am], &[F, G], &[Dm], &[Em]],
    &[&[Am], &[Dm, Em], &[Am], &[F, Em], &[Am], &[Dm, Em], &[F], &[C, Em]],
];

/// Every loop a song can draw.
#[cfg(test)]
pub(super) fn loops() -> impl Iterator<Item = Loop> {
    MAJOR_LOOPS.into_iter().chain(MINOR_LOOPS)
}

/// The key's pentatonic, as pitch classes over its major tonic: LOFI-BIBLE
/// R9's melody pool, which a major key and its relative minor share.
const PENTATONIC: [u8; 5] = [0, 2, 4, 7, 9];

/// A song's pool starts on its key's major tonic, which the tests read its key
/// off.
const _: () = assert!(PENTATONIC[0] == 0);

/// LOFI-BIBLE R9's pool in `key`: its [`PENTATONIC`], and over a `major`
/// loop its major seventh.
fn melody_pcs(key: u8, major: bool) -> Vec<u8> {
    let colour = major.then_some(MAJOR_SEVENTH);
    (PENTATONIC.into_iter().chain(colour))
        .map(|pc| (pc + key) % OCTAVE)
        .collect()
}

/// One chord of a song's loop, and the sixteenths from the loop's start it
/// sounds over, a bar at most, so every bar strikes its chord again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) steps: Range<usize>,
    pub(super) chord: Chord,
}

/// A song's harmony: its key's melody pool and tonic, and the chords every lane
/// reads.
#[derive(Debug)]
pub(super) struct Harmony {
    /// The pitch classes the lead sings, as [`melody_pcs`] gives them.
    pub(super) melody_pcs: Vec<u8>,
    /// The drawn loop's chords, cycled to fill the song's.
    pub(super) spans: Vec<Span>,
    /// The key's tonic: the major tonic, or over a minor loop its relative
    /// minor's.
    pub(super) tonic_pc: u8,
    /// Whether the key is minor.
    pub(super) minor: bool,
}

/// Whether `bars` change chord inside one.
fn splits(bars: Loop) -> bool {
    bars.iter().any(|chords| chords.len() > 1)
}

impl Harmony {
    /// The harmony stage: a loop in a drawn key, and which degrees are triads,
    /// tossed once a song, as a track mostly keeps a chord's kind each time the
    /// chord returns (LOFI-BIBLE R1).
    pub(super) fn draw(rng: &mut NoiseStream, chances: &HarmonyChances) -> Self {
        let (major, row) = (chance(rng, chances.major_share), rng.unit());
        let key = pick(rng, OCTAVE.into()) as u8;
        let split = chance(rng, chances.split_share);
        let loops: Vec<Loop> = if major { MAJOR_LOOPS } else { MINOR_LOOPS }
            .into_iter()
            .filter(|bars| splits(bars) == split)
            .collect();
        let bars = loops[nth(row, loops.len())];
        let triads: Vec<Degree> = (Degree::ALL.into_iter())
            .filter(|&degree| chance(rng, (chances.triad_p)(degree)))
            .collect();
        let mut spans: Vec<Span> = Vec::new();
        for (bar, chords) in bars.iter().cycle().take(GEN_LOOP_BARS).enumerate() {
            let len = SIXTEENTHS_PER_BAR / chords.len();
            for (i, &degree) in chords.iter().enumerate() {
                let from = bar * SIXTEENTHS_PER_BAR + i * len;
                spans.push(Span {
                    steps: from..from + len,
                    chord: degree.chord(key, triads.contains(&degree)),
                });
            }
        }
        let home = if major { C } else { Am };
        Self {
            melody_pcs: melody_pcs(key, major),
            spans,
            tonic_pc: home.root_pc(key),
            minor: !major,
        }
    }

    /// The span the loop's sixteenth `step` falls in.
    pub(super) fn span_at(&self, step: usize) -> &Span {
        let after = self.spans.partition_point(|span| span.steps.start <= step);
        &self.spans[after - 1]
    }

    /// The chord the loop's sixteenth `step` sounds over.
    pub(super) fn chord_at(&self, step: usize) -> &Chord {
        &self.span_at(step).chord
    }

    /// The chords as the pad holds them, each through its span.
    pub(super) fn held(&self, beat_s: f32) -> Vec<HeldChord> {
        (self.spans.iter())
            .map(|span| HeldChord::over(&span.steps, span.chord.notes(), beat_s))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::tests::{BAND_SIGMAS, SWEEP, drawn, songs};
    use super::super::{Drawn, SIXTEENTH_BEATS, chord_tones_in};
    use super::*;
    use crate::style::{SLEEP, drawn_styles};

    #[test]
    fn a_whole_number_of_every_loop_fills_the_song_loop() {
        for bars in loops() {
            let roots: BTreeSet<u8> = bars.concat().iter().map(|d| d.root_pc(0)).collect();
            assert!(roots.len() > 1, "{bars:?} never moves");
            assert_eq!(GEN_LOOP_BARS % bars.len(), 0, "{bars:?}");
            for chords in bars {
                assert_eq!(SIXTEENTHS_PER_BAR % chords.len(), 0, "{bars:?}");
            }
        }
    }

    /// A drawn song plays a loop of its own mode as it is written, over and over:
    /// its chords in their order, each over its share of its own bar.
    #[test]
    fn a_drawn_songs_chords_cycle_a_loop_as_written() {
        let written = |table: &[Loop]| -> Vec<Vec<(u8, Range<usize>)>> {
            let cycled = table.iter().map(|bars| {
                (bars.iter().cycle().take(GEN_LOOP_BARS).enumerate())
                    .flat_map(|(bar, chords)| {
                        let len = SIXTEENTHS_PER_BAR / chords.len();
                        (chords.iter().enumerate()).map(move |(i, degree)| {
                            let from = bar * SIXTEENTHS_PER_BAR + i * len;
                            (degree.root_pc(0), from..from + len)
                        })
                    })
                    .collect()
            });
            cycled.collect()
        };
        let (major, minor) = (written(&MAJOR_LOOPS), written(&MINOR_LOOPS));
        for (style, seed, Drawn { harmony, .. }) in drawn() {
            let key = harmony.melody_pcs[0];
            let table = if harmony.tonic_pc == key {
                &major
            } else {
                &minor
            };
            let played: Vec<(u8, Range<usize>)> = (harmony.spans.into_iter())
                .map(|Span { steps, chord }| ((chord.root_pc + OCTAVE - key) % OCTAVE, steps))
                .collect();
            assert!(table.contains(&played), "{style:?} seed {seed}: {played:?}");
        }
    }

    /// A drawn song keeps each chord's kind every time the chord returns, as its
    /// playlist's tracks mostly do (LOFI-BIBLE R1).
    #[test]
    fn a_drawn_song_keeps_each_chords_kind() {
        for (style, seed, Drawn { harmony, .. }) in drawn() {
            for span in &harmony.spans {
                let kept = (harmony.spans.iter())
                    .filter(|other| other.chord.root_pc == span.chord.root_pc)
                    .all(|other| other.chord == span.chord);
                assert!(kept, "{style:?} seed {seed}: {:?} changes", span.chord);
            }
        }
    }

    /// C major pitch classes, the one scale [`MAJOR_LOOPS`] and
    /// [`MINOR_LOOPS`] are written in.
    const C_MAJOR: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

    /// A drawn song keeps to its key as the tracks do (LOFI-BIBLE R3): every
    /// tone of every chord in it.
    #[test]
    fn a_drawn_song_keeps_to_its_key() {
        for (style, seed, Drawn { harmony, .. }) in drawn() {
            // the pool starts on the major tonic
            let key = C_MAJOR.map(|pc| (pc + harmony.melody_pcs[0]) % OCTAVE);
            for Span { chord, .. } in &harmony.spans {
                assert!(
                    chord.pcs().iter().all(|pc| key.contains(pc)),
                    "{style:?} seed {seed}: {chord:?} leaves {key:?}"
                );
            }
        }
    }

    /// A composed lead's pick among a chord's tones never finds none, on a strong
    /// beat either: every chord sounds a tone of LOFI-BIBLE R9's pool, other than
    /// its root, in the top octave of the lead's register, the narrowest window it
    /// picks from.
    #[test]
    fn every_chord_offers_the_lead_a_tone_over_its_root() {
        for degree in Degree::ALL {
            for key in 0..OCTAVE {
                for (triad, major) in [(true, true), (true, false), (false, true), (false, false)] {
                    let (chord, pool) = (degree.chord(key, triad), melody_pcs(key, major));
                    let lead = &SLEEP.playing.lead;
                    let lo = lead.lo.max(lead.hi.saturating_sub(OCTAVE));
                    let tones = chord_tones_in(&chord, lo, lead.hi);
                    assert!(
                        (tones.iter().map(|n| n % OCTAVE))
                            .any(|pc| pool.contains(&pc) && pc != chord.root_pc),
                        "key {key}: {chord:?} sounds none of {pool:?} but its root"
                    );
                }
            }
        }
    }

    /// A key no seed draws would narrow what hours of songs can sound like: the
    /// tracks sit in all twelve.
    #[test]
    fn seeds_draw_every_key() {
        for (style, chances) in drawn_styles() {
            let keys: BTreeSet<u8> = (0..SWEEP)
                .map(|seed| Drawn::of(chances, &style.playing, seed).harmony.melody_pcs[0])
                .collect();
            assert_eq!(keys.len(), usize::from(OCTAVE), "{style:?}");
        }
    }

    #[test]
    fn every_quality_has_a_suffix_of_its_own() {
        for quality in QUALITIES {
            let chord = Chord {
                root_pc: 0,
                quality,
            };
            assert_eq!(Chord::named(0, quality.suffix), Some(chord));
        }
        assert_eq!(Chord::named(0, "dim"), None);
    }

    /// A quality's intervals climb from the root, each to a note of its own:
    /// [`Chord::third_or_fourth`] takes the second.
    #[test]
    fn a_qualitys_intervals_climb_from_its_root() {
        for quality in QUALITIES {
            let chord = Chord {
                root_pc: 0,
                quality,
            };
            let notes = chord.notes();
            assert_eq!(notes[0] % OCTAVE, 0, "{quality:?}");
            assert!(notes.is_sorted(), "{quality:?}: {notes:?}");
            let pcs: BTreeSet<u8> = chord.pcs().into_iter().collect();
            assert_eq!(pcs.len(), notes.len(), "{quality:?}");
        }
    }

    /// A song's file can name MIDI's lowest notes, whose numbers are under a
    /// root's pitch class: the desk says they are out of their register, and must
    /// not panic on them.
    #[test]
    fn a_chord_judges_a_note_alike_in_every_octave() {
        let chord = Chord::named(11, "7b9").expect("a chord's name");
        let judged = |midi| (chord.rubs(midi), chord.adds(midi));
        for midi in 0..OCTAVE {
            assert_eq!(judged(midi), judged(midi + 2 * OCTAVE), "{midi}");
        }
    }

    /// The chart's own pairs: an interval at its floor sounds clear, a
    /// semitone under muddy, and a unison or an octave at any height clear.
    #[test]
    fn an_interval_under_its_floor_sounds_muddy() {
        for (lo, hi) in [
            (52, 53),
            (48, 51),
            (46, 50),
            (34, 41),
            (43, 51),
            (41, 50),
            (34, 50),
        ] {
            assert!(!muddy(lo, hi) && muddy(lo - 1, hi - 1), "{lo}-{hi}");
        }
        assert!(!muddy(24, 24) && !muddy(24, 36));
    }

    /// A chord sounds clear in every key, in root position with its root in
    /// one octave, so a key moves no chord's register.
    #[test]
    fn every_chord_sounds_clear_from_a_root_in_one_octave() {
        for chord in chords() {
            let notes = chord.notes();
            assert!(notes.is_sorted(), "{chord:?}: {notes:?}");
            assert_eq!(notes[0] % OCTAVE, chord.root_pc, "{chord:?}: {notes:?}");
            assert!(
                (VOICING_FLOOR..VOICING_FLOOR + OCTAVE).contains(&notes[0]),
                "{chord:?}: {notes:?}"
            );
            assert!(
                (notes.iter()).all(|&a| notes.iter().all(|&b| !muddy(a, b))),
                "{chord:?}: {notes:?}"
            );
        }
    }

    /// Seeds draw both modes and both paces, and each degree's triads, at their
    /// style's shares.
    #[test]
    fn seeds_draw_their_styles_shares() {
        const DRAWS: u32 = 8000;
        for (style, chances) in drawn_styles() {
            let harmony = &chances.harmony;
            let mut rng = NoiseStream::new(1);
            // what a song drew: how often it could, and how often it did
            let mut counts = [
                ("major", harmony.major_share, 0, 0),
                ("split", harmony.split_share, 0, 0),
            ];
            let mut triads = Degree::ALL.map(|degree| (degree, 0, 0));
            for _ in 0..DRAWS {
                let h = Harmony::draw(&mut rng, harmony);
                let tonic = h.melody_pcs[0];
                let split = h.spans.len() > GEN_LOOP_BARS;
                for (count, did) in counts.iter_mut().zip([h.tonic_pc == tonic, split]) {
                    count.2 += 1;
                    count.3 += u32::from(did);
                }
                for (degree, drawn, triad) in &mut triads {
                    let root_pc = degree.root_pc(tonic);
                    let played = h.spans.iter().find(|span| span.chord.root_pc == root_pc);
                    if let Some(span) = played {
                        *drawn += 1;
                        *triad += u32::from([&MAJOR, &MINOR].contains(&span.chord.quality));
                    }
                }
            }
            let shares = (counts.into_iter())
                .map(|(what, p, n, did)| (what.to_owned(), p, n, did))
                .chain((triads.into_iter()).map(|(degree, n, did)| {
                    (format!("{degree:?}"), (harmony.triad_p)(degree), n, did)
                }));
            for (what, p, n, did) in shares {
                let (p, n) = (f64::from(p), f64::from(n));
                let sd = (n * p * (1.0 - p)).sqrt();
                assert!(
                    (f64::from(did) - n * p).abs() <= BAND_SIGMAS * sd,
                    "{style:?} {what}: {did} of {n} vs {p}"
                );
            }
        }
    }

    /// The scorecard's batch picks its seeds by the score's tonic: a major
    /// loop's is its pool's first, a minor loop's its relative minor's.
    #[test]
    fn a_score_carries_its_harmonys_tonic() {
        for (seed, score, harmony) in songs() {
            let major = harmony.melody_pcs.len() > PENTATONIC.len();
            let home = if major { C } else { Am };
            let tonic = home.root_pc(harmony.melody_pcs[0]);
            assert_eq!(score.tonic_pc(), tonic, "seed {seed}");
        }
    }

    /// The pad holds each chord through its span, from its first sixteenth.
    #[test]
    fn a_pad_holds_each_chord_through_its_span() {
        for (_, score, harmony) in songs() {
            assert_eq!(score.chords.len(), harmony.spans.len());
            let step_s = score.beat_s() * SIXTEENTH_BEATS;
            for (held, span) in score.chords.iter().zip(&harmony.spans) {
                assert_eq!(held.at, span.steps.start as f32 * step_s);
                assert_eq!(held.dur, span.steps.len() as f32 * step_s);
                assert_eq!(held.notes, span.chord.notes());
            }
        }
    }
}
