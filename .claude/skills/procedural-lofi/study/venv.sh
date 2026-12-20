#!/usr/bin/env bash
# Syncs the venv LOCK pins, NAME-requirements.txt's at ~/.cache/lofi-NAME, and
# prints its Python: made on the Python the lock was compiled for, then exactly
# the lock, hashes checked, so a lock bump reaches the venv before anything
# runs in it, and nothing the lock dropped stays installed to key the judge's
# caches (`judge_local.environment`), as packages a lock had dropped once did.
#
#   venv.sh LOCK
set -euo pipefail

lock=$1
venv="$HOME/.cache/lofi-$(basename "$lock" -requirements.txt)"
if [ ! -x "$venv/bin/python" ]; then
    uv venv --quiet --python "$(sed -nE 's/.*--python-version ([0-9.]+).*/\1/p' "$lock" | head -1)" "$venv" >&2
fi
# the lock again as the build constraints, for the sdists it builds, as
# judge-requirements.in says
uv pip sync --quiet --python "$venv/bin/python" --require-hashes --build-constraints "$lock" \
    --require-build-hashes --preview-features build-dependency-hashes "$lock" >&2
printf '%s\n' "$venv/bin/python"
