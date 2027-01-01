//! Who plays when in a song a seed deals its writer.
//!
//! The plan is one a listener can follow, the playlists' own (LOFI-BIBLE R11):
//! the keys alone, the band, a rest two phrases in, or one in a three-phrase
//! body, the band back, the keys alone. Its weights are their tracks' counts, but
//! where a const or a style says otherwise.

use super::form::{End, PHRASE_BARS};
use super::{
    Chair, FilterPoint, Form, GEN_LOOP_BARS, SIXTEENTHS_PER_BAR, STEPS_PER_BEAT, Stage, chance,
    kind,
};

/// What an arrangement brings in and takes out: R11's layers, its keys split into
/// the lead and the comp, which enter and leave apart.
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
}

/// Which layers strike in one bar, each at its index in [`Layer::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plays([bool; Layer::ALL.len()]);

impl Plays {
    const ALL: Self = Self([true; Layer::ALL.len()]);

    /// The bed alone: the pad's chords.
    const BED: Self = Self([false; Layer::ALL.len()]).with(Layer::Pad, true);

    /// R11's keys: the lead and the comp.
    const KEYS: Self = Self([false; Layer::ALL.len()])
        .with(Layer::Lead, true)
        .with(Layer::Comp, true);

    /// These layers, with `layer` striking or not.
    const fn with(mut self, layer: Layer, strikes: bool) -> Self {
        self.0[layer as usize] = strikes;
        self
    }

    /// Whether `layer` strikes.
    const fn has(self, layer: Layer) -> bool {
        self.0[layer as usize]
    }

    /// Sets whether `layer` strikes.
    fn set(&mut self, layer: Layer, strikes: bool) {
        *self = self.with(layer, strikes);
    }
}

/// A song's form, and who plays in each of its bars.
pub(super) struct Arrangement {
    pub(super) form: Form,
    plays: Vec<Plays>,
}

impl Arrangement {
    /// Whether `layer` plays song bar `bar`.
    pub(super) fn strikes(&self, bar: usize, layer: Layer) -> bool {
        self.plays[bar].has(layer)
    }

    /// The bar of the seed's loop that song bar `bar` plays. The intro ends where
    /// the loop does, so the body starts on its first.
    pub(super) fn loop_bar(&self, bar: usize) -> usize {
        (bar + GEN_LOOP_BARS - self.form.intro()) % GEN_LOOP_BARS
    }
}

/// How a song closes.
#[derive(Clone, Copy)]
enum Closing {
    /// The keys play the outro, the beat gone.
    Keys,
    /// The pad's bar of the loop after the body, then a bar no layer strikes in,
    /// which outlasts its last chord's tail.
    RingOut,
    /// The band plays to the end through a fade.
    Band,
    /// No outro: the body's last bar is the song's.
    Cold,
}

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

/// How a dealt song's intro or outro moves its lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Fade,
    /// The filter opens from [`DULL_HZ`] across the intro, or shuts to it across
    /// the outro.
    Filter,
}

/// The corner a dealt song's filter shuts to. Opinion: a muffle like Neal's
/// verse piano, "run through a lowpass filter with a roll-off around 800 Hz"
/// (Organised Sound 27(1), 2022, §3.1).
const DULL_HZ: f32 = 800.0;

/// The bass plays on with the keys with this chance: of the playlists' tracks
/// that end on their keys and hold a bass, those whose bass outlasts the kit
/// (R11).
const BASS_STAYS_P: f32 = 22.0 / 116.0;

/// A ring-out's bars.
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

/// A song's filter shuts over the bar before its [`rest_phrase`] with this
/// chance: the archive.org corpus's tracks that filter mid-track (R11).
const DIP_P: f32 = 0.2;

/// How long a dip takes to shut, and to open again after its bar (opinion).
const DIP_STEPS: usize = STEPS_PER_BEAT;

/// Where the lead enters.
#[derive(Clone, Copy)]
pub(crate) enum LeadEntry {
    /// With the intro.
    Intro,
    /// This many bars into the body.
    Body(usize),
}

/// The chances a seed draws an arrangement by that are its style's own; the rest
/// of the grammar is every style's.
pub(crate) struct FormChances {
    /// The body's phrases, each count with its weight.
    pub(crate) phrases: &'static [(usize, u32)],
    /// How an intro comes in, each way with its weight.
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

/// Song seed `seed`'s arrangement by `chances`, from its own stream. Every
/// draw is made whether or not its branch applies, so a change to one row of the
/// grammar moves no other row's draws.
pub(super) fn arrange(seed: u64, chances: &FormChances) -> Arrangement {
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
    // the pad waits for the band (R11)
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
            let keys = Plays::KEYS
                .with(Layer::Pad, true)
                .with(Layer::Bass, bass_stays);
            plays.resize(body.end + outro_bars, keys);
            End {
                bars: outro_bars,
                fades: outro_edge == Some(Edge::Fade),
            }
        }
        Closing::RingOut => {
            plays.extend(RING_OUT);
            End {
                bars: RING_OUT.len(),
                fades: false,
            }
        }
        Closing::Band => {
            plays.resize(body.end + HALF_PHRASE, Plays::ALL);
            End {
                bars: HALF_PHRASE,
                fades: true,
            }
        }
        Closing::Cold => End::NONE,
    };
    let mut chairs = vec![Chair::First; plays.len()];
    if hands_off {
        let end = if hand_kept { plays.len() } else { rest.end };
        chairs[rest.start..end].fill(Chair::Second);
    }
    let mut filter = Vec::new();
    let mut point = |bar: usize, step: usize, corner_hz: Option<f32>| {
        let step = bar * SIXTEENTHS_PER_BAR + step;
        filter.push(FilterPoint { step, corner_hz });
    };
    if intro_edge == Some(Edge::Filter) && intro_bars > 0 {
        point(0, 0, Some(DULL_HZ));
        point(body.start, 0, None);
    }
    if let Some(dip) = dip {
        point(dip, 0, None);
        point(dip, DIP_STEPS, Some(DULL_HZ));
        point(dip + 1, 0, Some(DULL_HZ));
        point(dip + 1, DIP_STEPS, None);
    }
    if matches!(closing, Closing::Keys) && outro_edge == Some(Edge::Filter) {
        point(body.end, 0, None);
        point(plays.len(), 0, Some(DULL_HZ));
    }
    let intro = End {
        bars: intro_bars,
        fades: intro_edge == Some(Edge::Fade) && intro_bars > 0,
    };
    Arrangement {
        form: Form::new(intro, outro, filter, chairs),
        plays,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ops::Range;

    use super::*;
    use crate::compose::{Lane, assert_golden, band};
    use crate::style::{SLEEP, drawn_styles};

    /// How many seeds the sweeps here take.
    const FORMS: u64 = 512;

    /// The arrangements seeds draw, each with what a failure calls it.
    fn songs() -> impl Iterator<Item = (String, Arrangement)> {
        drawn_styles().flat_map(|(style, chances)| {
            (0..FORMS).map(move |seed| {
                let song = arrange(seed, &chances.form);
                (format!("{style:?} seed {seed}: {}", song.form), song)
            })
        })
    }

    /// Whether `song` ends on a bar no layer strikes in.
    fn rings_out(song: &Arrangement) -> bool {
        song.plays.ends_with(&RING_OUT)
    }

    /// The bars `form`'s rest may take.
    fn rest_bars(form: &Form) -> Range<usize> {
        let start = form.intro() + rest_phrase(form.body() / PHRASE_BARS) * PHRASE_BARS;
        start..start + PHRASE_BARS
    }

    /// The stretches `(first, len)` of the bars of `range` where `holds`.
    fn stretches(range: Range<usize>, holds: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for bar in range {
            if holds(bar) {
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
        // `name` reads a lane's name, `Plays` a layer and a score a chair's
        // comp, at its discriminant, which must be its place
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
    fn every_arrangement_is_well_formed() {
        for (name, song) in songs() {
            let form = &song.form;
            let first = song.loop_bar(form.intro());
            assert_eq!(first, 0, "body off loop bar 0: {name}");
            assert_eq!(form.body() % PHRASE_BARS, 0, "a phrase cut short: {name}");
            let last = form.bars() - 1;
            for bar in 0..form.bars() {
                let silent = rings_out(&song) && bar == last;
                let waits = bar < form.intro();
                assert_eq!(
                    song.plays[bar].has(Layer::Pad),
                    !silent && !waits,
                    "bar {bar}: {name}"
                );
                if bar > 0 {
                    let next = (song.loop_bar(bar - 1) + 1) % GEN_LOOP_BARS;
                    assert_eq!(song.loop_bar(bar), next, "the loop jumps at {bar}: {name}");
                }
                if bar > 0 && !silent && song.plays[bar] != song.plays[bar - 1] {
                    let into = song.loop_bar(bar) % HALF_PHRASE;
                    assert_eq!(into, 0, "a change off the line at {bar}: {name}");
                }
            }
            let steps: Vec<usize> = form.filter().iter().map(|point| point.step).collect();
            assert!(steps.is_sorted_by(|a, b| a < b), "{name}");
            // shut within the body, a dealt filter opens as the rest begins
            let [_, body, _] = form.parts();
            let mut shut = (form.filter().iter())
                .filter(|point| point.corner_hz.is_some())
                .map(|point| point.step / SIXTEENTHS_PER_BAR);
            if let Some(dip) = shut.find(|bar| body.contains(bar)) {
                assert_eq!(dip + 1, rest_bars(form).start, "{name}");
                assert!(song.plays[dip].has(Layer::Drums), "a dip on a rest: {name}");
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
        for (name, song) in songs() {
            let form = &song.form;
            let [intro, body, outro] = form.parts();
            let out = |layer: Layer, bars: Range<usize>| {
                stretches(bars, |bar| !song.plays[bar].has(layer))
            };
            assert!(
                intro.clone().all(|bar| !song.plays[bar].has(Layer::Drums)),
                "a kit in the intro: {name}"
            );
            let enters = (0..form.bars())
                .find(|&bar| song.plays[bar].has(Layer::Bass))
                .expect("a bass enters");
            assert!(
                enters + HALF_PHRASE >= body.start && enters <= body.start + HALF_PHRASE,
                "the bass enters at {enters}: {name}"
            );
            bass_enters.insert(enters.cmp(&body.start));
            let kit = out(Layer::Drums, body.clone());
            let bass = out(Layer::Bass, enters.max(body.start)..body.end);
            let place = rest_bars(form);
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
            let band = outro.clone().all(|bar| song.plays[bar] == Plays::ALL);
            assert!(
                band || outro.clone().all(|bar| !song.plays[bar].has(Layer::Drums)),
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
        let edge = |form: &Form, bars: Range<usize>, fades| {
            let [start, end] = [bars.start, bars.end].map(|bar| bar * SIXTEENTHS_PER_BAR);
            let filters = form.filter().windows(2).any(|pair| {
                let moves = pair[0].corner_hz != pair[1].corner_hz;
                moves && pair[0].step < end && pair[1].step > start
            });
            match (fades, filters) {
                (false, false) => "level",
                (true, false) => "fades",
                (false, true) => "filters",
                (true, true) => "fades and filters",
            }
        };
        let (mut opens, mut closes) = (BTreeSet::new(), BTreeSet::new());
        let mut bass_stays = BTreeSet::new();
        for (name, song) in songs() {
            let form = &song.form;
            let [intro, _, outro] = form.parts();
            let open = if intro.is_empty() {
                assert!(song.plays[0].has(Layer::Drums), "no kit opens: {name}");
                "the band"
            } else {
                "the keys"
            };
            opens.insert((open, edge(form, intro, form.fades_in())));
            let close = if rings_out(&song) {
                "a chord"
            } else if outro.is_empty() {
                "nothing"
            } else if song.plays[outro.start].has(Layer::Drums) {
                "the band"
            } else {
                bass_stays.insert(song.plays[outro.start].has(Layer::Bass));
                "the keys"
            };
            closes.insert((close, edge(form, outro, form.fades_out())));
        }
        assert!(
            opens.iter().eq(&[
                ("the band", "level"),
                ("the keys", "fades"),
                ("the keys", "filters"),
                ("the keys", "level"),
            ]),
            "{opens:?}"
        );
        assert!(
            closes.iter().eq(&[
                ("a chord", "level"),
                ("nothing", "level"),
                ("the band", "fades"),
                ("the keys", "fades"),
                ("the keys", "filters"),
                ("the keys", "level"),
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
        for (name, song) in songs() {
            let form = &song.form;
            let [intro, body, _] = form.parts();
            let place = rest_bars(form);
            let ends = [place.start + HALF_PHRASE, place.end];
            assert!(
                (0..body.end).all(|bar| song.plays[bar].has(Layer::Comp)),
                "the comp out before the outro: {name}"
            );
            let sung = stretches(0..form.bars(), |bar| song.plays[bar].has(Layer::Lead));
            let enters = sung.first().expect("a lead sings").0;
            with_intro += usize::from(!intro.is_empty() && enters == 0);
            late += usize::from(enters > body.start);
            assert!(
                enters == 0
                    || (body.start..=body.start + PHRASE_BARS).contains(&enters)
                    || ends.contains(&enters),
                "the lead enters at {enters}: {name}"
            );
            let left = stretches(enters..body.end, |bar| !song.plays[bar].has(Layer::Lead));
            for &(first, len) in &left {
                assert_eq!(first, place.start, "the lead leaves off the rest: {name}");
                assert!(ends.contains(&(first + len)), "{len} bars: {name}");
                rests += 1;
            }
            let second = stretches(0..form.bars(), |bar| form.chair(bar) == Chair::Second);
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
        let chances = (SLEEP.draft.as_ref()).expect("a seed draws sleep's drafts");
        for seed in 0..FORMS {
            let song = arrange(seed, &chances.form);
            for (bar, plays) in song.plays.iter().enumerate() {
                assert_eq!(
                    plays.has(Layer::Lead),
                    plays.has(Layer::Comp),
                    "seed {seed}, bar {bar}: {}",
                    song.form
                );
            }
        }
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

    /// Seeds 0..64's forms, every row and edge: a change to the grammar or its
    /// draw order moves this, and with it what every draft deals. A weight can
    /// be a few tracks off and move none of them.
    #[test]
    fn every_seed_arranges_the_form_it_did() {
        let mut words = Vec::new();
        let drawn = (0..64).flat_map(|seed| drawn_styles().map(move |drawn| (seed, drawn)));
        for (seed, (_, chances)) in drawn {
            let song = arrange(seed, &chances.form);
            let form = &song.form;
            words.extend([form.intro(), form.body(), form.outro()].map(|n| n as u64));
            for bar in 0..form.bars() {
                let bits = Layer::ALL.map(|layer| song.strikes(bar, layer));
                words.push(bits.iter().fold(0, |w, &b| w << 1 | u64::from(b)));
                words.push(form.chair(bar) as u64);
            }
            words.extend([form.fades_in(), form.fades_out()].map(u64::from));
            for point in form.filter() {
                let corner = point
                    .corner_hz
                    .map_or(u64::MAX, |hz| u64::from(hz.to_bits()));
                words.extend([point.step as u64, corner]);
            }
        }
        assert_golden(words, FORM_GOLDEN);
    }

    const FORM_GOLDEN: u64 = 0x0156_234c_fba4_311e;
}
