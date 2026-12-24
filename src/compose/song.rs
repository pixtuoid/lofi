//! A written song's file, read into the strokes [`hands`](super::hands) plays:
//! a header of what the song keeps throughout, then a line for each bar of
//! each part. A bar plays what is written in it, and nothing else plays.
//!
//! ```text
//! tempo 79                       a word of the header
//! pad 3: 0 F#m C#3 F#3 A3 | 8 D  a chord: its 16th, its name, the pad's notes
//! pad 9-39 = 1                   bar 9 plays bar 1, bar 10 bar 2, and on
//! kick 9: 0 10                   the 16ths a drum strikes
//! comp 1: 0>:9 A2 E3 | 10+ C#4   strokes: a 16th, a strum down (`>`) or up
//!                                (`<`), how hard (`--` to `++`), how many
//!                                16ths it is held, its notes
//! ```
//!
//! A `//` starts a comment, to its line's end.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;
use std::str::FromStr;

use super::drums::{HAT_OVER_SNARE, KICK_LAG, STRAIGHT, SWUNG, Touch};
use super::form::Form;
use super::harmony;
use super::{Chair, CompPart, DrumKind, Edge, Instrument, Kit, OCTAVE, SIXTEENTHS_PER_BAR, Spread};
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
    /// Its comps' parts, at each [`Chair`]'s index: the first's again for a
    /// song that names one.
    pub(super) comp_parts: [CompPart; Chair::ALL.len()],
    pub(super) comps: [Vec<WrittenStroke>; Chair::ALL.len()],
    pub(super) bass: Vec<WrittenStroke>,
    /// The 16ths of the song its drums strike.
    pub(super) hits: Vec<(usize, DrumKind)>,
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

/// One stroke, a drum's with no notes and a chord's with the pad's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WrittenStroke {
    /// The 16th it falls on.
    pub(super) step: usize,
    /// The chord it names, where it is one.
    pub(super) name: Option<harmony::Chord>,
    /// The way it strums, or none where it doesn't.
    pub(super) way: Option<Way>,
    /// How far over or under its part's middle strength, from -2 to 2.
    pub(super) lean: i8,
    /// The 16ths it is held, or none where its part says.
    pub(super) held: Option<usize>,
    /// Its notes, lowest first.
    pub(super) notes: Vec<u8>,
}

/// What is wrong with a song's file, which its `Display` says.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// The song `text` writes in `style`, or what is wrong with it: every line
    /// that doesn't read, or once each does, what doesn't fit the rest.
    pub(crate) fn read(style: &'static Style, text: &str) -> Result<Self, Vec<Fault>> {
        let mut page = Page::default();
        for (i, line) in text.lines().enumerate() {
            let line = line.split_once("//").map_or(line, |(said, _)| said).trim();
            if !line.is_empty() {
                page.line(i + 1, line);
            }
        }
        page.song(style).ok_or_else(|| {
            page.faults.sort_by_key(|fault| fault.line);
            page.faults.dedup();
            page.faults
        })
    }

    /// What of the song sounds in each bar.
    pub(crate) fn form(&self) -> &Form {
        &self.form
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
    Kick,
    Snare,
    Hat,
    /// The 16ths whose hat opens.
    Open,
}

impl WrittenPart {
    const ALL: [(&'static str, Self); 9] = [
        ("pad", Self::Pad),
        ("lead", Self::Lead),
        ("comp", Self::Comp),
        ("comp2", Self::Comp2),
        ("bass", Self::Bass),
        ("kick", Self::Kick),
        ("snare", Self::Snare),
        ("hat", Self::Hat),
        ("open", Self::Open),
    ];

    pub(super) fn name(self) -> &'static str {
        Self::ALL[self as usize].0
    }

    /// What a bar of the part writes in `text`, in the order struck.
    fn bar(self, text: &str) -> Result<Vec<WrittenStroke>, String> {
        let mut strokes: Vec<WrittenStroke> = match self {
            Self::Kick | Self::Snare | Self::Hat | Self::Open => (text.split_whitespace())
                .map(|step| {
                    Ok(WrittenStroke {
                        step: sixteenth(step)?,
                        ..WrittenStroke::default()
                    })
                })
                .collect::<Result<_, String>>()?,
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

/// The words of a header, which each file has once, but for `comp2` and `dip`,
/// which a song may lack.
const WORDS: [&str; 13] = [
    // `NOTE major`, or `NOTE minor`
    "key",
    // beats a minute
    "tempo",
    // the drums', in hundredths as [`Touch`] reads it; the lead and the comps
    // swing by [`SWING_COMP`](super::SWING_COMP) whatever it says
    "swing",
    // each an instrument of its style's pool
    "lead",
    "comp",
    "comp2",
    // on the beats and off them, in hundredths of the snare's gain
    "hats",
    // milliseconds behind the hats
    "kick-late",
    // in hundredths of the voices' own
    "kit",
    // bars, and how they come in and go out, if they move the music lanes
    "intro",
    "outro",
    // the bar of the body whose music lanes low-pass
    "dip",
    // in the song, its intro and its outro among them
    "bars",
];

/// A file's lines as read so far.
#[derive(Default)]
struct Page<'t> {
    /// What the header says of each word, and on which line.
    words: BTreeMap<&'t str, (usize, &'t str)>,
    /// What each part strikes in each bar, counted from 1, and on which line.
    bars: BTreeMap<(WrittenPart, usize), (usize, Vec<WrittenStroke>)>,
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
        let (word, says) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        one_of("word", word, WORDS.map(|word| (word, ())))?;
        if let Some((first, _)) = self.words.get(word) {
            return Err(format!("a second `{word}`, after line {first}'s"));
        }
        self.words.insert(word, (n, says.trim()));
        Ok(())
    }

    /// `PART BAR: STROKES`, or `PART BARS = BAR` for a copy from that bar on.
    fn bar_line(&mut self, n: usize, head: &str, tail: &str) -> Result<(), String> {
        let (name, bars) = head.split_once(char::is_whitespace).unwrap_or((head, ""));
        let part = one_of("part", name, WrittenPart::ALL)?;
        let bars = bars.trim();
        if let Some(text) = tail.strip_prefix(':') {
            let bar = number(bars)?;
            // a bar whose strokes don't read is still written, or each copy of
            // it would be a fault of its own
            let (strokes, read) = match part.bar(text) {
                Ok(strokes) => (strokes, Ok(())),
                Err(what) => (Vec::new(), Err(what)),
            };
            self.write(n, part, bar, strokes)?;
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
            let Some((_, strokes)) = self.bars.get(&(part, source)) else {
                return Err(format!(
                    "bar {source} of the {} is not written yet",
                    part.name()
                ));
            };
            self.write(n, part, bar, strokes.clone())?;
        }
        Ok(())
    }

    fn write(
        &mut self,
        n: usize,
        part: WrittenPart,
        bar: usize,
        strokes: Vec<WrittenStroke>,
    ) -> Result<(), String> {
        if bar == 0 {
            return Err("no bar 0".into());
        }
        if let Some((line, _)) = self.bars.get(&(part, bar)) {
            let part = part.name();
            return Err(format!("bar {bar} of the {part} is written on line {line}"));
        }
        self.bars.insert((part, bar), (n, strokes));
        Ok(())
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

    /// The song the page writes in `style`, or none, and its faults.
    fn song(&mut self, style: &'static Style) -> Option<WrittenSong> {
        let writing = &style.writing;
        let key = self.word("key", key);
        // each number stays between the least and the most a style's songs draw,
        // which is as far as a test holds the drums and the bass to what is
        // written: a kick read on its own 16th, a hat under the drums' low-pass
        let bpm = self.word("tempo", |says| {
            within(says, 1.0, writing.bpm.base, writing.bpm.hi())
        });
        let swing = self.word("swing", |says| {
            within(says, HUNDREDTHS, STRAIGHT, SWUNG.hi())
        });
        let lead = self.word("lead", |says| {
            let pool = writing.lead.instruments.iter();
            one_of("lead", says, pool.map(|&(on, _)| (on.name(), on)))
        });
        let comp = |says: &str| {
            let pool = writing.comp.iter();
            one_of("comp", says, pool.map(|&(p, _)| (p.instrument.name(), p)))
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
            let [on_beat, off_beat] = levels[..] else {
                return Err(format!("not two levels, on the beat and off it: {says}"));
            };
            Ok([
                drawn(on_beat, HAT_OVER_SNARE)?,
                drawn(off_beat, HAT_OVER_SNARE)?,
            ])
        });
        let kick_lag = self.word("kick-late", |says| {
            within(says, MS_PER_S, KICK_LAG.base, KICK_LAG.hi())
        });
        let kit = self.word("kit", |says| kit(says, &writing.kit));
        let intro = self.word("intro", end);
        let outro = self.word("outro", end);
        let bars = self.word("bars", number::<usize>);
        // the body's bars but its last: a dip opens into the bar after it, and an
        // outro's filter shuts from its own first
        let mut dips = None;
        if let (Some((intro, _)), Some((outro, _)), Some(bars)) = (intro, outro, bars) {
            if intro + outro < bars {
                dips = Some(intro + 1..bars - outro);
            } else {
                self.word("bars", |_| {
                    Err::<(), _>(format!(
                        "{bars} bars leave none between an intro of {intro} and an outro of {outro}"
                    ))
                });
            }
        }
        let dip = self.word_if_said("dip", |says| {
            let bar = number(says)?;
            if dips.is_some_and(|dips| !dips.contains(&bar)) {
                return Err(format!(
                    "a dip takes a bar of the body before its last: {bar}"
                ));
            }
            Ok(bar)
        });
        if !self.faults.is_empty() {
            return None;
        }
        let (bars, first) = (bars?, first?);
        self.misfits(first, second, bars);
        if !self.faults.is_empty() {
            return None;
        }
        let snare = writing.drums.snare_gain;
        Some(WrittenSong {
            style,
            form: Form::written(
                intro?,
                outro?,
                dip.map(|bar| bar - 1),
                (1..=bars).map(|bar| {
                    if self.bars.contains_key(&(WrittenPart::Comp2, bar)) {
                        Chair::Second
                    } else {
                        Chair::First
                    }
                }),
            ),
            key: key?,
            bpm: bpm?,
            chords: self.chords(),
            lead_instrument: lead?,
            lead: self.strokes(WrittenPart::Lead).collect(),
            comp_parts: [first, second.unwrap_or(first)],
            comps: [WrittenPart::Comp, WrittenPart::Comp2].map(|comp| self.strokes(comp).collect()),
            bass: self.strokes(WrittenPart::Bass).collect(),
            hits: self.hits(),
            touch: Touch {
                hat_gains: hats?.map(|over_snare| snare * over_snare),
                swing: swing?,
                kick_lag: kick_lag?,
            },
            kit: kit?,
        })
    }

    /// `part`'s strokes in the song, each on its 16th of it.
    fn strokes(&self, part: WrittenPart) -> impl Iterator<Item = WrittenStroke> {
        (self.bars.iter())
            .filter(move |((p, _), _)| *p == part)
            .flat_map(|((_, bar), (_, strokes))| {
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
            let end = (step / SIXTEENTHS_PER_BAR + 1) * SIXTEENTHS_PER_BAR;
            let steps = step..end;
            chords.extend(name.map(|name| WrittenChord { steps, name, notes }));
        }
        chords
    }

    /// What the drums strike, in order.
    fn hits(&self) -> Vec<(usize, DrumKind)> {
        let steps = |part| self.strokes(part).map(|stroke| stroke.step);
        let open: Vec<usize> = steps(WrittenPart::Open).collect();
        let mut hits: Vec<(usize, DrumKind)> = (steps(WrittenPart::Hat))
            .map(|step| {
                let opens = open.contains(&step);
                let kind = if opens {
                    DrumKind::OpenHat
                } else {
                    DrumKind::Hat
                };
                (step, kind)
            })
            .chain(steps(WrittenPart::Kick).map(|step| (step, DrumKind::Kick)))
            .chain(steps(WrittenPart::Snare).map(|step| (step, DrumKind::Snare)))
            .collect();
        hits.sort_by_key(|&(step, _)| step);
        hits
    }

    /// Finds what of a page whose every line reads doesn't fit the rest of it.
    fn misfits(&mut self, first: CompPart, second: Option<CompPart>, bars: usize) {
        let chords = self.chords();
        let mut misfits: Vec<(usize, String)> = Vec::new();
        for (&(part, bar), (line, strokes)) in &self.bars {
            if bar > bars {
                misfits.push((*line, format!("no bar {bar} in a song of {bars}")));
                continue;
            }
            let fits = match part {
                WrittenPart::Open => {
                    let hats = self
                        .bars
                        .get(&(WrittenPart::Hat, bar))
                        .map(|(_, hats)| hats);
                    let struck = |step| hats.is_some_and(|h| h.iter().any(|h| h.step == step));
                    match strokes.iter().find(|open| !struck(open.step)) {
                        Some(open) => Err(format!("no hat on {} to open", open.step)),
                        None => Ok(()),
                    }
                }
                WrittenPart::Lead | WrittenPart::Comp | WrittenPart::Comp2 | WrittenPart::Bass => {
                    let from = (bar - 1) * SIXTEENTHS_PER_BAR;
                    let held = |step| chords.iter().any(|c| c.steps.contains(&(from + step)));
                    match strokes.iter().find(|stroke| !held(stroke.step)) {
                        Some(s) => Err(format!("no chord under {} of bar {bar}", s.step)),
                        None => Ok(()),
                    }
                }
                WrittenPart::Pad | WrittenPart::Kick | WrittenPart::Snare | WrittenPart::Hat => {
                    Ok(())
                }
            };
            let fits = fits.and_then(|()| {
                let on = match part {
                    WrittenPart::Comp => first,
                    WrittenPart::Comp2 if self.bars.contains_key(&(WrittenPart::Comp, bar)) => {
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

/// The strokes of a bar, `|` between them.
fn written(bar: &str) -> impl Iterator<Item = &str> {
    (bar.split('|')).filter(|stroke| !stroke.trim().is_empty())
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

fn number<T: FromStr>(says: &str) -> Result<T, String> {
    says.parse().map_err(|_| format!("not a number: {says}"))
}

pub(super) const HUNDREDTHS: f32 = 100.0;
pub(super) const MS_PER_S: f32 = 1000.0;

/// The hundredths `says` counts, within what `spread` draws.
fn drawn(says: &str, spread: Spread) -> Result<f32, String> {
    within(says, HUNDREDTHS, spread.base, spread.hi())
}

/// What `says` counts, `per` one of them to the unit, from `lo` to `hi` units.
fn within(says: &str, per: f32, lo: f32, hi: f32) -> Result<f32, String> {
    let count = f32::from(number::<u16>(says)?);
    let [lo, hi] = [lo, hi].map(|end| (end * per).round());
    if (lo..=hi).contains(&count) {
        Ok(count / per)
    } else {
        Err(format!("{count} is not from {lo} to {hi}"))
    }
}

/// A 16th of a bar.
fn sixteenth(says: &str) -> Result<usize, String> {
    match number(says)? {
        step if step < SIXTEENTHS_PER_BAR => Ok(step),
        step => Err(format!("no 16th {step} in a bar")),
    }
}

/// The key a song is in, and how its notes are spelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub(super) tonic_pc: u8,
    minor: bool,
    /// Whether its signature is in flats, or else in sharps.
    pub(super) flats: bool,
}

impl Key {
    /// The key on `tonic`, spelled with the fewer of the two, and as `tonic` is
    /// where there are as many.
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
    let (tonic, minor) = match says.split_once(' ') {
        Some((tonic, "major")) => (tonic, false),
        Some((tonic, "minor")) => (tonic, true),
        _ => return Err(format!("not a key: {says}")),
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
        .ok_or_else(|| format!("no such note: {name}"))
}

/// The sharps past which the fewer flats say the same key, twelve less the
/// sharps: as many as sharps at this one, F# major's or Gb's
/// (<https://en.wikipedia.org/wiki/Key_signature>).
const MOST_SHARPS: u8 = 6;

/// The sharps in the signature of the key on `pc`, each a fifth up from the
/// key with one fewer.
fn sharps(pc: u8, minor: bool) -> u8 {
    let major = if minor { pc + harmony::MINOR_THIRD } else { pc };
    major * harmony::FIFTH % OCTAVE
}

/// A pitch class's name, in flats or in sharps.
fn pitch_name(pc: u8, flats: bool) -> &'static str {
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

/// `chord`'s symbol.
pub(super) fn symbol(chord: harmony::Chord, flats: bool) -> String {
    pitch_name(chord.root_pc, flats).to_owned() + &chord.quality()
}

/// `kick FALL, snare FALL BAND, hat FALL BAND`, in hundredths of the voices'
/// own.
fn kit(says: &str, draws: &Kit<Spread>) -> Result<Kit, String> {
    let words: Vec<&str> = (says.split([' ', ',']))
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
        return Err(format!(
            "not `kick FALL, snare FALL BAND, hat FALL BAND`: {says}"
        ));
    };
    Ok(Kit {
        kick_fall: drawn(kick_fall, draws.kick_fall)?,
        snare_fall: drawn(snare_fall, draws.snare_fall)?,
        snare_band: drawn(snare_band, draws.snare_band)?,
        hat_fall: drawn(hat_fall, draws.hat_fall)?,
        hat_band: drawn(hat_band, draws.hat_band)?,
    })
}

/// `BARS`, `BARS fade` or `BARS filter`: an intro or an outro.
fn end(says: &str) -> Result<(usize, Option<Edge>), String> {
    let (bars, edge) = says.split_once(' ').unwrap_or((says, ""));
    let edge = match edge {
        "" => None,
        "fade" => Some(Edge::Fade),
        "filter" => Some(Edge::Filter),
        _ => {
            return Err(format!(
                "not a number of bars, then `fade` or `filter` or neither: {says}"
            ));
        }
    };
    match (number(bars)?, edge) {
        (0, Some(_)) => Err("no bars to filter or fade over".into()),
        end => Ok(end),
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
    let name = pitch_class(symbol).and_then(|(pc, quality)| harmony::Chord::named(pc, quality));
    Ok(WrittenStroke {
        step,
        name: Some(name.ok_or_else(|| format!("no such chord: {symbol}"))?),
        notes: notes(words)?,
        ..WrittenStroke::default()
    })
}

/// `STEP[WAY][LEAN][:HELD] NOTES`.
fn stroke(text: &str) -> Result<WrittenStroke, String> {
    let mut words = text.split_whitespace();
    let how = words.next().unwrap_or_default();
    let not_one = || format!("not a stroke: {how}");
    let (struck, held) = match how.split_once(':') {
        Some((struck, held)) => (struck, Some(held)),
        None => (how, None),
    };
    let digits = struck.find(|c: char| !c.is_ascii_digit());
    let (step, marks) = struck.split_at(digits.unwrap_or(struck.len()));
    let step = sixteenth(step)?;
    let (way, lean) = match marks.split_at_checked(1) {
        Some((">", lean)) => (Some(Way::Down), lean),
        Some(("<", lean)) => (Some(Way::Up), lean),
        _ => (None, marks),
    };
    let lean = match lean {
        "--" => -2,
        "-" => -1,
        "" => 0,
        "+" => 1,
        "++" => 2,
        _ => return Err(not_one()),
    };
    let held = match held.map(str::parse) {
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
    use crate::compose::{Score, compose};
    use crate::style::{HIPHOP, Songs};

    /// A song with every word and mark a file has.
    pub(crate) const SONG: &str = "\
// a comment, then the header
key F# minor
tempo 80
swing 60
lead kalimba
comp guitar
comp2 piano
hats 80 40
kick-late 5
kit kick 110, snare 90 100, hat 120 95
intro 2 filter
outro 2 fade
dip 4
bars 12

pad 1: 0 F#m C#3 F#3 A3 | 8 Dmaj7 C#4 D3 F#3 A3
pad 2: 0 E E3 G#3 B3
pad 3-11 = 1     // a loop: the copy runs over what it has just written
pad 12: 0 F#m    // the chord alone, with no pad

hat 3: 0 2 4 6 8 10 12 14
hat 4: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15
hat 5-10 = 3
open 4: 14
snare 3: 4 12
snare 4-10 = 3
kick 3: 0 10
kick 4: 0 7 10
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
";

    /// The song `text` writes in hiphop, which has no fault.
    pub(crate) fn read(text: &str) -> WrittenSong {
        match WrittenSong::read(&HIPHOP, text) {
            Ok(song) => song,
            Err(faults) => panic!("{faults:#?}"),
        }
    }

    /// A score in `style` that plays every part, for a test that asks no more of
    /// it: not one of the style's own songs, which may leave any out.
    pub(crate) fn test_score(style: &'static Style) -> Score {
        match &style.songs {
            Songs::Written(_) => read(SONG).strike(0),
            Songs::Composed(composer) => compose(style, composer, 0),
        }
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
    pub(crate) fn changed(changes: &[(&str, &str)]) -> String {
        (changes.iter()).fold(SONG.to_owned(), |text, (from, to)| {
            assert_eq!(text.matches(from).count(), 1, "{from:?}");
            text.replace(from, to)
        })
    }

    /// What is wrong with [`changed`]'s song.
    fn faults(changes: &[(&str, &str)]) -> Vec<String> {
        let faults = WrittenSong::read(&HIPHOP, &changed(changes))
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
    fn a_header_reads_as_written() {
        let song = read(SONG);
        assert_eq!((song.key.tonic_pc, song.bpm), (6, 80.0));
        assert_eq!(song.lead_instrument, Instrument::Kalimba);
        assert_eq!(
            song.comp_parts.map(|part| part.instrument),
            [Instrument::Guitar, Instrument::Piano]
        );
        let snare = HIPHOP.writing.drums.snare_gain;
        assert_eq!(song.touch.hat_gains, [snare * 0.8, snare * 0.4]);
        assert_eq!((song.touch.swing, song.touch.kick_lag), (0.6, 0.005));
        assert_eq!(song.kit.factors(), [1.1, 0.9, 1.0, 1.2, 0.95]);
        assert_eq!(
            song.form().to_string(),
            "intro 2 filter · body 8 · outro 2 fade · dip 3 · handed 6-11"
        );
        assert_eq!((song.form().starts_on(), song.form().bars()), (0, 12));
    }

    #[test]
    fn an_end_may_move_nothing_and_leave_the_body_one_bar() {
        let ends = [("intro 2 filter", "intro 4"), ("outro 2 fade", "outro 7")];
        let text = (ends.iter()).fold(SONG.replace("dip 4\n", ""), |text, (from, to)| {
            text.replace(from, to)
        });
        assert_eq!(
            read(&text).form().to_string(),
            "intro 4 · body 1 · outro 7 · handed 6-11"
        );
    }

    #[test]
    fn a_dip_takes_any_bar_of_the_body_but_its_last() {
        for bar in [3, 9] {
            let song = read(&SONG.replace("dip 4", &format!("dip {bar}")));
            assert_eq!(song.form().dip(), Some(bar - 1));
        }
    }

    #[test]
    fn a_bar_reads_as_written() {
        let song = read(SONG);
        let chord = |steps, (pc, quality), notes: &[u8]| WrittenChord {
            steps,
            name: harmony::Chord::named(pc, quality).expect("a chord's name"),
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
                .filter(|&&(step, k)| k == kind && step / SIXTEENTHS_PER_BAR == bar)
                .map(|(step, _)| step % SIXTEENTHS_PER_BAR)
                .collect()
        };
        assert_eq!(struck(DrumKind::Kick, 3), [0, 7, 10]);
        assert_eq!(struck(DrumKind::Snare, 3), [4, 12]);
        assert_eq!(struck(DrumKind::OpenHat, 3), [14]);
        assert_eq!(struck(DrumKind::Hat, 3).len(), 15);
        assert!(song.hits.iter().all(|&(step, _)| (32..160).contains(&step)));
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
    fn a_song_with_one_comp_has_its_part_alone() {
        let text: String = (SONG.lines())
            .filter(|line| !line.starts_with("comp2"))
            .flat_map(|line| [line, "\n"])
            .collect();
        let song = read(&text);
        assert_eq!(
            song.comp_parts.map(|part| part.instrument),
            [Instrument::Guitar; 2]
        );
        assert!(song.comps[1].is_empty());
    }

    #[test]
    fn each_fault_names_its_line() {
        for (from, to, fault) in [
            ("tempo 80\n", "", "no `tempo`"),
            ("tempo 80", "tempo 180", "line 3: 180 is not from 62 to 85"),
            ("tempo 80", "tempo fast", "line 3: not a number: fast"),
            (
                "tempo 80",
                "temp 80",
                "no `tempo`; line 3: no such word: temp (key, tempo, swing, lead, comp, comp2, hats, kick-late, kit, intro, outro, dip, bars)",
            ),
            (
                "swing 60",
                "tempo 60",
                "no `swing`; line 4: a second `tempo`, after line 3's",
            ),
            ("key F# minor", "key F#", "line 2: not a key: F#"),
            ("key F# minor", "key H minor", "line 2: no such note: H"),
            (
                "lead kalimba",
                "lead tuba",
                "line 5: no such lead: tuba (pluck, kalimba, ep)",
            ),
            (
                "comp guitar",
                "comp kalimba",
                "line 6: no such comp: kalimba (ep, guitar, piano)",
            ),
            (
                "comp2 piano",
                "comp2 guitar",
                "line 7: both comps on the guitar",
            ),
            (
                "hats 80 40",
                "hats 80",
                "line 8: not two levels, on the beat and off it: 80",
            ),
            (
                "hat 120 95",
                "hat 120",
                "line 10: not `kick FALL, snare FALL BAND, hat FALL BAND`: kick 110, snare 90 100, hat 120",
            ),
            (
                "intro 2 filter",
                "intro 2 slowly",
                "line 11: not a number of bars, then `fade` or `filter` or neither: 2 slowly",
            ),
            (
                "intro 2 filter",
                "intro 0 filter",
                "line 11: no bars to filter or fade over",
            ),
            (
                "intro 2 filter",
                "intro 10 filter",
                "line 14: 12 bars leave none between an intro of 10 and an outro of 2",
            ),
            (
                "dip 4",
                "dip 13",
                "line 13: a dip takes a bar of the body before its last: 13",
            ),
            (
                "dip 4",
                "dip 2",
                "line 13: a dip takes a bar of the body before its last: 2",
            ),
            (
                "dip 4",
                "dip 10",
                "line 13: a dip takes a bar of the body before its last: 10",
            ),
            ("swing 60", "swing 6", "line 4: 6 is not from 50 to 78"),
            ("swing 60", "swing 79", "line 4: 79 is not from 50 to 78"),
            (
                "kick-late 5",
                "kick-late 14",
                "line 9: 14 is not from 0 to 13",
            ),
            (
                "hats 80 40",
                "hats 89 40",
                "line 8: 89 is not from 24 to 88",
            ),
            (
                "hats 80 40",
                "hats 80 23",
                "line 8: 23 is not from 24 to 88",
            ),
            ("kick 110", "kick 0", "line 10: 0 is not from 106 to 143"),
            (
                "snare 90 100",
                "snare 135 100",
                "line 10: 135 is not from 63 to 134",
            ),
            (
                "snare 90 100",
                "snare 90 72",
                "line 10: 72 is not from 73 to 110",
            ),
            (
                "hat 120 95",
                "hat 172 95",
                "line 10: 172 is not from 95 to 171",
            ),
            (
                "hat 120 95",
                "hat 120 950",
                "line 10: 950 is not from 84 to 165",
            ),
            ("pad 12: 0 F#m ", "pad 0: 0 F#m", "line 19: no bar 0"),
            (
                "pad 12: 0 F#m ",
                "pad 12: 0 F#3",
                "line 19: no such chord: F#3",
            ),
            ("pad 12: 0 F#m ", "pad 12: ", "line 19: nothing written"),
            (
                "bass 4-10 = 3",
                "bass 3 = 3",
                "line 42: bar 3 of the bass is written on line 41",
            ),
            (
                "bass 4-10 = 3",
                "bass 4 = 5",
                "line 42: bar 5 of the bass is not written yet",
            ),
            (
                "bass 4-10 = 3",
                "bass 10-4 = 3",
                "line 42: no bars from 10 to 4",
            ),
            (
                "bass 4-10 = 3",
                "sax 4-10 = 3",
                "line 42: no such part: sax (pad, lead, comp, comp2, bass, kick, snare, hat, open)",
            ),
            (
                "bass 4-10 = 3",
                "bass 13: 0 E1",
                "line 42: no bar 13 in a song of 12",
            ),
            (
                "kick 3: 0 10",
                "kick 3: 0 16",
                "line 27: no 16th 16 in a bar",
            ),
            ("kick 3: 0 10", "kick 3: 0 0", "line 27: two strokes on 0"),
            ("open 4: 14", "open 3: 13", "line 24: no hat on 13 to open"),
            ("13 Cb5", "13 Cb", "line 31: no such note: Cb"),
            ("13 Cb5", "13 Cb10", "line 31: no such note: Cb10"),
            ("13 Cb5", "13", "line 31: no note on 13"),
            (
                "13 Cb5",
                "13 C5 E5",
                "line 31: more than one note at once on 13",
            ),
            ("13 Cb5", "6 C5", "line 31: two strokes on 6"),
            ("13 Cb5", "13> C5", "line 31: no strings to strum on 13"),
            ("6++:6 E5", "6+-:6 E5", "line 31: not a stroke: 6+-:6"),
            ("6++:6 E5", "6++:0 E5", "line 31: not a stroke: 6++:0"),
            (
                "0 E3 G#3 B3 |",
                "0 E3 E3 B3 |",
                "line 36: a note twice on 0",
            ),
            ("0:4 C#4", "0:4 A3", "line 35: a note twice on 0"),
            (
                "comp2 8-12 = 7",
                "comp2 6 = 7",
                "line 39: the comp plays bar 6 too",
            ),
            (
                "pad 12: 0 F#m ",
                "pad 12: 8 F#m ",
                "line 39: no chord under 0 of bar 12",
            ),
        ] {
            assert_eq!(faults(&[(from, to)]).join("; "), fault, "{to:?}");
        }
    }

    #[test]
    fn a_part_that_plays_is_named() {
        assert_eq!(
            faults(&[("comp2 piano\n", "")]),
            [
                "line 37: a comp2 with no instrument",
                "line 38: a comp2 with no instrument"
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
                "line 38: no strings to strum on 12",
                "line 39: no strings to strum on 12"
            ]
        );
        assert_eq!(
            faults(&[
                ("comp guitar", "comp piano"),
                ("comp2 piano", "comp2 guitar")
            ]),
            [
                "line 35: no strings to strum on 0",
                "line 37: no strings to strum on 0"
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
                "line 3: not a number: fast",
                "line 26: no 16th 99 in a bar",
                "line 31: no such note: H4",
            ]
        );
    }
}
