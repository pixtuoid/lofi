//! A written song on the grid it is written on: the sixteenths each note sounds
//! on, which a [`sheet`](WrittenSong::sheet) prints and a listing lists, and the
//! rules its writer is held to, beyond what its file must say to be read. A rule
//! reads that grid, so no draw of the hands moves a verdict.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Range, RangeInclusive};

use super::drums::{KICK_LAG, SWUNG};
use super::form::{in_a_row, runs};
use super::hands::Hand;
use super::harmony::{MAJOR_SEVENTH, VOICING_FLOOR, muddy};
use super::song::{
    Ends, HUNDREDTHS, Hold, KIT, MOST_LEAN, MS_PER_S, WrittenChord, WrittenPart, WrittenSong,
    WrittenStroke, bar_of, marks, note_name, pitch_name, symbol, to_a_tenth,
};
use super::{
    BASS_LOW, DrumKind, OCTAVE, Playing, SIXTEENTHS_PER_BAR, STEPS_PER_BEAT, Spread, Swing,
};

/// The lowest note a comp is written on: E2, a guitar's lowest string
/// (<https://en.wikipedia.org/wiki/Guitar_tunings>).
const COMP_LOW: u8 = 40;

/// The notes a part is written between in a style whose band is `playing`, or
/// none for a drum.
pub(crate) fn register(part: WrittenPart, playing: &Playing) -> Option<RangeInclusive<u8>> {
    Some(match part {
        WrittenPart::Lead => playing.lead.lo..=playing.lead.hi,
        WrittenPart::Comp | WrittenPart::Comp2 => COMP_LOW..=playing.comp_hi,
        WrittenPart::Bass => BASS_LOW..=playing.bass.hi,
        // to the major 7th over the highest root in the octave from
        // `VOICING_FLOOR` (opinion, the song writers')
        WrittenPart::Pad => playing.pad_lo..=VOICING_FLOOR + (OCTAVE - 1) + MAJOR_SEVENTH,
        WrittenPart::Drum(_) => return None,
    })
}

/// The most notes a comp's hands strike at once (opinion, the song writers').
const MOST_AT_ONCE: usize = 6;

/// The voices the pad holds a chord with (opinion, the song writers').
const PAD_VOICES: RangeInclusive<usize> = 3..=4;

/// The sixteenths a lead note may be held into a chord it rubs on, as
/// [`Chord::rubs`](super::harmony::Chord::rubs) says (opinion, the song
/// writers').
const MOST_RUBBED: usize = 2;

/// The most sixteenths before a chord that a comp already strikes it on: one, as
/// chords "in the samba style" are (Jovino Santos Neto, "Ginga", p. 6,
/// <https://web.uvic.ca/~aschloss/course_mat/MU320/Global%20Rhtyhm%20and%20Human%20Consciousness/ARTICLES%20AND%20REFS%20FOR%20320/Brazilian_groove_ginga.pdf>),
/// and one more (opinion).
const MOST_AHEAD: usize = 2;

/// The sixteenths a blown lead note is held before a comp may answer over it
/// (opinion, the song writers').
const ANSWERED_AFTER: usize = STEPS_PER_BEAT;

/// The harder leans that move a part and not a stroke of it, once over half its
/// strokes have them (opinion).
const LOUD: RangeInclusive<i8> = 1..=MOST_LEAN;
/// The softer leans that do. Not `-`: a part a shade soft throughout is no fault,
/// where one a shade hard is (opinion).
const FAINT: RangeInclusive<i8> = -MOST_LEAN..=-MOST_LEAN;

/// The semitones past which two notes are too far apart to clash (opinion).
const WIDEST_CLASH: u8 = 2 * OCTAVE + 1;

/// How long a struck note is loud enough to clash, in seconds (opinion).
const CLASHES_FOR_S: f32 = 1.2;

/// A note as it is heard: the 16ths of the song from the one it is struck on,
/// as many as it lasts to the nearest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Heard {
    pub(super) part: WrittenPart,
    pub(super) steps: Range<usize>,
    pub(super) midi: u8,
}

impl Heard {
    fn name(&self, flats: bool) -> String {
        named(self.part, self.midi, flats)
    }

    /// The 16th of its bar it is struck on.
    fn on(&self) -> usize {
        self.steps.start % SIXTEENTHS_PER_BAR
    }
}

/// What was found in a song, each thing once, with the bars it is in.
#[derive(Default)]
struct Found(Vec<(String, BTreeSet<usize>)>);

impl Found {
    fn add(&mut self, step: usize, what: String) {
        let bar = bar_of(step);
        match self.0.iter_mut().find(|(found, _)| *found == what) {
            Some((_, bars)) => {
                bars.insert(bar);
            }
            None => self.0.push((what, BTreeSet::from([bar]))),
        }
    }

    fn lines(self) -> impl Iterator<Item = String> {
        self.0.into_iter().map(|(what, bars)| {
            let bars: Vec<usize> = bars.into_iter().collect();
            format!("{}: {what}", bars_named(&bars))
        })
    }
}

/// `bar 3`, or `bars 1, 3, 5-8`.
pub(super) fn bars_named(bars: &[usize]) -> String {
    let bar = if bars.len() == 1 { "bar" } else { "bars" };
    format!("{bar} {}", runs(bars).join(", "))
}

/// `1 bar`, or `4 bars`.
pub(super) fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// `the PART's NOTE`.
fn named(part: WrittenPart, midi: u8, flats: bool) -> String {
    format!("the {}'s {}", part.name(), note_name(midi, flats))
}

/// What a header's `kit` line calls each of its numbers, in the line's order.
fn kit_words() -> impl Iterator<Item = String> {
    KIT.split(", ").flat_map(|drum| {
        let mut words = drum.split(' ');
        let name = words.next().unwrap_or_default();
        words.map(move |number| format!("kit's {name} {number}"))
    })
}

impl WrittenSong {
    /// Bars in the song.
    pub fn bars(&self) -> usize {
        self.form.bars()
    }

    /// What breaks a rule. A song that does reads and plays all the same: only
    /// `lofi_desk` asks.
    pub fn faults(&self) -> Vec<String> {
        let mut found = Found::default();
        self.notes_misplaced(&mut found);
        self.pad_misvoiced(&mut found);
        self.lead_rubbed(&mut found);
        self.comp_over_the_lead(&mut found);
        self.next_chord_stopped(&mut found);
        (self.unlike_its_style().into_iter())
            .chain(self.unplayed())
            .chain(found.lines())
            .chain(self.marked_through())
            .collect()
    }

    /// The header's tempo, 8th swing and drums' numbers outside what its style
    /// plays, as a slipped digit is. No style gives a 16th swing a range.
    pub(super) fn unlike_its_style(&self) -> Vec<String> {
        let (playing, touch) = (&self.style.playing, &self.touch);
        let mut unlike = Vec::new();
        let mut hold = |word: &str, said: f32, spread: Spread, per: f32| {
            let said = to_a_tenth(said * per);
            let [low, high] = [spread.base, spread.hi()].map(|end| (end * per).round());
            if !(low..=high).contains(&said) {
                unlike.push(format!(
                    "{word}: {said} is not from {low} to {high}, what its style plays"
                ));
            }
        };
        hold("tempo", self.bpm, playing.bpm, 1.0);
        if let Swing::Eighths(first) = touch.swing {
            hold("swing", first, SWUNG, HUNDREDTHS);
        }
        let levels = ["hats on the beats", "hats on the off-eighths"];
        for (word, level) in levels.into_iter().zip(touch.hats_over_snare) {
            hold(word, level, playing.drums.hats_over_snare, HUNDREDTHS);
        }
        hold("kick-late", touch.kick_lag, KICK_LAG, MS_PER_S);
        let factors = self.kit.factors().into_iter().zip(playing.kit.factors());
        for (word, (factor, spread)) in kit_words().zip(factors) {
            hold(&word, factor, spread, HUNDREDTHS);
        }
        unlike
    }

    /// Whether the header names a second comp.
    pub(super) fn has_second_comp(&self) -> bool {
        let [first, second] = self.comp_styles.map(|comp| comp.instrument);
        second != first
    }

    /// The parts its comps' strokes are written in.
    fn comps_named(&self) -> &'static str {
        if self.has_second_comp() {
            "comp and comp2"
        } else {
            "comp"
        }
    }

    /// Instruments the song names and never plays.
    fn unplayed(&self) -> impl Iterator<Item = String> {
        [
            (WrittenPart::Lead, self.lead.is_empty()),
            (WrittenPart::Comp, self.comps[0].is_empty()),
            (
                WrittenPart::Comp2,
                self.has_second_comp() && self.comps[1].is_empty(),
            ),
        ]
        .into_iter()
        .filter(|&(_, unplayed)| unplayed)
        .map(|(part, _)| format!("the {} never plays", part.name()))
    }

    /// Notes out of their part's register, and a comp's too many or too low to
    /// tell apart.
    fn notes_misplaced(&self, found: &mut Found) {
        for note in self.heard() {
            if let Some(register) = register(note.part, &self.style.playing)
                && !register.contains(&note.midi)
            {
                let [low, high] =
                    [register.start(), register.end()].map(|&midi| note_name(midi, self.key.flats));
                let (name, on) = (note.name(self.key.flats), note.on());
                let what = format!("{name} on {on} is outside {low} to {high}");
                found.add(note.steps.start, what);
            }
        }
        for part in [WrittenPart::Comp, WrittenPart::Comp2] {
            let comp = self.sounded(part);
            for struck in comp.chunk_by(|a, b| a.steps.start == b.steps.start) {
                let (step, on) = (struck[0].steps.start, struck[0].on());
                if struck.len() > MOST_AT_ONCE {
                    let part = part.name();
                    let what =
                        format!("more than {MOST_AT_ONCE} notes at once in the {part} on {on}");
                    found.add(step, what);
                }
                let mut notes: Vec<u8> = struck.iter().map(|note| note.midi).collect();
                notes.sort_unstable();
                self.too_low(part, step, &notes, found);
            }
        }
    }

    /// Pairs of the `notes` that `part` strikes on `step`, lowest first, too low
    /// to tell apart.
    fn too_low(&self, part: WrittenPart, step: usize, notes: &[u8], found: &mut Found) {
        let on = step % SIXTEENTHS_PER_BAR;
        for (i, &low) in notes.iter().enumerate() {
            for &high in notes[i + 1..].iter().filter(|&&high| muddy(low, high)) {
                let low = named(part, low, self.key.flats);
                let high = note_name(high, self.key.flats);
                let what = format!("{low} with {high} on {on} is too low to be clear");
                found.add(step, what);
            }
        }
    }

    /// Chords the pad holds with too few or too many voices, without their
    /// third or suspended fourth, with a note of another or too low.
    fn pad_misvoiced(&self, found: &mut Found) {
        for chord in self.chords.iter().filter(|chord| !chord.notes.is_empty()) {
            let (step, on) = (chord.steps.start, chord.steps.start % SIXTEENTHS_PER_BAR);
            let symbol = symbol(chord.name, self.key.flats);
            let voices = chord.notes.len();
            if !PAD_VOICES.contains(&voices) {
                let (few, many) = (PAD_VOICES.start(), PAD_VOICES.end());
                let what =
                    format!("voices in the pad's {symbol} on {on}: {voices}, not {few} to {many}");
                found.add(step, what);
            }
            let needed = chord.name.third_or_fourth();
            if !chord.notes.iter().any(|midi| midi % OCTAVE == needed) {
                let needed = pitch_name(needed, self.key.flats);
                let what = format!("the pad's {symbol} on {on} is without its {needed}");
                found.add(step, what);
            }
            for &midi in (chord.notes.iter()).filter(|&&midi| !chord.name.names(midi)) {
                let voice = named(WrittenPart::Pad, midi, self.key.flats);
                let what = format!("{voice} is not in the {symbol} on {on}");
                found.add(step, what);
            }
            self.too_low(WrittenPart::Pad, step, &chord.notes, found);
        }
    }

    /// Lead notes held into a chord they rub on.
    fn lead_rubbed(&self, found: &mut Found) {
        let melody = self.melody();
        for struck in self.chords.chunk_by(|chord, next| chord.name == next.name) {
            let (chord, start) = (&struck[0], struck[0].steps.start);
            for note in &melody {
                let within = |chord: &WrittenChord| {
                    (note.steps.end.min(chord.steps.end)).saturating_sub(chord.steps.start)
                };
                let into: usize = struck.iter().map(within).sum();
                if note.steps.start < start && into > MOST_RUBBED && chord.name.rubs(note.midi) {
                    let name = note.name(self.key.flats);
                    let symbol = symbol(chord.name, self.key.flats);
                    let lasts = counted(into, "sixteenth");
                    let what = format!(
                        "{name}, held into the {symbol}, rubs on it for {lasts}, not {MOST_RUBBED} at most"
                    );
                    found.add(start, what);
                }
            }
        }
    }

    /// Comp notes struck at or over the lead note sounding, which they cover,
    /// but for one a breath has held as loud for [`ANSWERED_AFTER`].
    fn comp_over_the_lead(&self, found: &mut Found) {
        let mut melody = self.melody();
        if self.lead_instrument.blown() {
            for note in &mut melody {
                note.steps.end = note.steps.end.min(note.steps.start + ANSWERED_AFTER);
            }
        }
        for part in [WrittenPart::Comp, WrittenPart::Comp2] {
            for note in self.sounded(part) {
                let sung = melody
                    .iter()
                    .find(|sung| sung.steps.contains(&note.steps.start));
                if let Some(sung) = sung.filter(|sung| note.midi >= sung.midi) {
                    let (name, on) = (note.name(self.key.flats), note.on());
                    let sung = sung.name(self.key.flats);
                    let what = format!("{name} on {on} is struck at or over {sung}, sounding then");
                    found.add(note.steps.start, what);
                }
            }
        }
    }

    /// A comp's chords struck ahead of where they start, whose notes stop there
    /// for want of a written length.
    fn next_chord_stopped(&self, found: &mut Found) {
        let flats = self.key.flats;
        for part in [WrittenPart::Comp, WrittenPart::Comp2] {
            for struck in self.strokes(part).chunk_by(|a, b| a.step == b.step) {
                let step = struck[0].step;
                let notes =
                    || (struck.iter()).flat_map(|s| s.notes.iter().map(move |&midi| (s, midi)));
                let stops = |(stroke, midi)| match self.ends(part, stroke, midi) {
                    Ends {
                        hold: Hold::Chord(end),
                        cut: None,
                    } => Some((note_name(midi, flats), end)),
                    _ => None,
                };
                let (stopped, ends): (Vec<_>, Vec<_>) = notes().filter_map(stops).unzip();
                let says = |chord: &&WrittenChord| notes().all(|(_, midi)| chord.name.names(midi));
                // a note alone says no chord
                if notes().count() > 1
                    && let Some(&end) = ends.first()
                    && end - step <= MOST_AHEAD
                    && let Some(next) = self.chord_at(end).filter(says)
                    && self.chord_at(step).filter(says).is_none()
                {
                    let what = format!(
                        "the {}'s {} on {} won't last into the {} without a length",
                        part.name(),
                        stopped.join(" "),
                        step % SIXTEENTHS_PER_BAR,
                        symbol(next.name, flats),
                    );
                    found.add(step, what);
                }
            }
        }
    }

    /// Parts marked harder, or as softly as can be, through more than half of
    /// their strokes: both comps are one part, and both hats, which one hand plays.
    fn marked_through(&self) -> impl Iterator<Item = String> {
        let through = |part: &str, leans: &[i8], moves: RangeInclusive<i8>| {
            let marked = leans.iter().filter(|lean| moves.contains(lean)).count();
            let count = leans.len();
            (marked * 2 > count).then(|| {
                let quoted = |lean| format!("`{}`", marks(lean).collect::<String>());
                let marks = moves.map(quoted).collect::<Vec<_>>().join(" or ");
                format!(
                    "strokes of the {part} marked {marks}: {marked} of {count}, over half: \
                     mark fewer"
                )
            })
        };
        let leans_of =
            |strokes: &[WrittenStroke]| strokes.iter().map(|s| s.lean).collect::<Vec<_>>();
        let notes = [
            (WrittenPart::Lead.name(), leans_of(&self.lead)),
            (self.comps_named(), leans_of(&self.comps.concat())),
            (WrittenPart::Bass.name(), leans_of(&self.bass)),
        ];
        let mut hands = BTreeMap::<Hand, (Vec<&str>, Vec<i8>)>::new();
        for drum in DrumKind::ALL {
            let (names, _) = hands.entry(Hand::of(drum)).or_default();
            names.push(WrittenPart::Drum(drum).name());
        }
        for hit in &self.hits {
            let (_, leans) = hands.entry(Hand::of(hit.drum)).or_default();
            leans.push(hit.lean);
        }
        // not held to `FAINT`: most of a snare's strokes may be ghosts
        let drums = (hands.into_values())
            .filter_map(move |(names, leans)| through(&names.join(" and "), &leans, LOUD));
        (notes.into_iter())
            .flat_map(move |(part, leans)| {
                [LOUD, FAINT]
                    .into_iter()
                    .filter_map(move |moves| through(part, &leans, moves))
            })
            .chain(drums)
    }

    /// Notes a semitone apart, or that and whole octaves up to `WIDEST_CLASH`,
    /// that sound together: a writer means each or mends it. Left out are those
    /// the chord they sound over excuses throughout: two of its notes in one part,
    /// or a flat ninth it adds over its root.
    pub fn clashes(&self) -> Vec<String> {
        let loud = self.in_sixteenths(CLASHES_FOR_S);
        let mut notes = self.heard();
        // the pad, the bass and a wind hold their notes up
        let fades = |part| match part {
            WrittenPart::Pad | WrittenPart::Bass => false,
            WrittenPart::Lead => !self.lead_instrument.blown(),
            _ => true,
        };
        for note in &mut notes {
            if fades(note.part) {
                note.steps.end = note.steps.end.min(note.steps.start + loud);
            }
        }
        notes.sort_by_key(|note| note.steps.start);
        let mut found = Found::default();
        for (i, first) in notes.iter().enumerate() {
            let sounding = |note: &&Heard| note.steps.start < first.steps.end;
            for second in notes[i + 1..].iter().take_while(sounding) {
                let apart = first.midi.abs_diff(second.midi);
                let start = second.steps.start;
                let together = start..first.steps.end.min(second.steps.end);
                if apart % OCTAVE != 1
                    || apart > WIDEST_CLASH
                    || self.chords_excuse(first, second, &together)
                {
                    continue;
                }
                let before = match bar_of(start) - bar_of(first.steps.start) {
                    0 => String::new(),
                    1 => ", the bar before".into(),
                    bars => format!(", {bars} bars before"),
                };
                let what = format!(
                    "{} on {} clashes with {}, struck on {}{before}, for {}",
                    second.name(self.key.flats),
                    second.on(),
                    first.name(self.key.flats),
                    first.on(),
                    counted(together.len(), "sixteenth"),
                );
                found.add(start, what);
            }
        }
        found.lines().collect()
    }

    /// Whether, over every 16th two notes a semitone apart sound `together`, a
    /// chord makes them no clash: it names both and one part strikes them, at once
    /// or not, or it adds the upper to the lower, a flat ninth over its root.
    fn chords_excuse(&self, first: &Heard, second: &Heard, together: &Range<usize>) -> bool {
        let (low, high) = (first.midi.min(second.midi), first.midi.max(second.midi));
        let excuses = |chord: &WrittenChord| {
            let of_it = |midi| chord.name.names(midi);
            of_it(low) && (chord.name.adds(high) || first.part == second.part && of_it(high))
        };
        (together.clone()).all(|step| self.chord_at(step).is_some_and(excuses))
    }

    /// What a writer listens for that no rule judges: where the comp sits, where
    /// in the bar the lead's phrases enter, the chords the pad leaves out, and the
    /// longest stretch no lead, comp or bass strikes in.
    pub fn habits(&self) -> Vec<String> {
        let mut comp: Vec<u8> = (self.comps.iter().flatten())
            .flat_map(|stroke| stroke.notes.clone())
            .collect();
        comp.sort_unstable();
        let middle = comp.get(comp.len() / 2);
        let middle = middle.map(|&midi| {
            let (comps, note) = (self.comps_named(), note_name(midi, self.key.flats));
            format!("the middle note of the {comps} is {note}")
        });
        let mut padless: Vec<usize> = (self.chords.iter())
            .filter(|chord| chord.notes.is_empty())
            .map(|chord| bar_of(chord.steps.start))
            .collect();
        padless.dedup();
        let left_out = (!padless.is_empty())
            .then(|| format!("the pad leaves out chords in {}", bars_named(&padless)));
        let strokes = [&self.lead, &self.comps[0], &self.comps[1], &self.bass];
        let empty = self.bars_without(strokes.into_iter().flatten().map(|stroke| stroke.step));
        let struck = empty.into_iter().max_by_key(Vec::len).map_or(
            "the lead, a comp or the bass strikes in every bar".into(),
            |bars| {
                let bars = bars_named(&bars);
                format!("the longest stretch with no lead, comp or bass struck is {bars}")
            },
        );
        let bare = format!("in an empty room, whose drums are silent, {struck}");
        let told = [middle, self.phrases_enter(), left_out, Some(bare)];
        told.into_iter().flatten().collect()
    }

    /// The 16th of the bar the lead's phrases enter on most often, or each that
    /// ties. A phrase ends where half a bar passes with no new note.
    fn phrases_enter(&self) -> Option<String> {
        /// The fewest notes a listener knows a phrase by (opinion).
        const FEWEST: usize = 3;
        let phrases = (self.lead).chunk_by(|a, b| b.step - a.step < SIXTEENTHS_PER_BAR / 2);
        let enters: Vec<usize> = phrases
            .filter(|phrase| phrase.len() >= FEWEST)
            .map(|phrase| phrase[0].step % SIXTEENTHS_PER_BAR)
            .collect();
        let times = |step| enters.iter().filter(|&&enter| enter == step).count();
        let most = enters.iter().copied().map(times).max()?;
        let on: BTreeSet<usize> = (enters.iter().copied())
            .filter(|&step| times(step) == most)
            .collect();
        let on: Vec<String> = on.iter().map(usize::to_string).collect();
        Some(format!(
            "the lead's phrases of {FEWEST} notes or more enter most often on step {}, {most} of {}",
            on.join(" or "),
            enters.len()
        ))
    }

    /// What the song strikes, a line each, as `lofi_desk list`'s help says. A
    /// note lasts the 16ths it is heard for.
    pub fn listing(&self) -> Vec<String> {
        let at = |step: usize| format!("{} {}", bar_of(step), step % SIXTEENTHS_PER_BAR);
        let chords = self.chords.iter().map(|chord| {
            let (at, name) = (at(chord.steps.start), symbol(chord.name, self.key.flats));
            format!("chord {at} {name} {}", chord.steps.len())
        });
        let notes = self.heard().into_iter().map(|note| {
            let (part, at) = (note.part.name(), at(note.steps.start));
            format!("{part} {at} {} {}", note.midi, note.steps.len())
        });
        let hits = DrumKind::ALL.into_iter().flat_map(|drum| {
            let struck = self.hits.iter().filter(move |hit| hit.drum == drum);
            struck.map(move |hit| format!("{} {}", WrittenPart::Drum(drum).name(), at(hit.step)))
        });
        chords.chain(notes).chain(hits).collect()
    }

    /// The bars nothing of `struck` falls in, counted from 1, those in a row
    /// together.
    pub(super) fn bars_without(&self, struck: impl Iterator<Item = usize>) -> Vec<Vec<usize>> {
        let played: BTreeSet<usize> = struck.map(bar_of).collect();
        let empty: Vec<usize> = (1..=self.bars())
            .filter(|bar| !played.contains(bar))
            .collect();
        in_a_row(&empty).map(<[_]>::to_vec).collect()
    }

    /// Every note but the drums', a part after another, each part's in the
    /// order struck.
    pub(super) fn heard(&self) -> Vec<Heard> {
        (WrittenPart::NOTES.into_iter())
            .flat_map(|part| self.sounded(part))
            .collect()
    }

    /// The lead as the ear follows it: each note until the next.
    fn melody(&self) -> Vec<Heard> {
        let mut melody = self.sounded(WrittenPart::Lead);
        for i in 1..melody.len() {
            melody[i - 1].steps.end = melody[i - 1].steps.end.min(melody[i].steps.start);
        }
        melody
    }

    /// `seconds` of the song, to the nearest sixteenth.
    fn in_sixteenths(&self, seconds: f32) -> usize {
        (seconds / self.sixteenth_s()).round() as usize
    }

    /// `part`'s notes in the order struck, each stroke's lowest first.
    pub(super) fn sounded(&self, part: WrittenPart) -> Vec<Heard> {
        if part == WrittenPart::Pad {
            return self.pad();
        }
        let heard = |stroke: &WrittenStroke, midi| {
            let Ends { hold, cut } = self.ends(part, stroke, midi);
            let end = match hold {
                Hold::Written(steps) => stroke.step + steps,
                Hold::Rings(seconds) => stroke.step + self.in_sixteenths(seconds),
                Hold::Chord(end) => end,
            };
            let end = cut.map_or(end, |(by, _)| end.min(by.step));
            Heard {
                part,
                steps: stroke.step..end,
                midi,
            }
        };
        (self.strokes(part).iter())
            .flat_map(|stroke| stroke.notes.iter().map(move |&midi| heard(stroke, midi)))
            .collect()
    }

    fn pad(&self) -> Vec<Heard> {
        let voices = |chord: &WrittenChord| {
            let steps = chord.steps.clone();
            let notes = chord.notes.clone().into_iter();
            notes.map(move |midi| Heard {
                part: WrittenPart::Pad,
                steps: steps.clone(),
                midi,
            })
        };
        self.chords.iter().flat_map(voices).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::song::tests::{changed, read, song, with_bars};
    use super::super::{BassStyle, DrumStyle};
    use super::*;
    use crate::compose::Instrument;
    use crate::style::{HIPHOP, Style};

    #[test]
    fn a_note_is_heard_until_it_stops() {
        let part_of = |song: &WrittenSong, part| -> Vec<(std::ops::Range<usize>, u8)> {
            (song.sounded(part).into_iter())
                .map(|note| (note.steps, note.midi))
                .collect()
        };
        let whole = song(&[]);
        let part = |part| part_of(&whole, part);
        // a kalimba's note with no length rings for the lead's `dur`
        assert_eq!(
            part(WrittenPart::Lead)[..5],
            [
                (32..35, 73),
                (35..38, 73),
                (38..44, 76),
                (45..56, 71),
                (50..54, 69)
            ]
        );
        assert_eq!(
            part(WrittenPart::Comp)[..11],
            [
                (0..9, 42),
                (0..9, 49),
                (0..9, 57),
                (0..4, 61),
                (10..16, 50),
                (10..16, 54),
                (10..16, 57),
                // a B struck again
                (16..32, 52),
                (16..32, 56),
                (16..22, 59),
                (22..32, 59),
            ]
        );
        // a wind's next note cuts it
        let mut blown = song(&[]);
        blown.lead_instrument = Instrument::Saxophone;
        assert_eq!(
            part_of(&blown, WrittenPart::Lead)[3..5],
            [(45..50, 71), (50..54, 69)]
        );
        // a piano's stops where its length ends, or with none its chord
        assert_eq!(
            part(WrittenPart::Comp2)[..5],
            [
                (96..104, 49),
                (96..104, 54),
                (96..104, 57),
                (108..112, 57),
                (108..112, 61)
            ]
        );
        assert_eq!(part(WrittenPart::Bass)[..2], [(32..38, 30), (42..46, 38)]);
        let walks = song(&[("bass 3: 0:6 F#1 | 10:4 D2", "bass 3: 8 F#1 | 10:4 D2")]);
        assert_eq!(
            part_of(&walks, WrittenPart::Bass)[..2],
            [(40..42, 30), (42..46, 38)]
        );
        assert_eq!(
            part(WrittenPart::Pad)[..3],
            [(0..8, 49), (0..8, 54), (0..8, 57)]
        );
    }

    /// Strokes and chords that break a rule, each with the bars it is in, and
    /// some that come as near as a song may.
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
                "bars 3-10: the bass's F#2 on 10 is outside E1 to F2",
            ),
            (
                "0>:9 F#2 C#3 A3",
                "0>:9 D2 A3",
                "bars 1, 3, 5: the comp's D2 on 0 is outside E2 to A#4",
            ),
            (
                "0>:9 F#2 C#3 A3",
                "0>:9 F#2 B4",
                "bars 1, 3, 5: the comp's B4 on 0 is outside E2 to A#4",
            ),
            (
                "0>:9 F#2 C#3 A3",
                "0>:9 F#2 A2 A3",
                "bars 1, 3, 5: the comp's F#2 with A2 on 0 is too low to be clear",
            ),
            (
                "0>:9 F#2 C#3 A3",
                "0>:9 F#2 C#3 F#3 A3 F#4 A4",
                "bars 1, 3, 5: more than 6 notes at once in the comp on 0",
            ),
            ("6 B3", "6 E3 G#3 B3 D4 E4 G#4", ""),
            (
                "0:4 C#4",
                "0:4 A2",
                "bars 1, 3, 5: the comp's F#2 with A2 on 0 is too low to be clear; \
                 bars 1, 3, 5: the comp's A2 with C#3 on 0 is too low to be clear",
            ),
            (
                "0:8 C#3 F#3 A3",
                "0:8 F#2 A2 A3",
                "bars 7-12: the comp2's F#2 with A2 on 0 is too low to be clear",
            ),
            (
                "0 E E3 G#3 B3",
                "0 E E3 B3",
                "bars 2, 4, 6, 8, 10: voices in the pad's E on 0: 2, not 3 to 4; \
                 bars 2, 4, 6, 8, 10: the pad's E on 0 is without its G#",
            ),
            ("0 E E3 G#3 B3", "0 E9sus4 E3 A3 B3 D4", ""),
            (
                "0 E E3 G#3 B3",
                "0 E9sus4 E3 B3 D4",
                "bars 2, 4, 6, 8, 10: the pad's E9sus4 on 0 is without its A",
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
            (
                "0 E E3 G#3 B3",
                "0 E E3 G#3 B3 E4 G#4",
                "bars 2, 4, 6, 8, 10: voices in the pad's E on 0: 5, not 3 to 4",
            ),
            (
                "8 Dmaj7 C#4 D3 F#3 A3",
                "8 D7 C3 D3 F#3 A3",
                "bars 1, 3, 5, 7, 9, 11: the pad's C3 with D3 on 8 is too low to be clear",
            ),
        ] {
            assert_eq!(song(&[(from, to)]).faults().join("; "), faults, "{to:?}");
        }
    }

    #[test]
    fn a_song_is_held_to_its_own_styles_bounds() {
        const HATS: Spread = HIPHOP.playing.drums.hats_over_snare;
        // each bound a semitone, or a hundredth, further out than hiphop's
        static WIDER: Style = Style {
            playing: Playing {
                pad_lo: HIPHOP.playing.pad_lo - 1,
                comp_hi: HIPHOP.playing.comp_hi + 1,
                bass: BassStyle {
                    hi: HIPHOP.playing.bass.hi + 1,
                    ..HIPHOP.playing.bass
                },
                drums: DrumStyle {
                    hats_over_snare: Spread::between(HATS.base - 0.01, HATS.hi() + 0.01),
                    ..HIPHOP.playing.drums
                },
                ..HIPHOP.playing
            },
            draft: None,
            ..HIPHOP
        };
        for (pad, comp, bass, hats, faults) in [
            ("B2", "B4", "F#2", "89 23", ""),
            (
                "G#2",
                "C5",
                "G2",
                "90 22",
                "hats on the beats: 90 is not from 23 to 89, what its style plays; \
                 hats on the off-eighths: 22 is not from 23 to 89, what its style plays; \
                 bars 2, 4, 6, 8, 10: the pad's G#2 on 0 is outside B2 to A#4; \
                 bars 1, 3, 5: the comp's C5 on 0 is outside E2 to B4; \
                 bars 3-10: the bass's G2 on 10 is outside E1 to F#2",
            ),
        ] {
            let mut song = song(&[
                ("0 E E3 G#3 B3", &format!("0 E {pad} E3 G#3 B3")),
                ("0>:9 F#2 C#3 A3", &format!("0>:9 F#2 {comp}")),
                ("10:4 D2", &format!("10:4 {bass}")),
                ("hats 80 40", &format!("hats {hats}")),
            ]);
            song.style = &WIDER;
            assert_eq!(song.faults().join("; "), faults);
        }
    }

    #[test]
    fn a_number_outside_what_its_style_plays_is_a_fault() {
        for (from, to, faults) in [
            ("tempo 80", "tempo 62", ""),
            (
                "tempo 80",
                "tempo 61",
                "tempo: 61 is not from 62 to 85, what its style plays",
            ),
            ("8th 55", "none", ""),
            ("8th 55", "8th 64", ""),
            (
                "8th 55",
                "8th 64.1",
                "swing: 64.1 is not from 52 to 64, what its style plays",
            ),
            ("8th 55", "16th 66", ""),
            (
                "hats 80 40",
                "hats 89 23",
                "hats on the beats: 89 is not from 24 to 88, what its style plays; \
                 hats on the off-eighths: 23 is not from 24 to 88, what its style plays",
            ),
            (
                "kick-late 5",
                "kick-late 14",
                "kick-late: 14 is not from 0 to 13, what its style plays",
            ),
            (
                "hat 120 95",
                "hat 120 950",
                "kit's hat BAND: 950 is not from 84 to 165, what its style plays",
            ),
        ] {
            assert_eq!(song(&[(from, to)]).faults().join("; "), faults, "{to:?}");
        }
        // each of the kit's is said by its own place in the line
        let kit = song(&[(
            "kick 110, snare 90 100, hat 120 95",
            "kick 1, snare 2 3, hat 4 5",
        )]);
        let said: Vec<String> = (kit.faults().iter())
            .filter_map(|fault| Some(fault.split_once(" is not from ")?.0.to_owned()))
            .collect();
        assert_eq!(
            said,
            [
                "kit's kick FALL: 1",
                "kit's snare FALL: 2",
                "kit's snare BAND: 3",
                "kit's hat FALL: 4",
                "kit's hat BAND: 5",
            ]
        );
    }

    #[test]
    fn a_lead_note_may_rub_on_a_new_chord_for_half_a_beat() {
        // an F held into bar 4's E, whose root is under it by a semitone, in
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
        // one struck on the chord is meant
        let on = song(&[("2--:4 A4", "0:6 F5"), ("lead 7-8 = 3", "")]);
        assert_eq!(on.faults(), [""; 0]);
        // nor is a chord new where the pad strikes it again
        let again = song(&[
            ("pad 2: 0 E E3 G#3 B3", "pad 2: 0 Dmaj7 C#4 D3 F#3 A3"),
            ("13 Cb5", "13:6 D5"),
            ("2--:4 A4", "4--:4 A4"),
            ("lead 7-8 = 3", ""),
        ]);
        assert_eq!(again.faults(), [""; 0]);
        // and a rub goes on through each time it is struck
        let restruck = song(&[
            ("pad 2: 0 E", "pad 2: 0 E E3 G#3 B3 | 2 E"),
            ("13 Cb5", "13:6 F5"),
            ("2--:4 A4", "4--:4 A4"),
            ("lead 7-8 = 3", ""),
        ]);
        assert_eq!(
            restruck.faults(),
            ["bar 4: the lead's F5, held into the E, rubs on it for 3 sixteenths, not 2 at most"]
        );
        // but not through a stretch between that has no chord
        let apart = song(&[
            (
                "pad 3-11 = 1",
                "pad 3: 0 F#m C#3 F#3 A3 | 14 E E3 G#3 B3\npad 4: 8 E E3 G#3 B3\npad 5-6 = 1\npad 7-11 = 5",
            ),
            ("13 Cb5", "13:6 F5"),
            ("2--:4 A4", "9--:4 A4"),
            ("lead 7-8 = 3", ""),
            ("comp 3-6 = 1", "comp 3 = 1\ncomp 5-6 = 1"),
            ("bass 4-10 = 3", "bass 5 = 3\nbass 6-10 = 5"),
        ]);
        assert_eq!(apart.faults(), [""; 0]);
        // the next note ends it
        let cut = song(&[
            ("13 Cb5", "13:6 F5"),
            ("2--:4 A4", "2--:4 E5"),
            ("lead 7-8 = 3", ""),
        ]);
        assert_eq!(cut.faults(), [""; 0]);
    }

    /// A lead's F5 held 3 sixteenths into bar 4 rubs on the note a semitone
    /// under it, the major seventh under a root too, but not on a ninth, nor
    /// where the chord adds the F.
    #[test]
    fn a_lead_note_rubs_on_the_chord_note_a_semitone_under_it() {
        for (chord, rubs) in [
            ("E7 E3 G#3 D4", true),
            ("E9 E3 G#3 D4", true),
            ("E7b9 E3 G#3 D4", false),
            ("Dm9 D3 F3 C4", false),
            ("Fmaj7 F3 A3 E4", true),
            ("F6 F3 A3 D4", false),
        ] {
            let pad = format!("0 {chord}");
            let faults = song(&[
                ("0 E E3 G#3 B3", &pad),
                ("13 Cb5", "13:6 F5"),
                ("2--:4 A4", "4--:4 A4"),
                ("lead 7-8 = 3", ""),
            ])
            .faults();
            let found = faults.iter().any(|fault| fault.contains("rubs on it"));
            assert_eq!(found, rubs, "{chord}: {faults:#?}");
        }
    }

    #[test]
    fn a_comp_strikes_under_the_lead_note_sounding() {
        let struck = |part: &str, strikes: &str| {
            let to = format!("{part} 3: {strikes}");
            song(&[("comp 3-6 = 1", &to), ("6++:6 E5", "6++:6 A4")]).faults()
        };
        let over = |strikes: &str| struck("comp", strikes);
        let second = "bar 3: the comp2's A4 on 6 is struck at or over the lead's A4, sounding then";
        assert_eq!(struck("comp2", "6 A4"), [second]);
        // the lead: C#5 on 0 for 3, on 3 for 3, A4 on 6 for 6, B4 on 13
        assert_eq!(over("0 A3 A#4 | 12 A4"), [""; 0]);
        for (strikes, fault) in [
            (
                "3 C#5",
                "bar 3: the comp's C#5 on 3 is struck at or over the lead's C#5, sounding then",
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
    fn a_chord_struck_ahead_is_written_with_its_length() {
        // bar 3 goes from F#m to Dmaj7 on 8, and bar 4 is E
        let struck = |part: &str, strikes: &str| {
            let to = format!("{part} 3: {strikes}");
            song(&[("comp 3-6 = 1", &to)]).faults()
        };
        for (part, strikes, unheld) in [
            (
                "comp",
                "15 E3 G#3 B3",
                "comp's E3 G#3 B3 on 15 won't last into the E",
            ),
            (
                "comp2",
                "15 E3 G#3 B3",
                "comp2's E3 G#3 B3 on 15 won't last into the E",
            ),
            (
                "comp",
                "6 D3 A3",
                "comp's D3 A3 on 6 won't last into the Dmaj7",
            ),
            // the rest is struck again and held over, or held over itself
            (
                "comp",
                "14 E3 G#3 B3 | 15:3 E3 G#3",
                "comp's B3 on 14 won't last into the E",
            ),
            (
                "comp",
                "15:5 E3 G#3 | 15 B3",
                "comp's B3 on 15 won't last into the E",
            ),
        ] {
            let fault = format!("bar 3: the {unheld} without a length");
            assert_eq!(struck(part, strikes), [fault], "{strikes:?}");
        }
        // held over, struck again and held over, too early to be the next chord's, of
        // both chords, of neither, a note alone
        for strikes in [
            "15:3 E3 G#3 B3",
            "14 E3 G#3 B3 | 15:3 E3 G#3 B3",
            "13 E3 G#3 B3",
            "6 F#3 A3",
            "15 E3 A3",
            "15 E3",
        ] {
            assert_eq!(struck("comp", strikes), [""; 0], "{strikes:?}");
        }
        // the chord that ends it is the next one, however short
        let short = song(&[
            ("pad 3-11 = 1", "pad 3: 0 F#m | 15 C#m\npad 4-11 = 1"),
            ("comp 3-6 = 1", "comp 3: 14 E3 G#3"),
        ]);
        let fault = "bar 3: the comp's E3 G#3 on 14 won't last into the C#m without a length";
        assert_eq!(short.faults(), [fault]);
        // an ep's note rings on by itself
        let ep = song(&[
            ("comp guitar", "comp ep"),
            ("0>:9 F#2", "0:9 F#2"),
            ("10<+ D3", "10+ D3"),
            ("comp 3-6 = 1", "comp 3: 15 E3 G#3 B3"),
        ]);
        assert_eq!(ep.faults(), [""; 0]);
    }

    #[test]
    fn a_comp_answers_over_a_note_blown_for_a_beat() {
        let faults = |held: &str, strikes: &str| {
            let to = format!("comp 3: {strikes}");
            let mut song = song(&[("comp 3-6 = 1", &to), ("6++:6 E5", held)]);
            song.lead_instrument = Instrument::Saxophone;
            song.faults()
        };
        let fault = "bar 3: the comp's A4 on 9 is struck at or over the lead's A4, sounding then";
        assert_eq!(faults("6++:6 A4", "9 A4"), [fault]);
        assert_eq!(faults("6++:6 A4", "10 A4"), [""; 0]);
        // once let go, one isn't covered, even inside its beat
        assert_eq!(faults("6++:2 A4", "9 A4"), [""; 0]);
    }

    #[test]
    fn a_part_may_not_be_marked_loud_or_faint_through_most_of_a_song() {
        let bars = |marks: [&str; 4]| {
            let strikes = [0, 4, 8, 12].map(|step| format!("{step}{}:2 C#5", marks[step / 4]));
            let lead = format!("lead 3: {}", strikes.join(" | "));
            let lines = "lead 3: 0:3 C#5 | 3-:3 C#5 | 6++:6 E5 | 13 Cb5\n\
                         lead 4: 2--:4 A4\nlead 7-8 = 3";
            song(&[(lines, &lead)]).faults()
        };
        assert_eq!(bars(["-", "-", "-", "-"]), [""; 0]);
        assert_eq!(bars(["--", "--", "+", "++"]), [""; 0]);
        assert_eq!(
            bars(["--", "--", "--", ""]),
            ["strokes of the lead marked `--`: 3 of 4, over half: mark fewer"]
        );
        assert_eq!(
            bars(["+", "+", "++", ""]),
            ["strokes of the lead marked `+` or `++`: 3 of 4, over half: mark fewer"]
        );
        // both chairs' strokes are one comp's: 12 of 27, then 18
        let faint = [
            ("0 E3 G#3 B3 | 6 B3", "0-- E3 G#3 B3 | 6-- B3"),
            ("0:8 C#3 F#3 A3 | 12+", "0--:8 C#3 F#3 A3 | 12--"),
        ];
        assert_eq!(song(&faint[1..]).faults(), [""; 0]);
        assert_eq!(
            song(&faint).faults(),
            ["strokes of the comp and comp2 marked `--`: 18 of 27, over half: mark fewer"]
        );
        assert_eq!(
            song(&[("0:6 F#1 | 10:4 D2", "0+:6 F#1 | 10+:4 D2")]).faults(),
            ["strokes of the bass marked `+` or `++`: 16 of 16, over half: mark fewer"]
        );
        for (from, to, faults) in [
            ("snare 3: 4 12", "snare 3: 4-- 12--", ""),
            (
                "snare 3: 4 12",
                "snare 3: 4+ 12++",
                "strokes of the snare marked `+` or `++`: 16 of 16, over half: mark fewer",
            ),
            (
                "kick 4: 0 7 10++",
                "kick 4: 0+ 7+ 10++",
                "strokes of the kick marked `+` or `++`: 12 of 20, over half: mark fewer",
            ),
            // an open hat is one of the hats' strokes, so it may be the one accent
            ("open 4: 14", "open 4: 14+", ""),
            (
                "hat 4: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 15--",
                "hat 4: 0+ 1+ 2+ 3+ 4+ 5+ 6+ 7+ 8+ 9+ 10+ 11+ 12+ 13+",
                "strokes of the hat and open marked `+` or `++`: 56 of 89, over half: mark fewer",
            ),
        ] {
            assert_eq!(song(&[(from, to)]).faults().join("; "), faults, "{to}");
        }
    }

    #[test]
    fn a_clash_is_two_notes_a_semitone_apart_together() {
        // the lead's A4 over the E's G#3, the pad's and in bar 4 the comp's
        assert_eq!(
            song(&[]).clashes(),
            [
                "bars 4, 8: the lead's A4 on 2 clashes with the pad's G#3, struck on 0, \
                 for 4 sixteenths",
                "bar 4: the lead's A4 on 2 clashes with the comp's G#3, struck on 0, \
                 for 4 sixteenths",
                // the second comp's bar 7, F#m to Dmaj7, over the E
                "bars 8, 10: the comp2's A3 on 0 clashes with the pad's G#3, struck on 0, \
                 for 6 sixteenths",
                "bars 8, 10: the comp2's A3 on 12 clashes with the pad's G#3, struck on 0, \
                 for 4 sixteenths",
            ]
        );
        let one_comp = "bars 2, 4, 6: the comp's C4 on 6 clashes with the comp's B3, struck \
                        on 6, for 6 sixteenths";
        let struck = song(&[("6 B3", "6 B3 C4")]).clashes();
        assert!(struck.contains(&one_comp.to_owned()), "{struck:#?}");
        // two of the pad's are the chord's own
        let pad = song(&[("C#4 D3 F#3 A3", "C#3 F#3 A3 D4")]).clashes();
        let twice = |line: &String| line.matches("the pad's").count() == 2;
        assert!(!pad.iter().any(twice), "{pad:#?}");
        // the bass's E1 is three octaves and a semitone under
        let far = song(&[("13 Cb5", "13:3 F4"), ("10:4 D2", "10:6 E1")]).clashes();
        assert!(!far.concat().contains("the bass's"), "{far:#?}");
        // held under the bars after its own, the next bass note gone
        let held_under = song(&[
            ("10:4 D2", "10:40 E1"),
            ("bass 4-10 = 3\n", ""),
            ("0:4 C#4", "0:4 F3"),
        ]);
        let what = "bar 5: the comp's F3 on 0 clashes with the bass's E1, struck on 10, 2 bars \
                    before, for 4 sixteenths";
        let found = held_under.clashes();
        assert!(found.contains(&what.to_owned()), "{found:#?}");
        let late = |lead, tempo: &str, lasts: &str| {
            let mut song = song(&[
                ("tempo 80", tempo),
                ("2--:4 A4", "0:12 F5"),
                ("6 B3", "6 E4"),
            ]);
            song.lead_instrument = lead;
            let what = format!(
                "bar 4: the comp's E4 on 6 clashes with the lead's F5, struck on 0, for {lasts}"
            );
            song.clashes().contains(&what)
        };
        let [kalimba, sax] = [Instrument::Kalimba, Instrument::Saxophone];
        // a kalimba's note is loud for over half a 16th past the comp's strike at 85
        // to the minute, and for under half at 80
        assert!(late(kalimba, "tempo 85", "1 sixteenth"));
        assert!(!late(kalimba, "tempo 80", "1 sixteenth"));
        // a wind's note doesn't fade
        assert!(late(sax, "tempo 80", "6 sixteenths"));
        // held from bar 3 into the chord of bar 4
        let held = song(&[
            ("13 Cb5", "13:5 F5"),
            ("2--:4 A4", "4:2 E5"),
            ("lead 7-8 = 3", ""),
        ]);
        assert_eq!(
            held.clashes()[..2],
            [
                "bar 4: the pad's E3 on 0 clashes with the lead's F5, struck on 13, the bar \
                 before, for 2 sixteenths",
                "bar 4: the comp's E3 on 0 clashes with the lead's F5, struck on 13, the bar \
                 before, for 2 sixteenths",
            ]
        );
    }

    #[test]
    fn a_semitone_its_chord_excuses_is_no_clash() {
        let listed = |changes: &[(&str, &str)], pair: &str| {
            let found = song(changes).clashes();
            found.iter().any(|clash| clash.contains(pair))
        };
        let inside = "the comp's D4 on 8 clashes with the comp's C#4";
        let struck = ("10<+ D3 F#3 A3", "8 F#3 A3 C#4 D4");
        let named = ("8 Dmaj7 C#4 D3 F#3 A3", "8 D D3 F#3 A3");
        assert!(!listed(&[struck], inside));
        assert!(listed(&[struck, named], inside));
        // struck late in the Dmaj7, up to the E and held into it
        let late = "the comp's D4 on 14 clashes with the comp's C#4";
        assert!(!listed(&[("10<+ D3 F#3 A3", "14 C#4 D4")], late));
        assert!(listed(&[("10<+ D3 F#3 A3", "14:6 C#4 D4")], late));
        // or into a stretch that has no chord
        let bare = [
            ("10<+ D3 F#3 A3", "14:6 C#4 D4"),
            ("comp 2: 0 E3 G#3 B3 | 6 B3\ncomp 3-6 = 1\n", ""),
            (
                "pad 2: 0 E E3 G#3 B3\npad 3-11 = 1",
                "pad 2: 8 E E3 G#3 B3\npad 3 = 1\npad 4: 0 E E3 G#3 B3\npad 5-11 = 3",
            ),
        ];
        assert!(listed(&bare, late));
        let flat_ninth = "the comp's F4 on 6 clashes with the pad's E3";
        let struck = ("6 B3", "6 F4");
        let named = ("0 E E3 G#3 B3", "0 E7b9 E3 G#3 D4");
        assert!(listed(&[struck], flat_ninth));
        assert!(!listed(&[struck, named], flat_ninth));
        let foreign = "the pad's A3 on 0 clashes with the pad's G#3";
        assert!(listed(&[("0 E E3 G#3 B3", "0 E E3 G#3 A3")], foreign));
        // Dmaj7 names both, but two parts strike them
        let root = "the comp2's D4 on 8 clashes with the pad's C#4";
        assert!(listed(&[("12+ A3 C#4", "8 D4")], root));
    }

    #[test]
    fn a_songs_habits_are_read_off_its_strokes() {
        assert_eq!(
            song(&[]).habits(),
            [
                "the middle note of the comp and comp2 is A3",
                "the lead's phrases of 3 notes or more enter most often on step 0, 2 of 2",
                "the pad leaves out chords in bar 12",
                "in an empty room, whose drums are silent, the lead, a comp or the bass strikes in \
                 every bar",
            ]
        );
        assert_eq!(
            song(&[
                ("comp2 8-12 = 7", ""),
                ("C#4 D3 F#3 A3", ""),
                ("pad 12: 0 F#m", "pad 12: 0 F#m C#3 F#3 A3"),
            ])
            .habits(),
            [
                "the middle note of the comp and comp2 is G#3",
                "the lead's phrases of 3 notes or more enter most often on step 0, 2 of 2",
                "the pad leaves out chords in bars 1, 3, 5, 7, 9, 11",
                "in an empty room, whose drums are silent, the longest stretch with no lead, comp \
                 or bass struck is bars 11-12",
            ]
        );
        let one_comp = song(&[
            ("comp2 piano\n", ""),
            ("comp2 7:", "comp 7:"),
            ("comp2 8-12 = 7", "comp 8-12 = 7"),
        ]);
        assert_eq!(one_comp.faults(), [""; 0]);
        assert_eq!(one_comp.habits()[0], "the middle note of the comp is A3");
    }

    #[test]
    fn a_habit_says_where_in_the_bar_the_leads_phrases_enter() {
        let enters = |bars: &str| {
            let habits = with_bars(bars).habits();
            let says = habits.into_iter().find(|says| says.contains("enter"));
            says.map(|says| says.split_once("on step ").expect("a step").1.to_owned())
        };
        // half a bar with no new note parts two
        let two = "lead 3: 14 A4\nlead 4: 0 A4 | 2 A4 | 10 A4 | 12 A4 | 14 A4";
        assert_eq!(enters(two).as_deref(), Some("10 or 14, 1 of 2"));
        let one = two.replace("10 A4", "9 A4");
        assert_eq!(enters(&one).as_deref(), Some("14, 1 of 1"));
        let three = format!("{two}\nlead 6: 10 A4 | 12 A4 | 14 A4");
        assert_eq!(enters(&three).as_deref(), Some("10, 2 of 3"));
        // two notes are no phrase to know a song by
        assert_eq!(enters("lead 3: 0 A4 | 2 A4"), None);
    }

    #[test]
    fn what_a_song_strikes_is_listed_by_its_bar() {
        let listing = song(&[]).listing();
        let of = |part: &str| -> Vec<&String> {
            (listing.iter())
                .filter(|line| line.starts_with(part))
                .collect()
        };
        assert_eq!(of("pad ")[..2], ["pad 1 0 49 8", "pad 1 0 54 8"]);
        assert_eq!(of("lead ")[3..5], ["lead 3 13 71 11", "lead 4 2 69 4"]);
        assert_eq!(of("comp2 ")[0], "comp2 7 0 49 8");
        assert_eq!(of("bass ")[1], "bass 3 10 38 4");
        assert_eq!(of("chord ")[1..3], ["chord 1 8 Dmaj7 8", "chord 2 0 E 16"]);
        assert_eq!(of("kick ")[..3], ["kick 3 0", "kick 3 10", "kick 4 0"]);
        assert_eq!(of("open "), ["open 4 14"]);
    }

    #[test]
    fn an_instrument_named_plays() {
        let without = |part: &str| -> Vec<String> {
            let written = |line: &&str| line.starts_with(part) && line.contains([':', '=']);
            let text = changed(&[]);
            let text: Vec<&str> = text.lines().filter(|line| !written(line)).collect();
            read(&text.join("\n")).faults()
        };
        assert_eq!(without("lead "), ["the lead never plays"]);
        assert_eq!(without("comp2 "), ["the comp2 never plays"]);
        assert_eq!(without("comp "), ["the comp never plays"]);
    }
}
