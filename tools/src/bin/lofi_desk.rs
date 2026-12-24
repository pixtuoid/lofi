//! A song writer's desk: holds a song's file to the rules every song is held
//! to, and draws it on its sixteenths for a reader. The rules are lofi's own,
//! which its tests hold the songs it plays to.

use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, anyhow, ensure};
use clap::builder::TypedValueParser as _;
use clap::{Parser, Subcommand};
use pixtuoid_lofi::Controls;
use pixtuoid_lofi::audition::{self, STYLES};
use pixtuoid_lofi_tools::batch;

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    match &args.ask {
        Ask::Check { files } => {
            let mut faulty = 0;
            for file in files {
                let checked = check(&text(file)?, args.style);
                println!("{}\n{}", file.display(), checked.says);
                faulty += usize::from(!checked.stands);
            }
            ensure!(faulty == 0, "{faulty} of {} songs have faults", files.len());
        }
        Ask::Sheet { file, bars } => {
            let song = audition::read_song(&text(file)?, args.style)
                .map_err(|faults| anyhow!("{}:\n{}", file.display(), listed(&faults)))?;
            let last = song.bars();
            let bars = bars.clone().unwrap_or(1..=last);
            ensure!(
                *bars.start() >= 1 && *bars.end() <= last,
                "the song has bars 1 to {last}"
            );
            print!("{}", song.sheet(bars));
        }
    }
    Ok(())
}

/// Checks and draws songs written in files.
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

/// `lines` under `head`.
fn headed(head: &str, lines: &[impl ToString]) -> String {
    match lines {
        [] => format!("{head}: none\n"),
        lines => format!("{head}:\n{}", listed(lines)),
    }
}

/// `lines`, each on one of its own.
fn listed(lines: &[impl ToString]) -> String {
    (lines.iter())
        .map(|line| format!("  {}\n", line.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: &str = "\
key C major
tempo 80
swing 55
lead kalimba
comp guitar
hats 80 40
kick-late 5
kit kick 100, snare 100 100, hat 100 100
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
        let song = checked(SONG);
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
            let song = checked(&SONG.replace(from, to));
            assert!(!song.stands);
            assert!(song.says.contains(fault), "{}", song.says);
        }
    }

    #[test]
    fn a_sheets_bars_are_one_or_a_stretch() {
        assert_eq!(bars("13").ok(), Some(13..=13));
        assert_eq!(bars("13-20").ok(), Some(13..=20));
        assert!(bars("20-13").is_err() && bars("x").is_err());
    }
}
