# Contributing

You don't have to write code to help, or know music theory. Telling us what you heard is as useful as a change to the sound.

## Tell us what you heard

Leave it playing while you work. When something sounds wrong, or starts to get on your nerves, [open an issue](https://github.com/pixtuoid/lofi/issues/new) with:

- the command the player printed when it started, which plays the same songs again
- the version you have, which `git rev-parse --short HEAD` prints
- about how long it had been playing
- what bothered you, in your own words

## Change something and hear it

First [play it on your computer](README.md#play-it-on-your-computer). Then:

1. Play a song you can come back to. The same number always plays the same songs:

   ```sh
   cargo run --release -p pixtuoid-lofi-play -- --seed 7
   ```

2. Change something. An easy first one is the tempo: in `src/style.rs`, find `bpm` under `HIPHOP` and make both numbers larger.
3. Run the same command again, and listen for the difference.

A song is made in [layers](README.md#how-a-song-is-made), and each has its place in the code:

| Layer | Where |
|---|---|
| 1 · Instruments: how each one sounds | `src/synth/voices.rs` |
| 2 · Playing: the beat, the bass line, how the chords are played | `src/compose.rs`, and a file of its own in `src/compose/` for an instrument that has one |
| 3 · Chords and melody | `src/compose.rs` |
| 4 · The song: how it begins and ends, and who plays when | `src/compose/form.rs` |
| 5 · The style: tempo, which instruments, how much of each | `src/style.rs` |
| The mix: balance, echo and stereo | `src/stream/` |

When you know what you want to change but not what it is called, [this table](.claude/skills/procedural-lofi/SKILL.md#the-generator-loop-this-crates-composer--iterate-in-minutes-not-design-cycles) names the exact setting.

## Add an instrument

An instrument is a function that works out the sound of one note. Start with one that plays the tune, since one that plays the chords takes [a little more](#if-it-plays-the-chords).

1. **Write its sound.** In `src/synth/voices.rs`, `kalimba_note` is a short one to copy. It is given a note, how long it lasts, how hard it is played and how many samples make a second, and returns the samples. Start from how the real thing makes its sound, then tune it by ear. Beside each number, say where it comes from: a measurement, a paper, or your own ear.
2. **Give it a name.** Add it to `Instrument` in `src/compose.rs`, and to the two lists the compiler then asks you for: its name, and the function you wrote.
3. **Let songs choose it.** In `src/style.rs`, add it to the `instruments` of a style's `lead`, with a number for how often it comes up beside the others.
4. **Hear it.** This writes six songs to wav files in `audio-demos` and prints which instrument plays the tune, the `lead`, in each:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --seeds 6
   ```

   To hear the tune alone, with nothing over it:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --seeds 6 --engine whole --solo sparkle
   ```

5. **Run the tests**, which take a few minutes:

   ```sh
   cargo test --workspace --no-fail-fast
   ```

   `every_seed_composes_the_score_it_did` fails, because some songs now choose your instrument. Its message says what to change.
6. **Check the balance.** A new instrument can make the tune louder or softer in the mix than it was. This prints the level each layer is set to, beside the one it measures now:

   ```sh
   cargo run --release -p pixtuoid-lofi-tools --bin lofi_measure -- --pins
   ```

   The comment on `staging` in `src/style.rs` says how to follow a difference. If you aren't sure, leave it as it is and tell us.

### If it plays the chords

These play under the tune all the way through, so how they are played matters as much as how they sound.

- In step 3, add it to the style's `comp` instead, as a `CompPart`: the instrument, and how its part is written.
- To give it a way of playing of its own, as the guitar and the piano have, copy `src/compose/guitar.rs`.
- Set how loud it is so that it plays as loud as the first one in the list. `every_comp_part_plays_as_loud_as_its_pools_first` checks it.
- `--solo comp` plays the chords alone.

## Send it to us

Open a pull request with one change in it. Tell us what it changes and why, and which seeds show it best. If it changes the sound, attach a short clip from before and one from after: GitHub takes a wav file up to 25 MB, which is less than one whole song.

Two things we keep to:

- **Every sound is made by code.** No samples and no recordings, and no audio files in the repository.
- **The library needs no other crates.** The tools and the player may use them.

Then:

- We start the checks on your first pull request, and an automated review on every one. You can disagree with the review: say why, and we'll read it.
- If you changed the sound, we compare it with the playlists we learn from and post what we find. You can't run that part yourself, because those recordings aren't ours to share. Then a person listens, and has the last word.

[AGENTS.md](AGENTS.md) has the rules the code follows. It is written for coding agents, which read it by themselves, and its rules are the same for all of us.
