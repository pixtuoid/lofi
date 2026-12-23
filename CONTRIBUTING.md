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

1. Play a song you can come back to. The number after `--seed` picks the songs, and the same number always plays the same ones:

   ```sh
   cargo run --release -p pixtuoid-lofi-play -- --seed 7
   ```

2. Before you change anything, save the first song it plays, so that you can put the old and the new side by side:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --seeds 1 --start 7 --out audio-demos/before
   ```

3. Change something. An easy first one is the tempo: in `src/style.rs`, find `bpm` under `HIPHOP` and make both numbers larger.
4. Run the first command again, and listen for the difference.
5. When you like what you hear, save the same song again, with the command from step 2 and `audio-demos/after` in place of `audio-demos/before`.

A song is made in [layers](README.md#how-a-song-is-made), and each has its place in the code:

| Layer | Where |
|---|---|
| 1 · Instruments: how each one sounds | `src/synth/voices.rs` |
| 2 · Playing: the beat, the bass line, how the chords are played | `src/compose.rs`, and a file of its own in `src/compose/` for an instrument that has one |
| 3 · Chords and melody | `src/compose.rs` |
| 4 · The song: how it begins and ends, and who plays when | `src/compose/form.rs`, and how long each style's songs are and who rests in them under `form` in `src/style.rs` |
| 5 · The style: tempo, which instruments, how much of each | `src/style.rs` |
| The mix: balance, echo and stereo | `src/stream/` |

When you know what you want to change but not what it is called, [this table](.claude/skills/procedural-lofi/SKILL.md#the-generator-loop-this-crates-composer--iterate-in-minutes-not-design-cycles) names the exact setting.

## Add an instrument

First [play it on your computer](README.md#play-it-on-your-computer), if you haven't yet.

An instrument is a function that works out the sound of one note. Start with one that plays the tune, since one that plays the chords takes [a little more](#if-it-plays-the-chords).

Before you change anything, save twelve songs, and how loud each part is now. You'll compare with both later:

```sh
cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --seeds 12 --out audio-demos/before
cargo run --release -p pixtuoid-lofi-tools --bin lofi_measure -- --pins > audio-demos/before.txt
```

If your instrument is for the sleepy style, put `--style sleep` at the end of every `lofi_audition` command in this section, the one above included.

1. **Write its sound.** In `src/synth/voices.rs`, `kalimba_note` is a short one to copy. It is given a note, how long it lasts, how hard it is played, and how many numbers make a second of sound, and it returns those numbers. Start from how the real thing makes its sound, then tune it by ear. Beside each number you choose, say where it comes from: a measurement, a paper, or your own ear.
2. **Give it a name.** Add it to `Instrument` in `src/compose.rs`, and to the two lists the compiler then asks you for: its name, and the function you wrote.
3. **Let songs choose it.** In `src/style.rs`, add it to the `instruments` of a style's `lead`, which is what the code calls the tune, with a number for how often it comes up beside the others.
4. **Hear it.** This saves the same twelve songs as they are now, and prints which instrument has the `lead` in each:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --seeds 12 --out audio-demos/after
   ```

   If none of the twelve has it, make its number in step 3 larger.

   To hear the tune, which this tool calls `sparkle`, with nothing else playing:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --seeds 12 --engine whole --solo sparkle
   ```

5. **[Run the tests](#send-it-to-us).** `every_seed_composes_the_score_it_did` will usually fail, because some songs now choose your instrument. Its message says what to do. If a test about loudness or level fails, your instrument plays much louder or softer than the others, so set that right in its sound first.
6. **Check the balance.** A new instrument can make the tune louder or softer in the mix than it was, and the tests only catch a big change. So run the same `--pins` command again, this time into `audio-demos/after.txt`, and compare the `sparkle` line under your style's `staging`. The comment on `staging` in `src/style.rs` says how to follow a move. If you aren't sure, leave it as it is and tell us.

### If it plays the chords

The chords play under the tune for most of a song, and often pass from one instrument to another partway. So how they are played matters as much as how they sound.

- In step 3, add it to the style's `comp` instead, which is what the code calls the chords. Each entry is a `CompPart`: the instrument, and how its part is written.
- `CompPart::Keys` plays any instrument the way the electric piano is played. For a way of playing of its own, copy `src/compose/piano.rs`, add a `mod` line for your file beside the others in `src/compose.rs`, and add your part to `CompPart` there. The compiler then asks you for the rest.
- Set how loud it is with a constant beside its sound, as `PIANO_LEVEL` does, so that it plays as loud as the first one in the style's list. `every_comp_part_plays_as_loud_as_its_pools_first` checks it.
- In step 4, look for it under `comp`. That lists the instrument a song starts its chords on, then one it may pass them to, so pick a song that lists yours first. `--solo comp` plays only the first.
- In step 5, `a_plain_form_plays_every_cue_where_it_did` can fail too, for the same reason.
- In step 6, compare the `comp` line.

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

In the pull request, tell us what it changes and why, and which seeds show it best. If it changes the sound, attach a song from before and the same one from after, saved again if you have changed anything since. GitHub takes audio files [up to 25 MB](https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/attaching-files), and the wav of a whole song is usually bigger, so make an mp3 of each. [ffmpeg](https://ffmpeg.org/) does it, with the name of your song in place of `SONG`:

```sh
ffmpeg -i audio-demos/before/SONG.wav audio-demos/before.mp3
ffmpeg -i audio-demos/after/SONG.wav audio-demos/after.mp3
```

Two things we keep to:

- **Every sound is made by code.** No recordings, not even of a single note, and no audio files in the repository.
- **The library needs no other crates.** The tools and the player may use them.

What happens next:

- We start the checks on your first pull request, and an automated review on every one. You can disagree with the review: say why, and we'll read it.
- If you changed the sound, we compare it with the playlists we learn from and post what we find. You can't run that part yourself, because those recordings aren't ours to share. A person's ear has the last word.

[AGENTS.md](AGENTS.md) has the rules the code follows. It is written for coding agents, so if you use one, tell it to read that file and this one first. Its rules about the code are the same for all of us, and the ones about reviews, the merge queue and the Roadmap are ours to follow.
