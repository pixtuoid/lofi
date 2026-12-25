//! The written songs, a text file each in `src/songs`, which
//! [`crate::compose::song`] reads.
//!
//! Whoever adds or edits one runs `lofi_desk check` on it. No test does: a song
//! is accepted once, and a rule of the desk's may get stricter after.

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
    "a-moment-early",
    "asked-three-ways",
    "borrowed-bicycle-bell",
    "coin-on-edge",
    "cup-turned-over",
    "dropped-a-stitch",
    "flat-grey-pebble",
    "forgot-the-umbrella",
    "got-here-first",
    "half-landing",
    "heron-standing-still",
    "kite-comes-down",
    "lamp-between-rooms",
    "left-shoe-untied",
    "light-left-on",
    "nearly-said",
    "pencil-rolls-off",
    "puddle-getting-wider",
    "same-page-again",
    "saved-a-seat",
    "seesaw-after-rain",
    "slack-ferry-rope",
    "tap-tap-reach",
    "third-stair-creaks",
    "two-small-knocks",
    "waiting-for-toast",
    "where-marbles-stop",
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
    use crate::style::{STYLES, Songs};

    /// A file the list leaves out would never play, unseen. The list keeps the
    /// names' order, since a seed shuffles places in it: moving a song there would
    /// change what every seed plays.
    #[test]
    fn the_list_names_every_file_in_the_folder_by_name() {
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
        let listed: Vec<&str> = SONGS.iter().map(|song| song.name).collect();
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

    /// A style of written songs that has none would have nothing to play, and a
    /// song written in a style a seed composes would never play, unseen.
    #[test]
    fn a_style_has_songs_where_its_songs_are_written_and_none_where_they_are_composed() {
        for style in STYLES {
            let composed = matches!(style.songs, Songs::Composed(_));
            assert_eq!(written_in(style).is_empty(), composed, "{style:?}");
        }
    }
}
