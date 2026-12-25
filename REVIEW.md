# Review rules

What the automatic review ([`review.yml`](.github/workflows/review.yml)) checks in this repo, on top of [`AGENTS.md`](AGENTS.md) and the [review contract](https://github.com/pixtuoid/.github/blob/main/.github/workflows/claude-review.yml), which owns severity, format, evidence and the lenses every repo's review shares. Each rule names the failure it catches.

**Published contracts** here: the public API, the songs a seed plays within a release, and a shipped sound.

## Traps: the obvious reading is wrong here

- **The rng draw order is the sound.** A draw added anywhere but the tail of one of `compose::hands`' streams, or a re-pinned `the_test_song_is_struck_as_it_was`, `a_song_plays_every_cue_where_it_did`, `a_seed_shuffles_a_library_as_it_did` or `every_frozen_take_matches_its_ratified_fingerprint`, is a sound change, never a test fix: CI goes green on an office that plays its songs another way.
- **Semver rides the PR's title**, which the queue's squash makes main's commit title (the org's `.mergify.yml`, `commit_message_format`), and so the changelog line. A change [`AGENTS.md`](AGENTS.md#workflow) says takes `!`, without `!` there, ships a break as a patch.

## Always check

- New behavior without a test.

## Do not flag

- Anything a [`ci.yml`](.github/workflows/ci.yml) job gates, compiling included; pure style.
- Behavior documented where it is constrained: read the item's doc comment and the comments on the lines it governs first.
- Speculative defense in depth where a primary defense holds; risks that need unreachable preconditions.
- Runtime cost off `Performance::render`'s path, unless measurable. `render` runs for as long as the listener plays, so a cost on its path is flagged against `examples/lofi_bench.rs`'s per-chunk and mean-CPU gates.

## Correctness

- **CI-only gates**: name each `ci.yml` job the diff can turn red that a local `just test` does not run.
- **Siblings**: a guard added to some of a sibling set (the `HIPHOP` and `SLEEP` style records, the `Lane` arms, the `Instrument` seam) or to one caller of a shared fn: check the full set. A new lane joins `a_songs_lanes_keep_to_their_registers`, `every_lane_stays_finite_for_ten_minutes` and `a_voice_sounds_its_note_at_its_level`.
- **Population**: a list that selects a set (`Cargo.toml`'s `include`, the CI matrix, a test's seed sweep): name the set before and after; a silent shrink is a defect.
- **Test isolation**: a new or changed test reads no ambient state.
- **Security**: the trust boundary is CI. On a `.github/` change, report a secret in a command or log, untrusted code in a secret-bearing job, an argument spliced into a shell as code, or a gate the diff loosens, a fork, bot or cancelled run that no longer fails closed included. When the diff touches none, the summary says so.

## Design

1. **Consumers**: trace each changed `pub` item to its consumers here (`play/`, `tools/`, `bench/`, `examples/`, the README's doctest) and to pixtuoid, whose office plays a `Performance` and whose foley calls `dsp`.
2. **Load-bearing**: a hand-rolled mechanism `std` already provides is answered "reuse X", never with a new dependency of the library. Its zero dependencies, the chunk-invariant and history-free render, and the frozen takes are load-bearing.

## Must-run

The review only reads, so the author runs each item here the diff touches and writes its result, for the head it ran at, into the PR body; the `/pixtuoid-dev:local-review` skill runs them.

- **Render cost**: for a change on `Performance::render`'s path, the body either says that CodSpeed's check stands in for `lofi_bench`, on [AGENTS.md](AGENTS.md#workflow)'s terms, or gives the result of `lofi_bench` run natively and on wasm, with the machine and the numbers. A release PR always gives the result, since rises too small to fail the check add up.
- **Songs**: the body gives, for each song the PR adds, how its voters voted and which song any of them called it the same as, and for each it adds or whose tune it changes, what a look for a tune in copyright found. The [`write-songs`](.claude/skills/write-songs/SKILL.md) skill has both the vote and the look. On a pull request from outside the repo, whoever runs the two here writes what they gave into its body. A release PR gives the scorecard ([`study/score.sh`](.claude/skills/procedural-lofi/study/score.sh)) of each style whose songs changed since the last release, since no PR of songs alone is scored; its rows block nothing.
