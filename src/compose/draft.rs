//! A seed's song as its writer is given it, in the file they fill in: the
//! header, the chords, the drums and the filter the seed draws, and who plays
//! when.

use super::arrange::{Arrangement, Layer, arrange};
use super::drums::Groove;
use super::form::{corner_name, runs};
use super::harmony::Chord;
use super::song::{FILTER, HUNDREDTHS, Key, KeyNote, MS_PER_S, WrittenPart, symbol};
use super::{Chair, Drawn, DrumKind, FilterPoint, Form, OCTAVE, SIXTEENTHS_PER_BAR};
use crate::style::Style;

/// `seed`'s song in `style` as a file with its notes yet to be written, in the
/// key the seed draws or moved whole onto `tonic`. `None` in a style no seed
/// draws a song of.
pub(crate) fn draft(style: &'static Style, seed: u64, tonic: Option<KeyNote>) -> Option<String> {
    let chances = style.draft.as_ref()?;
    let song = Drawn::of(chances, &style.playing, seed);
    let plan = arrange(seed, &chances.form);
    let groove = (chances.drums).groove(seed, &style.playing.drums);

    let (harmony, home) = (&song.harmony, song.harmony.tonic_pc);
    let drawn = KeyNote {
        pc: home,
        flat: false,
    };
    let key = Key::on(tonic.unwrap_or(drawn), harmony.minor);
    let chords = |bar: usize| {
        let from = plan.loop_bar(bar) * SIXTEENTHS_PER_BAR;
        let named: Vec<String> = (harmony.spans.iter())
            .filter(|span| (from..from + SIXTEENTHS_PER_BAR).contains(&span.steps.start))
            .map(|span| {
                let root_pc = (span.chord.root_pc + OCTAVE - home + key.tonic_pc) % OCTAVE;
                let moved = Chord {
                    root_pc,
                    ..span.chord
                };
                format!("{} {}", span.steps.start - from, symbol(moved, key.flats))
            })
            .collect();
        named.join(" | ")
    };
    // a copy carries the notes a writer gives the bar it copies, so the bars the
    // pad rests in copy only one another
    let pad = |plays: bool| {
        let bars = (0..plan.form.bars())
            .map(|bar| (plan.strikes(bar, Layer::Pad) == plays).then(|| chords(bar)));
        written(WrittenPart::Pad.name(), bars)
    };
    let header = header(&song, &plan, &groove);
    let parts = [
        [
            vec![format!("style {}", style.name), format!("key {key}")],
            header,
        ]
        .concat(),
        [pad(false), pad(true)].concat(),
        [beat(&plan, &groove), filter(&plan.form)].concat(),
        cast(&song, &plan),
    ];
    Some(parts.map(|lines| lines.join("\n") + "\n").join("\n"))
}

/// What the song keeps throughout, its style and its key aside.
fn header(song: &Drawn, plan: &Arrangement, groove: &Groove) -> Vec<String> {
    let form = &plan.form;
    let hundredths = |x: f32| (x * HUNDREDTHS).round();
    let [on_beat, off_eighth] = groove.touch.hats_over_snare.map(hundredths);
    let kit = &song.kit;
    let [first, second] = song.comp_styles.map(|comp| comp.instrument.name());
    let end = |bars: usize, fades: bool| {
        let fade = if fades { " fade" } else { "" };
        format!("{bars}{fade}")
    };
    let mut lines = vec![
        format!("tempo {}", song.bpm),
        format!("swing {}", groove.touch.swing),
        format!("lead {}", song.lead_instrument.name()),
        format!("comp {first}"),
    ];
    if !bars_of(song, plan, Layer::Comp, Some(Chair::Second)).is_empty() {
        lines.push(format!("comp2 {second}"));
    }
    lines.extend([
        format!("hats {on_beat} {off_eighth}"),
        format!("kick-late {}", (groove.touch.kick_lag * MS_PER_S).round()),
        format!(
            "kit kick {}, snare {} {}, hat {} {}",
            hundredths(kit.kick_fall),
            hundredths(kit.snare_fall),
            hundredths(kit.snare_band),
            hundredths(kit.hat_fall),
            hundredths(kit.hat_band)
        ),
        format!("intro {}", end(form.intro(), form.fades_in())),
        format!("outro {}", end(form.outro(), form.fades_out())),
        format!("bars {}", form.bars()),
    ]);
    lines
}

/// The filter's points, by the bar each stands in, or on the line the song ends
/// on.
fn filter(form: &Form) -> Vec<String> {
    let points = |bar: usize| {
        let within = |point: &&FilterPoint| point.step / SIXTEENTHS_PER_BAR == bar;
        let points: Vec<String> = (form.filter().iter().filter(within))
            .map(|point| {
                let step = point.step % SIXTEENTHS_PER_BAR;
                format!("{step} {}", corner_name(point.corner_hz))
            })
            .collect();
        (!points.is_empty()).then(|| points.join(" | "))
    };
    written(FILTER, (0..=form.bars()).map(points))
}

/// The drums, bar by bar where the song plays them.
fn beat(plan: &Arrangement, groove: &Groove) -> Vec<String> {
    let part = |drum: DrumKind| {
        let struck = |bar: usize| {
            let strikes = |&step: &usize| {
                (groove.drums_on(plan.loop_bar(bar), step)).any(|kind| kind == drum)
            };
            let steps: Vec<String> = (0..SIXTEENTHS_PER_BAR)
                .filter(strikes)
                .map(|step| step.to_string())
                .collect();
            let plays = plan.strikes(bar, Layer::Drums) && !steps.is_empty();
            plays.then(|| steps.join(" "))
        };
        written(
            WrittenPart::Drum(drum).name(),
            (0..plan.form.bars()).map(struck),
        )
    };
    DrumKind::ALL.into_iter().flat_map(part).collect()
}

/// Who plays when, a comment for each part the song has but its drums, whose own
/// lines say.
fn cast(song: &Drawn, plan: &Arrangement) -> Vec<String> {
    [
        (WrittenPart::Lead, Layer::Lead, None),
        (WrittenPart::Comp, Layer::Comp, Some(Chair::First)),
        (WrittenPart::Comp2, Layer::Comp, Some(Chair::Second)),
        (WrittenPart::Bass, Layer::Bass, None),
        (WrittenPart::Pad, Layer::Pad, None),
    ]
    .into_iter()
    .map(|(part, layer, chair)| (part, bars_of(song, plan, layer, chair)))
    .filter(|(_, bars)| !bars.is_empty())
    .map(|(part, bars)| format!("// plays {} {}", part.name(), runs(&bars).join(", ")))
    .collect()
}

/// The bars `layer` plays, counted from 1, and of a comp's those `chair`'s
/// instrument does.
fn bars_of(song: &Drawn, plan: &Arrangement, layer: Layer, chair: Option<Chair>) -> Vec<usize> {
    let [first, second] = song.comp_styles.map(|comp| comp.instrument);
    let seated = |bar: usize| match chair {
        // one instrument in both chairs is one part to a writer
        Some(chair) if first == second => chair == Chair::First,
        Some(chair) => plan.form.chair(bar) == chair,
        None => true,
    };
    (0..plan.form.bars())
        .filter(|&bar| plan.strikes(bar, layer) && seated(bar))
        .map(|bar| bar + 1)
        .collect()
}

/// `part`'s lines: each of `bars` as written, or none for a `None`, and the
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
    use super::super::Swing;
    use super::super::harmony::MINOR_THIRD;
    use super::super::song::{WrittenSong, key_note};
    use super::*;
    use crate::style::{ALL_SWING, HIPHOP, drawn_styles};

    /// The seeds a draft is read back over, whose forms end every way.
    const SEEDS: std::ops::Range<u64> = 0..200;

    fn drafted(style: &'static Style, seed: u64, tonic: Option<KeyNote>) -> String {
        draft(style, seed, tonic).expect("a seed draws the style's songs")
    }

    #[test]
    fn a_draft_moves_whole_onto_a_key_note() {
        for (style, _) in drawn_styles() {
            for seed in 0..4 {
                let home = song(&drafted(style, seed, None));
                for tonic_pc in 0..OCTAVE {
                    let tonic = KeyNote {
                        pc: tonic_pc,
                        flat: false,
                    };
                    let moved = song(&drafted(style, seed, Some(tonic)));
                    assert_eq!(moved.key.tonic_pc, tonic_pc);
                    let over = |song: &WrittenSong| -> Vec<_> {
                        (song.chords.iter())
                            .map(|chord| {
                                let named = chord.name;
                                let root_pc = (named.root_pc + OCTAVE - song.key.tonic_pc) % OCTAVE;
                                (chord.steps.clone(), Chord { root_pc, ..named })
                            })
                            .collect()
                    };
                    assert_eq!(over(&moved), over(&home), "seed {seed} on {tonic_pc}");
                    assert_eq!(moved.hits, home.hits, "seed {seed} on {tonic_pc}");
                }
            }
        }
    }

    #[test]
    fn a_style_no_seed_draws_in_has_no_draft() {
        assert_eq!(draft(&ALL_SWING, 0, None), None);
    }

    /// D# minor has as many sharps as Eb minor has flats.
    #[test]
    fn a_draft_is_spelled_as_the_key_note_asked_for_is() {
        let on = |seed, name| {
            let tonic = key_note(name).expect("a note");
            drafted(&HIPHOP, seed, Some(tonic))
        };
        let seed = SEEDS
            .into_iter()
            .find(|&seed| on(seed, "Eb").contains("key Eb minor"));
        let seed = seed.expect("a seed draws a minor key");
        assert!(on(seed, "D#").contains("key D# minor\n"));
    }

    fn song(draft: &str) -> WrittenSong {
        match WrittenSong::read(draft) {
            Ok(song) => song,
            Err(faults) => panic!("{faults:#?}\n{draft}"),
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

    /// A writer gives notes to the chords the draft writes out in the bars the
    /// pad plays, and its copies carry them on.
    #[test]
    fn the_pad_sounds_where_the_draft_says_once_its_chords_have_notes() {
        for (style, chances) in drawn_styles() {
            for seed in SEEDS {
                let plan = arrange(seed, &chances.form);
                let plays = |bar: usize| plan.strikes(bar, Layer::Pad);
                let voiced = |line: &str| {
                    let written = line
                        .strip_prefix("pad ")
                        .and_then(|pad| pad.split_once(": "));
                    match written {
                        Some((bar, chords)) if plays(bar.parse::<usize>().expect("a bar") - 1) => {
                            format!("pad {bar}: {} E3", chords.replace(" |", " E3 |"))
                        }
                        _ => line.to_owned(),
                    }
                };
                let lines: Vec<String> = drafted(style, seed, None).lines().map(voiced).collect();
                let song = song(&lines.join("\n"));
                for chord in &song.chords {
                    let bar = chord.steps.start / SIXTEENTHS_PER_BAR;
                    assert_eq!(!chord.notes.is_empty(), plays(bar), "{seed} bar {bar}");
                }
            }
        }
    }

    #[test]
    fn a_draft_reads_back_as_the_seed_draws_it() {
        for (style, chances) in drawn_styles() {
            for seed in SEEDS {
                let draft = drafted(style, seed, None);
                let song = song(&draft);
                assert_eq!(song.style(), style);
                let drawn = Drawn::of(chances, &style.playing, seed);
                let harmony = &drawn.harmony;
                let plan = arrange(seed, &chances.form);
                let form = &plan.form;
                let groove = chances.drums.groove(seed, &style.playing.drums);
                assert_eq!((song.bpm, song.key.tonic_pc), (drawn.bpm, harmony.tonic_pc));
                let home = |chord: &Chord| chord.root_pc == harmony.tonic_pc;
                let mut at_home = harmony.spans.iter().filter(|span| home(&span.chord));
                let minor = at_home.any(|span| {
                    span.chord.third_or_fourth() == (harmony.tonic_pc + MINOR_THIRD) % OCTAVE
                });
                assert_eq!(song.key.to_string().ends_with("minor"), minor, "{seed}");
                assert_eq!(song.lead_instrument, drawn.lead_instrument);
                assert_eq!(
                    (song.form.bars(), song.form.parts(), song.form.filter()),
                    (form.bars(), form.parts(), form.filter())
                );
                let fades = |form: &Form| (form.fades_in(), form.fades_out());
                assert_eq!(fades(&song.form), fades(form));
                let near = |a: f32, b: f32, by: f32| (a - b).abs() <= by / 2.0 + 1e-4;
                let first = |swing| match swing {
                    Swing::Straight => 0.5,
                    Swing::Eighths(first) => first,
                    Swing::Sixteenths(_) => panic!("no style draws one"),
                };
                assert!(near(
                    first(song.touch.swing),
                    first(groove.touch.swing),
                    0.001
                ));
                assert_eq!(song.unlike_its_style(), [""; 0], "{seed}");
                assert!(near(song.touch.kick_lag, groove.touch.kick_lag, 0.001));
                for (read, drawn) in
                    (song.touch.hats_over_snare.iter()).zip(groove.touch.hats_over_snare)
                {
                    assert!(near(*read, drawn, 0.01));
                }
                for (read, drawn) in song.kit.factors().into_iter().zip(drawn.kit.factors()) {
                    assert!(near(read, drawn, 0.01), "{read} {drawn}");
                }
                let mut hits = Vec::new();
                for bar in 0..form.bars() {
                    let loop_bar = plan.loop_bar(bar);
                    let (from, on) = (loop_bar * SIXTEENTHS_PER_BAR, bar * SIXTEENTHS_PER_BAR);
                    let chords: Vec<_> = (song.chords.iter())
                        .filter(|chord| chord.steps.start / SIXTEENTHS_PER_BAR == bar)
                        .map(|chord| (chord.steps.start - on, chord.steps.end - on, chord.name))
                        .collect();
                    let drawn: Vec<_> = (harmony.spans.iter())
                        .filter(|span| {
                            (from..from + SIXTEENTHS_PER_BAR).contains(&span.steps.start)
                        })
                        .map(|span| (span.steps.start - from, span.steps.end - from, span.chord))
                        .collect();
                    assert_eq!(chords, drawn, "{seed} bar {bar}");
                    if plan.strikes(bar, Layer::Drums) {
                        hits.extend((0..SIXTEENTHS_PER_BAR).flat_map(|step| {
                            groove
                                .drums_on(loop_bar, step)
                                .map(move |drum| (on + step, drum, 0))
                        }));
                    }
                }
                let in_order = |mut hits: Vec<(usize, DrumKind, i8)>| {
                    hits.sort_by_key(|&(step, drum, _)| (step, drum as u8));
                    hits
                };
                let read = (song.hits.iter()).map(|hit| (hit.step, hit.drum, hit.lean));
                assert_eq!(in_order(read.collect()), in_order(hits), "{seed}");
                let [first, second] = drawn.comp_styles.map(|comp| comp.instrument);
                for (part, layer, chair) in [
                    ("lead", Layer::Lead, None),
                    ("comp", Layer::Comp, Some(Chair::First)),
                    ("comp2", Layer::Comp, Some(Chair::Second)),
                    ("bass", Layer::Bass, None),
                    ("pad", Layer::Pad, None),
                ] {
                    let sits = |bar: usize| {
                        let sits = match form.chair(bar) {
                            Chair::Second if first != second => Chair::Second,
                            _ => Chair::First,
                        };
                        plan.strikes(bar, layer) && chair.is_none_or(|chair| chair == sits)
                    };
                    let bars: Vec<usize> = (0..form.bars()).filter(|&bar| sits(bar)).collect();
                    if let Some(chair) = chair {
                        let on = [first, second][chair as usize].name();
                        assert_eq!(
                            (draft.lines()).find_map(|line| line.strip_prefix(&format!("{part} "))),
                            (!bars.is_empty()).then_some(on),
                            "{seed}"
                        );
                    }
                    let said =
                        (draft.lines()).find(|line| line.starts_with(&format!("// plays {part} ")));
                    let named = (!bars.is_empty()).then(|| {
                        runs(&bars.iter().map(|bar| bar + 1).collect::<Vec<_>>()).join(", ")
                    });
                    assert_eq!(
                        said.map(str::to_owned),
                        named.map(|bars| format!("// plays {part} {bars}")),
                        "{seed}"
                    );
                }
            }
        }
    }
}
