//! The songs written for a style, a text file each in the style's folder, which
//! [`crate::compose::song`] reads.
//!
//! Whoever adds or edits one runs `lofi_desk check` on it. No test does: a song
//! is accepted once, and a rule of the desk's may get stricter after.

/// A song's file.
#[derive(Debug)]
pub(crate) struct SongFile {
    /// The file's name, without its ending.
    pub(crate) name: &'static str,
    /// What it says.
    pub(crate) text: &'static str,
}

/// The songs `$style`'s folder holds under these names, so that no name can
/// stand beside another song's text.
macro_rules! songs {
    ($style:literal: $($name:literal),* $(,)?) => {
        &[$(SongFile {
            name: $name,
            text: include_str!(concat!("songs/", $style, "/", $name, ".txt")),
        }),*]
    };
}

/// Hiphop's songs.
pub(crate) static HIPHOP: &[SongFile] = songs!("hiphop":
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::compose::song::WrittenSong;
    use crate::style::{STYLES, Songs, Style};

    /// Each style that plays written songs, with its list.
    fn listed() -> impl Iterator<Item = (&'static Style, &'static [SongFile])> {
        STYLES.into_iter().filter_map(|style| match style.songs {
            Songs::Written { library, .. } => Some((style, library)),
            Songs::Composed(_) => None,
        })
    }

    /// A file the list leaves out would never play, unseen.
    #[test]
    fn a_styles_list_names_every_file_in_its_folder() {
        for (style, songs) in listed() {
            let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/songs");
            let mut files: Vec<String> = fs::read_dir(folder.join(style.name))
                .expect("the style has a folder")
                .map(|file| file.expect("the folder lists").file_name())
                .map(|file| file.into_string().expect("a file's name is text"))
                // the system's own, such as macOS's .DS_Store
                .filter(|file| !file.starts_with('.'))
                .collect();
            files.sort_unstable();
            let mut listed: Vec<String> = songs
                .iter()
                .map(|song| format!("{}.txt", song.name))
                .collect();
            listed.sort_unstable();
            assert_eq!(listed, files, "{style:?}");
        }
    }

    /// One run names every song's faults.
    #[test]
    fn every_song_reads() {
        let found: Vec<String> = listed()
            .flat_map(|(style, songs)| songs.iter().map(move |song| (style, song)))
            .flat_map(|(style, SongFile { name, text })| {
                let faults = WrittenSong::read(style, text).err().unwrap_or_default();
                (faults.into_iter()).map(move |fault| format!("{name}: {fault}"))
            })
            .collect();
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
}
