#!/usr/bin/env bash
# Prints TREE's committed head's scorecards, one per style: renders the card
# batch (`lofi_audition`'s `Named::Card`), splits its takes into stems on Modal,
# measures them as the style's references were measured (`targets.sh`), and
# reads them against the style's targets.json entry.
#
#   score.sh [--mix] TREE OUT
#
# --mix prints only the rows the mixes measure (`scorecard.py mix`), on this
# machine alone, so iterating on them takes no Modal until the full card.
#
# OUT stays outside the repo: it holds renders, in a directory of each commit's
# own, so no card reads another's takes. A Volume's stems are keyed by the
# take's name, which the head's sha makes fresh, so a dirty tree is refused
# rather than scored under a commit that isn't what played.
set -euo pipefail

mix=""
if [ "${1-}" = --mix ]; then
    mix=1
    shift
fi
tree=$1 out=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
modal_version=$(sed -nE 's/^modal==([^ ]+).*/\1/p' "$here/../judge/modal-requirements.txt")

if [ -n "$(git -C "$tree" status --porcelain)" ]; then
    echo "score.sh: $tree has uncommitted changes" >&2
    exit 1
fi
card=$("$here/render.sh" "$tree" HEAD card "$out")
out=$(dirname "$card")
# the card's own names, locally and on the Volume, so no other batch's takes
# of this commit, linked or split, are read as its
name=$(basename "$out")-card
prefix="take-${name}_"
in="$out/card-in"
mkdir -p "$in"

# gen_STYLE_MIX_STYLE_SEED.wav
styles=()
for take in "$card/gen_"*.wav; do
    IFS=_ read -r _ style _ <<<"$(basename "$take")"
    ln -f "$take" "$in/${name}_$(basename "$take")"
    case " ${styles[*]-} " in *" $style "*) ;; *) styles+=("$style") ;; esac
done

modal_run() {
    uvx --with numpy --with scipy --from "modal==$modal_version" modal run "$@" </dev/null
}

cd "$here"
[ -n "$mix" ] || modal_run stems.py::split_takes --takes "$in"
for style in "${styles[@]}"; do
    takes="${prefix}gen_${style}_"
    dir="$out/$style"
    mkdir -p "$dir"
    if [ -z "$mix" ]; then
        modal_run analyze.py::run --prefix "$takes" --out "$dir"
        modal_run basstone.py::run --prefix "$takes" --out "$dir"
        modal_run stemfad.py::run --corpus "$style" --prefix "$takes" --out "$dir"
    fi
    "$HOME/.cache/lofi-judge/bin/python" -I timbre.py "$dir/timbre.json" "$in/${name}_gen_${style}_"*.wav
    echo "== $style"
    if [ -n "$mix" ]; then
        python3 -I scorecard.py mix "$dir" "$style"
    else
        python3 -I scorecard.py score "$dir" "$takes" "$style"
    fi
done
