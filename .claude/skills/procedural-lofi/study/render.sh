#!/usr/bin/env bash
# Renders BATCH, a `lofi_audition --batch`, at COMMIT of TREE's repository,
# once, and prints the directory: OUT/g<sha>/BATCH, which no other commit's
# takes share. It builds the commit's own files, as `git archive` writes them,
# so what renders is the commit whatever TREE holds; a render that stopped
# short is never read as one.
#
#   render.sh TREE COMMIT BATCH OUT
set -euo pipefail

tree=$1 batch=$3 out=$4
sha=$(git -C "$tree" rev-parse --verify "$2^{commit}")
mkdir -p "$out"
dir="$(cd "$out" && pwd)/g${sha:0:12}"
takes="$dir/$batch"
lock="$dir/$batch.flock"
mkdir -p "$dir"

# one run per commit and batch at a time, so a second reads the first's render.
# The kernel drops the lock once nothing holds the descriptor open, as after a
# kill, and the file stays (lockf(1)). What outlives a run closes it (`9>&-`): a
# killed run's render, or a compiler cache's server its build started
exec 9>"$lock"
if ! lockf -s -t 0 9; then
    echo "render.sh: waiting on $lock" >&2
    lockf -s 9
fi
src="" stage=""
trap 'rm -rf ${src:+"$src"} ${stage:+"$stage"}' EXIT

if [ ! -f "$takes/COMMIT" ]; then
    src=$(mktemp -d "$dir/src.XXXXXX")
    stage=$(mktemp -d "$dir/stage.XXXXXX")
    git -C "$tree" archive "$sha" | tar -x -C "$src"
    # a target of its own: `git archive` stamps each file with the commit's time
    # (git-archive(1)), and cargo rebuilds a source only if it is newer than the
    # last build (https://github.com/rust-lang/cargo/blob/master/src/compiler/fingerprint/mod.rs,
    # "Mtime comparison"), so a shared target rendered another commit's binary
    (cd "$src" && cargo build --locked --release -p pixtuoid-lofi-tools --bin lofi_audition) 9>&-
    log="$dir/$batch.log"
    if ! "$src/target/release/lofi_audition" --batch "$batch" --out "$stage/$batch" \
        >"$log" 2>&1 9>&-; then
        echo "render.sh: the $batch render at ${sha:0:12} failed; see $log" >&2
        tail -3 "$log" >&2
        exit 1
    fi
    printf '%s\n' "$sha" >"$stage/$batch/COMMIT"
    # a render with no COMMIT never finished, and `mv` would nest the new one in it
    rm -rf "$takes"
    mv "$stage/$batch" "$takes"
fi
printf '%s\n' "$takes"
