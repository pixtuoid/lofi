//! A written song printed for a reader: who plays when, then each bar on its
//! sixteenths.

use std::array;
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use super::desk::{bars_named, counted};
use super::form::{FilterPoint, corner_name};
use super::song::{
    MOST_LEAN, WrittenChord, WrittenHit, WrittenPart, WrittenSong, bar_of, note_name, symbol,
};
use super::{DrumKind, SIXTEENTHS_PER_BAR, STATEMENT_BARS, STEPS_PER_BEAT};

/// What a [`sheet`](WrittenSong::sheet)'s marks say.
fn legend() -> String {
    let [softest, middle, hardest] = [-MOST_LEAN, 0, MOST_LEAN].map(strength);
    let drums = DrumKind::ALL.map(|drum| {
        let (letter, says) = mark(drum);
        format!("{letter} {says}")
    });
    let drums = drums.join(", ");
    format!(
        "\
A bar's chords stand beside its number, each after the sixteenth it starts on, and in the pad's row \
the notes it holds through each, | dividing the chords.
In the rows under it a column is a sixteenth, | divides the beats. A note's name stands where it \
starts, with its strength from :{softest} (softest) to :{hardest} (hardest); / joins notes \
struck together.
- is a note still held, . is silence. A part with no row is silent for that bar. {drums}, each with \
its strength where that isn't :{middle}."
    )
}

/// A stroke's `lean` as a sheet says it, counted from 1.
fn strength(lean: i8) -> i8 {
    lean + MOST_LEAN + 1
}

/// The fewest bars in a row a part strikes nothing in for a sheet to say it
/// rests, where it plays before and after them: a statement (opinion).
const REST_BARS: usize = STATEMENT_BARS;

/// A strike of `drum` on a sheet, and what the legend says it is.
fn mark(drum: DrumKind) -> (&'static str, &'static str) {
    match drum {
        DrumKind::Kick => ("K", "kick"),
        DrumKind::Snare => ("S", "snare"),
        DrumKind::Hat => ("x", "hat"),
        DrumKind::OpenHat => ("o", "open hat"),
        DrumKind::Shaker => ("s", "shaker"),
        DrumKind::Clap => ("C", "clap"),
        DrumKind::CrossStick => ("r", "cross-stick"),
    }
}

fn row(part: &str, what: &str) -> String {
    format!("  {part:<6} {what}")
}

/// What sounds on each 16th of a part's bar, or none where nothing does.
type Cells = [Option<String>; SIXTEENTHS_PER_BAR];

/// A bar's `rows` as a sheet prints them, each 16th as wide as the widest of
/// them says there.
fn grid(rows: &[(&str, Cells)]) -> Vec<String> {
    let says = |cell: &Option<String>| cell.clone().unwrap_or_else(|| ".".into());
    let widths: [usize; SIXTEENTHS_PER_BAR] = array::from_fn(|step| {
        let widths = rows.iter().map(|(_, cells)| says(&cells[step]).len());
        widths.max().unwrap_or(0)
    });
    let line = |(part, cells): &(&str, Cells)| {
        let cells: Vec<String> = (cells.iter().zip(widths))
            .map(|(cell, width)| format!("{:<width$}", says(cell)))
            .collect();
        let beats: Vec<String> = (cells.chunks(STEPS_PER_BEAT))
            .map(|beat| beat.join(" "))
            .collect();
        row(part, beats.join(" | ").trim_end())
    };
    rows.iter().map(line).collect()
}

impl WrittenSong {
    /// The song for a reader: what it is, who plays when, and `bars` of it,
    /// counted from 1, on their sixteenths.
    pub fn sheet(&self, bars: RangeInclusive<usize>) -> String {
        let [first, second] = self.comp_styles.map(|comp| comp.instrument.name());
        let comp = if self.has_second_comp() {
            format!("Comp: {first}. Comp2: {second}.")
        } else {
            format!("Comp: {first}.")
        };
        let lead = self.lead_instrument.name();
        let song = format!(
            "{} bpm, 4/4, key of {}, {}. Lead: {lead}. {comp}",
            self.bpm,
            self.key,
            counted(self.bars(), "bar")
        );
        let head = [song, String::new(), "FORM".into()];
        let form = self.cast().into_iter().chain(self.filter());
        let grid_head = ["".into(), "GRID".into(), legend()];
        let grids = bars.flat_map(|bar| self.bar_lines(bar));
        let lines = head.into_iter().chain(form).chain(grid_head).chain(grids);
        let lines: Vec<String> = lines.collect();
        lines.join("\n") + "\n"
    }

    /// Who plays in each stretch of the song, and what of it the stretch is.
    fn cast(&self) -> Vec<String> {
        let struck = |part: WrittenPart| self.strokes(part).iter().map(|stroke| stroke.step);
        let held = self.chords.iter().filter(|chord| !chord.notes.is_empty());
        let comps = || struck(WrittenPart::Comp).chain(struck(WrittenPart::Comp2));
        let rests = [
            self.resting(held.map(|chord| chord.steps.start)),
            self.resting(comps()),
            self.resting(struck(WrittenPart::Bass)),
            self.resting(self.hits.iter().map(|hit| hit.step)),
            self.resting(struck(WrittenPart::Lead)),
        ];
        let says = |bar: usize| {
            // whoever struck last sits in the comp's chair
            let last = |part| struck(part).rfind(|&step| bar_of(step) <= bar);
            let comp = match (last(WrittenPart::Comp), last(WrittenPart::Comp2)) {
                (first, second) if second > first => WrittenPart::Comp2,
                _ => WrittenPart::Comp,
            };
            let [pad, bass, lead] =
                [WrittenPart::Pad, WrittenPart::Bass, WrittenPart::Lead].map(WrittenPart::name);
            let parts = [pad, comp.name(), bass, "drums", lead];
            let playing: Vec<&str> = (parts.into_iter().zip(&rests))
                .filter(|(_, rests)| !rests.contains(&bar))
                .map(|(part, _)| part)
                .collect();
            let playing = match &playing[..] {
                [] => "nobody".to_owned(),
                parts => parts.join(", "),
            };
            let place = self.place(bar);
            playing + &place.map_or(String::new(), |place| format!(" [{place}]"))
        };
        let said: Vec<(usize, String)> = (1..=self.bars()).map(|bar| (bar, says(bar))).collect();
        (said.chunk_by(|(_, a), (_, b)| a == b))
            .map(|stretch| {
                let bars: Vec<usize> = stretch.iter().map(|&(bar, _)| bar).collect();
                format!("  {}: {}", bars_named(&bars), stretch[0].1)
            })
            .collect()
    }

    /// What the form makes of a bar, where it is more than one of the body's.
    fn place(&self, bar: usize) -> Option<String> {
        let [intro, _, outro] = self.form.parts();
        let ends = [
            ("intro", intro, self.form.fades_in(), "fading in"),
            ("outro", outro, self.form.fades_out(), "fading out"),
        ];
        let mut words = Vec::new();
        for (name, bars, fades, fading) in ends {
            if bars.contains(&(bar - 1)) {
                words.push(name.to_owned());
                words.extend(fades.then(|| fading.to_owned()));
            }
        }
        (!words.is_empty()).then(|| words.join(", "))
    }

    /// Where the filter goes, if it ever shuts.
    fn filter(&self) -> Option<String> {
        let points = self.form.filter();
        let point = |&FilterPoint { step, corner_hz }: &FilterPoint| {
            let hz = corner_hz.map_or("", |_| " Hz");
            let on = match step % SIXTEENTHS_PER_BAR {
                0 => String::new(),
                into => format!(" on {into}"),
            };
            let at = if bar_of(step) > self.bars() {
                "the end".to_owned()
            } else {
                format!("bar {}{on}", bar_of(step))
            };
            format!("{}{hz} at {at}", corner_name(corner_hz))
        };
        (points.iter().any(|point| point.corner_hz.is_some())).then(|| {
            let points: Vec<String> = points.iter().map(point).collect();
            format!(
                "  filter, straight from each to the next and held outside them: {}",
                points.join(", ")
            )
        })
    }

    /// The bars a part that strikes on `struck` rests in: before its first,
    /// after its last, and in between where it strikes in none of [`REST_BARS`] or more
    /// in a row.
    fn resting(&self, struck: impl Iterator<Item = usize>) -> BTreeSet<usize> {
        let ends = |rest: &[usize]| rest.contains(&1) || rest.contains(&self.bars());
        (self.bars_without(struck).into_iter())
            .filter(|rest| rest.len() >= REST_BARS || ends(rest))
            .flatten()
            .collect()
    }

    /// A blank line, then `bar`'s chords, and a row of each part that sounds.
    fn bar_lines(&self, bar: usize) -> Vec<String> {
        let chords: Vec<&WrittenChord> = (self.chords.iter())
            .filter(|chord| bar_of(chord.steps.start) == bar)
            .collect();
        let symbols: Vec<String> = (chords.iter())
            .map(|chord| {
                let on = chord.steps.start % SIXTEENTHS_PER_BAR;
                format!("{on} {}", symbol(chord.name, self.key.flats))
            })
            .collect();
        let mut lines = vec![
            String::new(),
            format!("bar {bar:<3} {}", symbols.join(" | ")),
        ];
        if chords.iter().any(|chord| !chord.notes.is_empty()) {
            let voices: Vec<String> = chords.iter().map(|c| self.names(&c.notes)).collect();
            lines.push(row(WrittenPart::Pad.name(), &voices.join(" | ")));
        }

        let first = (bar - 1) * SIXTEENTHS_PER_BAR;
        let drums = DrumKind::ALL.into_iter().map(|drum| {
            let (letter, _) = mark(drum);
            let cells: Cells = array::from_fn(|step| {
                let struck = |hit: &&WrittenHit| (hit.step, hit.drum) == (first + step, drum);
                self.hits.iter().find(struck).map(|hit| match hit.lean {
                    0 => letter.to_owned(),
                    lean => format!("{letter}:{}", strength(lean)),
                })
            });
            (WrittenPart::Drum(drum).name(), cells)
        });
        let parts = [
            WrittenPart::Bass,
            WrittenPart::Comp,
            WrittenPart::Comp2,
            WrittenPart::Lead,
        ]
        .map(|part| {
            let heard = self.sounded(part);
            let cells: Cells = array::from_fn(|step| {
                let step = first + step;
                let struck = self.strokes(part).iter().filter(|s| s.step == step);
                let struck: Vec<String> = struck
                    .map(|s| format!("{}:{}", self.names(&s.notes), strength(s.lean)))
                    .collect();
                let held = || heard.iter().any(|note| note.steps.contains(&step));
                match struck.is_empty() {
                    false => Some(struck.join("/")),
                    true => held().then(|| "-".into()),
                }
            });
            (part.name(), cells)
        });
        let rows: Vec<(&str, Cells)> = drums
            .chain(parts)
            .filter(|(_, cells)| cells.iter().any(Option::is_some))
            .collect();
        lines.extend(grid(&rows));
        lines
    }

    /// `notes` by name, as a sheet joins those struck together.
    fn names(&self, notes: &[u8]) -> String {
        let name = |&midi: &u8| note_name(midi, self.key.flats);
        notes.iter().map(name).collect::<Vec<_>>().join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::super::song::tests::{DIPS, OPENS, song};
    use super::*;

    fn sheet(song: &WrittenSong, bars: RangeInclusive<usize>) -> Vec<String> {
        song.sheet(bars).lines().map(str::to_owned).collect()
    }

    #[test]
    fn a_sheet_says_who_plays_when() {
        let form = |changes: &[(&str, &str)]| -> Vec<String> {
            let lines = sheet(&song(changes), 1..=1).into_iter();
            (lines.skip_while(|line| line != "FORM").skip(1))
                .take_while(|line| !line.is_empty())
                .collect()
        };
        assert_eq!(
            sheet(&song(&[]), 1..=1)[0],
            "80 bpm, 4/4, key of F# minor, 12 bars. Lead: kalimba. Comp: guitar. Comp2: piano."
        );
        // an intro as loud and as open as the body
        assert_eq!(form(&[(OPENS, "")])[0], "  bars 1-2: pad, comp [intro]");
        assert_eq!(
            form(&[(OPENS, ""), ("intro 2\n", "intro 2 fade\n")])[0],
            "  bars 1-2: pad, comp [intro, fading in]"
        );
        assert_eq!(
            form(&[]),
            [
                "  bars 1-2: pad, comp [intro]",
                "  bars 3-6: pad, comp, bass, drums, lead",
                "  bars 7-8: pad, comp2, bass, drums, lead",
                "  bars 9-10: pad, comp2, bass, drums",
                "  bar 11: pad, comp2 [outro, fading out]",
                "  bar 12: comp2 [outro, fading out]",
                "  filter, straight from each to the next and held outside them: 800 Hz at bar 1, open at bar 3, open at \
                 bar 4, 800 Hz at bar 4 on 4, 800 Hz at bar 5, open at bar 5 on 4",
            ]
        );
        let last = |changes: &[(&str, &str)]| form(changes).pop().expect("a form");
        let shuts = (DIPS, "filter 11: 0 open\nfilter 13: 0 450\n");
        assert_eq!(
            last(&[(OPENS, ""), shuts]),
            "  filter, straight from each to the next and held outside them: open at bar 11, 450 Hz at the end"
        );
        // no filter, and one that never shuts
        for never in ["", "filter 1: 0 open\n"] {
            let silent = ("comp2 8-12 = 7", "comp2 8-11 = 7");
            assert_eq!(
                last(&[silent, (OPENS, never), (DIPS, "")]),
                "  bar 12: nobody [outro, fading out]"
            );
        }
        // a part plays on through fewer than `REST_BARS` empty bars, and rests in as many
        let rests = |returns: RangeInclusive<usize>| {
            let bass = "bass 3: 0:6 F#1 | 10:4 D2\n";
            let written: String = returns.map(|bar| format!("bass {bar} = 3\n")).collect();
            let form = form(&[(
                &format!("{bass}bass 4-10 = 3\n"),
                &(bass.to_owned() + &written),
            )]);
            form.iter()
                .any(|line| line == "  bars 4-6: pad, comp, drums, lead")
        };
        assert!(!rests(7..=10));
        assert!(rests(8..=10));
    }

    #[test]
    fn a_sheet_prints_each_bar_on_its_sixteenths() {
        let lines = sheet(&song(&[]), 3..=4);
        let grid = lines.iter().skip_while(|line| *line != "GRID");
        let grid: Vec<&String> = grid.skip(1).collect();
        assert_eq!(
            grid,
            [
                "A bar's chords stand beside its number, each after the sixteenth it starts on, and \
                 in the pad's row the notes it holds through each, | dividing the chords.",
                "In the rows under it a column is a sixteenth, | divides the beats. A note's name \
                 stands where it starts, with its strength from :1 (softest) to :5 (hardest); / \
                 joins notes struck together.",
                "- is a note still held, . is silence. A part with no row is silent for that bar. K \
                 kick, S snare, x hat, o open hat, s shaker, C clap, r cross-stick, each with its \
                 strength where that isn't :3.",
                "",
                "bar 3   0 F#m | 8 Dmaj7",
                "  pad    C#3/F#3/A3 | D3/F#3/A3/C#4",
                "  kick   K                  . . .     | . . .    . | . . K           . | . .    . .",
                "  snare  .                  . . .     | S . .    . | . . .           . | S .    . .",
                "  hat    x                  . x .     | x . x    . | x . x           . | x .    x .",
                "  bass   F#1:3              - - -     | - - .    . | . . D2:3        - | - -    . .",
                "  comp   F#2/C#3/A3:3/C#4:3 - - -     | - - -    - | - . D3/F#3/A3:4 - | - -    - -",
                "  lead   C#5:3              - - C#5:2 | - - E5:5 - | - - -           - | . B4:3 - -",
                "",
                "bar 4   0 E",
                "  pad    E3/G#3/B3",
                "  kick   K           . .    . | . . .    K | . . K:5  . | . . . .",
                "  snare  .           . .    . | S . .    . | . . .    . | S . . .",
                "  hat    x           x x    x | x x x    x | x x x    x | x x . x:1",
                "  open   .           . .    . | . . .    . | . . .    . | . . o .",
                "  bass   F#1:3       - -    - | - - .    . | . . D2:3 - | - - . .",
                "  comp   E3/G#3/B3:3 - -    - | - - B3:3 - | - - -    - | - - - -",
                "  lead   -           - A4:1 - | - - -    - | . . .    . | . . . .",
            ]
        );
        let marked = sheet(&song(&[("snare 3: 4 12", "snare 3: 4+ 12 15--")]), 3..=3);
        let snare = marked.iter().find(|line| line.starts_with("  snare"));
        let struck = snare.expect("it plays").split_whitespace();
        let struck: Vec<&str> = struck.filter(|cell| cell.contains('S')).collect();
        assert_eq!(struck, ["S:4", "S", "S:1"]);
        let struck = (sheet(&song(&[]), 5..=6).into_iter()).filter(|line| {
            ["  shaker", "  clap", "  stick"]
                .iter()
                .any(|row| line.starts_with(row))
        });
        assert_eq!(
            struck.collect::<Vec<_>>(),
            [
                "  shaker .                  . s . | . . s . | . . s           . | . . s .",
                "  clap   .           . . . | C . .    . | . . .    . | C . . .",
                "  stick  .           . . . | . . .    r | . . .    . | . . . .",
            ]
        );
        // a chord with no pad
        let last = sheet(&song(&[]), 12..=12);
        assert_eq!(last[last.len() - 2], "bar 12  0 F#m");
    }
}
