//! The written songs, a text file each in `src/songs`, which
//! [`crate::compose::song`] reads.

use crate::compose::song::WrittenSong;
use crate::style::Style;

#[derive(Debug)]
pub(crate) struct SongFile {
    /// The file's name, without its ending.
    pub(crate) name: &'static str,
    pub(crate) text: &'static str,
}

impl SongFile {
    /// The style its file says it is written in.
    pub(crate) fn style(&self) -> Option<&'static Style> {
        WrittenSong::style_of(self.text)
    }
}

/// The songs `src/songs` holds under these names, so that no name can stand
/// beside another song's text.
macro_rules! songs {
    ($($name:literal),* $(,)?) => {
        &[$(SongFile {
            name: $name,
            text: include_str!(concat!("songs/", $name, ".txt")),
        }),*]
    };
}

pub(crate) static SONGS: &[SongFile] = songs!(
    "a-long-comma",
    "a-moment-early",
    "acorn-holds-on",
    "asked-three-ways",
    "barefoot-downstairs",
    "book-slips-again",
    "borrowed-beginning",
    "borrowed-bicycle-bell",
    "bucket-finds-water",
    "cat-moves-over",
    "chin-on-windowsill",
    "circling-the-cushion",
    "cloud-over-laundry",
    "coat-still-on",
    "coin-on-edge",
    "come-inside-now",
    "cup-turned-over",
    "curtain-breathes-out",
    "dog-turns-twice",
    "dog-walks-itself",
    "door-left-ajar",
    "dropped-a-stitch",
    "empty-swing-slows",
    "every-blink-longer",
    "feather-takes-ages",
    "flat-grey-pebble",
    "forgot-the-umbrella",
    "frog-thinks-twice",
    "got-here-first",
    "ground-floor-please",
    "half-landing",
    "halfway-through-goodnight",
    "hand-on-the-latch",
    "held-then-spilled",
    "heron-standing-still",
    "high-shelf",
    "holding-the-wool",
    "honey-still-falling",
    "ink-still-wet",
    "juggling-one-plum",
    "kite-comes-down",
    "lamp-between-rooms",
    "last-desk-lamp",
    "left-shoe-untied",
    "let-one-pass",
    "light-left-on",
    "loose-button",
    "loose-roof-tile",
    "moth-on-linen",
    "nearly-said",
    "neighbour-waves-back",
    "one-shade-down",
    "one-shelf-higher",
    "orange-in-midair",
    "owl-calls-twice",
    "parcel-on-lap",
    "pass-the-bread",
    "passing-the-blanket",
    "paw-tests-snow",
    "pencil-marks",
    "pencil-rolls-off",
    "picking-a-spot",
    "picture-nearly-straight",
    "plum-lets-go",
    "puddle-getting-wider",
    "reaching-for-pears",
    "returning-gull",
    "round-the-plughole",
    "same-page-again",
    "same-word-twice",
    "saved-a-seat",
    "say-it-slower",
    "seesaw-after-rain",
    "short-ladder",
    "slack-ferry-rope",
    "soap-gets-smaller",
    "sock-keeps-slipping",
    "somebody-breathes-in",
    "somebodys-lost-glove",
    "spoon-and-saucer",
    "stirring-cold-tea",
    "tap-tap-reach",
    "tea-leaves-settle",
    "the-bigger-half",
    "the-cool-side",
    "the-easy-guest",
    "the-next-rung",
    "the-note-stays",
    "the-second-asking",
    "the-spare-key",
    "third-stair-creaks",
    "tide-under-teacup",
    "told-by-two",
    "tulip-nods-off",
    "two-small-knocks",
    "waiting-for-toast",
    "where-marbles-stop",
    "written-by-hand",
    "yawn-goes-round",
);

/// The songs written in `style`, in their list's order.
pub(crate) fn written_in(style: &'static Style) -> Vec<&'static SongFile> {
    (SONGS.iter())
        .filter(|song| song.style() == Some(style))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    /// A file the list leaves out would never play, unseen.
    #[test]
    fn the_list_names_every_file_in_the_folder_once() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/songs");
        let mut files: Vec<String> = fs::read_dir(folder)
            .expect("the songs have a folder")
            .map(|file| file.expect("the folder lists").file_name())
            .map(|file| file.into_string().expect("a file's name is text"))
            // the system's own, such as macOS's .DS_Store
            .filter(|file| !file.starts_with('.'))
            .map(|file| file.strip_suffix(".txt").unwrap_or(&file).to_owned())
            .collect();
        files.sort_unstable();
        let mut listed: Vec<&str> = SONGS.iter().map(|song| song.name).collect();
        listed.sort_unstable();
        assert_eq!(listed, files);
    }

    /// One run names every song's faults.
    #[test]
    fn every_song_reads_in_the_style_a_run_finds_it_by() {
        let mut found = Vec::new();
        for file in SONGS {
            let name = file.name;
            match WrittenSong::read(file.text) {
                Ok(song) => assert_eq!(file.style(), Some(song.style()), "{name}"),
                Err(faults) => found.extend(faults.iter().map(|fault| format!("{name}: {fault}"))),
            }
        }
        assert!(found.is_empty(), "{}", found.join("\n"));
    }

    /// A run of a style that has none would have nothing to play.
    #[test]
    fn every_style_has_a_song() {
        for &style in Style::ALL {
            assert!(!written_in(style).is_empty(), "{style:?}");
        }
    }
}
