#!/usr/bin/env bash
# Syncs the venv of PROJECT, one of `venvs/`'s, and prints its Python: exactly
# its uv.lock, hashes checked, those of what builds its sdists included, so
# nothing the lock dropped stays installed to key the judge's caches
# (`record.environment`), as packages a lock had dropped once did.
#
#   venv.sh PROJECT
#
# Each is a project of its own, since the three need different Pythons and
# torches, and a bump of one lock mustn't key another's measures anew. Each
# lock's bytes get a venv of their own, so worktrees on two locks never sync
# one venv under each other's run; runs on one lock may share it, since uv
# locks a venv while it installs (https://docs.astral.sh/uv/concepts/cache/,
# "Cache safety"). Its packages are cloned from uv's cache
# (https://docs.astral.sh/uv/reference/cli/, `--link-mode`), so another lock's
# venv costs little disk; it stays until removed by hand.
set -euo pipefail
project=$1
venv="$HOME/.cache/lofi-venvs/$(basename "$project")-$(shasum -a 256 "$project/uv.lock" | cut -d' ' -f1)"
UV_PROJECT_ENVIRONMENT="$venv" uv sync --quiet --project "$project" --locked \
    --require-build-hashes --preview-features build-dependency-hashes >&2
printf '%s\n' "$venv/bin/python"
