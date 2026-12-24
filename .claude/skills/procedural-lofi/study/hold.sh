# shellcheck shell=bash
# Sourced by each script that reads the take store (`takestore.py`): holds it,
# by `store_lock` in its root, on descriptor 8 for as long as the script, or a
# child reading what it handed out, runs. A child that may outlive its run
# closes it (`8>&-`), or nothing is ever dropped again. A script with an EXIT
# trap of its own calls `dropped` in it.
takestore="$(dirname "${BASH_SOURCE[0]}")/../judge/takestore.py"
store_lock=$(python3 -I "$takestore" lock)
exec 8>>"$store_lock"
python3 -I "$takestore" hold 8
dropped() { python3 -I "$takestore" drop 8; }
trap dropped EXIT
