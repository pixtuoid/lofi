//! What a written song is held to beyond what its file must say to be read: the
//! rules its writer and the library's test check it by, one copy for both. A
//! rule reads the notes on the grid they are written on, so no draw of the
//! hands moves a verdict.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Range, RangeInclusive};

use super::bass::BASS_LOW;
use super::harmony::{VOICING_FLOOR, muddy};
use super::song::{Chord, Part, Song, Stroke, note_name, symbol};
use super::{DrumKind, Edge, OCTAVE, PHRASE_BARS, SIXTEENTH_BEATS, SIXTEENTHS_PER_BAR};

/// The notes a part is written between (opinion, the song writers').
fn register(part: Part) -> RangeInclusive<u8> {
    match part {
        // F4 to D6
        Part::Lead => 65..=86,
        // E2, a guitar's lowest string, to A#4
        Part::Comp | Part::Comp2 => BASS_LOW + OCTAVE..=70,
        // its window, and a step over it into the next chord's root
        Part::Bass => BASS_LOW..=BASS_LOW + OCTAVE + 1,
        // to the major 7th over the highest root
        _ => VOICING_FLOOR..=VOICING_FLOOR + 2 * (OCTAVE - 1),
    }
}

/// The most notes a comp's hands strike at once.
const MOST_AT_ONCE: usize = 6;

/// The voices the pad holds a chord with.
const PAD_VOICES: RangeInclusive<usize> = 3..=4;

/// The sixteenths a lead note may be held into a chord it stands a semitone
/// over a tone of. The songs the owner liked rub for a sixteenth at the
/// longest, and every place two of three listeners named in the others for
/// three or more.
const MOST_RUBBED: usize = 2;

/// The most of a part's strokes marked harder, or marked softer, in thirds: a
/// mark says a stroke stands out of its part (opinion).
const MOST_MARKED_THIRDS: usize = 2;

/// The sixteenths from one lead note to the next that end a phrase between
/// them: a beat and a half (opinion).
const PHRASE_GAP: usize = 6;

/// The semitones past which two notes are too far apart to clash (opinion).
const WIDEST_CLASH: u8 = 2 * OCTAVE + 1;

/// How long a struck note is loud enough to clash, in seconds (opinion).
const CLASHES_FOR_S: f32 = 1.2;

/// A note as it is heard: the 16ths of the song from the one it is struck on to
/// the one it stops in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Heard {
    pub(super) part: Part,
    pub(super) steps: Range<usize>,
    pub(super) midi: u8,
}

impl Heard {
    /// `the PART's NOTE`.
    fn name(&self, flats: bool) -> String {
        format!("the {}'s {}", self.part.name(), note_name(self.midi, flats))
    }

    /// The 16th of its bar it is struck on.
    fn on(&self) -> usize {
        self.steps.start % SIXTEENTHS_PER_BAR
    }
}

/// What a [`sheet`](Song::sheet)'s marks say.
const LEGEND: &str = "\
A column is a sixteenth of the bar. K is a kick, S a snare, x a hat and o an open one.
A note's name is where it starts, notes joined by / start together, - is a note still held.
The pad holds each chord's notes until the next, or the bar's end.";

/// The bars in a row a part strikes nothing in before a sheet says it rests:
/// a phrase, which a part may leave to another (opinion).
const RESTS_AFTER: usize = PHRASE_BARS;

/// What was found in a song, each thing once, with the bars it is in.
#[derive(Default)]
struct Found(Vec<(String, Vec<usize>)>);

impl Found {
    fn add(&mut self, step: usize, what: String) {
        let bar = bar_of(step);
        match self.0.iter_mut().find(|(found, _)| *found == what) {
            Some((_, bars)) if bars.contains(&bar) => {}
            Some((_, bars)) => bars.push(bar),
            None => self.0.push((what, vec![bar])),
        }
    }

    fn lines(self) -> impl Iterator<Item = String> {
        (self.0.into_iter()).map(|(what, bars)| format!("{}: {what}", bars_named(bars)))
    }
}

/// The bar the song's 16th `step` is in, counted from 1.
fn bar_of(step: usize) -> usize {
    step / SIXTEENTHS_PER_BAR + 1
}

/// A sheet's row of `part`.
fn row(part: &str, what: &str) -> String {
    format!("  {part:<5} {what}")
}

/// A sheet's row of `part` with what sounds on each 16th of its bar, or none
/// where nothing does.
fn cells_row(part: &str, cells: impl Iterator<Item = Option<String>>) -> Option<String> {
    let cells: Vec<Option<String>> = cells.collect();
    cells.iter().any(Option::is_some).then(|| {
        let cells: Vec<String> = (cells.into_iter())
            .map(|cell| format!("{:<3}", cell.as_deref().unwrap_or(".")))
            .collect();
        row(part, cells.join(" ").trim_end())
    })
}

/// `bar 3`, or `bars 1, 3, 5 to 8`.
fn bars_named(bars: Vec<usize>) -> String {
    let bar = if bars.len() == 1 { "bar" } else { "bars" };
    format!("{bar} {}", runs(bars))
}

/// `1, 3, 5 to 8`.
fn runs(mut bars: Vec<usize>) -> String {
    bars.sort_unstable();
    let runs: Vec<String> = (bars.chunk_by(|a, b| a + 1 == *b))
        .flat_map(|run| match run {
            [first, _, .., last] => vec![format!("{first} to {last}")],
            few => few.iter().map(usize::to_string).collect(),
        })
        .collect();
    runs.join(", ")
}

fn sixteenths(count: usize) -> String {
    format!("{count} sixteenth{}", if count == 1 { "" } else { "s" })
}

impl Song {
    /// Bars in the song.
    pub fn bars(&self) -> usize {
        self.form.bars()
    }

    /// What breaks a rule: nothing, in a song that plays.
    pub fn faults(&self) -> Vec<String> {
        let mut found = Found::default();
        self.notes_misplaced(&mut found);
        self.pad_misvoiced(&mut found);
        self.lead_rubbed(&mut found);
        self.comp_over_the_lead(&mut found);
        found.lines().chain(self.marked_one_way()).collect()
    }

    /// Notes out of their part's register, and a comp's too many or too low to
    /// tell apart.
    fn notes_misplaced(&self, found: &mut Found) {
        for note in self.heard() {
            let register = register(note.part);
            if !register.contains(&note.midi) {
                let [low, high] =
                    [register.start(), register.end()].map(|&midi| note_name(midi, self.flats));
                let (name, on) = (note.name(self.flats), note.on());
                let what = format!("{name} on {on} is outside {low} to {high}");
                found.add(note.steps.start, what);
            }
        }
        for part in [Part::Comp, Part::Comp2] {
            let comp = self.sounded(part);
            for struck in comp.chunk_by(|a, b| a.steps.start == b.steps.start) {
                let (step, on) = (struck[0].steps.start, struck[0].on());
                if struck.len() > MOST_AT_ONCE {
                    let part = part.name();
                    let what =
                        format!("more than {MOST_AT_ONCE} notes at once in the {part} on {on}");
                    found.add(step, what);
                }
                for (i, low) in struck.iter().enumerate() {
                    for high in struck[i + 1..]
                        .iter()
                        .filter(|high| muddy(low.midi, high.midi))
                    {
                        let with = note_name(high.midi, self.flats);
                        let low = low.name(self.flats);
                        found.add(
                            step,
                            format!("{low} with {with} on {on} is too low to be clear"),
                        );
                    }
                }
            }
        }
    }

    /// Chords the pad holds with too few or too many voices, without the third
    /// that says which chord it is, with a note of another or too low.
    fn pad_misvoiced(&self, found: &mut Found) {
        for chord in self.chords.iter().filter(|chord| !chord.notes.is_empty()) {
            let (step, on) = (chord.steps.start, chord.steps.start % SIXTEENTHS_PER_BAR);
            let (pcs, name) = (chord.name.pcs(), symbol(chord.name, self.flats));
            let voices = chord.notes.len();
            if !PAD_VOICES.contains(&voices) {
                let (few, many) = (PAD_VOICES.start(), PAD_VOICES.end());
                let what =
                    format!("the pad's {name} on {on} has {voices} voices, not {few} or {many}");
                found.add(step, what);
            }
            let third = (chord.name.root_pc + chord.name.third) % OCTAVE;
            if !chord.notes.iter().any(|midi| midi % OCTAVE == third) {
                found.add(
                    step,
                    format!("the pad's {name} on {on} is without its third"),
                );
            }
            for (i, &midi) in chord.notes.iter().enumerate() {
                let voice = note_name(midi, self.flats);
                if !pcs.contains(&(midi % OCTAVE)) {
                    found.add(
                        step,
                        format!("the pad's {voice} is not in the {name} on {on}"),
                    );
                }
                for &high in chord.notes[i + 1..]
                    .iter()
                    .filter(|&&high| muddy(midi, high))
                {
                    let high = note_name(high, self.flats);
                    found.add(
                        step,
                        format!("the pad's {voice} with {high} on {on} is too low to be clear"),
                    );
                }
            }
        }
    }

    /// Lead notes held into a chord they rub on.
    fn lead_rubbed(&self, found: &mut Found) {
        let line = self.line();
        for chord in &self.chords {
            let (start, pcs) = (chord.steps.start, chord.name.pcs());
            let rubs = |midi: u8| pcs.iter().any(|pc| (midi + OCTAVE - pc) % OCTAVE == 1);
            for note in &line {
                let into = note.steps.end.min(chord.steps.end).saturating_sub(start);
                if note.steps.start < start && into > MOST_RUBBED && rubs(note.midi) {
                    let (name, chord) = (note.name(self.flats), symbol(chord.name, self.flats));
                    let into = sixteenths(into);
                    let what = format!(
                        "{name}, held into the {chord}, rubs on it for {into}, not {MOST_RUBBED} at most"
                    );
                    found.add(start, what);
                }
            }
        }
    }

    /// Comp notes struck at or over the lead note sounding, which they cover.
    fn comp_over_the_lead(&self, found: &mut Found) {
        let line = self.line();
        for part in [Part::Comp, Part::Comp2] {
            for note in self.sounded(part) {
                let sung = line
                    .iter()
                    .find(|sung| sung.steps.contains(&note.steps.start));
                if let Some(sung) = sung.filter(|sung| note.midi >= sung.midi) {
                    let (name, on) = (note.name(self.flats), note.on());
                    let sung = sung.name(self.flats);
                    let what = format!("{name} on {on} is struck at or over {sung}, sounding then");
                    found.add(note.steps.start, what);
                }
            }
        }
    }

    /// Parts most of whose strokes are marked the same way, which moves the
    /// part and not a stroke of it.
    fn marked_one_way(&self) -> impl Iterator<Item = String> {
        let leans = |strokes: &[Stroke]| strokes.iter().map(|s| s.lean).collect::<Vec<_>>();
        let parts = [
            ("lead", leans(&self.lead)),
            ("comp", leans(&self.comps.concat())),
            ("bass", leans(&self.bass)),
        ];
        parts.into_iter().flat_map(|(part, leans)| {
            [("harder", 1), ("softer", -1)]
                .into_iter()
                .filter_map(move |(way, sign)| {
                    let marked = leans.iter().filter(|lean| lean.signum() == sign).count();
                    let count = leans.len();
                    (marked * 3 > count * MOST_MARKED_THIRDS).then(|| {
                        format!(
                            "{marked} of the {part}'s {count} strokes are marked {way}: mark fewer"
                        )
                    })
                })
        })
    }

    /// Notes a semitone apart, or one and up to two octaves, that sound
    /// together, but two of the pad's: a writer means each or mends it.
    pub fn clashes(&self) -> Vec<String> {
        let loud = (CLASHES_FOR_S / self.sixteenth_s()) as usize;
        let mut notes = self.heard();
        for note in &mut notes {
            // the pad and the bass hold their notes up
            if !matches!(note.part, Part::Pad | Part::Bass) {
                note.steps.end = note.steps.end.min(note.steps.start + loud);
            }
        }
        notes.sort_by_key(|note| note.steps.start);
        let mut found = Found::default();
        for (i, first) in notes.iter().enumerate() {
            let sounding = |note: &&Heard| note.steps.start < first.steps.end;
            for second in notes[i + 1..].iter().take_while(sounding) {
                let both_pad = first.part == Part::Pad && second.part == Part::Pad;
                let apart = first.midi.abs_diff(second.midi);
                if both_pad || apart % OCTAVE != 1 || apart > WIDEST_CLASH {
                    continue;
                }
                let start = second.steps.start;
                let together = first.steps.end.min(second.steps.end) - start;
                let before = start / SIXTEENTHS_PER_BAR - first.steps.start / SIXTEENTHS_PER_BAR;
                let before = match before {
                    0 => String::new(),
                    1 => " the bar before".into(),
                    bars => format!(" {bars} bars before"),
                };
                let what = format!(
                    "{} on {} is a semitone from {}, struck on {}{before}, for {}",
                    second.name(self.flats),
                    second.on(),
                    first.name(self.flats),
                    first.on(),
                    sixteenths(together),
                );
                found.add(start, what);
            }
        }
        found.lines().collect()
    }

    /// What a writer listens for that no rule draws a line under: how alike the
    /// lead's bars and phrases are, where the comp sits, and how long the pad
    /// is left alone.
    pub fn habits(&self) -> Vec<String> {
        let mut rhythms: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
        for sung in self.lead.chunk_by(|a, b| bar_of(a.step) == bar_of(b.step)) {
            let rhythm = sung.iter().map(|s| s.step % SIXTEENTHS_PER_BAR).collect();
            rhythms
                .entry(rhythm)
                .or_default()
                .push(bar_of(sung[0].step));
        }
        let sings: usize = rhythms.values().map(Vec::len).sum();
        let shared = (rhythms.into_iter())
            // a note alone is no rhythm, nor is a bar alone alike
            .filter(|(rhythm, bars)| rhythm.len() > 1 && bars.len() > 1)
            .max_by_key(|(_, bars)| bars.len())
            .map_or("no two of them".into(), |(_, bars)| {
                format!("{} of them ({})", bars.len(), runs(bars))
            });
        let phrases = self.lead.chunk_by(|a, b| b.step - a.step < PHRASE_GAP);
        let closes: Vec<bool> = phrases
            .map(|phrase| match phrase {
                [.., a, b, c] => [(a, b), (b, c)].iter().all(|(from, to)| {
                    (1..=2).contains(&(from.notes[0].saturating_sub(to.notes[0])))
                }),
                _ => false,
            })
            .collect();
        let falls = closes.iter().filter(|&&falls| falls).count();
        let mut comp: Vec<u8> = (self.comps.iter().flatten())
            .flat_map(|stroke| stroke.notes.clone())
            .collect();
        comp.sort_unstable();
        let middle = comp
            .get(comp.len() / 2)
            .map(|&midi| note_name(midi, self.flats));
        let strokes = [&self.lead, &self.comps[0], &self.comps[1], &self.bass];
        let alone = self.bars_without(strokes.into_iter().flatten().map(|stroke| stroke.step));
        // the last of the longest
        let alone = alone.into_iter().max_by_key(Vec::len);
        let alone = alone.map_or("never alone for a bar".into(), |bars| {
            format!("alone at the longest in {}", bars_named(bars))
        });
        [
            Some(format!(
                "the lead sings {sings} bars, {shared} in one rhythm"
            )),
            Some(format!(
                "{falls} of the lead's {} phrases close on a fall of two steps",
                closes.len()
            )),
            middle.map(|middle| format!("the comp's middle note is {middle}")),
            Some(format!(
                "in an empty room, whose drums are silent, the pad is {alone}"
            )),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// `bars` of the song, counted from 1, drawn on their sixteenths.
    pub fn sheet(&self, bars: RangeInclusive<usize>) -> String {
        let heard = self.heard();
        let chords = |bar| {
            self.chords
                .iter()
                .filter(move |c| bar_of(c.steps.start) == bar)
        };
        let mut lines = vec![LEGEND.to_owned()];
        for bar in bars {
            let symbols: Vec<String> = chords(bar).map(|c| symbol(c.name, self.flats)).collect();
            let words = self.bar_words(bar).join("; ");
            let words = if words.is_empty() {
                words
            } else {
                format!("   [{words}]")
            };
            lines.push(String::new());
            lines.push(format!("bar {bar:<3} {}{words}", symbols.join(" | ")));
            let voices: Vec<String> = chords(bar)
                .map(|chord| self.names(chord.notes.iter().copied()))
                .collect();
            if voices.iter().any(|names| !names.is_empty()) {
                lines.push(row("pad", &voices.join(" | ")));
            }
            let first = (bar - 1) * SIXTEENTHS_PER_BAR;
            let steps = first..first + SIXTEENTHS_PER_BAR;
            for (name, kinds) in [
                ("hat", &[(DrumKind::Hat, "x"), (DrumKind::OpenHat, "o")][..]),
                ("snare", &[(DrumKind::Snare, "S")]),
                ("kick", &[(DrumKind::Kick, "K")]),
            ] {
                let cells = steps.clone().map(|step| {
                    let mark = |&&(kind, _): &&(DrumKind, _)| self.hits.contains(&(step, kind));
                    kinds.iter().find(mark).map(|&(_, mark)| mark.to_owned())
                });
                lines.extend(cells_row(name, cells));
            }
            for part in [Part::Bass, Part::Comp, Part::Comp2, Part::Lead] {
                let part_heard = || heard.iter().filter(move |note| note.part == part);
                let cells = steps.clone().map(|step| {
                    let struck = part_heard().filter(|note| note.steps.start == step);
                    let names = self.names(struck.map(|note| note.midi));
                    let held = part_heard().any(|note| note.steps.contains(&step));
                    held.then(|| if names.is_empty() { "-".into() } else { names })
                });
                lines.extend(cells_row(part.name(), cells));
            }
        }
        lines.join("\n") + "\n"
    }

    /// `notes` by name, as a sheet joins those that start together.
    fn names(&self, notes: impl Iterator<Item = u8>) -> String {
        let names: Vec<String> = notes.map(|midi| note_name(midi, self.flats)).collect();
        names.join("/")
    }

    /// What of the song a bar is in, and who rests a phrase or more there.
    fn bar_words(&self, bar: usize) -> Vec<String> {
        let [intro, _, outro] = self.form.parts();
        let edge = |name: &str, edge: Option<Edge>| match edge {
            Some(Edge::Fade) => format!("{name} fade"),
            Some(Edge::Filter) => format!("{name} filter"),
            None => name.to_owned(),
        };
        let mut words = Vec::new();
        if intro.contains(&(bar - 1)) {
            words.push(edge("intro", self.form.intro_edge()));
        }
        if outro.contains(&(bar - 1)) {
            words.push(edge("outro", self.form.outro_edge()));
        }
        if self.form.dip() == Some(bar - 1) {
            words.push("dull".into());
        }
        let steps = |strokes: &[Stroke]| strokes.iter().map(|s| s.step).collect::<Vec<_>>();
        for (part, struck) in [
            ("lead", steps(&self.lead)),
            ("comp", steps(&self.comps.concat())),
            ("bass", steps(&self.bass)),
            ("drums", self.hits.iter().map(|&(step, _)| step).collect()),
        ] {
            let rests = self.bars_without(struck.into_iter());
            if (rests.iter()).any(|rest| rest.len() > RESTS_AFTER && rest.contains(&bar)) {
                words.push(format!("no {part}"));
            }
        }
        words
    }

    /// The bars nothing of `struck` falls in, counted from 1, those in a row
    /// together.
    fn bars_without(&self, struck: impl Iterator<Item = usize>) -> Vec<Vec<usize>> {
        let struck: BTreeSet<usize> = struck.map(bar_of).collect();
        let empty: Vec<usize> = (1..=self.form.bars())
            .filter(|bar| !struck.contains(bar))
            .collect();
        (empty.chunk_by(|a, b| a + 1 == *b))
            .map(<[_]>::to_vec)
            .collect()
    }

    /// Every note but the drums', a part after another, each part's in the
    /// order struck.
    pub(super) fn heard(&self) -> Vec<Heard> {
        [Part::Pad, Part::Lead, Part::Comp, Part::Comp2, Part::Bass]
            .into_iter()
            .flat_map(|part| self.sounded(part))
            .collect()
    }

    /// The lead as the ear follows it: each note until the next.
    fn line(&self) -> Vec<Heard> {
        let mut line = self.sounded(Part::Lead);
        for i in 1..line.len() {
            line[i - 1].steps.end = line[i - 1].steps.end.min(line[i].steps.start);
        }
        line
    }

    /// `part`'s notes in the order struck, each stroke's lowest first, held as
    /// [`perform`](Song::perform) holds them.
    fn sounded(&self, part: Part) -> Vec<Heard> {
        // what holds a stroke the song gives no length: its part, in seconds,
        // or where that is none, its chord
        let (strokes, part_holds) = match part {
            Part::Lead => (&self.lead, Some(self.style.writing.lead.dur)),
            Part::Comp => (&self.comps[0], self.comp_parts[0].dur()),
            Part::Comp2 => (&self.comps[1], self.comp_parts[1].dur()),
            Part::Bass => (&self.bass, None),
            _ => return self.pad(),
        };
        let part_holds = part_holds.map(|seconds| (seconds / self.sixteenth_s()) as usize);
        let mut out = Vec::new();
        for (i, stroke) in strokes.iter().enumerate() {
            let held = stroke.held.or(part_holds);
            let end = match held {
                Some(held) => stroke.step + held,
                None => self
                    .chord_at(stroke.step)
                    .map_or(stroke.step, |c| c.steps.end),
            };
            for &midi in &stroke.notes {
                let stops = |next: &&Stroke| match part {
                    Part::Bass => true,
                    _ => held.is_none() && next.notes.contains(&midi),
                };
                let next = strokes[i + 1..].iter().find(stops).map_or(end, |s| s.step);
                out.push(Heard {
                    part,
                    steps: stroke.step..end.min(next),
                    midi,
                });
            }
        }
        out
    }

    fn pad(&self) -> Vec<Heard> {
        let voices = |chord: &Chord| {
            let steps = chord.steps.clone();
            let notes = chord.notes.clone().into_iter();
            notes.map(move |midi| Heard {
                part: Part::Pad,
                steps: steps.clone(),
                midi,
            })
        };
        self.chords.iter().flat_map(voices).collect()
    }

    fn chord_at(&self, step: usize) -> Option<&Chord> {
        self.chords.iter().find(|chord| chord.steps.contains(&step))
    }

    fn sixteenth_s(&self) -> f32 {
        60.0 / self.bpm * SIXTEENTH_BEATS
    }
}

#[cfg(test)]
mod tests {
    use super::super::song::tests::{changed, read};
    use super::*;

    fn song(changes: &[(&str, &str)]) -> Song {
        read(&changed(changes))
    }

    #[test]
    fn a_note_is_heard_until_it_stops() {
        let song = song(&[]);
        let part = |part: Part| -> Vec<(std::ops::Range<usize>, u8)> {
            (song.heard().into_iter())
                .filter(|note| note.part == part)
                .map(|note| (note.steps, note.midi))
                .collect()
        };
        // a kalimba's note with no length rings its part's two seconds
        assert_eq!(
            part(Part::Lead)[..5],
            [
                (32..35, 73),
                (35..38, 73),
                (38..44, 76),
                (45..55, 71),
                (50..54, 69)
            ]
        );
        assert_eq!(
            part(Part::Comp)[..7],
            [
                (0..9, 42),
                (0..9, 49),
                (0..9, 57),
                (0..4, 61),
                (10..16, 50),
                (10..16, 54),
                (10..16, 57),
            ]
        );
        // a piano's rings until struck again or its chord ends
        assert_eq!(
            part(Part::Comp2)[..5],
            [
                (96..104, 49),
                (96..104, 54),
                (96..104, 57),
                (108..112, 57),
                (108..112, 61)
            ]
        );
        assert_eq!(part(Part::Bass)[..2], [(32..38, 30), (42..46, 38)]);
        assert_eq!(part(Part::Pad)[..3], [(0..8, 49), (0..8, 54), (0..8, 57)]);
    }

    /// The grid's copy of when a note starts and stops is the hands'.
    #[test]
    fn a_note_is_heard_as_the_hands_strike_it() {
        let song = song(&[]);
        for seed in 0..16 {
            let score = song.perform(seed);
            let lanes = [
                (Part::Lead, &score.sparkle),
                (Part::Comp, &score.comps[0].notes),
                (Part::Comp2, &score.comps[1].notes),
                (Part::Bass, &score.bass),
            ];
            for (part, struck) in lanes {
                // from the 16th it is on, to the one its end falls in
                let on_grid = |seconds: f32| (seconds / song.sixteenth_s()) as usize;
                let mut struck: Vec<(usize, u8, f32)> = (struck.iter())
                    .map(|n| (on_grid(n.at), n.midi, n.at + n.dur))
                    .collect();
                let mut heard = song.sounded(part);
                struck.sort_by_key(|&(start, midi, _)| (start, midi));
                heard.sort_by_key(|note| (note.steps.start, note.midi));
                assert_eq!(struck.len(), heard.len(), "{part:?}");
                for ((start, midi, end), note) in struck.into_iter().zip(heard) {
                    assert_eq!((start, midi), (note.steps.start, note.midi), "{part:?}");
                    let late = end / song.sixteenth_s() - note.steps.end as f32;
                    assert!((-0.01..1.0).contains(&late), "{note:?} ends {late} late");
                }
            }
        }
    }

    /// Each rule by the note that breaks it alone, and one that comes as near
    /// as a song may.
    #[test]
    fn a_fault_names_its_bars_and_what_breaks_a_rule() {
        assert_eq!(song(&[]).faults(), [""; 0]);
        for (from, to, faults) in [
            ("6++:6 E5", "6++:2 D6", ""),
            (
                "6++:6 E5",
                "6++:2 D#6",
                "bars 3, 7: the lead's D#6 on 6 is outside F4 to D6",
            ),
            ("10:4 D2", "10:4 F2", ""),
            (
                "10:4 D2",
                "10:4 F#2",
                "bars 3 to 10: the bass's F#2 on 10 is outside E1 to F2",
            ),
            (
                "0>:9 F#2 C#3 A3",
                "0>:9 D2 A3",
                "bars 1, 3, 5: the comp's D2 on 0 is outside E2 to A#4",
            ),
            (
                "0>:9 F#2 C#3 A3",
                "0>:9 F#2 A2 A3",
                "bars 1, 3, 5: the comp's F#2 with A2 on 0 is too low to be clear",
            ),
            (
                "0>:9 F#2 C#3 A3",
                "0>:9 F#2 C#3 F#3 A3 C#4 F#4 A4",
                "bars 1, 3, 5: more than 6 notes at once in the comp on 0",
            ),
            (
                "0 E E3 G#3 B3",
                "0 E E3 B3",
                "bars 2, 4, 6, 8, 10: the pad's E on 0 has 2 voices, not 3 or 4; \
                 bars 2, 4, 6, 8, 10: the pad's E on 0 is without its third",
            ),
            (
                "0 E E3 G#3 B3",
                "0 E E3 G#3 A3",
                "bars 2, 4, 6, 8, 10: the pad's A3 is not in the E on 0",
            ),
            (
                "0 E E3 G#3 B3",
                "0 E G#2 E3 B3",
                "bars 2, 4, 6, 8, 10: the pad's G#2 on 0 is outside C3 to A#4",
            ),
        ] {
            assert_eq!(song(&[(from, to)]).faults().join("; "), faults, "{to:?}");
        }
    }

    #[test]
    fn a_lead_note_may_rub_on_a_new_chord_for_half_a_beat() {
        // an F held into bar 4's E, whose third is under it by a semitone, in
        // another octave
        let held = |held: &str| {
            let to = format!("13:{held} F5");
            song(&[
                ("13 Cb5", &to),
                ("2--:4 A4", "4--:4 A4"),
                ("lead 7-8 = 3", ""),
            ])
            .faults()
        };
        assert_eq!(held("5"), [""; 0]);
        assert_eq!(
            held("6"),
            ["bar 4: the lead's F5, held into the E, rubs on it for 3 sixteenths, not 2 at most"]
        );
        // the next note ends it
        let cut = song(&[
            ("13 Cb5", "13:6 F5"),
            ("2--:4 A4", "2--:4 E5"),
            ("lead 7-8 = 3", ""),
        ]);
        assert_eq!(cut.faults(), [""; 0]);
    }

    #[test]
    fn a_comp_strikes_under_the_lead_note_sounding() {
        let over = |strikes: &str| {
            let to = format!("comp 3: {strikes}\ncomp 4-6 = 2");
            song(&[("comp 3-6 = 1", &to), ("6++:6 E5", "6++:6 A4")]).faults()
        };
        // the lead: C#5 on 0 for 3, on 3 for 3, A4 on 6 for 6, B4 on 13
        assert_eq!(over("0 A3 A#4 | 12 A4"), [""; 0]);
        for (strikes, fault) in [
            (
                "3 C#5",
                "bars 3, 5: the comp's C#5 on 3 is outside E2 to A#4",
            ),
            (
                "6 A4",
                "bar 3: the comp's A4 on 6 is struck at or over the lead's A4, sounding then",
            ),
            (
                "11 A#4",
                "bar 3: the comp's A#4 on 11 is struck at or over the lead's A4, sounding then",
            ),
        ] {
            assert!(
                over(strikes).contains(&fault.to_owned()),
                "{:?}",
                over(strikes)
            );
        }
    }

    #[test]
    fn a_part_may_not_lean_one_way_for_most_of_a_song() {
        let bars = |marks: [&str; 3]| {
            let strikes = [0, 4, 8].map(|step| format!("{step}{}:2 C#5", marks[step / 4]));
            let lead = format!("lead 3: {}", strikes.join(" | "));
            let lines = "lead 3: 0:3 C#5 | 3-:3 C#5 | 6++:6 E5 | 13 Cb5\n\
                         lead 4: 2--:4 A4\nlead 7-8 = 3";
            song(&[(lines, &lead)]).faults()
        };
        assert_eq!(bars(["-", "--", ""]), [""; 0]);
        assert_eq!(
            bars(["-", "--", "-"]),
            ["3 of the lead's 3 strokes are marked softer: mark fewer"]
        );
        assert_eq!(
            bars(["+", "+", "++"]),
            ["3 of the lead's 3 strokes are marked harder: mark fewer"]
        );
    }

    #[test]
    fn a_clash_is_two_parts_a_semitone_apart_together() {
        // the lead's A4 over the E's G#3, the pad's and in bar 4 the comp's
        assert_eq!(
            song(&[]).clashes(),
            [
                "bars 4, 8: the lead's A4 on 2 is a semitone from the pad's G#3, struck on 0, \
                 for 4 sixteenths",
                "bar 4: the lead's A4 on 2 is a semitone from the comp's G#3, struck on 0, \
                 for 4 sixteenths",
                // the second comp's bar 7, F#m to Dmaj7, over the E
                "bars 8, 10: the comp2's A3 on 0 is a semitone from the pad's G#3, struck on 0, \
                 for 6 sixteenths",
                "bars 8, 10: the comp2's A3 on 12 is a semitone from the pad's G#3, struck on 0, \
                 for 4 sixteenths",
            ]
        );
        // the bass's E1 is three octaves and a semitone under
        let far = song(&[("13 Cb5", "13:3 F4"), ("10:4 D2", "10:6 E1")]).clashes();
        assert!(!far.concat().contains("the bass's"), "{far:#?}");
        // held from bar 3 into the chord of bar 4
        let held = song(&[
            ("13 Cb5", "13:5 F5"),
            ("2--:4 A4", "4:2 E5"),
            ("lead 7-8 = 3", ""),
        ]);
        assert_eq!(
            held.clashes()[..2],
            [
                "bar 4: the pad's E3 on 0 is a semitone from the lead's F5, struck on 13 the bar \
                 before, for 2 sixteenths",
                "bar 4: the comp's E3 on 0 is a semitone from the lead's F5, struck on 13 the bar \
                 before, for 2 sixteenths",
            ]
        );
    }

    #[test]
    fn a_songs_habits_are_counted_from_its_strokes() {
        assert_eq!(
            song(&[]).habits(),
            [
                "the lead sings 4 bars, 2 of them (3, 7) in one rhythm",
                "0 of the lead's 4 phrases close on a fall of two steps",
                "the comp's middle note is A3",
                "in an empty room, whose drums are silent, the pad is never alone for a bar",
            ]
        );
        let falls = song(&[
            ("3-:3 C#5", "3-:3 B4"),
            ("6++:6 E5", "6++:6 A4"),
            ("comp2 8-12 = 7", ""),
        ]);
        assert_eq!(
            falls.habits()[1..],
            [
                "2 of the lead's 4 phrases close on a fall of two steps",
                "the comp's middle note is G#3",
                "in an empty room, whose drums are silent, the pad is alone at the longest in \
                 bars 11, 12",
            ]
        );
    }

    #[test]
    fn a_sheet_draws_each_bar_on_its_sixteenths() {
        let song = song(&[("comp 3-6 = 1", "comp 3-4 = 1")]);
        let drawn = song.sheet(3..=4);
        assert_eq!(
            drawn
                .lines()
                .skip(LEGEND.lines().count())
                .collect::<Vec<_>>(),
            [
                "",
                "bar 3   F#m | Dmaj7",
                "  pad   C#3/F#3/A3 | D3/F#3/A3/C#4",
                "  hat   x   .   x   .   x   .   x   .   x   .   x   .   x   .   x   .",
                "  snare .   .   .   .   S   .   .   .   .   .   .   .   S   .   .   .",
                "  kick  K   .   .   .   .   .   .   .   .   .   K   .   .   .   .   .",
                "  bass  F#1 -   -   -   -   -   .   .   .   .   D2  -   -   -   .   .",
                "  comp  F#2/C#3/A3/C#4 -   -   -   -   -   -   -   -   .   D3/F#3/A3 -   -   -   -   -",
                "  lead  C#5 -   -   C#5 -   -   E5  -   -   -   -   -   .   B4  -   -",
                "",
                "bar 4   E   [dull]",
                "  pad   E3/G#3/B3",
                "  hat   x   x   x   x   x   x   x   x   x   x   x   x   x   x   o   x",
                "  snare .   .   .   .   S   .   .   .   .   .   .   .   S   .   .   .",
                "  kick  K   .   .   .   .   .   .   K   .   .   K   .   .   .   .   .",
                "  bass  F#1 -   -   -   -   -   .   .   .   .   D2  -   -   -   .   .",
                "  comp  E3/G#3/B3 -   -   -   -   -   B3  -   -   -   -   -   -   -   -   -",
                "  lead  -   -   A4  -   -   -   -   .   .   .   .   .   .   .   .   .",
            ]
        );
        let heads = |bars| -> Vec<String> {
            (song.sheet(bars).lines())
                .filter(|line| line.starts_with("bar"))
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(heads(1..=1), ["bar 1   F#m | Dmaj7   [intro filter]"]);
        // bars 5 and 6 rest the comp, too few to say so; the lead rests from 9
        assert_eq!(heads(6..=6), ["bar 6   E"]);
        assert_eq!(
            heads(11..=12),
            [
                "bar 11  F#m | Dmaj7   [outro fade]",
                "bar 12  F#m   [outro fade]"
            ]
        );
        let bass_rests = super::tests::song(&[("bass 4-10 = 3", "")]);
        assert!(bass_rests.sheet(9..=9).contains("[no bass]"));
        assert!(!bass_rests.sheet(3..=3).contains('['));
    }
}
