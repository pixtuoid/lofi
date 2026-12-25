//! A song writer's desk: drafts the file a writer fills in, checks it by the
//! rules a song is written to, prints it on its sixteenths for a reader, lists
//! what it strikes for a script, and measures whether its B section is
//! heard.

mod b_section;

use std::fs;
use std::io::{self, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow, ensure};
use clap::builder::TypedValueParser as _;
use clap::{Parser, Subcommand};
use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, KeyNote, STYLES, WrittenSong};
use pixtuoid_lofi_tools::batch;

use b_section::Contrast;

fn main() -> anyhow::Result<()> {
    run(&Args::parse(), &mut io::stdout().lock())
}

/// What `args` ask for, said to `out`.
fn run(args: &Args, out: &mut impl Write) -> anyhow::Result<()> {
    match &args.ask {
        Ask::Check { files } => {
            let mut faulty = 0;
            for file in files {
                let checked = check(&text(file)?);
                writeln!(out, "{}\n{}", file.display(), checked.says)?;
                faulty += usize::from(!checked.stands);
            }
            ensure!(
                faulty == 0,
                "songs with faults: {faulty} of {}",
                files.len()
            );
        }
        Ask::Sheet { file, bars } => {
            let song = song(file)?;
            let bars = bars.clone().unwrap_or(1..=song.bars());
            within(&song, &bars)?;
            write!(out, "{}", song.sheet(bars))?;
        }
        Ask::List { file } => write!(out, "{}", lines("", &song(file)?.listing()))?,
        Ask::BSection { file, bars } => {
            write!(out, "{}", Contrast::of(song(file)?, bars.clone())?)?;
        }
        Ask::Draft { seed, style, key } => {
            write!(out, "{}", audition::draft(*seed, *style, *key))?;
        }
    }
    Ok(())
}

/// Drafts a song's file from a seed, and checks, prints, lists and measures songs
/// written in files.
#[derive(Debug, Parser)]
#[command(name = env!("CARGO_BIN_NAME"))]
struct Args {
    #[command(subcommand)]
    ask: Ask,
}

#[derive(Debug, Subcommand)]
enum Ask {
    /// List each song's faults, none of which may stand, then what its writer
    /// may mean
    Check {
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
    },
    /// Print a song bar by bar
    Sheet {
        file: PathBuf,
        /// The bars to print, every one if none is named
        #[arg(value_name = "FIRST-LAST", value_parser = bars)]
        bars: Option<RangeInclusive<usize>>,
    },
    /// List what a song or a draft strikes, for a script: `chord BAR SIXTEENTH
    /// NAME LASTS`, `PART BAR SIXTEENTH MIDI LASTS`, `DRUM BAR SIXTEENTH`
    List { file: PathBuf },
    /// Say whether a song's B section is heard: how far each four bars of it
    /// stand from the nearest four before it. A tune that another player takes
    /// over in one register is heard and reads low
    BSection {
        file: PathBuf,
        /// The bars it lasts
        #[arg(value_name = "FIRST-LAST", value_parser = bars)]
        bars: RangeInclusive<usize>,
    },
    /// Print the file a writer fills in: a seed's chords and drums, and who
    /// plays when
    Draft {
        seed: u64,
        /// The style it is written in
        #[arg(
            long,
            default_value = STYLES[0].0,
            value_parser = batch::index_in(STYLES.map(|(name, _)| name))
                .map(|i| Controls::default().with_daylight(STYLES[i].1))
        )]
        style: Controls,
        /// Move it whole onto this note, in place of the one the seed draws
        #[arg(long, value_name = "NOTE", value_parser = audition::key_note)]
        key: Option<KeyNote>,
    },
}

fn song(file: &Path) -> anyhow::Result<WrittenSong> {
    WrittenSong::read(&text(file)?)
        .map_err(|faults| anyhow!("{}:\n{}", file.display(), lines("  ", &faults)))
}

/// `13-20`, or `13`.
fn bars(says: &str) -> anyhow::Result<RangeInclusive<usize>> {
    let (first, last) = says.split_once('-').unwrap_or((says, says));
    let (first, last) = (first.parse()?, last.parse()?);
    ensure!(first <= last, "no bars from {first} to {last}");
    Ok(first..=last)
}

/// Refuses `bars` that `song` hasn't.
fn within(song: &WrittenSong, bars: &RangeInclusive<usize>) -> anyhow::Result<()> {
    let last = song.bars();
    ensure!(
        *bars.start() >= 1 && *bars.end() <= last,
        "the song has bars 1 to {last}"
    );
    Ok(())
}

fn text(file: &Path) -> anyhow::Result<String> {
    fs::read_to_string(file).with_context(|| file.display().to_string())
}

/// What the desk says of a song, and whether it stands.
struct Checked {
    says: String,
    stands: bool,
}

fn check(text: &str) -> Checked {
    let song = match WrittenSong::read(text) {
        Ok(song) => song,
        Err(faults) => {
            return Checked {
                says: headed("faults", &faults),
                stands: false,
            };
        }
    };
    let faults = song.faults();
    let says = [
        headed("faults", &faults),
        headed("clashes, each meant or to be mended", &song.clashes()),
        headed("habits", &song.habits()),
    ];
    Checked {
        says: says.concat(),
        stands: faults.is_empty(),
    }
}

/// Each of `what` under `head`.
fn headed(head: &str, what: &[impl ToString]) -> String {
    match what {
        [] => format!("{head}: none\n"),
        some => format!("{head}:\n{}", lines("  ", some)),
    }
}

/// Each of `what` on a line of its own, after `margin`.
fn lines(margin: &str, what: &[impl ToString]) -> String {
    (what.iter())
        .map(|line| format!("{margin}{}\n", line.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = include_str!("../../../testdata/two-bars.txt");

    #[test]
    fn a_song_stands_until_a_fault_is_found() {
        let song = check(TEXT);
        assert!(song.stands, "{}", song.says);
        assert!(
            song.says.starts_with("faults: none\nclashes"),
            "{}",
            song.says
        );
        // one that breaks a rule, and one that doesn't read
        for (from, to, fault) in [
            (
                "E5",
                "E6",
                "  bar 1: the lead's E6 on 0 is outside F4 to D6\n",
            ),
            ("tempo 80", "tempo", "  line 4: "),
        ] {
            let song = check(&TEXT.replace(from, to));
            assert!(!song.stands);
            assert!(song.says.contains(fault), "{}", song.says);
        }
    }

    /// What the desk says to `flags`, and whether it ends well.
    fn asked(flags: &[&str]) -> (String, bool) {
        let args = Args::try_parse_from([&["lofi_desk"], flags].concat()).expect("flags parse");
        let mut out = Vec::new();
        let ends_well = run(&args, &mut out).is_ok();
        (String::from_utf8(out).expect("text"), ends_well)
    }

    /// A file of `text` for `test`, whose path it returns.
    fn written(test: &str, text: &str) -> String {
        let file = std::env::temp_dir().join(format!("lofi_desk-{}-{test}", std::process::id()));
        fs::write(&file, text).expect("a file is written");
        file.display().to_string()
    }

    /// Every file is checked before one song's fault fails the run.
    #[test]
    fn a_check_fails_where_one_song_of_several_has_a_fault() {
        let good = written("good", TEXT);
        let bad = written("bad", &TEXT.replace("E5", "E6"));
        let (says, ends_well) = asked(&["check", &bad, &good]);
        assert!(!ends_well);
        assert!(says.contains(&format!("{good}\nfaults: none")), "{says}");
        assert!(asked(&["check", &good]).1);
        for file in [good, bad] {
            fs::remove_file(file).expect("the song is removed");
        }
    }

    #[test]
    fn a_sheet_is_of_the_bars_named_or_every_one() {
        let file = written("sheet", TEXT);
        let (whole, ends_well) = asked(&["sheet", &file]);
        let head = "80 bpm, 4/4, key of C major, 2 bars. Lead: kalimba. Comp: guitar.\n";
        assert!(ends_well && whole.starts_with(head), "{whole}");
        assert!(whole.contains("\nbar 1 ") && whole.contains("\nbar 2 "));
        let sheet = |bars| asked(&["sheet", &file, bars]);
        assert!(sheet("1").0.contains("\nbar 1 ") && sheet("1").1);
        assert!(!sheet("1").0.contains("\nbar 2 "));
        assert!(!sheet("0").1 && !sheet("0-1").1 && !sheet("1-3").1);
        fs::remove_file(&file).expect("the song is removed");
    }

    #[test]
    fn a_draft_is_printed_and_listed_as_a_song_is() {
        let file = written("draft", &asked(&["draft", "7"]).0);
        let [sheet, list] = ["sheet", "list"].map(|ask| asked(&[ask, &file]));
        fs::remove_file(&file).expect("the draft is removed");
        assert!(sheet.1 && list.1);
        assert!(sheet.0.contains("\nbar 1 "), "{}", sheet.0);
        let strikes = |part: &str| list.0.lines().any(|line| line.starts_with(part));
        assert!(strikes("chord ") && strikes("kick "), "{}", list.0);
        assert!(!strikes("lead ") && !strikes("pad "), "{}", list.0);
    }

    /// A script reads the lines, so none is indented and nothing stands between
    /// two.
    #[test]
    fn a_list_is_what_the_song_strikes_a_line_each() {
        let file = written("list", TEXT);
        let (says, ends_well) = asked(&["list", &file]);
        fs::remove_file(&file).expect("the song is removed");
        assert!(ends_well);
        assert_eq!(
            says,
            "chord 1 0 C 16\nchord 2 0 C 16\n\
             pad 1 0 48 16\npad 1 0 52 16\npad 1 0 55 16\n\
             pad 2 0 48 16\npad 2 0 52 16\npad 2 0 55 16\n\
             lead 1 0 76 11\ncomp 1 0 52 16\ncomp 1 0 55 16\n"
        );
    }

    /// A style named beside a file could only be the file's own, or wrong.
    #[test]
    fn a_draft_alone_is_asked_for_in_a_style() {
        for ask in ["check", "sheet", "list"] {
            let flags = ["lofi_desk", ask, "a-song.txt", "--style", "hiphop"];
            assert!(Args::try_parse_from(flags).is_err(), "{ask}");
        }
    }

    #[test]
    fn a_draft_is_in_the_style_and_the_key_asked_for() {
        // a minor song, whose key on Eb would else be spelled D#
        let (moved, _) = asked(&["draft", "5053", "--key", "Eb"]);
        assert!(moved.starts_with("style hiphop\nkey Eb minor\n"), "{moved}");
        let night = Controls::default().with_daylight(0.0);
        assert_eq!(
            asked(&["draft", "7", "--style", "sleep"]).0,
            audition::draft(7, night, None)
        );
        assert_ne!(asked(&["draft", "7"]).0, audition::draft(7, night, None));
    }

    #[test]
    fn a_section_of_too_few_bars_ends_the_run() {
        let file = written("section", TEXT);
        let (says, ends_well) = asked(&["b-section", &file, "1-2"]);
        fs::remove_file(&file).expect("the song is removed");
        assert!(says.is_empty() && !ends_well, "{says}");
    }

    #[test]
    fn a_sheets_bars_are_one_or_a_stretch() {
        assert_eq!(bars("13").ok(), Some(13..=13));
        assert_eq!(bars("13-20").ok(), Some(13..=20));
        assert!(bars("20-13").is_err() && bars("x").is_err());
    }
}
