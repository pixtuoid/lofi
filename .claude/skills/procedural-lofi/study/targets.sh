#!/usr/bin/env bash
# Measures STYLE's private corpus as score.sh measures a commit's takes, and
# writes STYLE's quartiles into targets.json; the per-track measures stay in
# OUT, so the targets regenerate from the corpus alone.
#
#   targets.sh STYLE REFS OUT
#
# REFS holds each style's corpus at REFS/STYLE, its audio/ and manifest.json,
# never committed; OUT stays outside the repo.
set -euo pipefail

style=$1 corpus=$(cd "$2/$1" && pwd) out=$3
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
split_python=$("$here/venv.sh" "$here/split-requirements.txt")
analyze_python=$("$here/venv.sh" "$here/analyze-requirements.txt")
judge_python=$("$here/venv.sh" "$here/../judge/judge-requirements.txt")

"$split_python" -I "$here/split.py" "$out/stems.json" --corpus "$corpus"
"$analyze_python" -I "$here/analyze.py" "$out/stems.json" "$style-" "$out"
"$judge_python" -I "$here/basstone.py" "$out/stems.json" "$style-" "$out"
"$judge_python" -I "$here/stemfad.py" "$out/stems.json" "$style" "" "$out"
# the manifest's tracks, not whatever else sits in audio/
files=()
while IFS= read -r file; do
    files+=("$corpus/audio/$file")
done < <(python3 -I -c 'import json, sys; print("\n".join(t["file"] for t in json.load(open(sys.argv[1]))["tracks"]))' "$corpus/manifest.json")
"$judge_python" -I "$here/timbre.py" "$out/timbre.json" "${files[@]}"
python3 -I "$here/scorecard.py" targets "$style" "$out"
