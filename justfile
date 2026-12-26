# The commands the git hooks, ci.yml and mutants.yml run, so each changes in one
# place; a workflow keeps inline only what runs nowhere else.

# One dialect on every platform: GitHub's Windows runners ship Git with Bash
# (https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md),
# so the test job's recipe runs there as it does here.
set shell := ["bash", "-euo", "pipefail", "-c"]

# mise.toml's tools, found without a shell that activates mise
_mise_paths := shell('command -v mise >/dev/null || exit 0; MISE_OFFLINE=1 mise env --paths')
export PATH := (if _mise_paths == '' { '' } else { replace_regex(_mise_paths, '\r?\n', PATH_VAR_SEP) + PATH_VAR_SEP }) + env('PATH')

# The nightly api/pixtuoid-lofi.txt is built on: rustdoc JSON is nightly-only,
# and mise.toml's cargo-public-api reads the nightlies its README's
# compatibility matrix lists for its version
# (https://github.com/cargo-public-api/cargo-public-api#compatibility-matrix)
API_NIGHTLY := "nightly-2026-12-15"
# the listing: `-s` is "--omit blanket-impls", in cargo-public-api's "shorthand
# for omitting noisy items" (`cargo public-api --help`)
# mise.toml's cargo-public-api, whatever else is on PATH
API_LIST := "RUSTUP_TOOLCHAIN=" + API_NIGHTLY + " mise exec -- cargo public-api -s"

# Turn on the pre-push hook and install mise.toml's tools, once per clone
setup:
    git config core.hooksPath .githooks
    mise install

# What pre-push runs: quick over a warm build, so the render-heavy tests stay CI's
preflight: fmt-check clippy doc api-check

fmt-check:
    cargo fmt --all --check

clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# The public docs, then every item's, every tool's and every example's: rustdoc
# resolves a link only on an item it renders
[doc('The public docs, then every item, tool and example, warnings as errors')]
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items --lib --bins --examples

# The public API, `#[doc(hidden)]` items aside (AGENTS.md), as a listing a PR's
# diff shows at review time; release-plz's semver check reports "in the release
# Pull Request and in the output of the `release-plz update` command"
# (https://release-plz.dev/docs/semver-check)
[doc('Rewrite api/pixtuoid-lofi.txt, the public API cargo-public-api lists')]
api: _api-nightly
    {{ API_LIST }} > api/pixtuoid-lofi.txt

# Fail when the public API moved off api/pixtuoid-lofi.txt
api-check: _api-nightly
    #!/usr/bin/env bash
    set -euo pipefail
    listed=$(mktemp)
    trap 'rm -f "$listed"' EXIT
    {{ API_LIST }} > "$listed"
    diff -u api/pixtuoid-lofi.txt "$listed" || {
        # a workflow command, as `ci-gate-needs` prints its own
        echo "::error::the public API moved off api/pixtuoid-lofi.txt: run 'just api' and commit it"
        exit 1
    }

_api-nightly:
    rustup toolchain install {{ API_NIGHTLY }} --profile minimal --no-self-update

# Every failing test, not only the first, and even then the doctests, which
# nextest doesn't run (https://nexte.st/docs/running/)
[doc('Run every test under cargo-nextest, then the doctests')]
test:
    #!/usr/bin/env bash
    set -uo pipefail
    failed=0
    cargo nextest run --workspace --all-targets --no-fail-fast || failed=1
    cargo test --workspace --doc || failed=1
    exit "$failed"

# No test holds a song to the desk's rules: one may get stricter after a song is
# accepted, and would fail it with no change of its own. Whoever edits a song
# meets today's.
[doc("Check the songs this branch adds or edits by lofi_desk's rules")]
songs base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    # fails where no song lies, which would check none and pass
    ls src/songs/*.txt > /dev/null
    # `git diff` leaves out a song git doesn't track yet
    {
        git diff -z --name-only --diff-filter=d --merge-base "{{ base }}" -- 'src/songs/*.txt'
        git ls-files -z --others --exclude-standard -- 'src/songs/*.txt'
    } | xargs -0r cargo run -q -p pixtuoid-lofi-tools --bin lofi_desk -- check

# `--workspace`, since from the root cargo-mutants changes the library alone. A
# mutant is tested by its own crate's tests (https://mutants.rs/workspaces.html).
# It exits 2 on one missed and 3 on one timed out
# (https://mutants.rs/exit-codes.html), and leaves each one's diff and log in
# mutants.out.
[doc("Name each wrong version (mutant) of the lines this branch changed that its crate's tests miss")]
mutants base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    changed=$(mktemp) index=$(mktemp)
    trap 'rm -f "$changed" "$index"' EXIT
    # a diff leaves out a file git doesn't track yet, so each is marked to be added,
    # in a copy of the index: the real one is its user's
    cp "$(git rev-parse --git-path index)" "$index"
    GIT_INDEX_FILE=$index git add --intent-to-add .
    # not `git diff`, whose output follows its user's config: cargo-mutants finds
    # no mutant in a diff it can't match, and exits 0
    GIT_INDEX_FILE=$index git diff-index -p -M --merge-base "{{ base }}" > "$changed"
    cargo mutants --workspace --in-diff "$changed"

# Cargo.toml's rust-version, checked as the Cargo book's CI guide checks it
# (https://doc.rust-lang.org/cargo/guide/continuous-integration.html#verifying-rust-version)
[doc("Check the build at Cargo.toml's rust-version")]
msrv:
    cargo hack check --rust-version --all-targets --locked

# The wasm32 build, and the lints and docs of the items the host build compiles out
wasm:
    cargo build --example lofi_bench --target wasm32-unknown-unknown
    cargo clippy --lib --example lofi_bench --target wasm32-unknown-unknown -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --document-private-items --lib --example lofi_bench --target wasm32-unknown-unknown

# A job blocks a merge only through ci-gate's needs
[doc('Check ci-gate needs every gating job')]
ci-gate-needs:
    #!/usr/bin/env bash
    set -euo pipefail
    jobs=$(yq '.jobs | keys | .[] | select(. != "ci-gate")' .github/workflows/ci.yml | sort)
    needs=$(yq '.jobs["ci-gate"].needs[]' .github/workflows/ci.yml | sort)
    if [ "$jobs" != "$needs" ]; then
        # a workflow command, which runs "sent to the runner over `stdout`" and which
        # "will create an annotation" (https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-commands);
        # run locally, it prints as plain text
        echo "::error::ci-gate's needs differ from the gating jobs (< jobs, > needs)"
        diff <(echo "$jobs") <(echo "$needs") >&2 || true
        exit 1
    fi
