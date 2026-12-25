---
name: write-songs
description: "Writes songs for lofi's engine, note by note, as the text files it plays: draw a task, write, check, read, look for a tune in copyright, vote, add. Use when asked for a new song, more songs in a style, a set of songs such as a Christmas one, or a change to a written song's notes. For how a song sounds (a voice, a mix level, the generator), use procedural-lofi."
---

# Write songs

A song is a text file in `src/songs`, which says its style, and its name in the list in `src/songs.rs`. The engine plays what the file says and nothing else. An agent writes the notes, and agents who had no part in it decide whether they go in.

None of them can hear it. What stands in for the ear is what went wrong before: the briefs here hold what the owner said of songs they heard, and what readers named in song after song until it was asked for otherwise. Keep to a brief's words when you hand it on; most of its sentences were bought with a song.

Where the rest is said, so that it isn't said here:

- how a file is written: the first comment of `src/compose/song.rs`;
- what breaks a rule, and the registers: `src/compose/desk.rs`, which `lofi_desk check` runs, and the style's record in `src/style.rs`, which gives it the bounds that are a style's own;
- what the desk answers: `lofi_desk --help`;
- how a change reaches main: `AGENTS.md`.

## The way of a song

Work in a folder of your own outside the checkout, a folder a song. Every reader and voter is a fresh agent that gets a brief and the sheets it names, and is told nothing of what others found. Songs that wait for nothing run side by side.

A song of the library whose notes change keeps its file and its place in the list. Run `DESK check` and, if it has a B section, `DESK b-section` before the change and after it: a section heard before is still heard. If a part that sings the tune changed, it gets step 3's look at the tune, and what follows from a yes there. Then its comments are held to the notes as in step 5, and it goes in by a pull request as step 6 says, with no row to take out and no votes to give (opinion).

The words in capitals in a brief are yours to fill. STYLE is a style that has its page in `styles/`. DESK is the whole path of the `lofi_desk` that `cargo build --release -p pixtuoid-lofi-tools --bin lofi_desk` leaves in the checkout's target folder. Build it once, before any agent starts.

### 1. Draw

A batch is the songs dealt together, no more than the style has rows left. One song's task is a seed's draft, a row of [rows.md](styles/rows.md), how far it leaves home, and the names already taken.

1. **The draft**: `DESK draft SEED --style STYLE` prints the chords, the drums, the filter, the tempo, the instruments and who plays when. Take seeds in order from 1, and pass over one whose
   - chord loop another song of the batch has, wherever in the loop it starts;
   - lead instrument more than half the batch has already, while another has a tempo left;
   - lead another song of the style has within 1 bpm of its tempo, or within 2 while any of the style's leads has a tempo left that is farther off: voters called half of the first pairs one song, and some of the second. `grep -l '^style STYLE' src/songs/*.txt | xargs grep -E '^(key|tempo|(lead|comp) [a-z])'` shows what there is.

   A style is full once every tempo it plays has a song within 1 bpm, on each of its leads: stop and say so. It takes more songs once its record has a further lead, which is that change's own pull request.

   Move it with `--key` onto a note few songs stand on, and never one where a song has the same lead with the same comp. No draft deals a comp that the style's record has in `comp` and not in `comp_instruments` (`src/style.rs`): put its name in the `comp` line yourself, in about one song of nine (opinion).
2. **The row**: how the tune opens, how high it sits and where it peaks, and where the comp strikes. Whatever a task leaves open, every writer settles in the same way, and songs that agree on it are one song to whoever hears them all day. Draw it at random, and again while another is left if a song of the batch sits and peaks as it does (opinion). Of two songs on one lead within 5 bpm, no two enter at the same one of the five places `enters` names, and a song whose steps tie enters at each (opinion: few pairs did, and voters called a larger share of those one song). `DESK check src/songs/*.txt | grep -E '^src|enter most'` says on which step each song's lead does. The task holds the row under its columns' names, with all that page says above its rows.
3. **How far it leaves home**: its B section, or none ([LOFI-BIBLE](../procedural-lofi/reference/LOFI-BIBLE.md)'s R11). Every song that goes away in one place for one length is a habit too, so deal it. Of every four songs dealt in a row one goes far, two a little and one stays, in any order (opinion):

   | | |
   |---|---|
   | far | eight bars or more, with as many changes at once as the style's page says |
   | a little | four bars, with one change |
   | stays | no B section: only who plays changes, and the first tune and its return carry the song |

   Deal the bars as well: they start as far after the intro as `DESK help b-section` asks or later, by fours, once the lead has sung the tune, and leave eight to come home in; not always past the middle. Where the draft's drums or bass rest once they have come in, the B section takes all of that rest in, or the seed is passed over: the writer can't play through a rest outside it, `DESK b-section` holds the section against one before it, and the song would come home to one after it. Then, from the three lists in [write.md](briefs/write.md#the-b-section), as many changes as its size takes, one player who keeps the time and one way back, so that neighbours differ. Other chords or a second tune move nobody, and a B section where nobody moves isn't heard: deal either with a player who leaves or comes in.
4. **The names taken**: those in `src/songs`, so that the writer gives another.

A song about something, or on a carol, gets that in its task as well, and only tunes [known-tunes.md](known-tunes.md) lists may be used. A carol brings an opening, a range and a peak of its own. Deal it a draft whose chords take its first lines, moved with `--key` to where its range fits the lead's, and the row nearest to it.

### 2. Write

An agent a song, with [write.md](briefs/write.md), the style's page and its task. It hands over a file `DESK check` finds no fault in, and whose B section `DESK b-section` hears, but for the one case write.md names. Voters don't replace that measure: they had kept two songs whose whole band played on through the B section.

### 3. Read, and look at the tune

Two agents, neither told of the other:

- [read.md](briefs/read.md), with the song's sheet (`DESK sheet FILE`) and nothing else;
- [tune.md](briefs/tune.md), whether its tune is a song's in copyright. A song goes back only when it sings a phrase of a song in copyright, notes and rhythm both, that a listener would name (the owner's rule).

Save each answer to a file as it stands. The writer gets both with [repair.md](briefs/repair.md), once. If a part that sings the tune changed in that repair, for whatever reason, a fresh agent looks at the tune once more with [tune.md](briefs/tune.md); on a yes then the song doesn't go in.

### 4. Vote

Three agents with [vote.md](briefs/vote.md), each with the same sheets, numbered in an order you draw: the batch's songs and, for each, the style's song that is most like it, on the same lead at the nearest tempo. However small the batch, there are three of those at the least. Nothing says which are new. ROOM is the first sentence of the style's page.

A song goes in with three keeps, none calling it the same as a song of the library. From then on it counts as one of those, in the draws and the ballots too, though its file waits for the pull request. Of two new songs a voter calls one, only one goes in: the one fewer such calls name, or else the one drawn first. A song voted out isn't mended and put again. Its seed, its row and its carol may be dealt again, to another writer. Stop and say so if fewer than two in three of a batch go in (opinion): what is wrong then is the task or the brief.

A voter's fourth answer decides no vote: `DESK b-section` says that the sound changes there, and a voter whether a listener would call it a section. A song that goes in though two of the three hear none counts as one that stays when the next are dealt (opinion).

### 5. Hold the comments to the notes

Name the file by its `// name` line, in lower case with hyphens, and drop that line and the draft's `// plays` lines. Then [comments.md](briefs/comments.md), a fresh agent for up to six songs. You change what it reports, comments alone, and run `DESK check` again.

### 6. Add

The file goes to `src/songs`, its name into the list, and its row out of [rows.md](styles/rows.md), so that no two songs are asked for the same. `just test` reads every file. The pull request's body gives what [REVIEW.md](../../../REVIEW.md#must-run)'s Songs item asks for.

Nothing else the engine plays changes in a pull request of songs, but for a number of the mix that a test then fails on and names `lofi_measure --pins` for. Such a number is read over the library's songs, so new ones move it. With the songs in the list, run `cargo run -q --release -p pixtuoid-lofi-tools --bin lofi_measure -- --pins`, set the number to what it prints, and run `just test` again. The body says what moved, and in which styles: the plate's sends are every style's. The number goes in with the songs, since it can't be read before them and `just test` fails without it, and the pull request then waits for the judge's verdict, which songs alone don't need (`AGENTS.md`, "Changing the sound"). One whose test passes stays, whatever `--pins` prints.

A song that needs a new voice, or that sounds right only at another level, waits for that change's own pull request.

## What needs the owner's Mac

A session with only this repo makes a song from end to end. What it can't do, and says so:

- hear a song beside the playlists, or run the judge: the recordings are copyrighted and stay there;
- measure a library beside its playlist, trait by trait, or add rows to [rows.md](styles/rows.md): the comp's columns are what was read off the tracks, numbers alone.
