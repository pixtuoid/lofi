//! A seed's song as its writer is given it, in the file they fill in: the
//! header, the chords and the drums the seed draws, and who plays when. It has
//! none of the notes the seed composes, which the writer hasn't heard.

use super::desk::bars_named;
use super::form::arrange;
use super::harmony::MINOR_THIRD;
use super::song::{MOST_SHARPS, pitch_name, sharps, symbol};
use super::{Chair, DrumKind, Edge, GEN_LOOP_BARS, Lane, SIXTEENTHS_PER_BAR, Stage, composed};
use crate::style::Style;

/// `seed`'s song in `style` as a file with its notes yet to be written.
pub(crate) fn draft(style: &'static Style, seed: u64) -> String {
    let (score, harmony) = composed(style, seed);
    let form = arrange(seed, &style.writing.form);
    let drums = &style.writing.drums;
    let groove = drums.groove(&mut Stage::Drums.stream(seed));

    let tonic = score.tonic_pc;
    let minor = (harmony.spans.iter())
        .any(|span| span.chord.root_pc == tonic && span.chord.third == MINOR_THIRD);
    let flats = sharps(tonic, minor) > MOST_SHARPS;
    let hundredths = |x: f32| (x * 100.0).round();
    let [on_beat, off_beat] =
        (groove.touch.hat_gains).map(|gain| hundredths(gain / drums.snare_gain));
    let kit = score.kit;
    let end = |bars: usize, edge: Option<Edge>| match edge {
        Some(Edge::Fade) => format!("{bars} fade"),
        Some(Edge::Filter) => format!("{bars} filter"),
        None => bars.to_string(),
    };
    let [first, second] = score.comps.each_ref().map(|comp| comp.instrument);
    let played = |lane: Lane, chair: Option<Chair>| -> Vec<usize> {
        // a pool of one instrument seats it in both chairs
        let seated = |bar: usize| match chair {
            Some(chair) if first != second => form.plays(bar).chair() == chair,
            chair => chair != Some(Chair::Second),
        };
        (0..form.bars())
            .filter(|&bar| form.plays(bar).strikes(lane) && seated(bar))
            .map(|bar| bar + 1)
            .collect()
    };
    let parts = [
        ("lead", played(Lane::Sparkle, None)),
        ("comp", played(Lane::Comp, Some(Chair::First))),
        ("comp2", played(Lane::Comp, Some(Chair::Second))),
        ("bass", played(Lane::Bass, None)),
        ("pad", played(Lane::Pad, None)),
    ];
    let handed = !parts[2].1.is_empty();

    let mut lines = vec![
        format!(
            "key {} {}",
            pitch_name(tonic, flats),
            if minor { "minor" } else { "major" }
        ),
        format!("tempo {}", score.bpm),
        format!("swing {}", hundredths(groove.touch.swing)),
        format!("lead {}", score.lead_instrument.name()),
        format!("comp {}", first.name()),
    ];
    lines.extend(handed.then(|| format!("comp2 {}", second.name())));
    lines.extend([
        format!("hats {on_beat} {off_beat}"),
        format!("kick-late {}", (groove.touch.kick_lag * 1000.0).round()),
        format!(
            "kit kick {}, snare {} {}, hat {} {}",
            hundredths(kit.kick_fall),
            hundredths(kit.snare_fall),
            hundredths(kit.snare_band),
            hundredths(kit.hat_fall),
            hundredths(kit.hat_band)
        ),
        format!("intro {}", end(form.intro(), form.intro_edge())),
        format!("outro {}", end(form.outro(), form.outro_edge())),
    ]);
    lines.extend(form.dip().map(|bar| format!("dull {}", bar + 1)));
    lines.push(format!("bars {}", form.bars()));
    lines.push(String::new());

    let loop_bar = |bar: usize| (form.starts_on() + bar) % GEN_LOOP_BARS;
    let chords = |bar: usize| {
        let lap = loop_bar(bar) * SIXTEENTHS_PER_BAR;
        let named: Vec<String> = (harmony.spans.iter())
            .filter(|span| (lap..lap + SIXTEENTHS_PER_BAR).contains(&span.steps.start))
            .map(|span| format!("{} {}", span.steps.start - lap, symbol(span.chord, flats)))
            .collect();
        Some(named.join(" | "))
    };
    lines.extend(written("pad", (0..form.bars()).map(chords)));
    lines.push(String::new());
    for (part, kinds) in [
        ("hat", &[DrumKind::Hat, DrumKind::OpenHat][..]),
        ("open", &[DrumKind::OpenHat]),
        ("snare", &[DrumKind::Snare]),
        ("kick", &[DrumKind::Kick]),
    ] {
        let struck = |bar: usize| {
            let strikes = |&step: &usize| {
                (groove.strikes(loop_bar(bar), step)).any(|kind| kinds.contains(&kind))
            };
            let steps: Vec<String> = (0..SIXTEENTHS_PER_BAR)
                .filter(strikes)
                .map(|step| step.to_string())
                .collect();
            let plays = form.plays(bar).strikes(Lane::Drums) && !steps.is_empty();
            plays.then(|| steps.join(" "))
        };
        lines.extend(written(part, (0..form.bars()).map(struck)));
    }
    lines.push(String::new());
    lines.extend(
        (parts.into_iter())
            .filter(|(_, bars)| !bars.is_empty())
            .map(|(part, bars)| format!("// {part} plays {}", bars_named(bars))),
    );
    lines.join("\n") + "\n"
}

/// `part`'s lines: each of `bars` as written, or none where it rests, and the
/// longest stretch that plays what bars before it do as a copy of them.
fn written(part: &str, bars: impl Iterator<Item = Option<String>>) -> Vec<String> {
    let bars: Vec<Option<String>> = bars.collect();
    let mut lines = Vec::new();
    let mut at = 0;
    while at < bars.len() {
        let alike = |from: usize| {
            let pairs = bars[at..].iter().zip(&bars[from..]);
            pairs
                .take_while(|(bar, source)| bar.is_some() && bar == source)
                .count()
        };
        // the nearest of the longest
        let source = (0..at).max_by_key(|&from| alike(from));
        let (from, copied) = source.map_or((0, 0), |from| (from, alike(from)));
        match (&bars[at], copied) {
            (None, _) => {}
            (Some(bar), 0) => lines.push(format!("{part} {}: {bar}", at + 1)),
            (_, 1) => lines.push(format!("{part} {} = {}", at + 1, from + 1)),
            _ => lines.push(format!("{part} {}-{} = {}", at + 1, at + copied, from + 1)),
        }
        at += copied.max(1);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::DrumKind;
    use super::super::song::Song;
    use super::*;
    use crate::style::STYLES;

    /// The seeds a draft is read back over, whose forms end every way.
    const SEEDS: std::ops::Range<u64> = 0..200;

    /// The song `draft` is with a note for each part it names, in the first bar
    /// the part plays.
    fn filled(style: &'static Style, draft: &str) -> Song {
        let mut text = draft.to_owned();
        for part in ["lead", "comp", "comp2"] {
            let plays = format!("// {part} plays bar");
            if let Some(line) = draft.lines().find(|line| line.starts_with(&plays)) {
                let bars = line[plays.len()..].trim_start_matches('s').trim();
                let first: String = bars.chars().take_while(char::is_ascii_digit).collect();
                text += &format!("{part} {first}: 0 C4\n");
            }
        }
        match Song::read(style, &text) {
            Ok(song) => song,
            Err(faults) => panic!("{faults:#?}\n{text}"),
        }
    }

    #[test]
    fn a_bar_that_plays_what_one_before_it_does_is_written_as_its_copy() {
        let bars = ["a", "a", "a", "", "a", "b", "a", "b", "a", "c"];
        let bars = bars.map(|bar| (!bar.is_empty()).then(|| bar.to_owned()));
        assert_eq!(
            written("kick", bars.into_iter()),
            [
                "kick 1: a",
                "kick 2-3 = 1",
                "kick 5 = 3",
                "kick 6: b",
                "kick 7-9 = 5",
                "kick 10: c"
            ]
        );
    }

    #[test]
    fn a_draft_reads_back_as_the_seed_draws_it() {
        for style in STYLES {
            for seed in SEEDS {
                let draft = draft(style, seed);
                let song = filled(style, &draft);
                let (score, harmony) = composed(style, seed);
                let form = arrange(seed, &style.writing.form);
                let groove = style.writing.drums.groove(&mut Stage::Drums.stream(seed));
                assert_eq!((song.bpm, song.tonic_pc), (score.bpm, score.tonic_pc));
                assert_eq!(song.lead_instrument, score.lead_instrument);
                assert_eq!(
                    (song.form.bars(), song.form.parts(), song.form.dip()),
                    (form.bars(), form.parts(), form.dip())
                );
                assert_eq!(song.form.intro_edge(), form.intro_edge());
                assert_eq!(song.form.outro_edge(), form.outro_edge());
                let near = |a: f32, b: f32, by: f32| (a - b).abs() <= by / 2.0 + 1e-4;
                assert!(near(song.touch.swing, groove.touch.swing, 0.01));
                assert!(near(song.touch.kick_lag, groove.touch.kick_lag, 0.001));
                for (read, drawn) in song.touch.hat_gains.iter().zip(groove.touch.hat_gains) {
                    assert!(near(*read, drawn, 0.01 * style.writing.drums.snare_gain));
                }
                for (read, drawn) in song.kit.factors().into_iter().zip(score.kit.factors()) {
                    assert!(near(read, drawn, 0.01), "{read} {drawn}");
                }
                let mut hits = Vec::new();
                for bar in 0..form.bars() {
                    let loop_bar = (form.starts_on() + bar) % GEN_LOOP_BARS;
                    let (lap, on) = (loop_bar * SIXTEENTHS_PER_BAR, bar * SIXTEENTHS_PER_BAR);
                    let chords: Vec<_> = (song.chords.iter())
                        .filter(|chord| chord.steps.start / SIXTEENTHS_PER_BAR == bar)
                        .map(|chord| (chord.steps.start - on, chord.steps.end - on, chord.name))
                        .collect();
                    let drawn: Vec<_> = (harmony.spans.iter())
                        .filter(|span| (lap..lap + SIXTEENTHS_PER_BAR).contains(&span.steps.start))
                        .map(|span| (span.steps.start - lap, span.steps.end - lap, span.chord))
                        .collect();
                    assert_eq!(chords, drawn, "{seed} bar {bar}");
                    if form.plays(bar).strikes(Lane::Drums) {
                        hits.extend((0..SIXTEENTHS_PER_BAR).flat_map(|step| {
                            groove
                                .strikes(loop_bar, step)
                                .map(move |kind| (on + step, kind))
                        }));
                    }
                }
                let in_order = |mut hits: Vec<(usize, DrumKind)>| {
                    hits.sort_by_key(|&(step, kind)| (step, kind as u8));
                    hits
                };
                assert_eq!(in_order(song.hits), in_order(hits), "{seed}");
                let [first, second] = score.comps.map(|comp| comp.instrument);
                for (part, lane, chair) in [
                    ("lead", Lane::Sparkle, None),
                    ("comp", Lane::Comp, Some(Chair::First)),
                    ("comp2", Lane::Comp, Some(Chair::Second)),
                    ("bass", Lane::Bass, None),
                    ("pad", Lane::Pad, None),
                ] {
                    let sits = |bar: usize| {
                        let plays = form.plays(bar);
                        let sits = match plays.chair() {
                            Chair::Second if first != second => Chair::Second,
                            _ => Chair::First,
                        };
                        plays.strikes(lane) && chair.is_none_or(|chair| chair == sits)
                    };
                    let bars: Vec<usize> = (0..form.bars()).filter(|&bar| sits(bar)).collect();
                    let said =
                        (draft.lines()).find(|line| line.starts_with(&format!("// {part} ")));
                    let named = (!bars.is_empty())
                        .then(|| bars_named(bars.iter().map(|bar| bar + 1).collect()));
                    assert_eq!(
                        said.map(str::to_owned),
                        named.map(|bars| format!("// {part} plays {bars}")),
                        "{seed}"
                    );
                }
            }
        }
    }
}
