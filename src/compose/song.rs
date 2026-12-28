//! A written song's file, read into the strokes [`hands`](super::hands) plays:
//! a header of what the song keeps throughout, then a line for each bar of
//! each part and of the filter. A part plays what is written in a bar and
//! nothing else, where the filter carries on from one point to the next.
//!
//! ```text
//! tempo 79                       a word of the header
//! pad 3: 0 F#m C#3 F#3 A3 | 8 D  a chord: its 16th, its name, the pad's notes
//! pad 9-39 = 1                   bar 9 plays bar 1, bar 10 bar 2, and on
//! snare 9: 4 12 15--             the 16ths a drum strikes, each with how much
//!                                harder (each `+`) or softer (each `-`)
//! comp 1: 0>:9 A2 E3 | 10+ C#4   strokes: a 16th, a strum down (`>`) or up
//!                                (`<`), how hard, how many 16ths it is held,
//!                                its notes
//! filter 9: 0 open | 8 1200      the filter's corner on a 16th, in hertz or
//!                                `open`, straight in octaves to the next, and
//!                                held before the first and past the last; 0 of
//!                                the bar after the last is the song's end
//! ```
//!
//! A `//` starts a comment, to its line's end.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::iter;
use std::ops::Range;

use super::drums::Touch;
use super::form::{End, FilterPoint, Form, OPEN};
use super::{
    ANTICIPATION_S, Chair, CompStyle, DrumKind, Instrument, Kit, LEAD_LAG, OCTAVE, SIXTEENTH_BEATS,
    SIXTEENTHS_PER_BAR, Spread, Swing, harmony,
};
use crate::style::Style;

/// A song as its file has it, each stroke on the grid and none struck yet.
#[derive(Debug)]
pub struct WrittenSong {
    pub(super) style: &'static Style,
    pub(super) form: Form,
    pub(super) key: Key,
    pub(super) bpm: f32,
    pub(super) chords: Vec<WrittenChord>,
    pub(super) lead_instrument: Instrument,
    pub(super) lead: Vec<WrittenStroke>,
    /// How each of its comps is played, at its [`Chair`]'s index: the first's
    /// again for a song that names one.
    pub(super) comp_styles: [CompStyle; Chair::ALL.len()],
    pub(super) comps: [Vec<WrittenStroke>; Chair::ALL.len()],
    pub(super) bass: Vec<WrittenStroke>,
    /// What its drums strike, in order.
    pub(super) hits: Vec<WrittenHit>,
    pub(super) touch: Touch,
    pub(super) kit: Kit,
}

/// A chord: the 16ths of the song it lasts, its name, and the notes the pad
/// holds through them, lowest first, or none.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct WrittenChord {
    pub(super) steps: Range<usize>,
    pub(super) name: harmony::Chord,
    pub(super) notes: Vec<u8>,
}

/// Which way a strum crosses the strings: down them, low to high, or up, high
/// to low: "An upstrum generally produces a descending arpeggiated chord"
/// (<https://patents.google.com/patent/US7420114B1/en>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Down,
    Up,
}

/// How far a stroke may lean, as many marks as a file may give it.
pub(super) const MOST_LEAN: i8 = 2;

/// One stroke, a drum's with no notes and a chord's with the pad's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WrittenStroke {
    /// The 16th it falls on.
    pub(super) step: usize,
    /// The chord it names, where it is one.
    pub(super) name: Option<harmony::Chord>,
    /// The way it strums, or none where it doesn't.
    pub(super) way: Option<Way>,
    /// How far over or under its part's middle strength, or its drum's own
    /// level, at most [`MOST_LEAN`].
    pub(super) lean: i8,
    /// The 16ths it is held, or none where its song doesn't say.
    pub(super) held: Option<usize>,
    /// Its notes, lowest first.
    pub(super) notes: Vec<u8>,
}

/// What holds a note no later stroke cuts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hold {
    /// The 16ths its song writes.
    Written(usize),
    /// The seconds of the `dur` it is played by.
    Rings(f32),
    /// Its chord, to the 16th that one ends on.
    Chord(usize),
}

/// What ends a note.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ends<'a> {
    pub(super) hold: Hold,
    /// The later stroke that cuts it if it still sounds by then, and the pitch
    /// there that does: its own, or a bass's or a wind's next.
    pub(super) cut: Option<(&'a WrittenStroke, u8)>,
}

/// A drum's stroke, on a 16th of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WrittenHit {
    pub(super) step: usize,
    pub(super) drum: DrumKind,
    /// As a [`WrittenStroke`]'s.
    pub(super) lean: i8,
}

/// What is wrong with a song's file, which its `Display` says.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fault {
    /// The line it is on, or none where the file lacks something.
    line: Option<usize>,
    what: String,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        f.write_str(&self.what)
    }
}

impl WrittenSong {
    /// The song `text` writes, or what is wrong with it.
    ///
    /// # Errors
    ///
    /// Every line that doesn't read or is missing, or once each reads, what doesn't
    /// fit the rest, or once it all does, what may start too late. The
    /// header's other words are looked for once it names a style there is, whose
    /// instruments its `lead` and its comps are.
    pub fn read(text: &str) -> Result<Self, Vec<Fault>> {
        let mut page = Page::default();
        for (n, line) in said(text) {
            page.line(n, line);
        }
        page.song().ok_or_else(|| {
            page.faults.sort();
            page.faults.dedup();
            page.faults
        })
    }

    /// The style `text` says it is written in, if it says one there is: what
    /// [`read`](Self::read) reads it in, without reading the rest.
    pub(crate) fn style_of(text: &str) -> Option<&'static Style> {
        let (_, says) = (said(text))
            .map(|(_, line)| first_word(line))
            .find(|&(word, _)| word == STYLE)?;
        style(says).ok()
    }

    /// The style the song is written in.
    pub fn style(&self) -> &'static Style {
        self.style
    }

    /// What of the song sounds in each bar.
    pub(crate) fn form(&self) -> &Form {
        &self.form
    }

    /// `part`'s strokes: none for the pad, whose notes are in `chords`, nor for a
    /// drum, whose strikes are in `hits`.
    pub(super) fn strokes(&self, part: WrittenPart) -> &[WrittenStroke] {
        match part {
            WrittenPart::Lead => &self.lead,
            WrittenPart::Comp => &self.comps[0],
            WrittenPart::Comp2 => &self.comps[1],
            WrittenPart::Bass => &self.bass,
            WrittenPart::Pad | WrittenPart::Drum(_) => &[],
        }
    }

    pub(super) fn beat_s(&self) -> f32 {
        60.0 / self.bpm
    }

    /// The chord written over the song's 16th `step`.
    pub(super) fn chord_at(&self, step: usize) -> Option<&WrittenChord> {
        self.chords.iter().find(|chord| chord.steps.contains(&step))
    }

    /// What ends `midi`, a note of `part`'s `stroke`.
    pub(super) fn ends(&self, part: WrittenPart, stroke: &WrittenStroke, midi: u8) -> Ends<'_> {
        let rings = match part {
            WrittenPart::Lead => Some(self.style.playing.lead.dur),
            WrittenPart::Comp => self.comp_styles[0].dur,
            WrittenPart::Comp2 => self.comp_styles[1].dur,
            WrittenPart::Bass | WrittenPart::Pad | WrittenPart::Drum(_) => None,
        };
        let chord_ends = || (self.chord_at(stroke.step)).map_or(stroke.step, |c| c.steps.end);
        let hold = match (stroke.held, rings) {
            (Some(steps), _) => Hold::Written(steps),
            (None, Some(seconds)) => Hold::Rings(seconds),
            (None, None) => Hold::Chord(chord_ends()),
        };
        let strokes = self.strokes(part);
        let mut later = strokes[strokes.partition_point(|s| s.step <= stroke.step)..].iter();
        // one string, or one breath, at a time
        let one_at_a_time = part == WrittenPart::Bass
            || (part == WrittenPart::Lead && self.lead_instrument.blown());
        let cut = match hold {
            _ if one_at_a_time => {
                later.find_map(|next| next.notes.first().map(|&midi| (next, midi)))
            }
            Hold::Chord(end) => later
                .take_while(|next| next.step < end)
                .find(|next| next.notes.contains(&midi))
                .map(|next| (next, midi)),
            Hold::Written(_) | Hold::Rings(_) => None,
        };
        Ends { hold, cut }
    }

    /// The soonest its chord's end and the note that cuts it may stop `midi`, a note
    /// of `part`'s `stroke`, in seconds past that stroke's 16th, each none where it
    /// doesn't. `late_s` is how far past its own 16th each of the part's notes may
    /// start.
    fn stops_s(
        &self,
        part: WrittenPart,
        stroke: &WrittenStroke,
        midi: u8,
        late_s: impl Fn(&WrittenStroke, u8) -> Spread,
    ) -> [Option<f32>; 2] {
        let Ends { hold, cut } = self.ends(part, stroke, midi);
        // the note that cuts it is late too, and the chord's end isn't
        let next = cut.map(|(by, midi)| self.apart_s(stroke.step, by.step) + late_s(by, midi).base);
        let chord = match hold {
            Hold::Chord(end) => Some(self.apart_s(stroke.step, end)),
            Hold::Written(_) | Hold::Rings(_) => None,
        };
        [chord, next]
    }

    /// The seconds from 16th `from` of the song to `to`.
    fn apart_s(&self, from: usize, to: usize) -> f32 {
        (to - from) as f32 * self.sixteenth_s()
    }

    pub(super) fn sixteenth_s(&self) -> f32 {
        self.beat_s() * SIXTEENTH_BEATS
    }

    /// The strokes that may start too late, each its part and its 16th. A note
    /// has to start before what stops it, and any stroke before its song ends,
    /// where the next song starts, as the pad's always do; a comp's also before
    /// the bar after its own latches, which the other comp may play. How far the
    /// bass lags and the drums stray, how fast the keys roll a chord and which parts
    /// swing are the style's, so their limits move when it is fitted again.
    fn too_late(&self) -> Vec<(WrittenPart, usize)> {
        let beat_s = self.beat_s();
        let song_ends_s = |step| self.apart_s(step, self.form.bars() * SIXTEENTHS_PER_BAR);
        let mut late = Vec::new();
        // in seconds past its 16th: when it starts at the latest, what may stop it
        // does at the soonest, and what it has to start before
        let mut judge = |part, step, starts_s: f32, stops_s: [Option<f32>; 2], before_s| {
            if starts_s >= stops_s.into_iter().flatten().fold(before_s, f32::min) {
                late.push((part, step));
            }
        };

        let drum_style = &self.style.playing.drums;
        let drum_late_s = |kind, step| drum_style.late_s(&self.touch, kind, step, beat_s);
        for &WrittenHit { step, drum, .. } in &self.hits {
            let starts_s = drum_late_s(drum, step).hi();
            judge(
                WrittenPart::Drum(drum),
                step,
                starts_s,
                [None; 2],
                song_ends_s(step),
            );
        }

        let swing = self.comp_swing();
        let lead_late_s =
            |stroke: &WrittenStroke, _| Spread::only(swing.late_s(stroke.step, beat_s)) + LEAD_LAG;
        for stroke in &self.lead {
            for &midi in &stroke.notes {
                let stops_s = self.stops_s(WrittenPart::Lead, stroke, midi, lead_late_s);
                let starts_s = lead_late_s(stroke, midi).hi();
                judge(
                    WrittenPart::Lead,
                    stroke.step,
                    starts_s,
                    stops_s,
                    song_ends_s(stroke.step),
                );
            }
        }

        let roll = self.style.playing.roll;
        for chair in Chair::ALL {
            let (part, comp) = (WrittenPart::comp(chair), self.comp_styles[chair as usize]);
            let late_s =
                |stroke: &WrittenStroke, midi| comp.late_s(stroke, midi, swing, roll, beat_s);
            for stroke in self.strokes(part) {
                let bar = bar_of(stroke.step);
                let mut before_s = self.apart_s(stroke.step, bar * SIXTEENTHS_PER_BAR);
                if bar < self.form.bars() {
                    before_s -= ANTICIPATION_S;
                }
                for &midi in &stroke.notes {
                    let stops_s = self.stops_s(part, stroke, midi, late_s);
                    judge(
                        part,
                        stroke.step,
                        late_s(stroke, midi).hi(),
                        stops_s,
                        before_s,
                    );
                }
            }
        }

        let kicks = self.hits.iter().filter(|hit| hit.drum == DrumKind::Kick);
        let kicks: BTreeSet<usize> = kicks.map(|kick| kick.step).collect();
        let bass = &self.style.playing.bass;
        let bass_late_s = |stroke: &WrittenStroke, _| {
            let kick = kicks.contains(&stroke.step);
            let kick_late_s = kick.then(|| drum_late_s(DrumKind::Kick, stroke.step));
            bass.late_s(stroke.step, kick_late_s, self.touch.swing, beat_s)
        };
        for stroke in &self.bass {
            for &midi in &stroke.notes {
                let stops_s = self.stops_s(WrittenPart::Bass, stroke, midi, bass_late_s);
                let starts_s = bass_late_s(stroke, midi).hi();
                judge(
                    WrittenPart::Bass,
                    stroke.step,
                    starts_s,
                    stops_s,
                    song_ends_s(stroke.step),
                );
            }
        }
        late
    }
}

/// A part the lines of a file's bars name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum WrittenPart {
    Pad,
    Lead,
    Comp,
    Comp2,
    Bass,
    Drum(DrumKind),
}

impl WrittenPart {
    /// The parts of notes, the rest being [`DrumKind::ALL`]'s.
    pub(super) const NOTES: [Self; 5] =
        [Self::Pad, Self::Lead, Self::Comp, Self::Comp2, Self::Bass];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Pad => "pad",
            Self::Lead => "lead",
            Self::Comp => "comp",
            Self::Comp2 => "comp2",
            Self::Bass => "bass",
            Self::Drum(DrumKind::Kick) => "kick",
            Self::Drum(DrumKind::Snare) => "snare",
            Self::Drum(DrumKind::Hat) => "hat",
            Self::Drum(DrumKind::OpenHat) => "open",
            Self::Drum(DrumKind::Shaker) => "shaker",
            Self::Drum(DrumKind::Clap) => "clap",
            Self::Drum(DrumKind::CrossStick) => "stick",
        }
    }

    /// The part `chair`'s comp is written in.
    pub(super) fn comp(chair: Chair) -> Self {
        match chair {
            Chair::First => Self::Comp,
            Chair::Second => Self::Comp2,
        }
    }

    /// What a bar of the part writes in `text`, in the order struck.
    fn bar(self, text: &str) -> Result<Vec<WrittenStroke>, String> {
        let mut strokes: Vec<WrittenStroke> = match self {
            Self::Drum(_) => text.split_whitespace().map(hit).collect::<Result<_, _>>()?,
            Self::Pad => written(text).map(chord).collect::<Result<_, _>>()?,
            Self::Lead | Self::Comp | Self::Comp2 | Self::Bass => {
                written(text).map(stroke).collect::<Result<_, _>>()?
            }
        };
        if strokes.is_empty() {
            return Err("nothing written".into());
        }
        strokes.sort_by_key(|stroke| stroke.step);
        let one_note = matches!(self, Self::Lead | Self::Bass);
        for together in strokes.chunk_by(|a, b| a.step == b.step) {
            let step = together[0].step;
            // a comp's hand may hold one note of a stroke longer than the rest
            if !matches!(self, Self::Comp | Self::Comp2) && together.len() > 1 {
                return Err(format!("two strokes on {step}"));
            }
            let mut notes = together.iter().flat_map(|stroke| &stroke.notes);
            let mut struck = BTreeSet::new();
            if !notes.all(|note| struck.insert(note)) {
                return Err(format!("a note twice on {step}"));
            }
            if one_note && struck.len() > 1 {
                return Err(format!("more than one note at once on {step}"));
            }
            if one_note && together[0].way.is_some() {
                return Err(no_strings(step));
            }
        }
        Ok(strokes)
    }
}

/// The header's word for the style the song is written in, by its name.
const STYLE: &str = "style";

/// The words of a header, which each file has once, but for `comp2`, which a
/// song may lack.
const WORDS: [&str; 13] = [
    STYLE,
    // `NOTE major`, or `NOTE minor`
    "key",
    // beats a minute
    "tempo",
    // `none`, or the note whose pairs swing and the percent of a pair its first
    // takes, to a tenth, `8th 57` or `16th 56.5`: the hats' and the shaker's, and that
    // of each part whose [`PartSwing`](super::PartSwing) is its song's
    "swing",
    // each an instrument of its style
    "lead",
    "comp",
    "comp2",
    // on the beats and on the off-eighths, in hundredths of the snare's gain
    "hats",
    // milliseconds behind the hats
    "kick-late",
    // in hundredths of the voices' own
    "kit",
    // bars, and whether the music lanes' level rises or falls across them
    "intro",
    "outro",
    // in the song, its intro and its outro among them
    "bars",
];

/// What the lines of a song's filter are called.
pub(super) const FILTER: &str = "filter";

/// What each bar that is written holds of one part, or of the filter, counted
/// from 1, and on which line.
type Bars<T> = BTreeMap<usize, (usize, Vec<T>)>;

/// A file's lines as read so far.
#[derive(Default)]
struct Page<'t> {
    /// What the header says of each word, and on which line.
    words: BTreeMap<&'t str, (usize, &'t str)>,
    /// What each part strikes.
    parts: BTreeMap<WrittenPart, Bars<WrittenStroke>>,
    /// The filter's points, each on its bar's 16th.
    filter: Bars<FilterPoint>,
    faults: Vec<Fault>,
}

impl<'t> Page<'t> {
    fn fault(&mut self, line: impl Into<Option<usize>>, what: impl Into<String>) {
        self.faults.push(Fault {
            line: line.into(),
            what: what.into(),
        });
    }

    fn line(&mut self, n: usize, line: &'t str) {
        let read = match line.find([':', '=']) {
            Some(mark) => {
                let (head, tail) = line.split_at(mark);
                self.bar_line(n, head, tail)
            }
            None => self.header_line(n, line),
        };
        if let Err(what) = read {
            self.fault(n, what);
        }
    }

    /// `WORD WHAT IT SAYS`.
    fn header_line(&mut self, n: usize, line: &'t str) -> Result<(), String> {
        let (word, says) = first_word(line);
        one_of("word", word, WORDS.map(|word| (word, ())))?;
        if let Some((first, _)) = self.words.get(word) {
            return Err(format!("a second `{word}`, after line {first}'s"));
        }
        self.words.insert(word, (n, says));
        Ok(())
    }

    /// `PART BAR: STROKES`, `filter BAR: POINTS`, or either's `BARS = BAR` for a
    /// copy from that bar on.
    fn bar_line(&mut self, n: usize, head: &str, tail: &str) -> Result<(), String> {
        let (name, bars) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
        let drums = DrumKind::ALL.map(WrittenPart::Drum);
        let parts = WrittenPart::NOTES.into_iter().chain(drums);
        let parts = parts.map(|part| (part.name(), Some(part)));
        match one_of("part", name, parts.chain([(FILTER, None)]))? {
            Some(part) => {
                let written = self.parts.entry(part).or_default();
                write_bars(written, n, name, bars, tail, |text| part.bar(text))
            }
            None => write_bars(&mut self.filter, n, name, bars, tail, points),
        }
    }

    /// What `read` makes of what the header says of `word`: none, and a fault,
    /// where it says nothing or `read` fails.
    fn word<T>(&mut self, word: &str, read: impl FnOnce(&str) -> Result<T, String>) -> Option<T> {
        let Some(&(line, says)) = self.words.get(word) else {
            self.fault(None, format!("no `{word}`"));
            return None;
        };
        read(says).map_err(|what| self.fault(line, what)).ok()
    }

    /// [`word`](Self::word), for one a song may lack.
    fn word_if_said<T>(
        &mut self,
        word: &str,
        read: impl FnOnce(&str) -> Result<T, String>,
    ) -> Option<T> {
        (self.words.contains_key(word)).then(|| self.word(word, read))?
    }

    /// The song the page writes, or none, and its faults.
    fn song(&mut self) -> Option<WrittenSong> {
        let style = self.word(STYLE, style)?;
        let playing = &style.playing;
        let key = self.word("key", key);
        // no number is refused for lying outside what its style plays: a style
        // fitted again would refuse a song that read before
        let bpm = self.word("tempo", |says| over_zero(says, 1.0));
        let swing = self.word("swing", swing);
        let lead = self.word("lead", |says| {
            let leads = playing.lead.instruments.iter();
            one_of("lead", says, leads.map(|&on| (on.name(), on)))
        });
        let comp = |says: &str| {
            let comps = playing.comp.iter();
            one_of("comp", says, comps.map(|&on| (on.instrument.name(), on)))
        };
        let first = self.word("comp", comp);
        let second = self.word_if_said("comp2", |says| {
            let second = comp(says)?;
            if first.is_some_and(|first| first.instrument == second.instrument) {
                return Err(format!("both comps on the {says}"));
            }
            Ok(second)
        });
        let hats = self.word("hats", |says| {
            let levels: Vec<&str> = says.split_whitespace().collect();
            let [on_beat, off_eighth] = levels[..] else {
                return Err(format!(
                    "not two levels, on the beats and on the off-eighths: {says}"
                ));
            };
            Ok([count(on_beat, HUNDREDTHS)?, count(off_eighth, HUNDREDTHS)?])
        });
        let kick_lag = self.word("kick-late", |says| count(says, MS_PER_S));
        let touch = match (hats, swing, kick_lag) {
            (Some(hats), Some(swing), Some(kick_lag)) => Some(Touch {
                hats_over_snare: hats,
                swing,
                kick_lag,
            }),
            _ => None,
        };
        let kit = self.word("kit", kit);
        let intro = self.word("intro", end);
        let outro = self.word("outro", end);
        let bars = self.word("bars", number::<usize>);
        if let (Some(End { bars: intro, .. }), Some(End { bars: outro, .. }), Some(bars)) =
            (intro, outro, bars)
            && intro + outro >= bars
        {
            self.word("bars", |_| {
                Err::<(), _>(format!(
                    "{bars} bars leave none between an intro of {intro} and an outro of {outro}"
                ))
            });
        }
        if !self.faults.is_empty() {
            return None;
        }
        let (bars, first, touch, bpm) = (bars?, first?, touch?, bpm?);
        self.misfits(first, second, bars);
        if !self.faults.is_empty() {
            return None;
        }
        let song = WrittenSong {
            style,
            form: Form::new(
                intro?,
                outro?,
                (self.filter.iter())
                    .flat_map(|(bar, (_, points))| {
                        points.iter().map(move |point| FilterPoint {
                            step: (bar - 1) * SIXTEENTHS_PER_BAR + point.step,
                            ..*point
                        })
                    })
                    .collect(),
                (1..=bars)
                    .map(|bar| {
                        if self.plays(WrittenPart::Comp2, bar) {
                            Chair::Second
                        } else {
                            Chair::First
                        }
                    })
                    .collect(),
            ),
            key: key?,
            bpm,
            chords: self.chords(),
            lead_instrument: lead?,
            lead: self.strokes(WrittenPart::Lead).collect(),
            comp_styles: [first, second.unwrap_or(first)],
            comps: [WrittenPart::Comp, WrittenPart::Comp2].map(|comp| self.strokes(comp).collect()),
            bass: self.strokes(WrittenPart::Bass).collect(),
            hits: self.hits(),
            touch,
            kit: kit?,
        };
        for (part, step) in song.too_late() {
            let (bar, on) = (bar_of(step), step % SIXTEENTHS_PER_BAR);
            let (line, _) = self.parts[&part][&bar];
            let part = part.name();
            self.fault(line, format!("the {part} on {on} may start too late"));
        }
        self.faults.is_empty().then_some(song)
    }

    /// Whether `part` has bar `bar` written.
    fn plays(&self, part: WrittenPart, bar: usize) -> bool {
        (self.parts.get(&part)).is_some_and(|bars| bars.contains_key(&bar))
    }

    /// `part`'s strokes in the song, each on its 16th of it.
    fn strokes(&self, part: WrittenPart) -> impl Iterator<Item = WrittenStroke> {
        (self.parts.get(&part).into_iter().flatten()).flat_map(|(bar, (_, strokes))| {
            let line = (bar - 1) * SIXTEENTHS_PER_BAR;
            strokes.iter().map(move |stroke| WrittenStroke {
                step: line + stroke.step,
                ..stroke.clone()
            })
        })
    }

    /// The song's chords, each until the next or its bar's end.
    fn chords(&self) -> Vec<WrittenChord> {
        let mut chords: Vec<WrittenChord> = Vec::new();
        for WrittenStroke {
            step, name, notes, ..
        } in self.strokes(WrittenPart::Pad)
        {
            if let Some(last) = chords.last_mut() {
                last.steps.end = last.steps.end.min(step);
            }
            let end = bar_of(step) * SIXTEENTHS_PER_BAR;
            let steps = step..end;
            chords.extend(name.map(|name| WrittenChord { steps, name, notes }));
        }
        chords
    }

    /// What the drums strike, in order.
    fn hits(&self) -> Vec<WrittenHit> {
        let mut hits: Vec<WrittenHit> = (DrumKind::ALL.into_iter())
            .flat_map(|drum| {
                self.strokes(WrittenPart::Drum(drum))
                    .map(move |stroke| WrittenHit {
                        step: stroke.step,
                        drum,
                        lean: stroke.lean,
                    })
            })
            .collect();
        hits.sort_by_key(|hit| hit.step);
        hits
    }

    /// Finds what of a page whose every line reads doesn't fit the rest of it.
    fn misfits(&mut self, first: CompStyle, second: Option<CompStyle>, bars: usize) {
        let chords = self.chords();
        let mut misfits: Vec<(usize, String)> = Vec::new();
        let no_bar = |bar| format!("no bar {bar} in a song of {bars}");
        for (&bar, (line, points)) in &self.filter {
            // the last may stand on the line the song ends on
            if bar > bars + 1 {
                misfits.push((*line, no_bar(bar)));
            } else if bar > bars && points.iter().any(|point| point.step > 0) {
                misfits.push((*line, format!("the song ends on 0 of bar {bar}")));
            }
        }
        let mut points = self.filter.values().flat_map(|(_, points)| points);
        if let Some((line, _)) = self.filter.values().next()
            && points.all(|point| point.corner_hz.is_none())
        {
            misfits.push((*line, "the filter never shuts".into()));
        }
        let parts = (self.parts.iter()).flat_map(|(&part, bars)| {
            (bars.iter()).map(move |(&bar, (line, strokes))| (part, bar, line, strokes))
        });
        for (part, bar, line, strokes) in parts {
            if bar > bars {
                misfits.push((*line, no_bar(bar)));
                continue;
            }
            let fits = match part {
                WrittenPart::Drum(DrumKind::OpenHat) => {
                    let closed = self.parts.get(&WrittenPart::Drum(DrumKind::Hat));
                    let closed = closed.and_then(|h| h.get(&bar));
                    let closed: Vec<usize> = (closed.into_iter())
                        .flat_map(|(_, hats)| hats.iter().map(|hat| hat.step))
                        .collect();
                    match strokes.iter().find(|open| closed.contains(&open.step)) {
                        Some(hat) => Err(format!("a hat both open and closed on {}", hat.step)),
                        None => Ok(()),
                    }
                }
                WrittenPart::Lead | WrittenPart::Comp | WrittenPart::Comp2 | WrittenPart::Bass => {
                    let from = (bar - 1) * SIXTEENTHS_PER_BAR;
                    let over = |step| chords.iter().any(|c| c.steps.contains(&(from + step)));
                    let misfit = |&WrittenStroke { step, held, .. }: &WrittenStroke| {
                        if !over(step) {
                            Some(format!("no chord under {step} of bar {bar}"))
                        } else if held.is_some_and(|held| held > bars * SIXTEENTHS_PER_BAR) {
                            Some(format!("held longer than its song on {step}"))
                        } else {
                            None
                        }
                    };
                    strokes.iter().find_map(misfit).map_or(Ok(()), Err)
                }
                WrittenPart::Pad | WrittenPart::Drum(_) => Ok(()),
            };
            let fits = fits.and_then(|()| {
                let on = match part {
                    WrittenPart::Comp => first,
                    WrittenPart::Comp2 if self.plays(WrittenPart::Comp, bar) => {
                        return Err(format!("the comp plays bar {bar} too"));
                    }
                    WrittenPart::Comp2 => second.ok_or("a comp2 with no instrument")?,
                    _ => return Ok(()),
                };
                match strokes.iter().find(|stroke| stroke.way.is_some()) {
                    Some(strum) if !on.instrument.strums() => Err(no_strings(strum.step)),
                    _ => Ok(()),
                }
            });
            misfits.extend(fits.err().map(|what| (*line, what)));
        }
        for (line, what) in misfits {
            self.fault(line, what);
        }
    }
}

/// Puts line `n`'s `BARS: WHAT` or `BARS = BAR` in `written`, the bars of what
/// `name` names, each `read` from what is written in it. `tail` is the line from
/// its mark on.
fn write_bars<T: Clone>(
    written: &mut Bars<T>,
    n: usize,
    name: &str,
    bars: &str,
    tail: &str,
    read: impl FnOnce(&str) -> Result<Vec<T>, String>,
) -> Result<(), String> {
    let write = |written: &mut Bars<T>, bar: usize, what: Vec<T>| {
        if bar == 0 {
            return Err("no bar 0".into());
        }
        if let Some((line, _)) = written.get(&bar) {
            return Err(format!("bar {bar} of the {name} is written on line {line}"));
        }
        written.insert(bar, (n, what));
        Ok(())
    };
    let bars = bars.trim();
    if let Some(text) = tail.strip_prefix(':') {
        let bar = number(bars)?;
        // a bar that doesn't read is still written, or each copy of it would be
        // a fault of its own
        let (what, read) = match read(text) {
            Ok(what) => (what, Ok(())),
            Err(fault) => (Vec::new(), Err(fault)),
        };
        write(written, bar, what)?;
        return read;
    }
    let (first, last) = match bars.split_once('-') {
        Some((first, last)) => (number(first)?, number(last)?),
        None => (number(bars)?, number(bars)?),
    };
    if last < first {
        return Err(format!("no bars from {first} to {last}"));
    }
    let from: usize = number(tail[1..].trim())?;
    for bar in first..=last {
        let source = from + (bar - first);
        let Some((_, what)) = written.get(&source) else {
            return Err(format!("bar {source} of the {name} is not written yet"));
        };
        write(written, bar, what.clone())?;
    }
    Ok(())
}

/// What is written in a bar, stroke by stroke or point by point, `|` between.
fn written(bar: &str) -> impl Iterator<Item = &str> {
    (bar.split('|')).filter(|stroke| !stroke.trim().is_empty())
}

/// The points of the filter's bar, `16TH CORNER`, in order.
fn points(text: &str) -> Result<Vec<FilterPoint>, String> {
    let point = |says: &str| {
        let (step, corner) = (says.trim().split_once(char::is_whitespace))
            .ok_or_else(|| format!("not a 16th and a corner: {}", says.trim()))?;
        let corner_hz = match corner.trim() {
            OPEN => None,
            hz => {
                let hz = over_zero(hz, 1.0);
                Some(hz.map_err(|fault| format!("not `{OPEN}`, and {fault}"))?)
            }
        };
        Ok(FilterPoint {
            step: sixteenth(step)?,
            corner_hz,
        })
    };
    let mut points = written(text)
        .map(point)
        .collect::<Result<Vec<_>, String>>()?;
    if points.is_empty() {
        return Err("nothing written".into());
    }
    points.sort_by_key(|point| point.step);
    match points.windows(2).find(|pair| pair[0].step == pair[1].step) {
        Some(pair) => Err(format!("two points on {}", pair[0].step)),
        None => Ok(points),
    }
}

/// Each line of `text` that says something, its comment cut off, and its number.
fn said(text: &str) -> impl Iterator<Item = (usize, &str)> {
    (1..)
        .zip(text.lines())
        .map(|(n, line)| {
            (
                n,
                line.split_once("//").map_or(line, |(said, _)| said).trim(),
            )
        })
        .filter(|(_, line)| !line.is_empty())
}

/// The style `says` names.
fn style(says: &str) -> Result<&'static Style, String> {
    one_of(
        STYLE,
        says,
        Style::ALL.iter().map(|&style| (style.name, style)),
    )
}

/// The one of `pool` that `name` names, a `what`.
fn one_of<T>(
    what: &str,
    name: &str,
    pool: impl IntoIterator<Item = (&'static str, T)>,
) -> Result<T, String> {
    let mut names = Vec::new();
    for (of, one) in pool {
        if of == name {
            return Ok(one);
        }
        names.push(of);
    }
    Err(format!("no such {what}: {name} ({})", names.join(", ")))
}

/// A whole number a file says, small enough that no sum or product of two
/// overflows.
fn number<T: From<u16>>(says: &str) -> Result<T, String> {
    (says.parse().map(u16::into))
        .map_err(|_| format!("not a whole number up to {}: {says}", u16::MAX))
}

/// The first word of `says`, and the rest.
fn first_word(says: &str) -> (&str, &str) {
    let (first, rest) = says.split_once(char::is_whitespace).unwrap_or((says, ""));
    (first, rest.trim_start())
}

pub(super) const HUNDREDTHS: f32 = 100.0;
pub(super) const MS_PER_S: f32 = 1000.0;

/// What `says` counts, `per` of them to the unit.
fn count(says: &str, per: f32) -> Result<f32, String> {
    Ok(number::<f32>(says)? / per)
}

/// [`count`], of a number something is divided by.
fn over_zero(says: &str, per: f32) -> Result<f32, String> {
    match count(says, per)? {
        0.0 => Err(format!("not over 0: {says}")),
        over => Ok(over),
    }
}

/// `number` to a tenth: no word of a header says one finer.
pub(super) fn to_a_tenth(number: f32) -> f32 {
    (number * 10.0).round() / 10.0
}

impl fmt::Display for Swing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let percent = |first: f32| to_a_tenth(first * HUNDREDTHS);
        match *self {
            Self::Straight => f.write_str("none"),
            Self::Eighths(first) => write!(f, "8th {}", percent(first)),
            Self::Sixteenths(first) => write!(f, "16th {}", percent(first)),
        }
    }
}

/// `none`, `8th PERCENT` or `16th PERCENT`.
fn swing(says: &str) -> Result<Swing, String> {
    let (note, percent) = first_word(says);
    let swung = match note {
        "none" if percent.is_empty() => return Ok(Swing::Straight),
        "8th" => Swing::Eighths,
        "16th" => Swing::Sixteenths,
        _ => {
            return Err(format!(
                "not `none`, `8th PERCENT` or `16th PERCENT`: {says}"
            ));
        }
    };
    let said: f32 = (percent.parse()).map_err(|_| format!("not a number: {percent}"))?;
    let first = said / HUNDREDTHS;
    // the scale starts at half the pair, which is `none`, and the whole of it
    // leaves the second note no time
    let bends = 0.5 < first && first < 1.0;
    if !bends {
        Err(format!("not over 50 and under 100: {percent}"))
    } else if to_a_tenth(said) != said {
        Err(format!("finer than a tenth: {percent}"))
    } else {
        Ok(swung(first))
    }
}

/// A 16th of a bar.
fn sixteenth(says: &str) -> Result<usize, String> {
    match number(says)? {
        step if step < SIXTEENTHS_PER_BAR => Ok(step),
        step => Err(format!("no 16th {step} in a bar")),
    }
}

/// The bar the song's 16th `step` is in, counted from 1.
pub(super) fn bar_of(step: usize) -> usize {
    step / SIXTEENTHS_PER_BAR + 1
}

/// The key a song is in, and how its notes are spelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub(super) tonic_pc: u8,
    minor: bool,
    /// Whether its notes are spelled in flats, or else in sharps.
    pub(super) flats: bool,
}

impl Key {
    /// The key on `tonic`, spelled in sharps or in flats, whichever it has fewer
    /// of, and as `tonic` is where it has as many.
    pub(super) fn on(tonic: KeyNote, minor: bool) -> Self {
        Self {
            tonic_pc: tonic.pc,
            minor,
            flats: match sharps(tonic.pc, minor).cmp(&MOST_SHARPS) {
                Ordering::Less => false,
                Ordering::Equal => tonic.flat,
                Ordering::Greater => true,
            },
        }
    }
}

impl fmt::Display for Key {
    /// As a header says it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mode = if self.minor { "minor" } else { "major" };
        write!(f, "{} {mode}", pitch_name(self.tonic_pc, self.flats))
    }
}

/// `NOTE major`, or `NOTE minor`.
fn key(says: &str) -> Result<Key, String> {
    let (tonic, minor) = match first_word(says) {
        (tonic, "major") => (tonic, false),
        (tonic, "minor") => (tonic, true),
        _ => return Err(format!("not `NOTE major` or `NOTE minor`: {says}")),
    };
    Ok(Key::on(key_note(tonic)?, minor))
}

/// The note a key is on, as it is named.
#[derive(Clone, Copy, Debug)]
pub struct KeyNote {
    pub(super) pc: u8,
    pub(super) flat: bool,
}

/// The note `name` names, of no octave.
///
/// # Errors
///
/// If it names none, or says more.
pub fn key_note(name: &str) -> Result<KeyNote, String> {
    pitch_class(name)
        .filter(|(_, rest)| rest.is_empty())
        .map(|(pc, _)| KeyNote {
            pc,
            flat: name.ends_with('b'),
        })
        .ok_or_else(|| format!("not a note's name alone, `F#` say: {name}"))
}

/// The most sharps a key is spelled with before its flats are fewer, twelve
/// less its sharps: at this many, F# major's or Gb's, it has as many flats as
/// sharps (<https://en.wikipedia.org/wiki/Key_signature>).
const MOST_SHARPS: u8 = 6;

/// The sharps the key on `pc` has where it is spelled in sharps alone, each a
/// fifth up from the key with one fewer.
fn sharps(pc: u8, minor: bool) -> u8 {
    let major = if minor { pc + harmony::MINOR_THIRD } else { pc };
    major * harmony::FIFTH % OCTAVE
}

/// A pitch class's name, in flats or in sharps.
pub(super) fn pitch_name(pc: u8, flats: bool) -> &'static str {
    const SHARPS: [&str; OCTAVE as usize] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    const FLATS: [&str; OCTAVE as usize] = [
        "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
    ];
    (if flats { FLATS } else { SHARPS })[usize::from(pc % OCTAVE)]
}

/// The name [`note`] reads `midi` by.
pub(super) fn note_name(midi: u8, flats: bool) -> String {
    let octave = i16::from(midi / OCTAVE) + LOWEST_OCTAVE;
    format!("{}{octave}", pitch_name(midi, flats))
}

pub(super) fn symbol(chord: harmony::Chord, flats: bool) -> String {
    pitch_name(chord.root_pc, flats).to_owned() + chord.quality.suffix
}

/// What a header's `kit` line says, in hundredths of the voices' own.
pub(super) const KIT: &str = "kick FALL, snare FALL BAND, hat FALL BAND";

fn kit(says: &str) -> Result<Kit, String> {
    let words: Vec<&str> = (says.split(|c: char| c.is_whitespace() || c == ','))
        .filter(|word| !word.is_empty())
        .collect();
    let [
        "kick",
        kick_fall,
        "snare",
        snare_fall,
        snare_band,
        "hat",
        hat_fall,
        hat_band,
    ] = words[..]
    else {
        return Err(format!("not `{KIT}`: {says}"));
    };
    Ok(Kit {
        kick_fall: over_zero(kick_fall, HUNDREDTHS)?,
        snare_fall: over_zero(snare_fall, HUNDREDTHS)?,
        snare_band: over_zero(snare_band, HUNDREDTHS)?,
        hat_fall: over_zero(hat_fall, HUNDREDTHS)?,
        hat_band: over_zero(hat_band, HUNDREDTHS)?,
    })
}

/// `BARS` or `BARS fade`: an intro or an outro.
fn end(says: &str) -> Result<End, String> {
    let (bars, how) = first_word(says);
    let fades = match how {
        "" => false,
        "fade" => true,
        _ => {
            return Err(format!(
                "not a number of bars, then `fade` or nothing: {says}"
            ));
        }
    };
    match number(bars)? {
        0 if fades => Err("no bars to fade over".into()),
        bars => Ok(End { bars, fades }),
    }
}

/// The pitch class of the note that starts `name`, and what follows the note.
fn pitch_class(name: &str) -> Option<(u8, &str)> {
    let (semitones, rest) = semitones_over_c(name)?;
    Some((semitones.rem_euclid(i16::from(OCTAVE)) as u8, rest))
}

/// How many semitones the note that starts `name` stands over the C its octave
/// counts from, which a Cb is under, and what follows the note.
fn semitones_over_c(name: &str) -> Option<(i16, &str)> {
    let letter = match name.chars().next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = &name[1..];
    Some(match rest.chars().next() {
        Some('#') => (letter + 1, &rest[1..]),
        Some('b') => (letter - 1, &rest[1..]),
        _ => (letter, rest),
    })
}

/// The octave MIDI's lowest C is in, its middle C the `C4`.
const LOWEST_OCTAVE: i16 = -1;

/// A note's MIDI number, middle C's `C4` 60.
fn note(name: &str) -> Result<u8, String> {
    const HIGHEST: u8 = 127;
    semitones_over_c(name)
        .and_then(|(pc, octave)| {
            let octave = i16::from(octave.parse::<i8>().ok()?);
            u8::try_from((octave - LOWEST_OCTAVE) * i16::from(OCTAVE) + pc).ok()
        })
        .filter(|&midi| midi <= HIGHEST)
        .ok_or_else(|| format!("no such note: {name}"))
}

/// Notes, lowest first.
fn notes<'t>(names: impl Iterator<Item = &'t str>) -> Result<Vec<u8>, String> {
    let mut notes = names.map(note).collect::<Result<Vec<u8>, _>>()?;
    notes.sort_unstable();
    Ok(notes)
}

/// `STEP NAME NOTES`: a chord from its 16th on, with the notes the pad holds,
/// or none where the pad is silent under it.
fn chord(text: &str) -> Result<WrittenStroke, String> {
    let mut words = text.split_whitespace();
    let step = sixteenth(words.next().unwrap_or_default())?;
    let symbol = words.next().unwrap_or_default();
    let name = pitch_class(symbol).and_then(|(pc, suffix)| harmony::Chord::named(pc, suffix));
    Ok(WrittenStroke {
        step,
        name: Some(name.ok_or_else(|| format!("no such chord: {symbol}"))?),
        notes: notes(words)?,
        ..WrittenStroke::default()
    })
}

fn not_a_stroke(says: &str) -> String {
    format!("not a stroke: {says}")
}

/// The 16th `struck` starts with, and its marks.
fn marked(struck: &str) -> Result<(usize, &str), String> {
    let digits = struck.find(|c: char| !c.is_ascii_digit());
    match struck.split_at(digits.unwrap_or(struck.len())) {
        ("", _) => Err(not_a_stroke(struck)),
        (step, marks) => Ok((sixteenth(step)?, marks)),
    }
}

/// How a file marks a stroke that leans by `lean`: a `+` for each step over the
/// middle, or a `-` for each under it.
pub(super) fn marks(lean: i8) -> impl Iterator<Item = char> {
    let mark = if lean.is_negative() { '-' } else { '+' };
    iter::repeat_n(mark, lean.unsigned_abs().into())
}

/// The lean whose [`marks`] are `says`, or none where a file has no such marks.
fn lean(says: &str) -> Option<i8> {
    (-MOST_LEAN..=MOST_LEAN).find(|&lean| marks(lean).eq(says.chars()))
}

/// `STEP[LEAN]`, a drum's.
fn hit(text: &str) -> Result<WrittenStroke, String> {
    let (step, marks) = marked(text)?;
    Ok(WrittenStroke {
        step,
        lean: lean(marks).ok_or_else(|| not_a_stroke(text))?,
        ..WrittenStroke::default()
    })
}

/// `STEP[WAY][LEAN][:HELD] NOTES`.
fn stroke(text: &str) -> Result<WrittenStroke, String> {
    let mut words = text.split_whitespace();
    let how = words.next().unwrap_or_default();
    let not_one = || not_a_stroke(how);
    let (struck, held) = match how.split_once(':') {
        Some((struck, held)) => (struck, Some(held)),
        None => (how, None),
    };
    let (step, marks) = marked(struck)?;
    let (way, leans) = match marks.split_at_checked(1) {
        Some((">", leans)) => (Some(Way::Down), leans),
        Some(("<", leans)) => (Some(Way::Up), leans),
        _ => (None, marks),
    };
    let lean = lean(leans).ok_or_else(not_one)?;
    let held = match held.map(number) {
        None => None,
        Some(Ok(held)) if held > 0 => Some(held),
        Some(_) => return Err(not_one()),
    };
    let notes = notes(words)?;
    if notes.is_empty() {
        return Err(format!("no note on {step}"));
    }
    Ok(WrittenStroke {
        step,
        name: None,
        way,
        lean,
        held,
        notes,
    })
}

fn no_strings(step: usize) -> String {
    format!("no strings to strum on {step}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::compose::Score;
    use crate::style::{ALL_SWING, HIPHOP, SLEEP, SLOW_ROLL};

    /// A song with every word and mark a file has.
    pub(crate) const SONG: &str = "\
style hiphop     // a comment, after a word of the header
key F# minor
tempo 80
swing 8th 55
lead kalimba
comp guitar
comp2 piano
hats 80 40
kick-late 5
kit kick 110, snare 90 100, hat 120 95
intro 2
outro 2 fade
bars 12

pad 1: 0 F#m C#3 F#3 A3 | 8 Dmaj7 C#4 D3 F#3 A3
pad 2: 0 E E3 G#3 B3
pad 3-11 = 1     // a loop: the copy runs over what it has just written
pad 12: 0 F#m    // the chord alone, with no pad

hat 3: 0 2 4 6 8 10 12 14
hat 4: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 15--
hat 5-10 = 3
open 4: 14
snare 3: 4 12
snare 4-10 = 3
kick 3: 0 10
kick 4: 0 7 10++
kick 5-10 = 3

lead 3: 0:3 C#5 | 3-:3 C#5 | 6++:6 E5 | 13 Cb5
lead 4: 2--:4 A4
lead 7-8 = 3

comp 1: 0>:9 F#2 C#3 A3 | 0:4 C#4 | 10<+ D3 F#3 A3
comp 2: 0 E3 G#3 B3 | 6 B3
comp 3-6 = 1
comp2 7: 0:8 C#3 F#3 A3 | 12+ A3 C#4
comp2 8-12 = 7

bass 3: 0:6 F#1 | 10:4 D2
bass 4-10 = 3

filter 1: 0 800
filter 3: 0 open
filter 4: 0 open | 4 800
filter 5: 0 800 | 4 open
shaker 5: 2 6 10 14
clap 6: 4 12
stick 6: 7
";

    /// The lines of [`SONG`]'s filter that open it across the intro, and those
    /// that shut it over a bar of the body.
    pub(crate) const OPENS: &str = "filter 1: 0 800\nfilter 3: 0 open\n";
    pub(crate) const DIPS: &str = "filter 4: 0 open | 4 800\nfilter 5: 0 800 | 4 open\n";

    /// The song `text` writes, which has no fault.
    pub(crate) fn read(text: &str) -> WrittenSong {
        match WrittenSong::read(text) {
            Ok(song) => song,
            Err(faults) => panic!("{faults:#?}"),
        }
    }

    /// [`SONG`] as `style` plays it, on its instruments and in the middle of its
    /// tempos and kits: a song that plays every part, for a test that asks no more
    /// of it, where the style's own songs may leave any out.
    pub(crate) fn song_in(style: &'static Style) -> WrittenSong {
        song_on(style, style.playing.lead.instruments[0])
    }

    /// [`song_in`]'s song with its lead on `lead`.
    pub(crate) fn song_on(style: &'static Style, lead: Instrument) -> WrittenSong {
        let playing = &style.playing;
        let lead = lead.name();
        let mut comps = playing.comp.iter().map(|comp| comp.instrument.name());
        let [first, second] = [(); 2].map(|()| comps.next().expect("two comps"));
        let mid = |spread: Spread| spread.base + spread.span / 2.0;
        let [kick, snare, band, hat, hats] =
            (playing.kit.factors()).map(|spread| (mid(spread) * HUNDREDTHS).round());
        let text = changed(&[
            ("style hiphop", &format!("style {}", style.name)),
            ("tempo 80", &format!("tempo {}", mid(playing.bpm).round())),
            ("lead kalimba", &format!("lead {lead}")),
            ("comp guitar", &format!("comp {first}")),
            ("comp2 piano", &format!("comp2 {second}")),
            (
                "kit kick 110, snare 90 100, hat 120 95",
                &format!("kit kick {kick}, snare {snare} {band}, hat {hat} {hats}"),
            ),
            // no style's every comp has strings to strum
            ("comp 1: 0>:9", "comp 1: 0:9"),
            ("10<+ D3", "10+ D3"),
        ]);
        // a test's own style reads as the one listed under its name
        WrittenSong {
            style,
            ..read(&text)
        }
    }

    /// [`song_in`]'s song struck.
    pub(crate) fn test_score(style: &'static Style) -> Score {
        song_in(style).strike(0)
    }

    /// The song [`SONG`] is with its lead, comp and bass bars those of `bars`
    /// alone.
    pub(in crate::compose) fn with_bars(bars: &str) -> WrittenSong {
        let kept = (SONG.lines()).filter(|line| {
            let part = line.split(' ').next().unwrap_or_default();
            !(["lead", "comp", "comp2", "bass"].contains(&part) && line.contains([':', '=']))
        });
        read(&(kept.chain(bars.lines()).collect::<Vec<_>>()).join("\n"))
    }

    /// [`SONG`] once each of `changes` has put one text in place of another.
    pub(in crate::compose) fn changed(changes: &[(&str, &str)]) -> String {
        (changes.iter()).fold(SONG.to_owned(), |text, (from, to)| {
            assert_eq!(text.matches(from).count(), 1, "{from:?}");
            text.replace(from, to)
        })
    }

    /// [`changed`]'s song, which has no fault.
    pub(crate) fn song(changes: &[(&str, &str)]) -> WrittenSong {
        read(&changed(changes))
    }

    /// What is wrong with [`changed`]'s song.
    fn faults(changes: &[(&str, &str)]) -> Vec<String> {
        let faults = WrittenSong::read(&changed(changes))
            .err()
            .unwrap_or_default();
        faults.iter().map(Fault::to_string).collect()
    }

    #[test]
    fn a_key_is_spelled_by_its_signature() {
        for (says, tonic_pc, flats, spelled) in [
            ("C major", 0, false, "C major"),
            ("F major", 5, true, "F major"),
            ("D minor", 2, true, "D minor"),
            ("E minor", 4, false, "E minor"),
            ("F# minor", 6, false, "F# minor"),
            ("Gb major", 6, true, "Gb major"),
            ("F# major", 6, false, "F# major"),
            ("Cb major", 11, false, "B major"),
            ("A# minor", 10, true, "Bb minor"),
        ] {
            let key = key(says).expect(says);
            assert_eq!((key.tonic_pc, key.flats), (tonic_pc, flats), "{says}");
            assert_eq!(key.to_string(), spelled);
        }
        assert_eq!(note_name(60, false), "C4");
        assert_eq!([true, false].map(|f| note_name(70, f)), ["Bb4", "A#4"]);
        for midi in 0..=127 {
            for flats in [true, false] {
                assert_eq!(note(&note_name(midi, flats)), Ok(midi));
            }
        }
        let song = read(SONG);
        let symbols: Vec<String> = (song.chords[..3].iter())
            .map(|chord| symbol(chord.name, song.key.flats))
            .collect();
        assert_eq!(symbols, ["F#m", "Dmaj7", "E"]);
    }

    #[test]
    fn a_chord_reads_back_by_the_symbol_it_was_written_with() {
        for symbols in [
            ["C#m7b5", "F#7b9"],
            ["G#dim7", "A6/9"],
            ["B9sus4", "E13"],
            ["Dmaj9", "F#m6"],
        ] {
            let [first, second] = symbols;
            let song = read(&SONG.replace(
                "pad 12: 0 F#m ",
                &format!("pad 12: 0 {first} | 8 {second} "),
            ));
            let read = song.chords[song.chords.len() - 2..].iter();
            let read: Vec<String> = read.map(|c| symbol(c.name, song.key.flats)).collect();
            assert_eq!(read, symbols);
        }
    }

    #[test]
    fn a_song_is_read_in_the_style_its_file_names() {
        let read = |says: &str| WrittenSong::read(&changed(&[("style hiphop", says)]));
        assert_eq!(read("style  hiphop").map(|song| song.style), Ok(&HIPHOP));
        // the test song's lead is one that sleep doesn't have
        let asleep = read("style sleep").expect_err("it is hiphop's");
        assert!(
            asleep[0]
                .to_string()
                .starts_with("line 5: no such lead: kalimba (")
        );
    }

    /// A lead no style has isn't checked against one the file didn't name.
    #[test]
    fn a_header_is_read_once_it_names_a_style_there_is() {
        for (says, fault) in [
            ("", "no `style`".to_owned()),
            (
                "style polka",
                format!(
                    "line 1: no such style: polka ({})",
                    Vec::from_iter(Style::ALL.iter().map(|style| style.name)).join(", ")
                ),
            ),
        ] {
            assert_eq!(
                faults(&[("style hiphop", says), ("lead kalimba", "lead tuba")]),
                [fault]
            );
        }
    }

    #[test]
    fn a_header_reads_as_written() {
        let song = read(SONG);
        assert_eq!((song.key.tonic_pc, song.bpm), (6, 80.0));
        assert_eq!(song.lead_instrument, Instrument::Kalimba);
        assert_eq!(
            song.comp_styles.map(|comp| comp.instrument),
            [Instrument::Guitar, Instrument::Piano]
        );
        assert_eq!(song.touch.hats_over_snare, [0.8, 0.4]);
        assert_eq!(
            (song.touch.swing, song.touch.kick_lag),
            (Swing::Eighths(0.55), 0.005)
        );
        assert_eq!(song.kit.factors(), [1.1, 0.9, 1.0, 1.2, 0.95]);
        assert_eq!(
            song.form().to_string(),
            "intro 2 · body 8 · outro 2 fade · filter 0:0 800, 2:0 open, 3:0 open, 3:4 800, \
             4:0 800, 4:4 open · handed 6-11"
        );
        assert_eq!(song.form().bars(), 12);
    }

    #[test]
    fn an_end_may_move_nothing_and_leave_the_body_one_bar() {
        let ends = [
            ("intro 2\n", "intro 4\n"),
            ("outro 2 fade", "outro 7"),
            (OPENS, ""),
            (DIPS, ""),
        ];
        assert_eq!(
            song(&ends).form().to_string(),
            "intro 4 · body 1 · outro 7 · handed 6-11"
        );
    }

    #[test]
    fn a_filters_points_read_as_written() {
        let points = |lines: &str| {
            let song = song(&[(OPENS, lines), (DIPS, "")]);
            let points = song.form().filter().iter();
            points.map(|p| (p.step, p.corner_hz)).collect::<Vec<_>>()
        };
        assert_eq!(points(""), []);
        // in the bar's order, whatever the file's, a copy, and the song's last line
        assert_eq!(
            points("filter 2: 8 1200 | 0 open\nfilter 9 = 2\nfilter 13: 0 450\n"),
            [
                (16, None),
                (24, Some(1200.0)),
                (128, None),
                (136, Some(1200.0)),
                (192, Some(450.0))
            ]
        );
    }

    #[test]
    fn a_bar_reads_as_written() {
        let song = read(SONG);
        let chord = |steps, (pc, suffix), notes: &[u8]| WrittenChord {
            steps,
            name: harmony::Chord::named(pc, suffix).expect("a chord's name"),
            notes: notes.to_vec(),
        };
        assert_eq!(
            song.chords[..3],
            [
                chord(0..8, (6, "m"), &[49, 54, 57]),
                chord(8..16, (2, "maj7"), &[50, 54, 57, 61]),
                chord(16..32, (4, ""), &[52, 56, 59]),
            ]
        );
        let stroke = |step, way, lean, held, notes: &[u8]| WrittenStroke {
            step,
            name: None,
            way,
            lean,
            held,
            notes: notes.to_vec(),
        };
        assert_eq!(
            song.lead[..5],
            [
                stroke(32, None, 0, Some(3), &[73]),
                stroke(35, None, -1, Some(3), &[73]),
                stroke(38, None, 2, Some(6), &[76]),
                stroke(45, None, 0, None, &[71]),
                stroke(50, None, -2, Some(4), &[69]),
            ]
        );
        assert_eq!(
            song.comps[0][..3],
            [
                stroke(0, Some(Way::Down), 0, Some(9), &[42, 49, 57]),
                stroke(0, None, 0, Some(4), &[61]),
                stroke(10, Some(Way::Up), 1, None, &[50, 54, 57]),
            ]
        );
        assert_eq!(song.bass[0], stroke(32, None, 0, Some(6), &[30]));
        let struck = |kind, bar: usize| -> Vec<usize> {
            (song.hits.iter())
                .filter(|hit| hit.drum == kind && hit.step / SIXTEENTHS_PER_BAR == bar)
                .map(|hit| hit.step % SIXTEENTHS_PER_BAR)
                .collect()
        };
        assert_eq!(struck(DrumKind::Kick, 3), [0, 7, 10]);
        assert_eq!(struck(DrumKind::Snare, 3), [4, 12]);
        assert_eq!(struck(DrumKind::OpenHat, 3), [14]);
        assert_eq!(struck(DrumKind::Shaker, 4), [2, 6, 10, 14]);
        assert_eq!(struck(DrumKind::Clap, 5), [4, 12]);
        assert_eq!(struck(DrumKind::CrossStick, 5), [7]);
        assert_eq!(struck(DrumKind::Hat, 3).len(), 15);
        assert!((song.hits.iter()).all(|hit| (32..160).contains(&hit.step)));
    }

    /// A written length holds whatever a part does, and only the next note of a
    /// bass or a wind, which sound one at a time, cuts it short.
    #[test]
    fn a_note_ends_as_its_part_has_it() {
        let mut song = with_bars(
            "lead 3: 0 C5 | 2:3 D5 | 4:2 C5 | 8 C5\n\
             comp 1: 0 E3 A3 | 0:9 C#4 | 4 A3 | 6:1 E3 | 8 A3 C#4\n\
             comp2 2: 0:20 E3 | 4 E3\n\
             bass 3: 0 F#1 | 3:9 F#1 | 8 D2\nbass 4: 2 E1\n",
        );
        // a note's 16th and pitch
        type At = (usize, u8);
        let ends = |song: &WrittenSong, part: WrittenPart| -> Vec<(At, Hold, Option<At>)> {
            let of = |stroke: &WrittenStroke, midi| {
                let Ends { hold, cut } = song.ends(part, stroke, midi);
                let at = |stroke: &WrittenStroke, midi| (stroke.step, midi);
                (at(stroke, midi), hold, cut.map(|(by, midi)| at(by, midi)))
            };
            (song.strokes(part).iter())
                .flat_map(|stroke| stroke.notes.iter().map(move |&midi| of(stroke, midi)))
                .collect()
        };
        let rings = Hold::Rings(song.style.playing.lead.dur);
        assert_eq!(
            ends(&song, WrittenPart::Lead),
            [
                ((32, 72), rings, None),
                ((34, 74), Hold::Written(3), None),
                ((36, 72), Hold::Written(2), None),
                ((40, 72), rings, None),
            ]
        );
        // the guitar's next A3 cuts its first, and the one after is another chord's
        assert_eq!(
            ends(&song, WrittenPart::Comp),
            [
                ((0, 52), Hold::Chord(8), Some((6, 52))),
                ((0, 57), Hold::Chord(8), Some((4, 57))),
                ((0, 61), Hold::Written(9), None),
                ((4, 57), Hold::Chord(8), None),
                ((6, 52), Hold::Written(1), None),
                ((8, 57), Hold::Chord(16), None),
                ((8, 61), Hold::Chord(16), None),
            ]
        );
        assert_eq!(
            ends(&song, WrittenPart::Comp2),
            [
                ((16, 52), Hold::Written(20), None),
                ((20, 52), Hold::Chord(32), None),
            ]
        );
        assert_eq!(
            ends(&song, WrittenPart::Bass),
            [
                ((32, 30), Hold::Chord(40), Some((35, 30))),
                ((35, 30), Hold::Written(9), Some((40, 38))),
                ((40, 38), Hold::Chord(48), Some((50, 28))),
                ((50, 28), Hold::Chord(64), None),
            ]
        );
        song.lead_instrument = Instrument::Saxophone;
        assert_eq!(
            ends(&song, WrittenPart::Lead),
            [
                ((32, 72), rings, Some((34, 74))),
                ((34, 74), Hold::Written(3), Some((36, 72))),
                ((36, 72), Hold::Written(2), Some((40, 72))),
                ((40, 72), rings, None),
            ]
        );
        // an electric piano's `dur` holds its notes
        let ep = read(&SONG.replace("comp2 piano", "comp2 ep"));
        let stroke = (ep.comps[1].iter()).find(|stroke| stroke.held.is_none());
        let stroke = stroke.expect("a stroke with no length");
        let held = ep.comp_styles[1].dur.expect("an ep holds its notes");
        let ends = ep.ends(WrittenPart::Comp2, stroke, stroke.notes[0]);
        assert_eq!(ends.hold, Hold::Rings(held));
        assert!(ends.cut.is_none());
    }

    #[test]
    fn a_swing_reads_as_the_note_it_bends_and_where_that_falls() {
        for (says, swing) in [
            ("none", Swing::Straight),
            ("8th 56.5", Swing::Eighths(0.565)),
            ("16th 58", Swing::Sixteenths(0.58)),
        ] {
            let song = read(&SONG.replace("8th 55", says));
            assert_eq!(song.touch.swing, swing, "{says}");
        }
    }

    /// A style's spreads are fitted to its playlist again and again, so no number
    /// is refused for lying outside them.
    #[test]
    fn a_song_reads_outside_what_its_style_plays() {
        for (from, to) in [
            ("tempo 80", "tempo 40"),
            ("tempo 80", "tempo 180"),
            ("hats 80 40", "hats 130 0"),
            ("kick 110, snare 90 100", "kick 900, snare 10 900"),
            ("hat 120 95", "hat 10 10"),
        ] {
            assert_eq!(faults(&[(from, to)]), [""; 0], "{to:?}");
        }
    }

    #[test]
    fn a_header_reads_however_its_words_are_spaced() {
        let spaced = changed(&[
            ("F# minor", "F#  minor"),
            ("8th 55", "8th\t55"),
            ("2 fade", "2   fade"),
            ("kick 110", "kick\t110"),
            ("| 4 800", "|  4\t800"),
        ]);
        assert_eq!(format!("{:?}", read(&spaced)), format!("{:?}", read(SONG)));
    }

    /// A comp's note that starts once its pitch is struck again would be silent,
    /// and one that starts as the next bar latches would sound in that bar, which
    /// the other comp may play.
    #[test]
    fn a_comps_every_note_has_time_to_sound() {
        let (guitar, piano) = ("0>:9 F#2 C#3 A3 | 0:4 C#4", "0:8 C#3 F#3 A3 | 12+ A3 C#4");
        let struck_again = "0 C#3 F#3 A3 C#4 E4 A4 | 1 A4";
        // each at the fastest tempo that leaves its last note time
        for (from, to, on, latest, lines) in [
            // a roll on its bar's last 16th
            (piano, "15 A3 C#4 E4 A4", "comp2 on 15", 112, [37, 38]),
            // one whose chord ends on 8
            (piano, "7 A3 C#4 E4 A4", "comp2 on 7", 161, [37, 38]),
            // the top of a roll, whose chord ends before it is struck again: that
            // stroke has a length of its own, so its chord doesn't end it
            (
                piano,
                "6 C#3 F#3 A3 C#4 E4 A4 | 7:4 C#3 F#3 A3 C#4 E4 A4",
                "comp2 on 6",
                223,
                [37, 38],
            ),
            // a guitar's chord on its bar's last 16th, plucked at once
            (guitar, "15 F#2 C#3 F#3 A3 C#4", "comp on 15", 210, [34, 36]),
            // the lowest string, which an upstroke strikes last, struck again
            (
                guitar,
                "0< F#2 C#3 F#3 A3 C#4 | 1 F#2",
                "comp on 0",
                508,
                [34, 36],
            ),
            // the top of a roll, struck again
            (piano, struck_again, "comp2 on 0", 128, [37, 38]),
        ] {
            let at = |tempo: u32| {
                (SONG.replace("tempo 80", &format!("tempo {tempo}"))).replace(from, to)
            };
            let song = read(&at(latest));
            for seed in 0..64 {
                let score = song.strike(seed);
                for (strokes, comp) in song.comps.iter().zip(&score.comps) {
                    assert!(comp.notes.iter().all(|n| n.dur > 0.0), "{to}, seed {seed}");
                    let bars = (strokes.iter())
                        .flat_map(|s| vec![s.step / SIXTEENTHS_PER_BAR; s.notes.len()]);
                    for (note, bar) in comp.notes.iter().zip(bars) {
                        let latches = (bar + 1) as f32 * score.bar_s() - ANTICIPATION_S;
                        assert!(note.at < latches, "{to}, seed {seed}: {note:?}");
                    }
                }
            }
            let refused = WrittenSong::read(&at(latest + 1)).err();
            let faults: Vec<String> = refused.iter().flatten().map(Fault::to_string).collect();
            let fault = |line| format!("line {line}: the {on} may start too late");
            assert_eq!(faults, lines.map(fault), "{to}");
        }
        // its bottom starts long before, and a note with a length of its own,
        // written or its instrument's `dur`, isn't stopped
        for (from, to) in [
            ("| 1 A4", "| 1 C#3"),
            ("7: 0 C#3", "7: 0:1 C#3"),
            ("comp2 piano", "comp2 ep"),
        ] {
            let fast = (SONG.replace("tempo 80", "tempo 150")).replace(piano, struck_again);
            assert_eq!(fast.matches(from).count(), 1, "{from}");
            read(&fast.replace(from, to));
        }
        // nor does its chord's end stop one, inside its bar
        let fast = SONG.replace("tempo 80", "tempo 162");
        read(&fast.replace(piano, "7:2 A3 C#4 E4 A4"));
    }

    /// What would start once its song has ended would sound over the next song.
    #[test]
    fn a_songs_last_16th_starts_before_its_song_ends() {
        // the song's header and chords alone
        let bare = |line: &&str| line.starts_with("pad") || !line.contains([':', '=']);
        let bare: Vec<&str> = SONG.lines().filter(bare).collect();
        // each at the most of a word of the header that leaves it time
        for (part, last_bar, says, more, latest) in [
            ("kick", "kick 12: 15", "kick-late 5", "kick-late", 161),
            ("snare", "snare 12: 15", "tempo 80", "tempo", 2678),
            ("clap", "clap 12: 15", "tempo 80", "tempo", 2678),
            ("stick", "stick 12: 15", "tempo 80", "tempo", 2678),
            ("hat", "hat 12: 15", "swing 8th 55", "swing 16th", 98),
            ("open", "open 12: 15", "swing 8th 55", "swing 16th", 98),
            ("shaker", "shaker 12: 15", "swing 8th 55", "swing 16th", 98),
            ("lead", "lead 12: 15 F#4", "tempo 80", "tempo", 661),
            // a roll, which no bar after the last leaves less time
            (
                "comp2",
                "comp2 12: 15 A3 C#4 E4 A4",
                "tempo 80",
                "tempo",
                161,
            ),
            // a bass on its kick, whether or not it is written with its length
            (
                "bass",
                "kick 12: 15\nbass 12: 15 F#1",
                "kick-late 5",
                "kick-late",
                111,
            ),
            (
                "bass",
                "kick 12: 15\nbass 12: 15:4 F#1",
                "kick-late 5",
                "kick-late",
                111,
            ),
        ] {
            let at = |much: u32| {
                let text = [&bare[..], &[last_bar]].concat().join("\n");
                assert_eq!(text.matches(says).count(), 1, "{says}");
                text.replace(says, &format!("{more} {much}"))
            };
            let song = read(&at(latest));
            for seed in 0..64 {
                let score = song.strike(seed);
                let hits = score.drums.iter().map(|hit| hit.at);
                let comps = score.comps.iter().flat_map(|comp| &comp.notes);
                let notes = score.sparkle.iter().chain(&score.bass).chain(comps);
                let last = hits.chain(notes.map(|note| note.at)).fold(0.0, f32::max);
                assert!(last < score.secs(), "{part}, seed {seed}");
            }
            let refused = WrittenSong::read(&at(latest + 1)).err();
            let faults: Vec<String> = refused.iter().flatten().map(Fault::to_string).collect();
            let line = bare.len() + last_bar.lines().count();
            let fault = format!("line {line}: the {part} on 15 may start too late");
            assert_eq!(faults, [fault], "{last_bar}");
        }
    }

    /// A wind's next note cuts it, however long it is written, so one that starts
    /// later than that would be silent.
    #[test]
    fn a_blown_note_has_time_to_sound() {
        // each at the fastest tempo that leaves it time past the lead's swing and lag
        for (on, lead, latest) in [
            (34, "2 C5 | 3 D5", 1039.0),
            (34, "2:4 C5 | 3 D5", 1039.0),
            (36, "4 C5 | 5 D5", 1103.0),
        ] {
            let at = |bpm, lead_instrument| {
                let mut song = with_bars(&format!("lead 3: {lead}"));
                (song.bpm, song.lead_instrument) = (bpm, lead_instrument);
                song
            };
            let song = at(latest, Instrument::Saxophone);
            assert_eq!(song.too_late(), [], "{lead}");
            for seed in 0..64 {
                let lead = song.strike(seed).sparkle;
                assert!(lead.iter().all(|n| n.dur > 0.0), "seed {seed}: {lead:?}");
            }
            let late = at(latest + 1.0, Instrument::Saxophone).too_late();
            assert_eq!(late, [(WrittenPart::Lead, on)], "{lead}");
            // a struck note rings on under its next
            let struck = at(latest + 1.0, Instrument::Kalimba).too_late();
            assert_eq!(struck, [], "{lead}");
        }
    }

    /// Read by another swing than it is struck in, a part would be let through too
    /// late, or refused in time.
    #[test]
    fn a_part_that_swings_with_its_song_has_the_less_time() {
        const LAST: usize = SIXTEENTHS_PER_BAR - 1;
        for (part, bar) in [
            (WrittenPart::Lead, 12),
            (WrittenPart::Comp, 6),
            (WrittenPart::Comp2, 7),
            (WrittenPart::Bass, 7),
        ] {
            // one voice, which no hand rolls
            let mut song = with_bars(&format!("{} {bar}: {LAST} C3", part.name()));
            song.touch.swing = Swing::Eighths(0.64);
            let on = (part, (bar - 1) * SIXTEENTHS_PER_BAR + LAST);
            // the slowest tempo it is too late at
            let [own, songs] = [&SLEEP, &ALL_SWING].map(|style| {
                song.style = style;
                let mut tempos = 80_u16..;
                tempos.find(|&bpm| {
                    song.bpm = f32::from(bpm);
                    song.too_late().contains(&on)
                })
            });
            assert!(songs < own, "{on:?}: {songs:?} and {own:?}");
        }
    }

    /// Read by another roll than it is struck with, a chord would be let through too
    /// late for its last voice to sound, or refused in time.
    #[test]
    fn a_chord_rolled_slower_has_the_less_time() {
        const LAST: usize = SIXTEENTHS_PER_BAR - 1;
        let mut song = with_bars(&format!("comp2 7: {LAST} A3 C#4 E4 A4"));
        let on = (WrittenPart::Comp2, 6 * SIXTEENTHS_PER_BAR + LAST);
        // the slowest tempo it is too late at
        let [slow, own] = [&SLOW_ROLL, &HIPHOP].map(|style| {
            song.style = style;
            (80_u16..).find(|&bpm| {
                song.bpm = f32::from(bpm);
                song.too_late().contains(&on)
            })
        });
        assert!(slow < own, "{slow:?} and {own:?}");
    }

    /// A note held back past its next, or past its chord's end, would be silent.
    #[test]
    fn a_bass_note_has_time_to_sound() {
        // each the last to leave time in tempo 80's 16ths past the kick's jitter and
        // the bass's lag
        for (swing, on, bass, latest) in [
            ("none", 2, "2 F#1 | 3 F#1", 165),
            ("8th 56", 2, "2 F#1 | 3 F#1", 120),
            ("8th 70", 2, "2 F#1 | 3 F#1", 15),
            // on the beat no swing holds a kick back
            ("8th 70", 4, "4 F#1 | 5 F#1", 165),
            // to the next note two 16ths on
            ("8th 71", 2, "2 F#1 | 4 F#1", 195),
            // to the chord's end, which doesn't lag as a note does
            ("none", 7, "7 F#1", 130),
        ] {
            let late = |ms: u32| {
                SONG.replace("8th 55", swing)
                    .replace("kick-late 5", &format!("kick-late {ms}"))
                    .replace("kick 3: 0 10", &format!("kick 3: {on}"))
                    .replace("bass 3: 0:6 F#1 | 10:4 D2", &format!("bass 3: {bass}"))
            };
            let song = read(&late(latest));
            for seed in 0..64 {
                let bass = song.strike(seed).bass;
                assert!(bass.iter().all(|n| n.dur > 0.0), "{swing}, seed {seed}");
            }
            let refused = WrittenSong::read(&late(latest + 1)).err();
            let faults: Vec<String> = refused.iter().flatten().map(Fault::to_string).collect();
            // the bar as written, then its copies
            let fault = |line| format!("line {line}: the bass on {on} may start too late");
            assert_eq!(faults, [fault(40), fault(41)], "{swing}, {bass}");
        }
        // a chord's end stops no note written with its length
        let held = SONG
            .replace("kick-late 5", "kick-late 131")
            .replace("kick 3: 0 10", "kick 3: 7")
            .replace("bass 3: 0:6 F#1 | 10:4 D2", "bass 3: 7:2 F#1");
        assert!(read(&held).strike(0).bass.iter().all(|n| n.dur > 0.0));
        // with no kick, a fast song's 16th can still be shorter than the bass's lag
        let fast = (SONG.replace("tempo 80", "tempo 320"))
            .replace("bass 3: 0:6 F#1 | 10:4 D2", "bass 3: 7 F#1");
        assert!(WrittenSong::read(&fast).is_err());
        // no kick holds back a bass it doesn't share a 16th with
        let apart = (SONG.replace("kick-late 5", "kick-late 1000"))
            .replace("bass 3: 0:6 F#1 | 10:4 D2", "bass 3: 2 F#1 | 3 F#1");
        assert!(read(&apart).strike(0).bass.iter().all(|n| n.dur > 0.0));
        // the next note's own kick holds that one back as well
        let both = |swing: &str| {
            (SONG.replace("8th 55", swing))
                .replace("kick 3: 0 10", "kick 3: 2 3")
                .replace("bass 3: 0:6 F#1 | 10:4 D2", "bass 3: 2 F#1 | 3 F#1")
        };
        for seed in 0..64 {
            let bass = read(&both("8th 93")).strike(seed).bass;
            assert!(bass.iter().all(|n| n.dur > 0.0), "seed {seed}");
        }
        assert!(WrittenSong::read(&both("8th 94")).is_err());
    }

    #[test]
    fn a_copied_stretch_plays_its_source_from_the_front() {
        let song = read(SONG);
        let bar = |n: usize| -> Vec<(usize, Vec<u8>)> {
            let steps = n * SIXTEENTHS_PER_BAR..(n + 1) * SIXTEENTHS_PER_BAR;
            (song.chords.iter())
                .filter(|c| steps.contains(&c.steps.start))
                .map(|c| (c.steps.start - steps.start, c.notes.clone()))
                .collect()
        };
        for n in 2..11 {
            assert_eq!(bar(n), bar(n % 2), "bar {}", n + 1);
        }
        assert_eq!(bar(11), [(0, Vec::new())]);
    }

    #[test]
    fn one_hand_plays_either_guitar() {
        let [electric, nylon] = ["guitar", "nylon"].map(|on| {
            let song = read(&SONG.replace("comp guitar", &format!("comp {on}")));
            song.strike(0).comps
        });
        assert_eq!(nylon[0].instrument, Instrument::Nylon);
        assert_eq!(nylon[0].notes, electric[0].notes);
    }

    #[test]
    fn a_song_with_one_comp_has_its_part_alone() {
        let text: String = (SONG.lines())
            .filter(|line| !line.starts_with("comp2"))
            .flat_map(|line| [line, "\n"])
            .collect();
        let song = read(&text);
        assert_eq!(
            song.comp_styles.map(|comp| comp.instrument),
            [Instrument::Guitar; 2]
        );
        assert!(song.comps[1].is_empty());
    }

    #[test]
    fn each_fault_names_its_line() {
        for (from, to, fault) in [
            ("tempo 80\n", "", "no `tempo`"),
            ("tempo 80", "tempo 0", "line 3: not over 0: 0"),
            (
                "tempo 80",
                "tempo 79.5",
                "line 3: not a whole number up to 65535: 79.5",
            ),
            (
                "intro 2",
                "intro 65536",
                "line 11: not a whole number up to 65535: 65536",
            ),
            (
                "tempo 80",
                "temp 80",
                "no `tempo`; line 3: no such word: temp (style, key, tempo, swing, lead, comp, comp2, hats, kick-late, kit, intro, outro, bars)",
            ),
            (
                "swing 8th 55",
                "tempo 60",
                "no `swing`; line 4: a second `tempo`, after line 3's",
            ),
            (
                "key F# minor",
                "key F#",
                "line 2: not `NOTE major` or `NOTE minor`: F#",
            ),
            (
                "key F# minor",
                "key F#3 minor",
                "line 2: not a note's name alone, `F#` say: F#3",
            ),
            (
                "key F# minor",
                "key H minor",
                "line 2: not a note's name alone, `F#` say: H",
            ),
            (
                "comp2 piano",
                "comp2 guitar",
                "line 7: both comps on the guitar",
            ),
            (
                "hats 80 40",
                "hats 80",
                "line 8: not two levels, on the beats and on the off-eighths: 80",
            ),
            (
                "hat 120 95",
                "hat 120",
                "line 10: not `kick FALL, snare FALL BAND, hat FALL BAND`: kick 110, snare 90 100, hat 120",
            ),
            (
                "intro 2\n",
                "intro 2 slowly\n",
                "line 11: not a number of bars, then `fade` or nothing: 2 slowly",
            ),
            (
                "outro 2 fade",
                "outro 0 fade",
                "line 12: no bars to fade over",
            ),
            (
                "intro 2\n",
                "intro 10\n",
                "line 13: 12 bars leave none between an intro of 10 and an outro of 2",
            ),
            (
                "swing 8th 55",
                "swing 55",
                "line 4: not `none`, `8th PERCENT` or `16th PERCENT`: 55",
            ),
            (
                "swing 8th 55",
                "swing none 55",
                "line 4: not `none`, `8th PERCENT` or `16th PERCENT`: none 55",
            ),
            ("swing 8th 55", "swing 8th", "line 4: not a number: "),
            (
                "swing 8th 55",
                "swing 8th 50",
                "line 4: not over 50 and under 100: 50",
            ),
            (
                "swing 8th 55",
                "swing 8th nan",
                "line 4: not over 50 and under 100: nan",
            ),
            (
                "swing 8th 55",
                "swing 8th 64.04",
                "line 4: finer than a tenth: 64.04",
            ),
            (
                "swing 8th 55",
                "swing 16th 100",
                "line 4: not over 50 and under 100: 100",
            ),
            (
                "hats 80 40",
                "hats 80 low",
                "line 8: not a whole number up to 65535: low",
            ),
            ("kick 110", "kick 0", "line 10: not over 0: 0"),
            ("snare 90 100", "snare 0 100", "line 10: not over 0: 0"),
            ("snare 90 100", "snare 90 0", "line 10: not over 0: 0"),
            ("hat 120 95", "hat 0 95", "line 10: not over 0: 0"),
            ("hat 120 95", "hat 120 0", "line 10: not over 0: 0"),
            ("pad 12: 0 F#m ", "pad 0: 0 F#m", "line 18: no bar 0"),
            (
                "pad 12: 0 F#m ",
                "pad 12: 0 F#3",
                "line 18: no such chord: F#3",
            ),
            ("pad 12: 0 F#m ", "pad 12: ", "line 18: nothing written"),
            (
                "bass 4-10 = 3",
                "bass 3 = 3",
                "line 41: bar 3 of the bass is written on line 40",
            ),
            (
                "bass 4-10 = 3",
                "bass 4 = 5",
                "line 41: bar 5 of the bass is not written yet",
            ),
            (
                "bass 4-10 = 3",
                "bass 10-4 = 3",
                "line 41: no bars from 10 to 4",
            ),
            (
                "bass 4-10 = 3",
                "sax 4-10 = 3",
                "line 41: no such part: sax (pad, lead, comp, comp2, bass, kick, snare, hat, open, shaker, clap, stick, filter)",
            ),
            (
                "bass 4-10 = 3",
                "bass 13: 0 E1",
                "line 41: no bar 13 in a song of 12",
            ),
            (
                "kick 3: 0 10",
                "kick 3: 0 16",
                "line 26: no 16th 16 in a bar",
            ),
            ("kick 3: 0 10", "kick 3: 0 0", "line 26: two strokes on 0"),
            ("kick 3: 0 10", "kick 3: 0 0-", "line 26: two strokes on 0"),
            ("kick 3: 0 10", "kick 3: 0 -", "line 26: not a stroke: -"),
            (
                "kick 3: 0 10",
                "kick 3: 0 10>",
                "line 26: not a stroke: 10>",
            ),
            (
                "kick 3: 0 10",
                "kick 3: 0 10:4",
                "line 26: not a stroke: 10:4",
            ),
            (
                "open 4: 14",
                "open 4: 13",
                "line 23: a hat both open and closed on 13",
            ),
            ("13 Cb5", "13 Cb", "line 30: no such note: Cb"),
            ("13 Cb5", "13 Cb10", "line 30: no such note: Cb10"),
            ("13 Cb5", "13", "line 30: no note on 13"),
            (
                "2--:4 A4",
                "2--:193 A4",
                "line 31: held longer than its song on 2; line 32: held longer than its song on 2",
            ),
            (
                "13 Cb5",
                "13 C5 E5",
                "line 30: more than one note at once on 13",
            ),
            ("13 Cb5", "6 C5", "line 30: two strokes on 6"),
            ("13 Cb5", "13> C5", "line 30: no strings to strum on 13"),
            ("6++:6 E5", "6+-:6 E5", "line 30: not a stroke: 6+-:6"),
            ("6++:6 E5", "6+++:6 E5", "line 30: not a stroke: 6+++:6"),
            ("6++:6 E5", "6++:0 E5", "line 30: not a stroke: 6++:0"),
            (
                "0 E3 G#3 B3 |",
                "0 E3 E3 B3 |",
                "line 35: a note twice on 0",
            ),
            ("0:4 C#4", "0:4 A3", "line 34: a note twice on 0"),
            (
                "comp2 8-12 = 7",
                "comp2 6 = 7",
                "line 38: the comp plays bar 6 too",
            ),
            (
                "pad 12: 0 F#m ",
                "pad 12: 8 F#m ",
                "line 38: no chord under 0 of bar 12",
            ),
            (
                "filter 3: 0 open",
                "filter 3: 0",
                "line 44: not a 16th and a corner: 0",
            ),
            (
                "filter 3: 0 open",
                "filter 3: 0 shut",
                "line 44: not `open`, and not a whole number up to 65535: shut",
            ),
            (
                "filter 3: 0 open",
                "filter 3: 0 0",
                "line 44: not `open`, and not over 0: 0",
            ),
            (
                "filter 3: 0 open",
                "filter 3: 0 open | 0 800",
                "line 44: two points on 0",
            ),
            ("filter 3: 0 open", "filter 3:", "line 44: nothing written"),
            (
                "filter 3: 0 open",
                "filter 1: 0 open",
                "line 44: bar 1 of the filter is written on line 43",
            ),
            (
                "filter 3: 0 open",
                "filter 13: 1 open",
                "line 44: the song ends on 0 of bar 13",
            ),
            (
                "filter 3: 0 open",
                "filter 14: 0 open",
                "line 44: no bar 14 in a song of 12",
            ),
        ] {
            assert_eq!(faults(&[(from, to)]).join("; "), fault, "{to:?}");
        }
        assert_eq!(
            faults(&[(OPENS, "filter 1: 0 open\n"), (DIPS, "filter 4: 8 open\n")]),
            ["line 43: the filter never shuts"]
        );
        // a note may be held as long as its song
        assert_eq!(faults(&[("2--:4 A4", "2--:192 A4")]), [""; 0]);
        // then the style's instruments, which a new one joins
        for (from, to, fault) in [
            ("lead kalimba", "lead tuba", "line 5: no such lead: tuba ("),
            (
                "comp guitar",
                "comp kalimba",
                "line 6: no such comp: kalimba (",
            ),
        ] {
            let found = faults(&[(from, to)]).join("; ");
            assert!(found.starts_with(fault), "{found}");
        }
    }

    #[test]
    fn a_drums_stroke_says_how_hard() {
        let song = read(&SONG.replace("snare 3: 4 12", "snare 3: 4-- 5- 6 7+ 12++"));
        let snares = song.hits.iter().filter(|hit| hit.drum == DrumKind::Snare);
        let first: Vec<_> = snares
            .map(|hit| (hit.step - 32, hit.lean))
            .take(5)
            .collect();
        assert_eq!(first, [(4, -2), (5, -1), (6, 0), (7, 1), (12, 2)]);
    }

    #[test]
    fn a_part_that_plays_is_named() {
        assert_eq!(
            faults(&[("comp2 piano\n", "")]),
            [
                "line 36: a comp2 with no instrument",
                "line 37: a comp2 with no instrument"
            ]
        );
    }

    #[test]
    fn a_song_reads_before_its_notes_are_written() {
        let (blank, whole) = (with_bars(""), read(SONG));
        assert!(blank.lead.is_empty() && blank.bass.is_empty());
        assert_eq!(blank.comps, [vec![], vec![]]);
        assert_eq!((blank.chords, blank.hits), (whole.chords, whole.hits));
    }

    #[test]
    fn a_strum_needs_strings() {
        assert_eq!(
            faults(&[("12+ A3 C#4", "12<+ A3 C#4")]),
            [
                "line 37: no strings to strum on 12",
                "line 38: no strings to strum on 12"
            ]
        );
        assert_eq!(
            faults(&[
                ("comp guitar", "comp piano"),
                ("comp2 piano", "comp2 guitar")
            ]),
            [
                "line 34: no strings to strum on 0",
                "line 36: no strings to strum on 0"
            ]
        );
    }

    #[test]
    fn a_copys_faults_are_each_listed_once() {
        assert_eq!(
            faults(&[
                ("comp guitar", "comp piano"),
                ("comp2 piano", "comp2 guitar"),
                ("| 6 B3", "| 6< B3"),
            ]),
            [
                "line 34: no strings to strum on 0",
                "line 35: no strings to strum on 6",
                "line 36: no strings to strum on 0",
                "line 36: no strings to strum on 6"
            ]
        );
    }

    #[test]
    fn every_lines_fault_is_listed_in_the_files_order() {
        let changes = [
            ("tempo 80", "tempo fast"),
            ("bars 12\n", ""),
            ("kick 3: 0 10", "kick 3: 0 99"),
            ("lead 4: 2--:4 A4", "lead 4: 2--:4 H4"),
        ];
        assert_eq!(
            faults(&changes),
            [
                "no `bars`",
                "line 3: not a whole number up to 65535: fast",
                "line 25: no 16th 99 in a bar",
                "line 30: no such note: H4",
            ]
        );
    }
}
