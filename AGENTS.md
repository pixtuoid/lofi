# AGENTS.md

Instructions for any AI coding agent in this repo. A rule that governs one item lives on that item; read its doc comment and header before changing it.

<!-- org-rules:begin -->
## Org rules

Shared by every pixtuoid repo. The source is pixtuoid/.github's `.github/actions/org-rules/org-rules.md`, and that action fails CI when a repo's copy differs: change the rules there, then sync each repo's copy.

The owner's bar: every change is best practice, the best architecture design and the most future-proof, follows the industry's standard practice and these md rules, and refactors existing code that breaks them; no low-ROI work, no over-engineering, no legacy or backward-compatibility paths.

- **Evidence.** An external claim, "best practice" included, cites a doc URL or `path:line` fetched this session, or is labelled opinion. A session that says it can't do something names what it tried and the error, or says that it didn't try.
- **Refactor.** Existing code a change touches that breaks a written rule is refactored in that change. Any other code may be, in a commit of its own, when that removes a named defect, never on taste alone.
- **Every mechanism earns its upkeep.** Code, config, a test, a CI job or a doc stays only if it names a failure it prevents that nothing else already does. A maintained library, the platform or the upstream tool's own mechanism is reused before one is built.
- **One source.** What every repo shares lives once, in pixtuoid/.github or, for CodeRabbit, pixtuoid/coderabbit, and is referenced, never copied, but for these rules in each agent guide and the files a repo holds to reference the rest, whose drift the org-rules action fails CI on. The org's agent skills are pixtuoid/.github's `pixtuoid-dev` Claude Code plugin, which project settings enable but each clone installs once (code.claude.com/docs/en/plugins/loading, "Enabled in project settings but not installed"): `claude plugin install pixtuoid-dev --marketplace pixtuoid/.github --scope project`, which also declares the marketplace in the user's settings (code.claude.com/docs/en/discover-plugins, "Add and install from your shell", Claude Code v2.1.292 or later).
- **TDD.** A failing test, then the minimal implementation, then the commit.
- **Comments are WHY only**, doc prose included, and sit on the narrowest thing they constrain; a PR body says what the change does and why (the problem, why this approach, its shortcomings) as claims each checked against the diff, never how it got there, and is re-read against the head before it queues. Name the authority instead of restating its value. Measurements go in the PR body.
- **No magic numbers.** Reuse the existing authority, else one named constant at the narrowest scope; when a copy of a value must cross a boundary, a test pins the pair. No `unwrap()` outside tests.
- **Review findings.** A finding's premise is checked against the item it names before it is accepted. A refuted finding produces a mechanism (a test, a compile-time constraint, a CI gate) or nothing. A `pre-existing` one is fixed in the PR, refuted, or fixed in another PR that its reply links. A fix lengthens prose only when its disposition names a reader who would act wrongly without the added words.
- **Local review.** A session runs `/pixtuoid-dev:local-review` on its own work before a PR from the repo's own branches opens for review, and before a push to it, once open for review, carrying a change that neither answers a review thread, the owner's included, nor merges the base branch. The PR body names the head that review ended on, its last fold included, and such a change after that head is a finding; the rest is left to the [CI review](https://github.com/pixtuoid/.github/blob/main/.github/workflows/claude-review.yml).
- **Docs** change in the same commit as what they describe, and no new doc lands unless the owner asks.
- **Git.** Never force-push and never skip hooks. A fork's code is only read, on the web or with `gh pr diff`; no session checks it out, applies it or runs it on the owner's machine unless the owner asks, in chat, for that PR by number, once its whole diff has been read, and then at the head that was read. A change reaches `main` only through a pull request and the org's Mergify queue, a release PR aside, which merges by hand. The session that opened a PR queues it (`@mergifyio queue`) once every finding has its disposition and the repo's must-run results are in the body; whoever queues a bot's PR reads it first. A PR is called queued only once Mergify's merge queue status comment says so.
- **The [Roadmap](https://github.com/orgs/pixtuoid/projects/1) is the plan of record**, the owner's rule: every step (an item started or finished, a PR opened, merged or closed, a reorder) updates its item, the draft or the issue it tracks, in the same turn. Agents add Roadmap draft items, never issues.
<!-- org-rules:end -->

## The goal

Our own lofi, in several styles, each learned from a Lofi Girl playlist of its own, without leaving the genre. The A/B judge holds the genre; each style's guard rail is its own playlist's quartiles of a mix's spectral centroid and slope, which every sound change is read against with [`study/score.sh --mix`](.claude/skills/procedural-lofi/study/score.sh), and a change that takes a style out of either, or moves one already out further out, says so beside the judge's verdict. The first listener is [pixtuoid](https://github.com/pixtuoid/pixtuoid)'s office, which plays lofi for as long as it runs, so the music must not fatigue over hours.

## Changing the sound

The owner's order: each instrument is taken whole. First its timbre, a voice in `synth`. Then its part, what it plays (register, rhythm, density), written for it rather than inherited from the lane it sounds in. Then its place in a song's arrangement: which songs play it, and where in a song it enters and leaves. Instruments move in parallel, each in a session and a worktree of its own, for pace. The org's [Roadmap](https://github.com/orgs/pixtuoid/projects/1) holds that order and the work beside it: read it before choosing a change, and close the issue an item tracks from the PR that finishes it (`Fixes #n`).

An instrument is heard alone first by the owner, against its stem from the references where Logic Pro's Stem Splitter gives it one, then in the mix, where a quiet part hides what changed (opinion). [`study/score.sh`](.claude/skills/procedural-lofi/study/score.sh) prints a scorecard a style: every measured dimension against its playlist's quartiles, which [`study/targets.sh`](.claude/skills/procedural-lofi/study/targets.sh) measures, by layer of the signal chain, then how a song is laid out and how far apart two songs are. It locates a change against the playlist: a PR names the rows it moves, and a row is evidence, never the goal. The judge's FAD reads a mono fold, so the side rows rest on the card and the owner's ear; so do the harmony rows, on #65's factor runs (opinion).

A PR that changes the render, unless songs alone change it (`src/songs` and their list in `src/songs.rs`), records in its body the judge's verdict at its head, the `summary.md` [`study/ab.sh`](.claude/skills/procedural-lofi/study/ab.sh) writes (the `procedural-lofi` skill's "Judging a change"), which the queue squashes into main's commit: the judge runs on the owner's Mac, beside the private corpora (the owner's rule), so no CI job scores a PR. The owner's blind listen, when given, overrides it. The judge pairs takes by their names, so it scores no song that is added, and fails an edit of a few songs however good it is: a PR of songs alone owes no verdict and no row of the card, and records what [REVIEW.md](REVIEW.md#must-run) asks of them instead. Where each taste axis lives: the `procedural-lofi` skill's "GENERATOR loop". How to add an instrument: [CONTRIBUTING.md](CONTRIBUTING.md#add-an-instrument). The taste anchor is in [`docs/phase0-ratification.md`](docs/phase0-ratification.md).

## Map

- `perform`: the public engine, `Performance`, its `Controls` and lofi's output level.
- `stream`: the engine's chunk-invariant parts: the song schedule, the lane chains, the plate, what rain does to a song, the side's widener and shifter, and the master: each lane's gain for the intensity, and the ceiling.
- `compose`: a song's `Score` and `Form`, from its file, which `song` reads and `hands` strike. `desk` says which sixteenths each written note sounds on, which `sheet` prints, and holds the rules `lofi_desk` checks a song by, which reading and playing it don't; `draft` writes the file a song's writer fills in, dealt from a seed, who plays when by `arrange`, and `sheet` prints a song for a reader.
- `style`: one record per style: the time of day it plays at, how its band plays its songs, what a seed draws for a new one's writer, and how it sounds, its level beside the other styles' included.
- `songs`: the songs, a text file each, which says its style, and the list that names them.
- `synth`: voices, what each lane plays on them, and the recipe its chain in `stream` reads.
- `dsp`: the public primitives, and the causal filters other modules share, dependency-free on purpose.
- `audition`: lofi's own tools' access to the parts; no contract.

Beside `src/`, the unpublished members: `play/` plays lofi through the speakers, on the public API alone; in `tools/`, `lofi_audition` writes takes to wav files, `lofi_measure` measures the plate's sends and each style's levels again, beside what the source holds, and `lofi_desk` drafts, checks, prints and lists a song written in a text file, and measures whether its B section is heard; `bench/` is CodSpeed's benchmark.

## Invariants no single item owns

- **The score is bit-identical everywhere; rendered audio is not.** `+ - * /` are exact ([RFC 3514](https://rust-lang.github.io/rfcs/3514-float-semantics.html)) but `sin`/`exp` [are not](https://doc.rust-lang.org/std/primitive.f32.html#method.sin), so tests pin fingerprints, never sample values.
- **Output is a pure function of the seed and the `(position, Controls)` timeline**: no `render` chunking changes it, and song k's noise comes from `(seed, k)`, never from render history (the chunk-invariance and no-history tests).
- **The public API is what `src/lib.rs` exports, `#[doc(hidden)]` items aside** ([they promise nothing](https://predr.ag/blog/checking-semver-for-doc-hidden-items/)): every other `pub` is a semver promise. [`api/pixtuoid-lofi.txt`](api/pixtuoid-lofi.txt) lists it, and `just api` rewrites it.
- **No audio or video file is ever committed** (`.gitignore`, CI): the references are copyrighted.

## Workflow

- [`ci.yml`](.github/workflows/ci.yml) is the gate, and runs the [`justfile`](justfile)'s recipes. `mise exec -- just setup`, once per clone, installs the tools and turns on the pre-push hook, which runs `just preflight` first.
- [`codspeed.yml`](.github/workflows/codspeed.yml) compares a PR's render cost with main's. Its `CodSpeed Performance Analysis` check stands in for `lofi_bench`, on any PR but a release one, when it passed at the PR's head having compared every benchmark with main, none of them new, skipped or acknowledged. Whoever queues the PR reads that off the check, which the review can't. [`lofi_bench`](examples/lofi_bench.rs) gates what CI can't: the share of a core `Performance::render` takes in real time, in each style, and the wasm build playing finite sound. [REVIEW.md](REVIEW.md#must-run) says which of the two a PR's body names.
- [`mutants.yml`](.github/workflows/mutants.yml) runs `just mutants` on each merge to main that touches Rust, and gates nothing. Its job's summary, in the run of the merge's commit, lists each wrong version (mutant) of the merge's lines that its crate's tests miss, and each that times them out. The session that opened the merge's PR answers each one missed in a comment on that PR, with the test that catches it, and the PR that adds it if it is new, or why none should. One timed out is answered like one missed, unless its tests never end: a PR whose own code hung them would fail `ci.yml`'s job. A line it lists nothing for isn't proved tested: cargo-mutants never tries a `0.7` as a `0.8`, for one ([what it tries](https://mutants.rs/mutants.html)), nor changes anything in a method named `new` ([27.1.0](https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/visit.rs#L466)).
- A session pushes its own PR branches and queues its own PR as the org rules' Git bullet says. [`.mergify.yml`](.mergify.yml) is the org's queue, whose `@mergifyio queue` waits until the PR meets its `queue_conditions` ([queue](https://docs.mergify.com/commands/queue/)). A finding of the org's [shared review](https://github.com/pixtuoid/.github/blob/main/.github/workflows/claude-review.yml) that it refutes is dispositioned and resolved in its thread before the review re-runs (`gh run rerun <id> --failed`). For work no Roadmap item holds it adds a draft item, never a second one for work an item holds.
- A PR's title is its changelog line, unless [`release-plz.toml`](release-plz.toml) leaves it out for its type or scope. In 0.x, `feat`/`fix` bump the patch and `!` bumps the minor ([release-plz](https://release-plz.dev/docs/config)). A changed public `dsp` output takes `!`: pixtuoid's foley hears it, and no semver check does. A new `Controls` field doesn't ([`#[non_exhaustive]`](https://doc.rust-lang.org/cargo/reference/semver.html#struct-add-public-field-when-no-private)), as long as its default keeps the old sound.
- Releasing is the owner's: a hand-dispatched release PR, then the owner-approved `release` environment ([`release-plz.yml`](.github/workflows/release-plz.yml)).

## Conventions

- Reuse never adds a dependency to the published crate, which has none on purpose.
- Self-evident `0`/`1`/`2`, indices and test fixtures aren't magic numbers.
- A design change first looks up the field's standard design for its seam.
