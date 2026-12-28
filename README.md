# pixtuoid-lofi

Endless lofi, played by code. There are no recordings inside: every drum hit, chord and guitar note is worked out while you listen, and the songs keep coming for as long as you leave it on.

**Hear it now:** open [pixtuoid.dev](https://pixtuoid.dev/) and click the speaker in the bottom-right corner. It is the soundtrack of [pixtuoid](https://github.com/pixtuoid/pixtuoid), a little pixel office for your coding agents. If your system is set to reduce motion, the page stays still and shows no speaker; [play it on your computer](#play-it-on-your-computer) instead.

## The goal

Lofi you can leave on all day without getting tired of it, made in the open, so anyone can see how it works, use it and build on it.

## The idea

Other projects make lofi with code too. What we add is a yardstick: the lofi people already love.

Each of our styles has a Lofi Girl playlist to learn from. We measure how that music sounds, how fast it is, how bright, how wide, how loud the drums are, and hold ours up against it each time we change the sound. The numbers show where we are still off, and a person's ear has the last word. The songs are our own.

## How a song is made

In layers, each resting on the one below:

```mermaid
---
config:
  flowchart:
    wrappingWidth: 600
---
flowchart BT
  accTitle: The layers of a lofi song
  accDescr: From the bottom up, the instruments, the playing, the chords and melody, the song, the style, then the mix, which is what you hear.
  L1["<b>1 · Instruments</b><br/>drums, bass, guitar, piano, electric piano, vibraphone…"]
  L2["<b>2 · Playing</b><br/>the beat, the bass line, the rhythm of the chords"]
  L3["<b>3 · Chords and melody</b><br/>the tune, and the harmony under it"]
  L4["<b>4 · The song</b><br/>how it begins and ends, and who plays when"]
  L5["<b>5 · The style</b><br/>hip-hop, bossa nova, jazz and house by day, sleepy by night"]
  MIX["<b>The mix</b><br/>balance, echo and stereo"]
  OUT(["What you hear"])
  L1 --> L2 --> L3 --> L4 --> L5 --> MIX --> OUT
```

Every song has a style, which shapes every layer under it. The songs are written ahead, note by note, and played live: no two times through one are struck quite alike. When one song ends, another begins, in a style that suits the time of day. The music also follows the room: tell it how busy it is and whether it's raining, and it adjusts as it plays.

## Play it on your computer

With [Rust installed](https://rustup.rs/), this downloads the code and plays it through your speakers until you press Ctrl+C:

```sh
git clone https://github.com/pixtuoid/lofi
cd lofi
cargo run --release -p pixtuoid-lofi-play
```

The first run takes a little longer, because it builds the player. On Linux, install `pkg-config` and ALSA's development files before it: `libasound2-dev` on Debian and Ubuntu, `alsa-lib-devel` on Fedora.

To choose what you hear, add your choices after `--`. This is lofi for a rainy night, with no drums:

```sh
cargo run --release -p pixtuoid-lofi-play -- --time night --mood calm --rain
```

`--help` in the same place lists them all.

## Save some songs

In the same folder, this writes one song to a wav file:

```sh
cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --song src/songs/two-small-knocks.txt
```

Every song has a file beside that one, which says its style. Leave `--song` and its file out to save all the hip-hop ones, and put `--style` and another style's name in their place to save all of that one's.

## Use it in your own program

```sh
cargo add pixtuoid-lofi
```

```rust
use pixtuoid_lofi::{Controls, Frame, Performance};

// 7 is the seed: another number, another run of songs
let mut music = Performance::new(7, Controls::default().with_intensity(1.0));

// fill a chunk with the next bit of music; your program does this over and over
let mut chunk = [Frame::default(); 1024];
music.render(&mut chunk);
assert_eq!(music.position(), 1024);
```

It brings in no other crates, and it doesn't play the sound itself: your program renders ahead of time, outside the audio callback, and sends each chunk to the speakers, as [this small player](https://github.com/pixtuoid/lofi/blob/main/play/src/main.rs) does. Each `Frame` is one left and one right sample, at `dsp::SAMPLE_RATE` a second.

[The docs of `Controls`](https://docs.rs/pixtuoid-lofi/latest/pixtuoid_lofi/struct.Controls.html) say what each one changes in the music.

The same seed, given the same `Controls` at the same moments, plays the same songs on every computer. The sound can differ very slightly between them, because Rust's [`sin`](https://doc.rust-lang.org/std/primitive.f32.html#method.sin) and `exp` do. This holds within one release of lofi. Any new release, even a patch, may bring new songs, and the seed then plays others.

## Work on it

[CONTRIBUTING.md](https://github.com/pixtuoid/lofi/blob/main/CONTRIBUTING.md) shows you how: tell us what you heard, change something and hear it, or add an instrument.

## License

MIT
