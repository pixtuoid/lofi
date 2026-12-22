# pixtuoid-lofi

Endless lofi, played by code. There are no recordings inside: every drum hit, chord and guitar note is worked out while you listen, and the songs keep coming for as long as you leave it on.

**Hear it now:** open [pixtuoid.dev](https://pixtuoid.dev/) and click the speaker in the bottom-right corner. It is the soundtrack of [pixtuoid](https://github.com/pixtuoid/pixtuoid), a little pixel office for your coding agents.

## The goal

Lofi you can leave on all day without getting tired of it, made in the open, so anyone can see how it works, use it and build on it.

## The idea

Other projects make lofi with code too. What we add is a yardstick: the lofi people already love.

Each of our styles has a Lofi Girl playlist to learn from. We measure how that music sounds, how fast it is, how bright, how wide, how loud the drums are, and hold ours up against it each time we change the sound. The numbers show where we are still off, and a person's ear has the last word. The songs are our own.

## How a song is made

From the bottom up, the way a band would do it:

```mermaid
---
config:
  flowchart:
    wrappingWidth: 600
---
flowchart BT
  accTitle: How a lofi song is made, from the bottom up
  accDescr: First the instruments, such as drums, bass, guitar and electric piano. Then what each one plays, such as the beat and the bass line. Then the chords and the melody. Then the whole song, its beginning, middle and end, and who plays when. Then the style, hip-hop by day and sleepy by night. Last the mix, which balances everything and adds some echo and stereo, and that is what you hear.
  L1["<b>1 · Instruments</b><br/>drums, bass, guitar, electric piano, vibraphone…"]
  L2["<b>2 · Playing</b><br/>the beat, the bass line, the rhythm of the chords"]
  L3["<b>3 · Chords and melody</b><br/>the tune, and the harmony under it"]
  L4["<b>4 · The song</b><br/>how it begins and ends, and who plays when"]
  L5["<b>5 · The style</b><br/>hip-hop by day, sleepy by night"]
  MIX["<b>The mix</b><br/>balance, echo and stereo"]
  OUT(["What you hear"])
  L1 --> L2 --> L3 --> L4 --> L5 --> MIX --> OUT
```

When one song ends, a new one begins. The music also follows the room: tell it the time of day, how busy it is and whether it's raining, and it adjusts as it plays.

## Save some songs

In a clone of this repo, this writes four of them to wav files:

```sh
cargo run --release --example lofi_audition -- --seeds 4
```

## Use it in your own program

```sh
cargo add pixtuoid-lofi
```

```rust
use pixtuoid_lofi::{Controls, Frame, Performance};

// 7 is the seed: another number, other songs
let mut music = Performance::new(7, Controls::default().with_intensity(1.0));

// fill a chunk with the next bit of music; your program does this over and over
let mut chunk = [Frame::default(); 1024];
music.render(&mut chunk);
assert_eq!(music.position(), 1024);
```

It brings in no other crates, and it doesn't play the sound itself: your program sends each chunk to the speakers. Each `Frame` is one left and one right sample, at `dsp::SAMPLE_RATE` a second.

The same seed, in the same room, writes the same songs on every computer. The sound can differ very slightly between them, because Rust's [`sin`](https://doc.rust-lang.org/std/primitive.f32.html#method.sin) and `exp` do.

## Work on it

[AGENTS.md](https://github.com/pixtuoid/lofi/blob/main/AGENTS.md) has the map of the code and how the sound gets better.

## License

MIT
