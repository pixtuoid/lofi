#!/usr/bin/env bash
# Prints TREE's committed head's scorecards, one per style: renders the card
# batch (`lofi_audition`'s `Named::Card`), splits its takes into stems on Modal,
# measures them as the style's references were measured (`targets.sh`), and
# reads them against the style's targets.json entry.
#
#   score.sh [--mix | --fad] TREE OUT
#
# --mix prints only the rows the mixes measure (`scorecard.py mix`), on this
# machine alone, so iterating on them takes no Modal until the full card.
# --fad prints only the stems' FAD rows (`scorecard.py fad`), the takes split
# and embedded on this machine (`localsplit.py`, `localfad.py`) against the
# references' embeddings a full card left on the Volume, so iterating on them
# takes no GPU; the references' stems were split on Modal's, so a row reads
# near, not at, the full card's.
#
# OUT stays outside the repo: it holds renders, in a directory of each commit's
# own, so no card reads another's takes. A Volume's stems are keyed by the
# take's name, which the head's sha makes fresh, so a dirty tree is refused
# rather than scored under a commit that isn't what played.
set -euo pipefail

mode=card
case "${1-}" in
--mix | --fad)
    mode=${1#--}
    shift
    ;;
esac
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
judge_python="$HOME/.cache/lofi-judge/bin/python"
case $mode in
card) modal_run stems.py::split_takes --takes "$in" ;;
fad)
    stems="$out/card-stems-local"
    # `-I` keeps this directory off the path
    # (https://docs.python.org/3/using/cmdline.html#cmdoption-I)
    of_split() { python3 -I -c "import sys; sys.path.insert(0, '.'); import stemsplit; $1"; }
    packages=()
    while IFS= read -r package; do
        packages+=(--with "$package")
    done < <(of_split 'print("\n".join(stemsplit.PACKAGES))')
    # torch 2.0.1 imports pkg_resources, which setuptools 82 removed
    # (https://setuptools.pypa.io/en/stable/history.html#v82-0-0), and which
    # Modal's image holds and an environment uv makes doesn't
    uv run --no-project --python "$(of_split 'print(stemsplit.PYTHON)')" \
        "${packages[@]}" --with "setuptools<82" python -I localsplit.py "$stems" "$in"/*.wav
    ;;
esac
for style in "${styles[@]}"; do
    takes="${prefix}gen_${style}_"
    dir="$out/$style"
    mkdir -p "$dir"
    case $mode in
    card)
        modal_run analyze.py::run --prefix "$takes" --out "$dir"
        modal_run basstone.py::run --prefix "$takes" --out "$dir"
        modal_run stemfad.py::run --corpus "$style" --prefix "$takes" --out "$dir"
        "$judge_python" -I timbre.py "$dir/timbre.json" "$in/${name}_gen_${style}_"*.wav
        echo "== $style"
        python3 -I scorecard.py score "$dir" "$takes" "$style"
        ;;
    mix)
        "$judge_python" -I timbre.py "$dir/timbre.json" "$in/${name}_gen_${style}_"*.wav
        echo "== $style"
        python3 -I scorecard.py mix "$dir" "$style"
        ;;
    fad)
        modal_run stemfad.py::kept --corpus "$style" --out "$dir/references.npz"
        "$judge_python" -I localfad.py "$style" "$dir/references.npz" "$stems" "$takes" "$dir"
        echo "== $style"
        python3 -I scorecard.py fad "$dir" "$style"
        ;;
    esac
done
