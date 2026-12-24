#!/usr/bin/env bash
# Measures STYLE's private corpus as score.sh measures a commit's takes, and
# writes STYLE's quartiles into targets.json; the per-track measures stay in
# OUT, so the targets regenerate from the corpus alone.
#
#   targets.sh STYLE REFS OUT
#
# REFS holds each style's corpus at REFS/STYLE, its audio/ and manifest.json,
# never committed; OUT stays outside the repo, one for each style and each
# checkout, since a run writes over the last one's files. Keep it: after an edit
# of scorecard.py alone, `scorecard.py targets STYLE OUT` makes the quartiles
# anew.
set -euo pipefail

style=$1 corpus=$(cd "$2/$1" && pwd) out=$3
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
split_python=$("$here/venv.sh" "$here/../venvs/split")
analyze_python=$("$here/venv.sh" "$here/../venvs/analyze")
judge_python=$("$here/venv.sh" "$here/../venvs/judge")

# the split names the code that measures, so a run that stops short leaves no
# measure of the last run's beside it
rm -f "$out/study-$style.json" "$out"/{basstone,form,stemfad,timbre}.json
"$split_python" -I "$here/split.py" "$out" --corpus "$corpus"
"$analyze_python" -I "$here/analyze.py" "$out" "$style" "$style-"
"$judge_python" -I "$here/basstone.py" "$out" "$style-"
"$judge_python" -I "$here/form.py" "$out" "$style-"
"$judge_python" -I "$here/stemfad.py" "$out" "$style" ""
# the manifest's tracks, not whatever else sits in audio/; listed apart, so
# a refused corpus fails the run
listed=$(python3 -I "$here/../judge/corpus.py" "$corpus")
files=()
while IFS= read -r file; do
    files+=("$file")
done <<<"$listed"
"$judge_python" -I "$here/timbre.py" "$out/timbre.json" "${files[@]}"
python3 -I "$here/scorecard.py" targets "$style" "$out"
