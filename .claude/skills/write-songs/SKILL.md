---
name: write-songs
description: "Write songs for lofi's engine, note by note, as the text files it plays: draw a task, write, check, read, look for known tunes, vote, add. Use when asked for a new song, more songs in a style, a set of songs such as a Christmas one, or a change to a written song's notes. For how a song sounds (a voice, a mix level, the generator), use procedural-lofi."
---

# Write songs

A song is a text file in `src/songs/STYLE/`, and its name in the style's list in `src/songs.rs`. The engine plays what the file says and nothing else. An agent writes the notes, and agents who had no part in it decide whether they go in.

None of them can hear it. What stands in for the ear is what went wrong before: the briefs here hold what the owner said of songs they heard, and what readers named in song after song until it was asked for otherwise. Keep to a brief's words when you hand it on; most of its sentences were bought with a song.

Where the rest is said, so that it isn't said here:

- how a file is written: the first comment of `src/compose/song.rs`;
- what breaks a rule, and the registers: `src/compose/desk.rs`, which `lofi_desk check` runs;
- what the tools answer: `lofi_desk --help`, `lofi_audition --help`. Run them as `cargo run -q --release -p pixtuoid-lofi-tools --bin lofi_desk -- --style STYLE check FILE`;
- how a change reaches main: `AGENTS.md`.

## The way of a song

Work in a folder of your own outside the checkout, a folder a song. Every reader and voter is a fresh agent that gets a brief and the sheets it names, and is told nothing of what others found. Songs that wait for nothing run side by side.

### 1. Draw

One song's task is a seed's draft, a row of its style's page, and a turn.

1. **The draft**: `lofi_desk draft SEED` prints the chords, the drums, the tempo, the instruments and who plays when. Take seeds in order, and pass over one whose
   - chord loop another song of the batch has, wherever in the loop it starts;
   - lead instrument more than half the batch has already;
   - lead another song of the style has within 1 bpm of its tempo: voters called such pairs one song. `grep -E '^(key|tempo|lead|comp) ' src/songs/STYLE/*.txt` shows what there is.

   Move it with `--key` onto a note few songs stand on, and never one where a song has the same lead with the same comp.
2. **The row**: how the tune opens and what it is like, off one track of the style's playlist. Whatever a task leaves open, every writer settles in the same way, and songs that agree on it are one song to whoever hears them all day. Of two songs on one lead within 5 bpm, no two enter at one place of the bar. Take the row out of the page in the pull request that adds the song.
3. **The turn**: where the song leaves its loop and how (LOFI-BIBLE's R11 is the rule). Eight bars that start on a section's first bar, 40 to 65 of 100 of the way through. Deal each of the three lists in [write.md](briefs/write.md#how-a-song-turns) so that neighbours differ.
4. **A name's ground**: the names already taken, so that the writer gives another.

A song about something, or on a carol, gets that in its task as well, and only tunes [known-tunes.md](known-tunes.md) lists may be used.

### 2. Write

An agent a song, with [write.md](briefs/write.md), the style's page and its task. It hands over a file `lofi_desk check` finds no fault in.

### 3. Read, and look at the tune

Two agents, neither told of the other:

- [read.md](briefs/read.md), with the song's sheet (`lofi_desk sheet FILE`) and nothing else;
- [tune.md](briefs/tune.md), the one look for a tune in copyright. A song goes back only when it sings a phrase of a song in copyright, notes and rhythm both, that a listener would name (the owner's rule). A stricter one was tried: counting notes alone, more than half of our songs shared five in a row with some famous line, and what was mended for it got worse.

Then the writer gets both reports with [repair.md](briefs/repair.md), once. A phrase changed for its tune is looked at once more by the same reader, and that is the end of it.

### 4. Hear the turn

```bash
cargo run -q --release -p pixtuoid-lofi-tools --bin lofi_audition -- --style STYLE --song FILE --out FOLDER
"$(.claude/skills/procedural-lofi/study/venv.sh .claude/skills/procedural-lofi/venvs/analyze)" .claude/skills/write-songs/heard.py FILE WAV FIRST
```

It prints how far the turn stands from the song's other bars. Under 2, somebody working beside it hears one section from end to end: the writer changes who plays, not the tune. Six turns that every reader of the notes had kept weren't heard, since the whole band played on through them.

### 5. Vote

Three agents with [vote.md](briefs/vote.md), each with the same sheets: the batch's songs among three from `src/songs/STYLE/` that they are most like, the same lead at the nearest tempo first, numbered in an order you draw. Nothing says which are new.

A song goes in with three keeps, none calling it the same as another. Of two new songs called one, one goes. A song voted out isn't mended and put again. Stop and say so if fewer than four of six go in: what is wrong then is the task or the brief.

### 6. Hold the comments to the notes

[comments.md](briefs/comments.md), a fresh agent for up to six songs. In our first 47 songs dozens had gone untrue when a note was mended after them.

### 7. Add

The file goes to `src/songs/STYLE/`, named by the song's name in lower case with hyphens, and that name into the list. Drop the draft's `// plays` lines, the writer's task. `just test` reads every file. The pull request's body gives, for each song, its votes, what any voter called it the same as, and what the look at its tune answered.

Songs go in a pull request with nothing else in it. One that needs a new voice or another level waits for that change's own.

## What needs the owner's Mac

A session with only this repo makes a song from end to end. What it can't do, and says so:

- hear a song beside the playlists, or run the judge: the recordings are copyrighted and stay there;
- measure a library beside its playlist, trait by trait. The rows in `styles/` are what was read off the tracks, numbers alone;
- hold a tune against `~/Developer/lofi-listen/library/tunes/openings.txt`, 591 famous first phrases. They are in copyright, so they aren't here. The list only told the reader where to look first, and the reader's own memory is the check in both places.
