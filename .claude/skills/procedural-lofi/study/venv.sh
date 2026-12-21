#!/usr/bin/env bash
# Syncs the venv of LOCK, a NAME-requirements.txt, and prints its Python: made
# on the Python the lock was compiled for, then exactly the lock, hashes
# checked, so nothing the lock dropped stays installed to key the judge's
# caches (`judge_local.environment`), as packages a lock had dropped once did.
#
#   venv.sh LOCK
#
# Each lock's bytes get a venv of their own, so worktrees on two locks never
# sync one venv under each other's run; runs on one lock may share it, since uv
# locks a venv while it installs (https://docs.astral.sh/uv/concepts/cache/,
# "Cache safety"). Its packages are cloned from uv's cache
# (https://docs.astral.sh/uv/reference/cli/, `--link-mode`), so another lock's
# venv costs little disk; it stays until removed by hand.
set -euo pipefail
lock=$1
venv="$HOME/.cache/lofi-venvs/$(basename "$lock" -requirements.txt)-$(shasum -a 256 "$lock" | cut -d' ' -f1)"
if [ ! -x "$venv/bin/python" ]; then
    # two runs making it at once both succeed
    uv venv --quiet --allow-existing --python "$(sed -nE 's/.*--python-version ([0-9.]+).*/\1/p' "$lock" | head -1)" "$venv" >&2
fi
# the lock again as the build constraints, for the sdists it builds, as
# judge-requirements.in says
uv pip sync --quiet --python "$venv/bin/python" --require-hashes --build-constraints "$lock" \
    --require-build-hashes --preview-features build-dependency-hashes "$lock" >&2
printf '%s\n' "$venv/bin/python"
