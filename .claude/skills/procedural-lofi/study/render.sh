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
lock="$dir/$batch.lock"
mkdir -p "$dir"

# one run per commit and batch at a time, so a second reads the first's render:
# mkdir is atomic, and a lock a SIGKILL left stays until removed by hand
# (https://mywiki.wooledge.org/BashFAQ/045)
until mkdir "$lock" 2>/dev/null; do
    if [ ! -d "$lock" ]; then
        # no run held it: one more try takes it, and if that fails with still no
        # lock there, no run is in the way, and mkdir's own error says what is
        mkdir "$lock" && break
        [ -d "$lock" ] || exit 1
    fi
    [ -n "${waiting:-}" ] || echo "render.sh: waiting on $lock" >&2
    waiting=1
    sleep 1
done
src="" stage=""
trap 'rm -rf ${src:+"$src"} ${stage:+"$stage"}; rmdir "$lock"' EXIT

if [ ! -f "$takes/COMMIT" ]; then
    src=$(mktemp -d "$dir/src.XXXXXX")
    stage=$(mktemp -d "$dir/stage.XXXXXX")
    git -C "$tree" archive "$sha" | tar -x -C "$src"
    # a target of its own: `git archive` stamps each file with the commit's time
    # (git-archive(1)), and cargo rebuilds a source only if it is newer than the
    # last build (https://github.com/rust-lang/cargo/blob/master/src/compiler/fingerprint/mod.rs,
    # "Mtime comparison"), so a shared target rendered another commit's binary
    (cd "$src" && cargo build --locked --release --example lofi_audition)
    log="$dir/$batch.log"
    if ! "$src/target/release/examples/lofi_audition" --batch "$batch" --out "$stage/$batch" \
        >"$log" 2>&1; then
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
