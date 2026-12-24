#!/usr/bin/env bash
# Renders BATCH, a `lofi_audition --batch`, at COMMIT of TREE's repository,
# once for every OUT on this machine, and prints its takes' directory in the
# take store (`takestore.py`), where they last as long as a script that holds
# the store (`hold.sh`) reads them. It builds the commit's own files, as `git
# archive` writes them, so what renders is the commit whatever TREE holds; a
# render that stopped short is never read as one.
#
#   render.sh TREE COMMIT BATCH
set -euo pipefail

tree=$1 batch=$3
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
sha=$(git -C "$tree" rev-parse --verify "$2^{commit}")
# shellcheck source=hold.sh
. "$here/hold.sh"
dir="$(dirname "$store_lock")/renders/${sha:0:12}-$batch"
takes="$dir/takes"
lock="$dir/lock"
mkdir -p "$dir"

# one run per commit and batch at a time, so a second reads the first's render.
# The kernel drops the lock once nothing holds the descriptor open, as after a
# kill, and the file stays (lockf(1)). What outlives a run closes it (`9>&-`),
# and the store's (`8>&-`): a killed run's render, or a compiler cache's server
# its build started
exec 9>"$lock"
if ! lockf -s -t 0 9; then
    echo "render.sh: waiting on $lock" >&2
    lockf -s 9
fi
src="" stage=""
trap 'rm -rf ${src:+"$src"} ${stage:+"$stage"}; dropped' EXIT

if [ ! -f "$takes/COMMIT" ]; then
    src=$(mktemp -d "$dir/src.XXXXXX")
    stage=$(mktemp -d "$dir/stage.XXXXXX")
    git -C "$tree" archive "$sha" | tar -x -C "$src"
    # a target of its own: `git archive` stamps each file with the commit's time
    # (git-archive(1)), and cargo rebuilds a source only if it is newer than the
    # last build (https://github.com/rust-lang/cargo/blob/master/src/compiler/fingerprint/mod.rs,
    # "Mtime comparison"), so a shared target rendered another commit's binary
    (cd "$src" && cargo build --locked --release -p pixtuoid-lofi-tools --bin lofi_audition) 8>&- 9>&-
    log="$dir/log"
    if ! "$src/target/release/lofi_audition" --batch "$batch" --out "$stage/$batch" \
        >"$log" 2>&1 8>&- 9>&-; then
        echo "render.sh: the $batch render at ${sha:0:12} failed; see $log" >&2
        tail -3 "$log" >&2
        exit 1
    fi
    printf '%s\n' "$sha" >"$stage/$batch/COMMIT"
    # a render with no COMMIT never finished, and `mv` would nest the new one in it
    rm -rf "$takes"
    mv "$stage/$batch" "$takes"
fi
touch "$dir"
printf '%s\n' "$takes"
