//! A song writer's desk: drafts the file a writer fills in, checks it by the
//! rules a song is written to, and draws it on its sixteenths for a reader.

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

fn main() -> anyhow::Result<()> {
    run(&Args::parse(), &mut io::stdout().lock())
}

/// What `args` ask for, said to `out`.
fn run(args: &Args, out: &mut impl Write) -> anyhow::Result<()> {
    match &args.ask {
        Ask::Check { files } => {
            let mut faulty = 0;
            for file in files {
                let checked = check(&text(file)?, args.style);
                writeln!(out, "{}\n{}", file.display(), checked.says)?;
                faulty += usize::from(!checked.stands);
            }
            ensure!(faulty == 0, "{faulty} of {} songs have faults", files.len());
        }
        Ask::Sheet { file, bars } => {
            let song = args.song(file)?;
            let last = song.bars();
            let bars = bars.clone().unwrap_or(1..=last);
            ensure!(
                *bars.start() >= 1 && *bars.end() <= last,
                "the song has bars 1 to {last}"
            );
            write!(out, "{}", song.sheet(bars))?;
        }
        Ask::Notes { file } => write!(out, "{}", lines("", &args.song(file)?.notes()))?,
        Ask::Draft { seed, key } => {
            write!(out, "{}", audition::draft(*seed, args.style, *key))?;
        }
    }
    Ok(())
}

/// Drafts, checks and draws songs written in files.
#[derive(Debug, Parser)]
#[command(name = env!("CARGO_BIN_NAME"))]
struct Args {
    /// The style the songs are written in
    #[arg(
        long,
        global = true,
        default_value = STYLES[0].0,
        value_parser = batch::index_in(STYLES.map(|(name, _)| name))
            .map(|i| Controls::default().with_daylight(STYLES[i].1))
    )]
    style: Controls,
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
    /// Draw a song bar by bar
    Sheet {
        file: PathBuf,
        /// The bars to draw, every one if none is named
        #[arg(value_name = "FIRST-LAST", value_parser = bars)]
        bars: Option<RangeInclusive<usize>>,
    },
    /// List what a song or a draft strikes, for a script: `chord BAR SIXTEENTH
    /// NAME LASTS`, `PART BAR SIXTEENTH MIDI LASTS`, `DRUM BAR SIXTEENTH`
    Notes { file: PathBuf },
    /// Print the file a writer fills in: a seed's chords and drums, and who
    /// plays when
    Draft {
        seed: u64,
        /// Move it whole onto this note, in place of the one the seed draws
        #[arg(long, value_name = "NOTE", value_parser = audition::key_note)]
        key: Option<KeyNote>,
    },
}

impl Args {
    /// The song written in `file`.
    fn song(&self, file: &Path) -> anyhow::Result<WrittenSong> {
        audition::read_song(&text(file)?, self.style)
            .map_err(|faults| anyhow!("{}:\n{}", file.display(), lines("  ", &faults)))
    }
}

/// `13-20`, or `13`.
fn bars(says: &str) -> anyhow::Result<RangeInclusive<usize>> {
    let (first, last) = says.split_once('-').unwrap_or((says, says));
    let (first, last) = (first.parse()?, last.parse()?);
    ensure!(first <= last, "no bars from {first} to {last}");
    Ok(first..=last)
}

fn text(file: &Path) -> anyhow::Result<String> {
    fs::read_to_string(file).with_context(|| file.display().to_string())
}

/// What the desk says of a song, and whether it stands.
struct Checked {
    says: String,
    stands: bool,
}

fn check(text: &str, style: Controls) -> Checked {
    let song = match audition::read_song(text, style) {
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

    /// A song with little more than a file must say.
    const TEXT: &str = "\
key C major
tempo 80
swing 8th 57
lead kalimba
comp guitar
hats 80 40
kick-late 5
kit kick 110, snare 100 100, hat 100 100
intro 0
outro 0
bars 1
pad 1: 0 C C3 E3 G3
lead 1: 0:4 E5
comp 1: 0 E3 G3
";

    fn checked(text: &str) -> Checked {
        check(text, Controls::default())
    }

    #[test]
    fn a_song_stands_until_a_fault_is_found() {
        let song = checked(TEXT);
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
            ("tempo 80", "tempo", "  line 2: "),
        ] {
            let song = checked(&TEXT.replace(from, to));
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
    fn a_sheet_draws_no_bar_the_song_lacks() {
        let file = written("sheet", TEXT);
        let sheet = |bars| asked(&["sheet", &file, bars]);
        assert!(sheet("1").0.contains("\nbar 1 ") && sheet("1").1);
        assert!(!sheet("0").1 && !sheet("0-1").1 && !sheet("1-2").1);
        fs::remove_file(&file).expect("the song is removed");
    }

    #[test]
    fn a_draft_is_in_the_style_and_the_key_asked_for() {
        // a minor song, whose key on Eb would else be spelled D#
        let (moved, _) = asked(&["draft", "5053", "--key", "Eb"]);
        assert!(moved.starts_with("key Eb minor\n"), "{moved}");
        let night = Controls::default().with_daylight(0.0);
        assert_eq!(
            asked(&["draft", "7", "--style", "sleep"]).0,
            audition::draft(7, night, None)
        );
        assert_ne!(asked(&["draft", "7"]).0, audition::draft(7, night, None));
    }

    #[test]
    fn a_sheets_bars_are_one_or_a_stretch() {
        assert_eq!(bars("13").ok(), Some(13..=13));
        assert_eq!(bars("13-20").ok(), Some(13..=20));
        assert!(bars("20-13").is_err() && bars("x").is_err());
    }
}
