# Contributing

You don't have to write code to help, or know music theory. Telling us what you heard is as useful as a change to the sound.

## Tell us what you heard

[Leave it playing](README.md#play-it-on-your-computer) while you work. When something sounds wrong, or starts to get on your nerves, [open an issue](https://github.com/pixtuoid/lofi/issues/new) with:

- the command the player printed when it started, which plays the same songs again
- the version you have, which `git rev-parse --short HEAD` prints
- about how long it had been playing
- what bothered you, in your own words

If you heard it on [pixtuoid.dev](https://pixtuoid.dev/), say so instead of the first two.

## Change something and hear it

First [play it on your computer](README.md#play-it-on-your-computer). Then:

1. Pick a song. Each hip-hop one is a text file in `src/songs`, named after the song, with a line that says `style hiphop`. Save it as it is now, so that you can put the old and the new side by side:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --song src/songs/two-small-knocks.txt --out audio-demos/before
   ```

2. Change something. An easy first one is the tempo: in the song's file, make the number after `tempo` larger.
3. Save it again, with the command from step 1 and `audio-demos/after` in place of `audio-demos/before`, and listen for the difference. If the song can't be read, the command names the line.

A song is made in [layers](README.md#how-a-song-is-made), and each has its place. Layers 2 to 4 of a hip-hop song are written in its file. The code composes the sleepy style's songs, each from a number, its seed:

| Layer | Where |
|---|---|
| 1 · Instruments: how each one sounds, and how loud beside the others | `src/synth/voices.rs`, and a file of its own in `src/synth/voices/` for an instrument that has one |
| 2 · Playing: the beat, the bass line, how the chords are played | hip-hop: the song's file, and `src/compose/hands.rs` for how its notes are struck; sleepy: `src/compose.rs`, `src/compose/drums.rs` and `src/compose/bass.rs` |
| 3 · Chords and melody | hip-hop: the song's file; sleepy: `src/compose/harmony.rs` for the chords, `src/compose.rs` for the melody |
| 4 · The song: how it begins and ends, and who plays when | hip-hop: the song's file; sleepy: `src/compose/form.rs`, and `form` under `SLEEP` in `src/style.rs` |
| 5 · The style: which instruments it has, and how loud the tune, the chords, the bass and the drums are | `src/style.rs` |
| The mix: how the balance changes as the room gets busier, echo and stereo | `src/stream/`; how loud the pad, the chords held long under the rest, plays then is in `src/style.rs`, and so is what keeps each style as loud in every room |

When you know what you want to change but not what it is called, [this table](.claude/skills/procedural-lofi/SKILL.md#the-generator-loop-this-crates-composer--iterate-in-minutes-not-design-cycles) names the exact setting.

## Add an instrument

First [play it on your computer](README.md#play-it-on-your-computer), if you haven't yet.

An instrument is a function that works out the sound of one note. Start with one that plays the tune, since one that plays the chords takes [a little more](#if-it-plays-the-chords).

Before you change anything, save the songs. You'll compare with them later:

```sh
cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --out audio-demos/before
```

That saves every hip-hop song. If your instrument is for the sleepy style, put `--style sleep` at the end of every `lofi_audition` command in this section, the one above included, and it saves twelve sleepy ones.

1. **Write its sound.** In `src/synth/voices.rs`, `kalimba_note` is a short one to copy. It is given a note, how long it lasts, how hard it is played, and how many numbers make a second of sound, and it returns those numbers. Start from how the real thing makes its sound, then tune it by ear. Beside each number you choose, say where it comes from: a measurement, a paper, or your own ear.
2. **Give it a name.** Add it to `Instrument` in `src/compose.rs`, and to the lists the compiler then asks you for: its name, the function you wrote, and whether a hand strums a chord on it, as on a guitar, or rolls it, as on keys.
3. **Let a song play it.** In `src/style.rs`, add it to the `instruments` of a style's `lead`, which is what the code calls the tune. A sleepy song picks its own, so under `SLEEP` add it to `lead_instruments` too, with a number for how often it comes up beside the others. A hip-hop song names its instruments, so open one in `src/songs` and put yours, by its name from step 2, on the line that says `lead`.
4. **Hear it.** This saves the same songs as they are now, and prints which instrument has the `lead` in each:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --out audio-demos/after
   ```

   If no sleepy song has it, make its number in step 3 larger.

   To hear the tune, which this tool calls `sparkle`, with nothing else playing:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --solo sparkle
   ```

   The tune plays where its song brings it in, which can be about a minute from the start, so a silent start doesn't mean your instrument is broken.

5. **Set how loud it is.** Pick a song whose `lead` is your instrument, and play it from `before` beside the same one from `after`. The tune should sit as well in the mix as it did. If it's too loud or too soft, multiply every number your function returns by a constant of its own, as `PIANO_LEVEL` does for the piano, then save the songs again with step 4's first command and listen again. Nothing else evens it out. If you aren't sure, leave it as it is and tell us.
6. **[Run the tests](#send-it-to-us).** Two will usually fail, and each one's message says what to do. One is `a_voice_sounds_its_note_at_its_level`, because it keeps how loud each instrument is and doesn't have yours yet. The other, for a sleepy instrument, is `every_seed_composes_the_score_it_did`, because some songs now choose yours, and for a hip-hop one, `the_judge_batch_gives_every_instrument_its_floor_and_no_more`, because few songs play yours yet.

### If it plays the chords

The chords play under the tune for most of a song, and often pass from one instrument to another partway. So how they are played matters as much as how they sound.

- In step 3, add it to the style's `comp` instead, which is what the code calls the chords. Each entry is a `CompStyle`: the instrument, how hard it is played, and how long a note rings, which a sleepy one has to say. Under `SLEEP` add the instrument to `comp_instruments` too, with its number. A hip-hop song names it on the line that says `comp`.
- In step 4, look for it under `comp`. That lists the instrument a song starts its chords on, then one it may pass them to, so pick a song that lists yours first. `--solo comp` plays the chords alone, on whichever has them.
- In step 5, the chords should sound as loud as they do on the first instrument in the style's list.
- In step 6, `a_plain_form_plays_every_cue_where_it_did` can fail too for a sleepy instrument, because songs choose differently now.

## Send it to us

First let [Rust's tools](https://doc.rust-lang.org/book/appendix-04-useful-development-tools.html) tidy the code and point out mistakes, then run the tests. It can take ten minutes or more:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
```

Some tests hold what the songs play, so they fail when you change it. If that is what you meant, their message says what to do. If another test fails and you can't tell why, send your change anyway and tell us.

Then open a pull request, with one change in it. [GitHub's guide](https://docs.github.com/en/get-started/exploring-projects-on-github/contributing-to-a-project) shows each step: you make a copy of the project under your own name, called a fork, then a branch, a commit and a push. You already have the code on your computer, so where the guide clones the fork, [point your folder at it](https://docs.github.com/en/get-started/git-basics/managing-remote-repositories) instead:

```sh
git remote set-url origin https://github.com/YOUR-NAME/lofi
```

In the pull request, tell us what it changes and why, and which songs show it best. If it changes the sound, attach a song from before and the same one from after, saved again if you have changed anything since. GitHub takes audio files [up to 25 MB](https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/attaching-files), and the wav of a whole song is usually bigger, so make an mp3 of each. [ffmpeg](https://ffmpeg.org/) does it, with the name of your song in place of `SONG`:

```sh
ffmpeg -i audio-demos/before/SONG.wav audio-demos/before.mp3
ffmpeg -i audio-demos/after/SONG.wav audio-demos/after.mp3
```

Two things we keep to:

- **Every sound is made by code.** No recordings, not even of a single note, and no audio or video files in the repository.
- **The library needs no other crates.** The tools and the player may use them.

What happens next:

- We start the checks on your first pull request, and an automated review on every one. You can disagree with the review: say why, and we'll read it.
- If you changed the sound, we compare it with the playlists we learn from and post what we find. You can't run that part yourself, because those recordings aren't ours to share. A person's ear has the last word.

[AGENTS.md](AGENTS.md) has the rules the code follows. It is written for coding agents, so if you use one, tell it to read that file and this one first. Its rules about the code are the same for all of us, and the ones about reviews, forks, the merge queue and the Roadmap are ours to follow.
