//! A song's FORM: its intro, its body and its outro, which of its two ends fade,
//! where its filter shuts and opens, and which of its two comps plays each bar.
//! Its file says them.

use std::fmt;
use std::ops::Range;

use super::{Chair, SIXTEENTHS_PER_BAR};

/// Bars in a phrase: what a song's tails rest within and its lengths are dealt
/// in.
pub(crate) const PHRASE_BARS: usize = 8;

/// A song's intro or its outro. No bars is the body's first bar being the
/// song's, or its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct End {
    pub(super) bars: usize,
    /// Whether the music lanes' level rises across it, an intro, or falls, an
    /// outro.
    pub(super) fades: bool,
}

impl End {
    pub(super) const NONE: Self = Self {
        bars: 0,
        fades: false,
    };
}

/// A point of the curve a song's filter follows: the 16th of the song it stands
/// on, the line the song ends on among them, and the corner it has there, in
/// hertz, or none where it stands open, at each lane's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FilterPoint {
    pub(crate) step: usize,
    pub(crate) corner_hz: Option<f32>,
}

/// One song's form: an intro, a body and an outro, each bar naming the comp that
/// plays in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    intro: End,
    outro: End,
    /// Its filter's points, each on a later 16th than the one before, or none
    /// where it stands open throughout.
    filter: Vec<FilterPoint>,
    chairs: Vec<Chair>,
}

impl Form {
    /// The form whose bars are `chairs`, the comp of each, its intro and its
    /// outro each a count of them.
    pub(super) fn new(
        intro: End,
        outro: End,
        filter: Vec<FilterPoint>,
        chairs: Vec<Chair>,
    ) -> Self {
        Self {
            intro,
            outro,
            filter,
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

    /// Whether the music lanes' level rises across the intro.
    pub(crate) fn fades_in(&self) -> bool {
        self.intro.fades
    }

    /// Whether the music lanes' level falls across the outro.
    pub(crate) fn fades_out(&self) -> bool {
        self.outro.fades
    }

    /// Its filter's points, in order: its corner moves straight in octaves from
    /// each to the next, and holds before the first and after the last.
    pub(crate) fn filter(&self) -> &[FilterPoint] {
        &self.filter
    }

    /// Which of its song's comps plays song bar `bar`.
    pub(crate) fn chair(&self, bar: usize) -> Chair {
        self.chairs[bar]
    }

    /// Whether the form fades or filters somewhere.
    pub(crate) fn edged(&self) -> bool {
        self.fades_in() || self.fades_out() || !self.filter.is_empty()
    }

    /// The form with no fade and no filter.
    pub(crate) fn unedged(self) -> Self {
        let level = |end: End| End {
            fades: false,
            ..end
        };
        Self {
            intro: level(self.intro),
            outro: level(self.outro),
            filter: Vec::new(),
            ..self
        }
    }

    /// Puts `chair`'s comp in `bars`.
    #[cfg(test)]
    pub(crate) fn seat(&mut self, chair: Chair, bars: Range<usize>) {
        self.chairs[bars].fill(chair);
    }

    /// The form of `bars` bars that neither fades nor filters, its song's first
    /// comp in every one.
    #[cfg(test)]
    pub(crate) fn plain(bars: usize) -> Self {
        Self::new(End::NONE, End::NONE, Vec::new(), vec![Chair::First; bars])
    }
}

/// Whether `forms` span a form: a proof over songs that hand no comp on, or
/// that neither fade nor filter, proves nothing of one.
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

/// Each part's bar count and whether it fades, then its filter's points, each by
/// its bar and its 16th there, then the bars its song's second comp plays:
/// `intro 4 · body 40 · outro 4 fade · filter 0:0 800, 4:0 open · handed 20-27`.
impl fmt::Display for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fade = |fades: bool| if fades { " fade" } else { "" };
        write!(
            f,
            "intro {}{} · body {} · outro {}{}",
            self.intro(),
            fade(self.fades_in()),
            self.body(),
            self.outro(),
            fade(self.fades_out())
        )?;
        let mut sep = " · filter";
        for FilterPoint { step, corner_hz } in self.filter() {
            let (bar, step) = (step / SIXTEENTHS_PER_BAR, step % SIXTEENTHS_PER_BAR);
            write!(f, "{sep} {bar}:{step} {}", corner_name(*corner_hz))?;
            sep = ",";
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

/// A filter's corner as a file says it: its hertz, or `open`.
pub(super) fn corner_name(corner_hz: Option<f32>) -> String {
    corner_hz.map_or(OPEN.to_owned(), |hz| hz.to_string())
}

/// What a file says of a filter that stands open.
pub(super) const OPEN: &str = "open";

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

    /// Shut to 800 Hz at `from`, open again at `to`, each a 16th of the song.
    fn shut(from: usize, to: usize) -> [FilterPoint; 2] {
        [(from, Some(800.0)), (to, None)].map(|(step, corner_hz)| FilterPoint { step, corner_hz })
    }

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
        let [intro, outro] = [(4, false), (8, true)].map(|(bars, fades)| End { bars, fades });
        let form = Form::new(intro, outro, shut(0, 4 * 16 + 2).to_vec(), form.chairs);
        assert_eq!(
            form.to_string(),
            "intro 4 · body 20 · outro 8 fade · filter 0:0 800, 4:2 open · handed 8-15, 20"
        );
        assert_eq!(
            form.unedged().to_string(),
            "intro 4 · body 20 · outro 8 · handed 8-15, 20"
        );
    }

    #[test]
    fn songs_span_a_form_only_where_one_hands_on_and_one_fades_or_filters() {
        let end = |fades| End {
            bars: PHRASE_BARS,
            fades,
        };
        // a plain end fades none
        let whole = Form::new(end(false), end(false), Vec::new(), vec![Chair::First; 32]);
        let mut hands = whole.clone();
        hands.seat(Chair::Second, 7..8);
        let fades_in = Form {
            intro: end(true),
            ..whole.clone()
        };
        let fades_out = Form {
            outro: end(true),
            ..whole.clone()
        };
        let filters = Form {
            filter: shut(0, 1).to_vec(),
            ..whole.clone()
        };

        for edged in [&fades_in, &fades_out, &filters] {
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
