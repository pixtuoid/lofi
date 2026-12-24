#!/usr/bin/env bash
# Judges TREE's committed head against its merge-base with origin/main on this
# machine, the verdict a PR that changes the render records in its body: renders
# both commits (`render.sh`), and runs TREE's `ab_judge.py` over the pair against
# REFS, each style's private corpus, in the judge's venv, synced to its lock
# first. OUT, which stays outside the repo, keeps the verdict in a directory of
# the pair's own, whose takes last until the take store (`takestore.py`) drops
# them. A factor gets a verdict before it gets a PR.
#
#   ab.sh TREE REFS OUT
set -euo pipefail

tree=$1 refs=$2 out=$3
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# a run of the take store's, which keeps every take it reads until it ends
# (`takestore.py`), by flock(1)'s boilerplate
# (https://github.com/util-linux/util-linux/blob/v2.41/sys-utils/flock.1.adoc)
[ -n "${TAKE_RUN_FILE-}" ] || exec python3 -I "$here/../judge/takestore.py" run bash "$0" "$@"

if [ -n "$(git -C "$tree" status --porcelain)" ]; then
    echo "ab.sh: $tree has uncommitted changes" >&2
    exit 1
fi
cand_sha=$(git -C "$tree" rev-parse HEAD)
base_sha=$(git -C "$tree" merge-base origin/main HEAD)
skill="$tree/.claude/skills/procedural-lofi"
python=$("$here/venv.sh" "$skill/venvs/judge")

base=$("$here/render.sh" "$tree" "$base_sha" judge)
cand=$("$here/render.sh" "$tree" "$cand_sha" judge)
work="$out/ab-${base_sha:0:12}-${cand_sha:0:12}"
mkdir -p "$work"
# removed first, since `ln` puts its link inside a directory it finds there, and
# symbolic, since a hard link keeps the disk of takes the store has dropped
rm -rf "$work/base" "$work/cand"
ln -sfn "$base" "$work/base"
ln -sfn "$cand" "$work/cand"

status=0
"$python" -I "$skill/scripts/ab_judge.py" "$work" --refs "$refs" >"$work/judge.log" 2>&1 || status=$?

echo "== ${cand_sha:0:12} exit $status"
# a group's row is its name, then its pairs and identical counts; a take's
# row starts with its name, whose words `_` joins
grep -E '^(group |[a-z]+ +[0-9]+ +[0-9]+ )|^unpaired|^kept: |verdict:|invalid|takes: base' "$work/judge.log" |
    sed -E 's/^FAD calibration, ([a-z]+):.*takes: /  \1 /' | cut -c1-120 || true
# the judge exits 1 for a failing verdict and for a run that stopped before
# one alike, so a run with no verdict line never scored
if ! grep -q '^verdict: ' "$work/judge.log"; then
    echo "ab.sh: no verdict; see $work/judge.log" >&2
    tail -3 "$work/judge.log" >&2
    exit $((status == 0 ? 1 : status))
fi
# a REGRESSION is this experiment's result, never this script's failure
exit 0
