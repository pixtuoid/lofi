---
name: procedural-lofi
version: 1.0.0
description: "Generate a lofi soundtrack ENTIRELY in code — no sampled audio ships. Fingerprint a beloved reference recording, shape synthesis to the measured spectral + temporal curve, freeze one human-blessed take into constant tables, then grow a seeded generator judged by A/B batches (~0 KB, no sample to license). Use when adding generative lofi to an app, game, terminal UI, or site, or on 'add another lofi voice'. Bundles the parameter tables (LOFI-BIBLE.md), the A/B judge and the playlist study."
---

# Procedural Lofi — build a soundtrack in code, not in a sample pack

This skill is the end-to-end recipe for a lofi soundtrack that is **synthesized at
runtime from constants** — no audio file ships, and no two minutes sound the same.

**`reference/LOFI-BIBLE.md`** holds the parameter tables: harmony (chord grammar,
voice-leading, register clamps), groove (swing %, drag ms, velocity curves), per-voice
sound design (pad / bass / EP keys / sparkle / drums / texture / tape chain), mix targets
(band shares, HPF strategy, loudness), and generative lessons from prior art. Every number
is cited and, where it conflicts with a measurement, the measurement wins. Read it when you
reach the step that needs it. This file is the map.

---

## The core idea (why code, not samples)

A sampled lofi loop is: (a) a licensing liability, (b) heavy to bundle, and (c) audibly
repetitive — the brain catches a loop seam on its 3rd or 4th pass (LOFI-BIBLE's
anti-repetition row names the sources). Synthesizing it solves all three:

- **Legal**: you measure a reference to get target numbers (this band has 55% of the power,
  the centroid sits at 150 Hz) and never keep or ship its bytes; what ships is your own
  oscillator code hitting those numbers. US copyright doesn't extend to "any idea,
  procedure, process, system, method of operation, concept, principle, or discovery" (17
  U.S.C. § 102(b)); that this covers measured numbers is opinion, not legal advice.
- **Size**: a few kilobytes of constant tables + a synth function vs. megabytes of PCM.
- **Never repeats (in practice)**, from stacked tricks: (1) a style holds many songs, written ones
  (`songs`), all of which play before one comes round while the style holds, or a
  new one a seed (`compose`), and within a composed song the musical lanes loop in lockstep on a loop made **long
  enough** not to fatigue (the day loop doubled from 4 to 8 bars because a short looped
  melody *was* audibly repetitive — "loop the bed" does not mean "make it short"); (2)
  each song has a form (LOFI-BIBLE R11) that mutes and restores lanes over
  its loop, and a `Performance` layers each lane's gain by `Controls::intensity` on top, which
  a consumer sets, e.g. by how busy an office is.

The one law of the whole method:

> **Measurement is the machine's ears; taste is the human's.** You (or your tooling)
> cannot reliably *hear* whether it sounds good — you can only measure proxies (band
> energies, onset rate, dB deltas), which say where a sound sits, never that it is good.
> A human listens **once per major revision** and gives a yes/no. Pick your measurable
> proxy carefully, close the gap it shows, and hand over a finished audition — don't ask
> the human to babysit each tweak.

---

## The pipeline (five phases)

### Phase 0 — Audition in a scripting language first (numpy), NOT in your ship language

Prototype the whole sound in Python/numpy where the write→hear loop is seconds. Only port
to Rust/C++/wasm once a human has ratified the *sound*. Iterating synth recipes in a compiled
language first is the classic time sink.

### Phase 1 — Reference-fingerprint each sound

For the bed and each voice in it:

1. **Get a beloved reference.** An owner-supplied reference beats a "community ideal"
   every time — build to what *they* love, not to what a forum says lofi should be.
   (`yt-dlp` / `curl` for analysis only; for an endless live stream, `yt-dlp -g` gets the
   HLS URL, then `ffmpeg -t 180` grabs a finite slice.)
2. **Confirm the CHARACTER before deep-matching.** One sentence — "a sleepy night or a
   bright study session?" — saves wasted versions built to the wrong reference.
3. **Fingerprint it.** Measure **9 octave-band energies + spectral centroid + rolloff**.
   For anything *rhythmic or event-bearing* ALSO measure the **temporal** fingerprint —
   onset rate, inter-onset-interval spread, per-stroke decay, and the dB level of
   foreground events vs. the bed. Spectral averages are blind to events: a snare ghost
   doesn't show up in an averaged spectrum at all, only in the temporal pass.

### Phase 2 — Shape synthesis to the measured curve

Build your oscillators/noise-shapers and drive their parameters until a re-measurement of
*your* output lands within a few percentage points of the reference fingerprint. The
`LOFI-BIBLE.md` gives you the starting parameter values per voice; the fingerprint tells
you which way to push them. Search the literature for the *physics* (inharmonic tine
modes for a kalimba, tape wow/flutter + head-bump for the lofi chain) but *tune to the
reference*, not to the physics ideal.

### Phase 3 — Human LISTEN gate → freeze the realization

When the numbers converge, a human auditions once (`afplay file.wav` on macOS, or hand
them the wav). On yes:

> **The RNG was the composer. Freeze the one take they blessed.**

The generative script drew notes/velocities/timings from a seeded RNG. That *one seed's
output* is what got ratified — so capture its exact event stream into **constant tables**
(an exporter that prints a `.rs` / `.h` table), plus a **full-table checksum**. Do NOT re-run
the RNG in production and hope; a later library bump silently redraws and you ship a
different, un-ratified take. **The freeze is the contract.** (Subtlety: your exporter must
reproduce the *exact draw order* of the original — argument-evaluation order, nested draws
inside a `choice()` — or the frozen table desyncs from what was auditioned.)

### Phase 4 — Port + ship (synthesize at launch)

Port the numpy synth to your runtime language reading the frozen tables. Key engineering:

- **The port must keep the audition's fingerprints.** Keep the ratified fingerprint and
  checksum tests; passing them after the port is your oracle that nothing shifted.
- **No wall-clock reads inside the audio math.** Pass `dt` / `now` in as parameters. On
  wasm especially, `SystemTime::now()` isn't available — and a backgrounded tab that jumps
  the clock will otherwise ramp-snap your crossfades and burst-replay every queued event
  (the "stall-clock" bug). Clamp big `dt` gaps.
- **Loop the frozen composition, scatter only the stochastic layers.** All the musical
  stems (pad/drums/keys/sparkle) tile in lockstep on one loop length — make that loop long
  enough to not fatigue, and let the song's form and the busy-ness mute and fade whole
  stems (see "Never repeats" above). Tiny RAM: one copy of each stem loop.
- **Keep the sub band clear.** The sub-bass register must belong to the bass alone or the
  low end turns to mud. Two ways to get there: the textbook one is to high-pass every
  non-bass stem ~140 Hz (LOFI-BIBLE §4); the cheaper one this project used is to *voice the
  other stems out of that register in the first place* (mid-register EP notes; the sub
  register belongs to the bass lane alone) so there's nothing to filter. Either way, any
  "medium" noise goes in ONE texture stem — per-stem hiss *stacks* (every musical stem
  adding a little sums to real mud) — 25–35 dB below the music. This crate's holds its
  crackle alone: its owner heard the hiss as a fault (LOFI-BIBLE §3).

---

## The failure catalog (bugs this method hit, so you don't)

- **Reference outranks literature.** Search for physics; tune to the reference: the
  BIBLE's measured rows override its literature rows wherever they disagree.
- **Phantom-octave measurement bug.** Fingerprints extracted from the *listening artifacts*
  (stereo wav, soft-clipped) read every frequency halved (interleaved stereo read as mono =
  2× time-stretch). **Pin spectral references on the raw float synthesis chain, never on the
  exported/played wav.**
- **Spectral averages can't see events.** A snare ghost, a hat accent —
  measure them *temporally* (level vs. bed, onset rate) or you'll "match" a reference and
  still be missing its soul.
- **Head-only crossfade ≠ a seamless loop.** Fading the *start* of a loop back over its end
  leaves the wrap audible. A noise bed is filtered between copies of itself, so its ends
  meet: blending in a continuation past the loop point hides the step
  but mixes two unrelated noises, whose level dips in a linear blend.
- **Two frozen copies of one truth desync silently.** Derive the copy from its source, as the
  sidechain reads the drums' kicks, or a later edit to one drifts from the other
  with no error.
- **Control plane off the data plane.** A mute/volume press must not ride the same queue as
  audio frames — a synthesis burst can saturate the queue and eat the keypress, so the beds
  fade in *unmuted* while the UI says muted. Put mute/volume on an atomic flag the audio
  thread reads, separate from the frame channel.
- **Empty-room-uncanny.** A truly silent "idle" state feels broken, but a full bed under
  nothing feels wrong too. Keep the register (don't octave-drop), voice harmonically, and play
  the chords' rhythm softly under a sparse lead (LOFI-BIBLE R11) — neither the pad alone nor
  pure silence.

---

## Quickstart for a fresh project

1. Copy `reference/LOFI-BIBLE.md` into your repo (or just read it).
2. Install: `python3 -m venv .venv && .venv/bin/pip install numpy scipy` (+ `yt-dlp`,
   `ffmpeg` for grabbing references).
3. Pick and *character-confirm* a reference, and fingerprint it (Phase 1).
4. Prototype the voices in numpy (Phase 0) and shape them to the fingerprint until a
   re-measurement converges (Phase 2).
5. Human listens once. On yes, freeze the take + checksum (Phase 3).
6. Port to your runtime; keep the fingerprint tests as the oracle; synthesize at launch,
   loop the frozen composition, gate stems by busy-ness.

---

## The GENERATOR loop (this crate's composer — iterate in minutes, not design cycles)

Once a project graduates from frozen takes to a theory-constrained generator
(`compose`'s scores, which a `Performance` plays through `synth`'s voices and `stream`'s
chains), the iteration loop changes shape: the gate becomes **statistical** (`ab_judge.py`
judges a batch of songs, "Judging a change"; PASS = the GENERATOR ships — REGRESSION = tighten a
constraint and re-batch), and every taste axis is a data table or named const with ONE home:

| Want to change…            | Edit (all in `compose.rs` unless noted)                  |
|----------------------------|----------------------------------------------------------|
| what to work on next       | the Roadmap's order (AGENTS.md, "Changing the sound"); where a change stands: `study/score.sh TREE REFS OUT`'s scorecard; the mix's rows alone, no split: `--mix`; the stems' FAD rows alone: `--fad`; one factor's A/B: `study/ab.sh` |
| harmony vocabulary         | `compose::harmony`: `MAJOR_LOOPS` / `MINOR_LOOPS` (rows of bars of `Degree`s) |
| hiphop's songs             | `src/songs/hiphop`, a file each; `lofi_desk` drafts one, checks it and draws it |
| how a style's band plays (the lead's and the comps' instruments, registers, velocities and holds, the drums' gains, the bass's lag, whether the kick swings, the tempi and kits its songs span) | `style.rs`: its record's `playing` |
| the instruments, harmony, groove and form a seed draws, for a hiphop song's draft or a sleep song | `style.rs`: the `Writing` in its record's `songs` |
| a style's lane tones and levels | `style.rs`: its record's `sound` |
| one instrument's level beside the others its lane plays | its voice's own constant in `synth::voices`, as `PIANO_LEVEL` |
| sleep's melody rules       | the lead stage's consts and its `Role`s (quote, close, peak, leap bound, grid) |
| the drums a seed draws (kick figures, backbeat, hats, swing, lag, levels) | `compose::drums`' consts; their shares and chances: `style.rs`'s `GrooveChances` |
| the bass's register and velocity, and the line sleep's plays | `compose::bass`' consts; the line's chances: `style.rs`'s `BassChances` |
| the tape (drive, head bump, roll-off; wow and flutter) | `stream::lanes`' consts; the drive, `synth::recipe`'s `DRIVE` or a lane's own in `style.rs`'s `Recipe`s; the wow and flutter, `synth::wow_flutter`'s consts |
| the crackle                | `stream::schedule`'s `CRACKLE_POPS_PER_SEC` and `synth::voices`' `POP_*` consts; a style's level: `style.rs`'s `pop_peak_db` |
| each lane's gain by intensity, mix level | `stream::master`: `tier_gains`; `Performance::MASTER_GAIN` |
| a lane's width, the side's turn | `stream::widener`'s `*_SIDE_DB` and `KIT_SIDE_HZ`; `stream::shifter::SHIFT_HZ` |
| how a written song is struck | a comp's answer and strum: `compose::hands`' `ANSWER_SOFTER`, `STRING_GAP` and `UPSTROKE_SOFTER`; how evenly its hands strike: `compose`'s `HAND_ACCENT`; its lead's and comps' swing: `SWING_COMP` there; a mark's strength: a note's is `compose::hands`' `leant`, over the part's velocities (`style.rs`, `compose::bass`) and the lead's `PEAK_ACCENT`, a drum's the kit's `marks` (`style.rs`); the rest is the parts' own |
| what a written song is held to | `compose::desk`'s consts and `register`; its lead's notes: `style.rs`'s record; its tempo, 8th swing and drums' numbers: what its style plays, in `style.rs` and `compose::drums` |
| song form (intro, sections, outro, edges, the comp's hand-off) | `compose::form`'s consts; a style's lengths, intro edges and rests, and its lead's entry and rests: `style.rs`'s `form`; a filtered edge's corner: `stream::lanes::FILTERED_HZ` |
| **a new instrument**       | [CONTRIBUTING.md](../../../CONTRIBUTING.md#add-an-instrument)'s steps |

Mix LANES stay instrument-blind (`stream::master::lane_gain` sees lanes, never voices; a
consumer sets `Controls` and receives `Frame`s) — a lane is a busy-ness ROLE, whatever instrument
a song draws for it.

### Judging a change

Render the lane you changed alone (`cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition --
--solo <lane>`) for the owner's listen (AGENTS.md, "Changing the sound"), then the batch the judge
scores (`cargo run --release -p pixtuoid-lofi-tools --bin lofi_audition -- --batch judge`) → `ab_judge.py` gates it → tighten
or ship. A change to a shipped sound runs `study/ab.sh TREE REFS OUT` from a clean tree: it renders the batch at
the merge-base (`git merge-base origin/main HEAD`) and at the committed head, keeps the verdict in OUT, durable and
outside the repo, and the takes in the take store, which drops the least recently used past its limit
(`judge/takestore.py`), and `ab_judge.py` gates the pair (its header holds FAD's blind
spots; `verdict.judged` holds the verdict rule) against REFS, which holds each style's private corpus at
REFS/STYLE (`audio/` and its `manifest.json` of sha256s, never committed), in the venv `study/venv.sh` syncs to
`venvs/judge/uv.lock`. The PR body carries the `summary.md` that `ab_judge.py` writes into the batch
beside `judge.json`, judged at the PR's head; bytes judged before read their kept verdict, so a head that renders
what the last one did costs a render. A batch made by hand, DIR/base and DIR/cand each with the commit it rendered at in COMMIT, is judged
the same way:
```bash
S=.claude/skills/procedural-lofi; J=$($S/study/venv.sh $S/venvs/judge)
$J -I $S/scripts/ab_judge.py DIR --refs REFS
```
The owner's blind listen is optional and, when given, overrides the judge. A sitting checks the
judge: it hears `ab_listen.py`'s `PAIRS` pairs of the batch, each a clip of either side and none a sitting
beside it drew, and the judge scoring those same clips measures how often its FAD sides with the owner,
over every sitting; its tally overrides the judge only when the owner gives it as their verdict. The
judge's verdict on a sitting's few pairs a group is no gate, so the INSUFFICIENT it often exits 1 with is
expected, and `agreement` reads each pair's gain alone:
```bash
python3 $S/scripts/ab_listen.py listen DIR --out DIR/sitting-1
$J -I $S/scripts/ab_judge.py DIR/sitting-1 --refs REFS
python3 $S/scripts/ab_listen.py agreement DIR/sitting-1 [DIR/sitting-2 ...]
```
`ab.sh`'s batch is `OUT/ab-BASE-CAND`, whose `base` and `cand` are links into the take store. Where a sitting on it
says that one `is not a directory`, the store has dropped its takes: render them again, at the commit the batch's
name gives that side:
```bash
python3 -I $S/judge/takestore.py run $S/study/render.sh TREE COMMIT judge
```
