#!/usr/bin/env bash
# Prints TREE's committed head's scorecards, one per style: renders the card
# batch (`lofi_audition --batch card`), splits its takes into stems,
# measures them as the style's references were measured (`targets.sh`), and
# reads them against the style's targets.json entry.
#
#   score.sh [--mix | --fad] TREE REFS OUT
#
# --mix prints only the rows the mixes measure (`scorecard.py mix`), which no
# stem decides, so iterating on them takes no split. --fad prints only the
# stems' FAD rows (`scorecard.py fad`), as the full card reads them.
#
# REFS holds each style's corpus at REFS/STYLE, as `targets.sh` reads it: the
# references' stems a split already holds are read, not split again. OUT stays
# outside the repo: it keeps the measures, in a directory of each commit's own,
# so no card reads another's, and the take store (`takestore.py`) the takes and
# their stems, until it drops them. The card is the committed head's, so a
# dirty tree is refused rather than scored as edits that never played.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# a run of the take store's, which keeps every take it reads until it ends
# (`takestore.py`), by flock(1)'s boilerplate
# (https://github.com/util-linux/util-linux/blob/v2.41/sys-utils/flock.1.adoc)
[ -n "${TAKE_RUN_FILE-}" ] || exec python3 -I "$here/../judge/takestore.py" run bash "$0" "$@"

mode=card
case "${1-}" in
--mix | --fad)
    mode=${1#--}
    shift
    ;;
esac
tree=$1 refs=$(cd "$2" && pwd) out=$3

if [ -n "$(git -C "$tree" status --porcelain)" ]; then
    echo "score.sh: $tree has uncommitted changes" >&2
    exit 1
fi
sha=$(git -C "$tree" rev-parse HEAD)
card=$("$here/render.sh" "$tree" "$sha" card)
out="$out/g${sha:0:12}"
judge_python=$("$here/venv.sh" "$here/../venvs/judge")
if [ "$mode" != mix ]; then
    split_python=$("$here/venv.sh" "$here/../venvs/split")
fi
if [ "$mode" = card ]; then
    analyze_python=$("$here/venv.sh" "$here/../venvs/analyze")
fi

# gen_STYLE_MIX_STYLE_SONG.wav
styles=()
for take in "$card/gen_"*.wav; do
    IFS=_ read -r _ style _ <<<"$(basename "$take")"
    case " ${styles[*]-} " in *" $style "*) ;; *) styles+=("$style") ;; esac
done

for style in "${styles[@]}"; do
    dir="$out/$style"
    mkdir -p "$dir"
    takes=("$card/gen_${style}_"*.wav)
    if [ "$mode" != mix ]; then
        keyed=()
        for take in "${takes[@]}"; do
            keyed+=("take-$(basename "$take" .wav)=$take")
        done
        "$split_python" -I "$here/split.py" "$dir" --corpus "$refs/$style" "${keyed[@]}"
    fi
    case $mode in
    card)
        "$analyze_python" -I "$here/analyze.py" "$dir" "$style" take-
        "$judge_python" -I "$here/basstone.py" "$dir" take-
        "$judge_python" -I "$here/form.py" "$dir" take-
        ;;
    esac
    [ "$mode" = mix ] || "$judge_python" -I "$here/stemfad.py" "$dir" "$style" take-
    [ "$mode" = fad ] || "$judge_python" -I "$here/timbre.py" "$dir/timbre.json" "${takes[@]}"
    echo "== $style"
    case $mode in
    card) python3 -I "$here/scorecard.py" score "$dir" take- "$style" ;;
    mix) python3 -I "$here/scorecard.py" mix "$dir" "$style" ;;
    fad) python3 -I "$here/scorecard.py" fad "$dir" take- "$style" ;;
    esac
done
