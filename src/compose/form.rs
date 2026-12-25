//! A song's FORM: which layers strike in each bar of the window a song cuts
//! from its tiled loop, which of its song's two comps plays there, and how its
//! edges fade or filter. A layer only ever drops out over the loop, and a
//! hand-off only picks which of its score's comps plays, so a form adds nothing
//! to the music.
//!
//! A written song's plan is its file's. The one [`arrange`] draws for any other
//! is one a listener can follow, the playlists' own (LOFI-BIBLE R11): the keys
//! alone, the band, a rest two phrases in, or one in a three-phrase body, the
//! band back, the keys alone. Its weights are their tracks' counts, but where a
//! const or a style says otherwise.

use std::fmt;
use std::ops::Range;

use super::{Chair, GEN_LOOP_BARS, Lane, Stage, chance, kind};

/// What a form arranges: R11's layers, its keys split into the lead and the
/// comp, which enter and leave apart. The texture is in none: the crackle
/// plays through every bar and every edge, one song into the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Pad,
    Lead,
    Comp,
    Drums,
    Bass,
}

impl Layer {
    /// Every layer, each at its index.
    const ALL: [Layer; 5] = [
        Layer::Pad,
        Layer::Lead,
        Layer::Comp,
        Layer::Drums,
        Layer::Bass,
    ];

    /// Each layer's name in [`Layer::ALL`] order, as a form prints it.
    const NAMES: [&'static str; Layer::ALL.len()] = ["pad", "lead", "comp", "drums", "bass"];

    /// The layer `lane` plays in, or none for the crackle.
    pub(crate) const fn of(lane: Lane) -> Option<Layer> {
        match lane {
            Lane::Pad => Some(Layer::Pad),
            Lane::Sparkle => Some(Layer::Lead),
            Lane::Comp => Some(Layer::Comp),
            Lane::Drums => Some(Layer::Drums),
            Lane::Bass => Some(Layer::Bass),
            Lane::Texture => None,
        }
    }

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// Which layers strike in one bar, each at its index in [`Layer::ALL`], and
/// which of its song's comps plays there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plays {
    layers: [bool; Layer::ALL.len()],
    chair: Chair,
}

impl Plays {
    pub(crate) const ALL: Self = Self {
        layers: [true; Layer::ALL.len()],
        chair: Chair::First,
    };

    /// The bed alone: the pad's chords.
    const BED: Self = Self {
        layers: [false; Layer::ALL.len()],
        chair: Chair::First,
    }
    .with(Layer::Pad, true);

    /// R11's keys alone: the bed, the lead and the comp.
    const KEYS: Self = Self::BED.with(Layer::Lead, true).with(Layer::Comp, true);

    /// These layers, with `layer` striking or not.
    const fn with(mut self, layer: Layer, strikes: bool) -> Self {
        self.layers[layer as usize] = strikes;
        self
    }

    /// Whether `layer` strikes.
    const fn has(self, layer: Layer) -> bool {
        self.layers[layer as usize]
    }

    /// Whether every layer strikes, whichever comp plays.
    pub(crate) fn whole(self) -> bool {
        self.layers == Self::ALL.layers
    }

    /// Which of its song's comps plays.
    pub(crate) const fn chair(self) -> Chair {
        self.chair
    }

    /// Whether `lane` strikes: its layer's say, and the crackle always.
    pub(crate) const fn strikes(self, lane: Lane) -> bool {
        match Layer::of(lane) {
            Some(layer) => self.has(layer),
            None => true,
        }
    }

    /// Sets whether `layer` strikes.
    pub(crate) fn set(&mut self, layer: Layer, strikes: bool) {
        self.layers[layer as usize] = strikes;
    }

    /// Puts the comp in `chair`, for a test of a hand-off the grammar draws.
    #[cfg(test)]
    pub(crate) fn set_chair(&mut self, chair: Chair) {
        self.chair = chair;
    }
}

/// How a song's intro or outro moves its music lanes' level or colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    /// The music lanes' level rises across the intro, or falls across the outro.
    Fade,
    /// The music lanes' low-pass opens across the intro, or closes across the
    /// outro.
    Filter,
}

/// As a written song's file names it.
impl fmt::Display for Edge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Fade => "fade",
            Self::Filter => "filter",
        })
    }
}

/// A song's intro, or an outro that doesn't ring out. No bars is the body's
/// first bar being the song's, or its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    bars: usize,
    /// How its bars move the music lanes, if they do.
    edge: Option<Edge>,
}

impl End {
    /// `bars` bars through `edge`, or no bars and no edge.
    fn new(bars: usize, edge: Option<Edge>) -> Self {
        Self {
            bars,
            edge: edge.filter(|_| bars > 0),
        }
    }

    /// The end with `edge` over its bars.
    fn with_edge(self, edge: Option<Edge>) -> Self {
        Self::new(self.bars, edge)
    }
}

/// A song's outro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outro {
    Ends(End),
    /// The pad's bar of the loop after the body, then a bar no layer strikes
    /// in, which outlasts its last chord's tail.
    RingOut,
}

impl Outro {
    const fn bars(self) -> usize {
        match self {
            Self::Ends(end) => end.bars,
            Self::RingOut => RING_OUT_BARS,
        }
    }

    const fn edge(self) -> Option<Edge> {
        match self {
            Self::Ends(end) => end.edge,
            Self::RingOut => None,
        }
    }
}

/// One song's form: an intro, a body and an outro, each bar naming the layers
/// and the comp that play in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    starts_on: usize,
    intro: End,
    outro: Outro,
    /// The bar whose music lanes low-pass, if one does.
    dip: Option<usize>,
    plays: Vec<Plays>,
}

impl Form {
    /// The form of a song written out bar by bar, the comp of each in its
    /// `chairs`, its intro and its outro each a count of bars and what moves
    /// them. A written part rests where nothing is written, so it mutes none.
    pub(super) fn written(
        intro: (usize, Option<Edge>),
        outro: (usize, Option<Edge>),
        dip: Option<usize>,
        chairs: impl Iterator<Item = Chair>,
    ) -> Self {
        Self {
            starts_on: 0,
            intro: End::new(intro.0, intro.1),
            outro: Outro::Ends(End::new(outro.0, outro.1)),
            dip,
            plays: chairs
                .map(|chair| Plays {
                    chair,
                    ..Plays::ALL
                })
                .collect(),
        }
    }

    /// Bars in the song.
    pub fn bars(&self) -> usize {
        self.plays.len()
    }

    /// Bars before the body.
    pub fn intro(&self) -> usize {
        self.intro.bars
    }

    /// Bars in the body.
    pub fn body(&self) -> usize {
        self.bars() - self.intro() - self.outro()
    }

    /// Bars after the body.
    pub fn outro(&self) -> usize {
        self.outro.bars()
    }

    /// The intro's, the body's and the outro's bars.
    pub(crate) fn parts(&self) -> [Range<usize>; 3] {
        let body = self.intro()..self.intro() + self.body();
        [
            0..body.start,
            body.clone(),
            body.end..body.end + self.outro(),
        ]
    }

    /// How the intro moves the music lanes, if it does.
    pub(crate) fn intro_edge(&self) -> Option<Edge> {
        self.intro.edge
    }

    /// How the outro moves the music lanes, if it does.
    pub(crate) fn outro_edge(&self) -> Option<Edge> {
        self.outro.edge()
    }

    /// The song bar whose music lanes low-pass for one bar, if any.
    pub(crate) fn dip(&self) -> Option<usize> {
        self.dip
    }

    /// Whether the song closes on a ring-out, whose last bar the pad sits out.
    #[cfg(test)]
    pub(crate) fn rings_out(&self) -> bool {
        self.outro == Outro::RingOut
    }

    /// The bar of its score the song starts on.
    pub(crate) fn starts_on(&self) -> usize {
        self.starts_on
    }

    /// What song bar `bar` plays.
    pub(crate) fn plays(&self, bar: usize) -> &Plays {
        &self.plays[bar]
    }

    /// Whether some bar mutes some layer.
    fn mutes_any(&self) -> bool {
        self.plays.iter().any(|&plays| !plays.whole())
    }

    /// Whether the form fades or filters somewhere: an edge or a dip.
    pub(crate) fn edged(&self) -> bool {
        self.intro_edge().is_some() || self.outro_edge().is_some() || self.dip.is_some()
    }

    /// The form a band with no beat plays: the lead through its intro, its outro
    /// as drawn, its body whole, and no edge or dip. A rest and an edge move a
    /// groove; with no beat they thin a band already without its kit. The
    /// judge's Empty takes heard an edge, and the drops an older body had, as
    /// worse, and the archive.org corpus as no closer (the figures are in the
    /// commit that made this rule); the rest and the lead's entry thin it the
    /// same way, which no judge run has scored (opinion). A hand-off thins
    /// nothing, so the comp passes as drawn.
    pub(crate) fn beatless(mut self) -> Self {
        let [intro, body, _] = self.parts();
        for bar in &mut self.plays[intro] {
            bar.set(Layer::Lead, true);
        }
        for bar in &mut self.plays[body] {
            bar.layers = Plays::ALL.layers;
        }
        self.intro = self.intro.with_edge(None);
        if let Outro::Ends(end) = self.outro {
            self.outro = Outro::Ends(end.with_edge(None));
        }
        self.dip = None;
        self
    }

    /// The form with `intro_edge` over its intro and `outro_edge` over its
    /// outro, the rest kept, for a test's twin.
    #[cfg(test)]
    pub(crate) fn with_edges(mut self, intro_edge: Option<Edge>, outro_edge: Option<Edge>) -> Self {
        self.intro = self.intro.with_edge(intro_edge);
        if let Outro::Ends(end) = self.outro {
            self.outro = Outro::Ends(end.with_edge(outro_edge));
        }
        self
    }

    /// What song bar `bar` plays, to change for a test.
    #[cfg(test)]
    pub(crate) fn plays_mut(&mut self, bar: usize) -> &mut Plays {
        &mut self.plays[bar]
    }

    /// The song a test of a mechanism a form would mute plays: every layer
    /// for [`PLAIN_PHRASES`] phrases, as every song played before it had a form.
    #[cfg(test)]
    pub(crate) fn plain() -> Self {
        Self {
            starts_on: 0,
            intro: End::new(0, None),
            outro: Outro::Ends(End::new(0, None)),
            dip: None,
            plays: vec![Plays::ALL; PLAIN_PHRASES * PHRASE_BARS],
        }
    }
}

/// The phrases a song played before it had a form, a loop each then.
#[cfg(test)]
const PLAIN_PHRASES: usize = 4;

/// Whether `forms` span a form: a proof over songs that mute no layer, or
/// that no edge moves, proves nothing of one.
///
/// # Errors
///
/// If no form of `forms` mutes a layer somewhere, or none fades or filters.
pub fn spans_a_form<'a>(forms: impl IntoIterator<Item = &'a Form>) -> Result<(), String> {
    let (mut mutes, mut edged, mut seen) = (false, false, Vec::new());
    for form in forms {
        mutes |= form.mutes_any();
        edged |= form.edged();
        seen.push(form.to_string());
    }
    match (mutes, edged) {
        (true, true) => Ok(()),
        (false, _) => Err(format!("no song mutes a layer: {seen:?}")),
        (true, false) => Err(format!("no song fades or filters: {seen:?}")),
    }
}

/// Each part's bar count, then each layer out in it as the bars it is out,
/// then the bars its song's second comp plays:
/// `intro 4: drums 0-3 · body 40: bass 20-27 · outro 4 fade · handed 20-27`.
impl fmt::Display for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [intro, body, outro] = self.parts();
        let parts = [
            ("intro", intro, self.intro_edge()),
            ("body", body, None),
            ("outro", outro, self.outro_edge()),
        ];
        for (i, (name, bars, edge)) in parts.into_iter().enumerate() {
            if i > 0 {
                write!(f, " · ")?;
            }
            write!(f, "{name} {}", bars.len())?;
            if let Some(edge) = edge {
                write!(f, " {edge}")?;
            }
            let mut sep = ":";
            for layer in Layer::ALL {
                let out: Vec<usize> = bars
                    .clone()
                    .filter(|&b| !self.plays[b].has(layer))
                    .collect();
                for run in runs(&out) {
                    write!(f, "{sep} {} {run}", layer.name())?;
                    sep = ",";
                }
            }
        }
        if let Some(dip) = self.dip() {
            write!(f, " · dip {dip}")?;
        }
        let handed: Vec<usize> = (0..self.bars())
            .filter(|&b| self.plays[b].chair == Chair::Second)
            .collect();
        if !handed.is_empty() {
            write!(f, " · handed {}", runs(&handed).join(", "))?;
        }
        Ok(())
    }
}

/// `bars`, in order, split where one doesn't follow the last.
pub(super) fn in_a_row(bars: &[usize]) -> impl Iterator<Item = &[usize]> {
    bars.chunk_by(|bar, next| bar + 1 == *next)
}

/// `bars`, in order, each run of them `FIRST-LAST`, or `BAR` for one alone.
pub(super) fn runs(bars: &[usize]) -> Vec<String> {
    in_a_row(bars)
        .map(|run| match run {
            [bar] => bar.to_string(),
            [first, .., last] => format!("{first}-{last}"),
            [] => String::new(),
        })
        .collect()
}

/// How a song closes.
#[derive(Clone, Copy)]
enum Closing {
    /// The keys play the outro, the beat gone.
    Keys,
    /// [`Outro::RingOut`].
    RingOut,
    /// The band plays to the end through a fade.
    Band,
    /// No outro: the body's last bar is the song's.
    Cold,
}

/// Bars in a phrase: the body's unit, which its rest and its dip fall on.
pub(crate) const PHRASE_BARS: usize = 8;
const HALF_PHRASE: usize = PHRASE_BARS / 2;

/// The bars before the kit enters, each with the playlists' tracks that hold
/// it back so long (R11): none, half a phrase, or a phrase and more.
const INTRO_BARS: [(usize, u32); 3] = [(0, 6), (HALF_PHRASE, 42), (PHRASE_BARS, 108)];

/// How many bars after the kit the bass enters, each with the playlists'
/// tracks whose bass does (R11).
const BASS_ENTRIES: [(isize, u32); 3] = [
    (-(HALF_PHRASE as isize), 24),
    (0, 109),
    (HALF_PHRASE as isize, 20),
];

/// How a song closes, each way with the playlists' tracks that do (R11). Of the
/// kits that play to within two bars of the end, those that fade there are the
/// band's row, over half a phrase (opinion). No stem says how the others end,
/// so the archive.org corpus's ends split them.
const OUTRO_KINDS: [(Closing, u32); 4] = [
    (Closing::Keys, 119),
    (Closing::RingOut, 18),
    (Closing::Band, 15),
    (Closing::Cold, 4),
];

/// The bars the keys play on after the kit, and how: each with the
/// playlists' tracks that do (R11).
const OUTRO_BARS: [(usize, u32); 2] = [(HALF_PHRASE, 66), (PHRASE_BARS, 53)];
const OUTRO_EDGES: [(Option<Edge>, u32); 3] =
    [(Some(Edge::Fade), 75), (Some(Edge::Filter), 6), (None, 38)];
/// The bass plays on with the keys with this chance: of the playlists' tracks
/// that end on their keys and hold a bass, those whose bass outlasts the kit
/// (R11).
const BASS_STAYS_P: f32 = 22.0 / 116.0;

const RING_OUT_BARS: usize = RING_OUT.len();

/// A ring-out's bars: the pad's, then no layer over its last chord's tail.
const RING_OUT: [Plays; 2] = [Plays::BED, Plays::BED.with(Layer::Pad, false)];

/// The phrase of a body of `phrases` whose first bar the rest starts on: two
/// phrases in, where the playlists' most often start (R11), or one in a body
/// too short to come back from that. One place for every song's is one a
/// listener comes to know (opinion).
fn rest_phrase(phrases: usize) -> usize {
    (phrases / 2).min(2)
}

/// A rest takes its whole phrase with this chance, or its first half: of the
/// playlists' long rests, those that last six bars or more (R11).
const WHOLE_REST_P: f32 = 57.0 / 105.0;

/// A song low-passes the bar before its [`rest_phrase`] with this chance: the
/// archive.org corpus's tracks that filter mid-track (R11).
const DIP_P: f32 = 0.2;

/// Where the lead enters.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LeadEntry {
    /// With the intro.
    Intro,
    /// This many bars into the body.
    Body(usize),
}

/// The chances a seed draws a song's form by that are its style's own; the rest
/// of the grammar is every style's.
#[derive(Debug)]
pub(crate) struct FormChances {
    /// The body's phrases, each count with its weight.
    pub(crate) phrases: &'static [(usize, u32)],
    /// How an intro moves the music lanes, each way with its weight.
    pub(crate) intro_edges: &'static [(Option<Edge>, u32)],
    /// The layers that rest together in the body, each set with its weight.
    pub(crate) rests: &'static [(&'static [Layer], u32)],
    /// Where the lead enters, each with its weight.
    pub(crate) lead_entries: &'static [(LeadEntry, u32)],
    /// The chance the lead sits out the rest's span, whoever else rests.
    pub(crate) lead_rest_p: f32,
}

/// A song hands its comp to its second for the rest's span with this
/// chance, and keeps it there to the song's end with `HAND_KEPT_P`: fitted to
/// LOFI-BIBLE R11's harmony-instrument read, whose references pass the chords
/// on for good as often as they hand them back (opinion).
const HAND_P: f32 = 0.6;
const HAND_KEPT_P: f32 = 0.5;

/// Song seed `seed`'s form by `chances`, from its own stream. Every draw is
/// made whether or not its branch applies, so a change to one row of the
/// grammar moves no other row's draws.
pub(crate) fn arrange(seed: u64, chances: &FormChances) -> Form {
    let mut rng = Stage::Form.stream(seed);
    let intro_bars = kind(rng.unit(), &INTRO_BARS);
    let intro_edge = kind(rng.unit(), chances.intro_edges);
    let bass_entry = kind(rng.unit(), &BASS_ENTRIES);
    let phrases = kind(rng.unit(), chances.phrases);
    let resting = kind(rng.unit(), chances.rests);
    let whole = chance(&mut rng, WHOLE_REST_P);
    let dips = chance(&mut rng, DIP_P);
    let closing = kind(rng.unit(), &OUTRO_KINDS);
    let outro_bars = kind(rng.unit(), &OUTRO_BARS);
    let outro_edge = kind(rng.unit(), &OUTRO_EDGES);
    let bass_stays = chance(&mut rng, BASS_STAYS_P);
    let lead_entry = kind(rng.unit(), chances.lead_entries);
    let lead_rests = chance(&mut rng, chances.lead_rest_p);
    let hands_off = chance(&mut rng, HAND_P);
    let hand_kept = chance(&mut rng, HAND_KEPT_P);

    let body = intro_bars..intro_bars + phrases * PHRASE_BARS;
    let mut plays = vec![Plays::KEYS; body.start];
    plays.resize(body.end, Plays::ALL);
    let bass_at = body.start.saturating_add_signed(bass_entry);
    for (i, bar) in plays.iter_mut().enumerate() {
        bar.set(Layer::Bass, i >= bass_at);
    }

    let rest = body.start + rest_phrase(phrases) * PHRASE_BARS;
    let dip = dips.then(|| rest - 1);
    let rest = rest..rest + if whole { PHRASE_BARS } else { HALF_PHRASE };
    for bar in &mut plays[rest.clone()] {
        for &layer in resting {
            bar.set(layer, false);
        }
        bar.set(Layer::Lead, !lead_rests);
    }
    if let LeadEntry::Body(bars) = lead_entry {
        for bar in &mut plays[..body.start + bars] {
            bar.set(Layer::Lead, false);
        }
    }

    let outro = match closing {
        Closing::Keys => {
            let keys = Plays::KEYS.with(Layer::Bass, bass_stays);
            plays.resize(body.end + outro_bars, keys);
            Outro::Ends(End::new(outro_bars, outro_edge))
        }
        Closing::RingOut => {
            plays.extend(RING_OUT);
            Outro::RingOut
        }
        Closing::Band => {
            plays.resize(body.end + HALF_PHRASE, Plays::ALL);
            Outro::Ends(End::new(HALF_PHRASE, Some(Edge::Fade)))
        }
        Closing::Cold => Outro::Ends(End::new(0, None)),
    };
    if hands_off {
        let end = if hand_kept { plays.len() } else { rest.end };
        for bar in &mut plays[rest.start..end] {
            bar.chair = Chair::Second;
        }
    }
    // the intro ends where the loop does, so the body's first beat is the loop's
    let starts_on = (GEN_LOOP_BARS - intro_bars % GEN_LOOP_BARS) % GEN_LOOP_BARS;
    Form {
        starts_on,
        intro: End::new(intro_bars, intro_edge),
        outro,
        dip,
        plays,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::compose::tests::composer;
    use crate::compose::{assert_golden, band};
    use crate::style::drawn_styles;

    /// How many seeds the sweeps here take.
    const FORMS: u64 = 512;

    /// The forms seeds draw, each with what a failure calls it.
    fn forms() -> impl Iterator<Item = (String, Form)> {
        drawn_styles().flat_map(|(style, chances)| {
            (0..FORMS).map(move |seed| {
                let form = arrange(seed, &chances.form);
                (format!("{style:?} seed {seed}: {form}"), form)
            })
        })
    }

    /// The bars `form`'s rest may take.
    fn rest_bars(form: &Form) -> Range<usize> {
        let start = form.intro() + rest_phrase(form.body() / PHRASE_BARS) * PHRASE_BARS;
        start..start + PHRASE_BARS
    }

    /// The stretches `(first, len)` of `form`'s bars where `out` holds, within `range`.
    fn stretches(
        form: &Form,
        range: Range<usize>,
        out: impl Fn(&Plays) -> bool,
    ) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for bar in range {
            if out(form.plays(bar)) {
                match runs.last_mut() {
                    Some((first, len)) if *first + *len == bar => *len += 1,
                    _ => runs.push((bar, 1)),
                }
            }
        }
        runs
    }

    #[test]
    fn every_lane_layer_and_chair_sits_at_its_index() {
        // `name` reads a lane's or a layer's name, `Plays` a layer and a score
        // a chair's comp, at its discriminant, which must be its place
        for (i, lane) in Lane::ALL.into_iter().enumerate() {
            assert_eq!(lane as usize, i, "{lane:?}");
            assert_eq!(lane.name(), Lane::NAMES[i]);
        }
        for (i, layer) in Layer::ALL.into_iter().enumerate() {
            assert_eq!(layer as usize, i, "{layer:?}");
        }
        for (i, chair) in Chair::ALL.into_iter().enumerate() {
            assert_eq!(chair as usize, i, "{chair:?}");
        }
    }

    #[test]
    fn every_form_is_well_formed() {
        for (name, form) in forms() {
            assert_eq!(
                (form.starts_on() + form.intro()) % GEN_LOOP_BARS,
                0,
                "body off loop bar 0: {name}"
            );
            assert_eq!(form.body() % PHRASE_BARS, 0, "a phrase cut short: {name}");
            let last = form.bars() - 1;
            for bar in 0..form.bars() {
                let silent = form.rings_out() && bar == last;
                assert_eq!(
                    form.plays(bar).has(Layer::Pad),
                    !silent,
                    "bar {bar}: {name}"
                );
                if bar > 0 && !silent && form.plays(bar) != form.plays(bar - 1) {
                    let into = (bar + GEN_LOOP_BARS - form.intro()) % HALF_PHRASE;
                    assert_eq!(into, 0, "a change off the line at {bar}: {name}");
                }
            }
            if let Some(dip) = form.dip() {
                assert_eq!(dip + 1, rest_bars(&form).start, "{name}");
                assert!(form.plays(dip).has(Layer::Drums), "a dip on a rest: {name}");
            }
        }
    }

    /// The plan a listener follows: the kit enters with the body, it and the
    /// bass may rest two phrases in, or one in a three-phrase body, whichever
    /// do leaving and returning together, and it plays the body out.
    #[test]
    fn the_kit_and_the_bass_enter_rest_and_return_on_the_songs_plan() {
        let mut rested = BTreeSet::new();
        let mut bass_enters = BTreeSet::new();
        for (name, form) in forms() {
            let [intro, body, outro] = form.parts();
            let out = |layer: Layer, bars: Range<usize>| stretches(&form, bars, |p| !p.has(layer));
            assert!(
                intro.clone().all(|bar| !form.plays(bar).has(Layer::Drums)),
                "a kit in the intro: {name}"
            );
            let enters = (0..form.bars())
                .find(|&bar| form.plays(bar).has(Layer::Bass))
                .expect("a bass enters");
            assert!(
                enters + HALF_PHRASE >= body.start && enters <= body.start + HALF_PHRASE,
                "the bass enters at {enters}: {name}"
            );
            bass_enters.insert(enters.cmp(&body.start));
            let kit = out(Layer::Drums, body.clone());
            let bass = out(Layer::Bass, enters.max(body.start)..body.end);
            let place = rest_bars(&form);
            let before_rest = if form.body() / PHRASE_BARS > 3 { 16 } else { 8 };
            assert_eq!(
                place.start - body.start,
                before_rest,
                "the band plays {before_rest} bars before it rests: {name}"
            );
            for &(first, len) in kit.iter().chain(&bass) {
                assert_eq!(first, place.start, "a rest off its place: {name}");
                assert!(
                    [HALF_PHRASE, PHRASE_BARS].contains(&len),
                    "{len} bars: {name}"
                );
                assert!(first + len < body.end, "no return: {name}");
            }
            if !kit.is_empty() && !bass.is_empty() {
                assert_eq!(kit, bass, "they rest apart: {name}");
            }
            rested.insert((kit.len(), bass.len()));
            // a kit that leaves with the body stays gone
            let band = outro.clone().all(|bar| form.plays(bar).whole());
            assert!(
                band || outro.clone().all(|bar| !form.plays(bar).has(Layer::Drums)),
                "the kit comes and goes in the outro: {name}"
            );
        }
        assert_eq!(rested.len(), 4, "a rest no form takes: {rested:?}");
        assert_eq!(
            bass_enters.len(),
            3,
            "an entry no bass makes: {bass_enters:?}"
        );
    }

    /// A song opens on its keys, at their own level or through an edge, or on
    /// the band at once. It closes on its keys the same ways, with its bass or
    /// without, on the band through a fade, on a chord that rings out, or on a
    /// last bar that stops.
    #[test]
    fn a_song_opens_and_closes_each_way_the_tables_hold() {
        let (mut opens, mut closes) = (BTreeSet::new(), BTreeSet::new());
        let mut bass_stays = BTreeSet::new();
        for (name, form) in forms() {
            let [intro, _, outro] = form.parts();
            opens.insert(if intro.is_empty() {
                assert!(form.plays(0).has(Layer::Drums), "no kit opens: {name}");
                format!("the band, {:?}", form.intro_edge())
            } else {
                format!("the keys, {:?}", form.intro_edge())
            });
            let close = if form.rings_out() {
                "a chord"
            } else if outro.is_empty() {
                "nothing"
            } else if form.plays(outro.start).has(Layer::Drums) {
                "the band"
            } else {
                bass_stays.insert(form.plays(outro.start).has(Layer::Bass));
                "the keys"
            };
            closes.insert(format!("{close}, {:?}", form.outro_edge()));
        }
        assert!(
            opens.iter().eq([
                "the band, None",
                "the keys, None",
                "the keys, Some(Fade)",
                "the keys, Some(Filter)",
            ]),
            "{opens:?}"
        );
        assert!(
            closes.iter().eq([
                "a chord, None",
                "nothing, None",
                "the band, Some(Fade)",
                "the keys, None",
                "the keys, Some(Fade)",
                "the keys, Some(Filter)",
            ]),
            "{closes:?}"
        );
        assert!(
            bass_stays.iter().eq([&false, &true]),
            "the bass plays on with the keys: {bass_stays:?}"
        );
    }

    /// The lead enters on a line: with the intro, with the body, or half a
    /// phrase or a phrase into it, or where a rest it sits out from its entry
    /// ends, and after that it leaves only for the rest's span. The comp plays
    /// the whole intro and body, handed to its song's second comp for that
    /// span, or from it to the song's end.
    #[test]
    fn the_lead_and_the_comp_move_on_the_bodys_lines() {
        let (mut with_intro, mut late, mut rests, mut handed, mut kept) = (0, 0, 0, 0, 0);
        for (name, form) in forms() {
            let [intro, body, _] = form.parts();
            let place = rest_bars(&form);
            let ends = [place.start + HALF_PHRASE, place.end];
            assert!(
                (0..body.end).all(|bar| form.plays(bar).has(Layer::Comp)),
                "the comp out before the outro: {name}"
            );
            let sung = stretches(&form, 0..form.bars(), |p| p.has(Layer::Lead));
            let enters = sung.first().expect("a lead sings").0;
            with_intro += usize::from(!intro.is_empty() && enters == 0);
            late += usize::from(enters > body.start);
            assert!(
                enters == 0
                    || (body.start..=body.start + PHRASE_BARS).contains(&enters)
                    || ends.contains(&enters),
                "the lead enters at {enters}: {name}"
            );
            for &(first, len) in &stretches(&form, enters..body.end, |p| !p.has(Layer::Lead)) {
                assert_eq!(first, place.start, "the lead leaves off the rest: {name}");
                assert!(ends.contains(&(first + len)), "{len} bars: {name}");
                rests += 1;
            }
            let second = stretches(&form, 0..form.bars(), |p| p.chair() == Chair::Second);
            assert!(second.len() <= 1, "the comp passes twice: {name}");
            if let Some(&(first, len)) = second.first() {
                let end = first + len;
                assert_eq!(first, place.start, "the comp passes off the rest: {name}");
                assert!(
                    ends.contains(&end) || end == form.bars(),
                    "the comp comes back at {end}: {name}"
                );
                handed += 1;
                kept += usize::from(end == form.bars());
            }
        }
        // the sweep draws every move, a hand-off handed back among them, so
        // each rule above is proven
        let back = handed - kept;
        assert!(
            [with_intro, late, rests, handed, kept, back]
                .iter()
                .all(|&n| n > 0),
            "{with_intro} with the intro, {late} late, {rests} resting, {handed} handed, \
             {kept} kept, {back} handed back"
        );
    }

    /// Sleep's lead never moves apart from its keys (`SLEEP`'s `lead_entries`
    /// says why).
    #[test]
    fn sleeps_lead_plays_wherever_its_keys_play() {
        for seed in 0..FORMS {
            let form = arrange(seed, &composer().song.form);
            for bar in 0..form.bars() {
                let plays = form.plays(bar);
                assert_eq!(
                    plays.has(Layer::Lead),
                    plays.has(Layer::Comp),
                    "seed {seed}, bar {bar}: {form}"
                );
            }
        }
    }

    /// A beatless intro's lead plays, whatever its entry held out of it.
    #[test]
    fn a_beatless_intros_lead_plays() {
        let mut held = 0;
        for (name, form) in forms() {
            let [intro, ..] = form.parts();
            let beatless = form.clone().beatless();
            for bar in intro {
                let (drawn, beatless) = (form.plays(bar), beatless.plays(bar));
                held += usize::from(!drawn.has(Layer::Lead));
                assert_eq!(
                    beatless.layers,
                    drawn.with(Layer::Lead, true).layers,
                    "bar {bar}: {name}"
                );
            }
        }
        assert!(held > 0, "no intro held its lead out");
    }

    #[test]
    fn a_draw_takes_each_row_of_a_table_by_its_weight() {
        fn weights<T>(table: &[(T, u32)]) -> Vec<u32> {
            table.iter().map(|&(_, w)| w).collect()
        }
        for weights in [weights(&INTRO_BARS), weights(&OUTRO_KINDS)] {
            let total: u32 = weights.iter().sum();
            let mut below = 0;
            for (row, &w) in weights.iter().enumerate() {
                // half a unit inside each edge of the row's band
                for at in [below as f32 + 0.5, (below + w) as f32 - 0.5] {
                    let u = at / total as f32;
                    assert_eq!(band(u, &weights), row, "row {row} of {weights:?} at {u}");
                }
                below += w;
            }
        }
    }

    /// Seeds 0..64's forms, every row and edge: a change to the grammar, its
    /// weights or its draw order moves this, a sound change, never a test fix.
    #[test]
    fn every_seed_arranges_the_form_it_did() {
        let mut words = Vec::new();
        let drawn = (0..64).flat_map(|seed| drawn_styles().map(move |drawn| (seed, drawn)));
        for (seed, (_, chances)) in drawn {
            let form = arrange(seed, &chances.form);
            words.extend([form.intro(), form.body(), form.outro()].map(|n| n as u64));
            for p in &form.plays {
                let bits = Lane::ALL.map(|lane| p.strikes(lane));
                words.push(bits.iter().fold(0, |w, &b| w << 1 | u64::from(b)));
                words.push(p.chair() as u64);
            }
            let edge = |edge: Option<Edge>| edge.map_or(0, |edge| edge as u64 + 1);
            words.extend([edge(form.intro_edge()), edge(form.outro_edge())]);
            words.push(form.dip().map_or(u64::MAX, |d| d as u64));
        }
        assert_golden(words, FORM_GOLDEN);
    }

    const FORM_GOLDEN: u64 = 0xf3aa_575b_3093_f362;

    #[test]
    fn a_form_prints_its_parts() {
        assert_eq!(Form::plain().to_string(), "intro 0 · body 32 · outro 0");
        let mut cut = Form::plain();
        for bar in [3, 5, 6, 7] {
            cut.plays[bar].set(Layer::Drums, false);
        }
        assert_eq!(
            cut.to_string(),
            "intro 0 · body 32: drums 3, drums 5-7 · outro 0"
        );
        for bar in &mut cut.plays[8..16] {
            bar.chair = Chair::Second;
        }
        assert_eq!(
            cut.to_string(),
            "intro 0 · body 32: drums 3, drums 5-7 · outro 0 · handed 8-15"
        );
        cut.plays[20].chair = Chair::Second;
        assert_eq!(
            cut.to_string(),
            "intro 0 · body 32: drums 3, drums 5-7 · outro 0 · handed 8-15, 20"
        );
    }

    #[test]
    fn songs_span_a_form_only_where_one_mutes_and_one_fades_or_filters() {
        let phrase = End::new(PHRASE_BARS, None);
        // a hand-off mutes no layer, and an end with no edge fades or filters none
        let mut whole = Form {
            intro: phrase,
            outro: Outro::Ends(phrase),
            ..Form::plain()
        };
        whole.plays[7].set_chair(Chair::Second);
        let mut mutes = whole.clone();
        mutes.plays[7].set(Layer::Drums, false);
        let fades_in = whole.clone().with_edges(Some(Edge::Fade), None);
        let filters_out = whole.clone().with_edges(None, Some(Edge::Filter));
        let dips = Form {
            dip: Some(0),
            ..whole.clone()
        };

        for edged in [&fades_in, &filters_out, &dips] {
            // two of each: a second one must not cancel the first
            assert_eq!(
                spans_a_form([&mutes, &mutes, edged, edged]),
                Ok(()),
                "{edged}"
            );
            let e = spans_a_form([&whole, edged]).unwrap_err();
            assert!(e.starts_with("no song mutes a layer"), "{edged}: {e}");
        }
        let e = spans_a_form([&whole, &mutes]).unwrap_err();
        assert!(e.starts_with("no song fades or filters"), "{e}");
    }
}
