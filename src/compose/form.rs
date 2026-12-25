//! A song's FORM: its intro, its body and its outro, how the two ends fade or
//! filter, the bar it goes dull in, and which of its two comps plays each bar.
//! Its file says them.

use std::fmt;
use std::ops::Range;

use super::Chair;

/// Bars in a phrase: what a song's tails rest within and its lengths are dealt
/// in.
pub(crate) const PHRASE_BARS: usize = 8;

/// How a song's intro or outro moves its lanes' level or colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    /// The music lanes' level rises across the intro, or falls across the outro.
    Fade,
    /// The low-pass on the lanes its style filters opens across the intro, or
    /// closes across the outro.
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

/// A song's intro or its outro. No bars is the body's first bar being the
/// song's, or its last.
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
}

/// One song's form: an intro, a body and an outro, each bar naming the comp that
/// plays in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    intro: End,
    outro: End,
    /// The bar the lanes its style filters low-pass in, if any.
    dip: Option<usize>,
    chairs: Vec<Chair>,
}

impl Form {
    /// The form whose bars are `chairs`, the comp of each, its intro and its
    /// outro each a count of them and what moves them.
    pub(super) fn new(
        intro: (usize, Option<Edge>),
        outro: (usize, Option<Edge>),
        dip: Option<usize>,
        chairs: Vec<Chair>,
    ) -> Self {
        Self {
            intro: End::new(intro.0, intro.1),
            outro: End::new(outro.0, outro.1),
            dip,
            chairs,
        }
    }

    /// Bars in the song.
    pub fn bars(&self) -> usize {
        self.chairs.len()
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
        self.outro.bars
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
        self.outro.edge
    }

    /// The song bar the lanes its style filters low-pass in, if any.
    pub(crate) fn dip(&self) -> Option<usize> {
        self.dip
    }

    /// Which of its song's comps plays song bar `bar`.
    pub(crate) fn chair(&self, bar: usize) -> Chair {
        self.chairs[bar]
    }

    /// Whether the form fades or filters somewhere: an edge or a dip.
    pub(crate) fn edged(&self) -> bool {
        self.intro_edge().is_some() || self.outro_edge().is_some() || self.dip.is_some()
    }

    /// The form with no edge and no dip.
    pub(crate) fn unedged(self) -> Self {
        Self {
            intro: End::new(self.intro.bars, None),
            outro: End::new(self.outro.bars, None),
            dip: None,
            ..self
        }
    }

    /// Puts `chair`'s comp in `bars`.
    #[cfg(test)]
    pub(crate) fn seat(&mut self, chair: Chair, bars: Range<usize>) {
        self.chairs[bars].fill(chair);
    }

    /// The form of `bars` bars that no edge or dip moves, its song's first comp
    /// in every one.
    #[cfg(test)]
    pub(crate) fn plain(bars: usize) -> Self {
        Self::new((0, None), (0, None), None, vec![Chair::First; bars])
    }
}

/// Whether `forms` span a form: a proof over songs that hand no comp on, or
/// that no edge moves, proves nothing of one.
///
/// # Errors
///
/// If no form of `forms` plays its song's second comp, or none fades or filters.
pub fn spans_a_form<'a>(forms: impl IntoIterator<Item = &'a Form>) -> Result<(), String> {
    let (mut hands, mut edged, mut seen) = (false, false, Vec::new());
    for form in forms {
        hands |= form.chairs.contains(&Chair::Second);
        edged |= form.edged();
        seen.push(form.to_string());
    }
    match (hands, edged) {
        (true, true) => Ok(()),
        (false, _) => Err(format!("no song hands its comp on: {seen:?}")),
        (true, false) => Err(format!("no song fades or filters: {seen:?}")),
    }
}

/// Each part's bar count and edge, then its dip's bar, then the bars its song's
/// second comp plays: `intro 4 · body 40 · outro 4 fade · dip 23 · handed 20-27`.
impl fmt::Display for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let edge = |edge: Option<Edge>| edge.map_or(String::new(), |edge| format!(" {edge}"));
        write!(
            f,
            "intro {}{} · body {} · outro {}{}",
            self.intro(),
            edge(self.intro_edge()),
            self.body(),
            self.outro(),
            edge(self.outro_edge())
        )?;
        if let Some(dip) = self.dip() {
            write!(f, " · dip {dip}")?;
        }
        let handed: Vec<usize> = (0..self.bars())
            .filter(|&bar| self.chair(bar) == Chair::Second)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_prints_its_parts() {
        let mut form = Form::plain(32);
        assert_eq!(form.to_string(), "intro 0 · body 32 · outro 0");
        form.seat(Chair::Second, 8..16);
        assert_eq!(
            form.to_string(),
            "intro 0 · body 32 · outro 0 · handed 8-15"
        );
        form.seat(Chair::Second, 20..21);
        let ends = [(4, Some(Edge::Filter)), (8, Some(Edge::Fade))];
        let form = Form::new(ends[0], ends[1], Some(11), form.chairs);
        assert_eq!(
            form.to_string(),
            "intro 4 filter · body 20 · outro 8 fade · dip 11 · handed 8-15, 20"
        );
        assert_eq!(
            form.unedged().to_string(),
            "intro 4 · body 20 · outro 8 · handed 8-15, 20"
        );
    }

    #[test]
    fn songs_span_a_form_only_where_one_hands_on_and_one_fades_or_filters() {
        // an end with no edge fades or filters none
        let ends = [(PHRASE_BARS, None); 2];
        let whole = Form::new(ends[0], ends[1], None, vec![Chair::First; 32]);
        let mut hands = whole.clone();
        hands.seat(Chair::Second, 7..8);
        let fades_in = Form {
            intro: End::new(PHRASE_BARS, Some(Edge::Fade)),
            ..whole.clone()
        };
        let filters_out = Form {
            outro: End::new(PHRASE_BARS, Some(Edge::Filter)),
            ..whole.clone()
        };
        let dips = Form {
            dip: Some(0),
            ..whole.clone()
        };

        for edged in [&fades_in, &filters_out, &dips] {
            // two of each: a second one must not cancel the first
            assert_eq!(
                spans_a_form([&hands, &hands, edged, edged]),
                Ok(()),
                "{edged}"
            );
            let e = spans_a_form([&whole, edged]).unwrap_err();
            assert!(e.starts_with("no song hands its comp on"), "{edged}: {e}");
        }
        let e = spans_a_form([&whole, &hands]).unwrap_err();
        assert!(e.starts_with("no song fades or filters"), "{e}");
    }
}
