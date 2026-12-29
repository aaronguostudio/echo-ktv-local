#!/bin/sh
# Equivalent to the checks run by the community workflow. Uses no household storage.
set -eu
cd "$(dirname "$0")"
export PYTHONDONTWRITEBYTECODE=1 PYTHONNOUSERSITE=1
export ECHO_YOUTUBE=0 ECHO_BILIBILI=0 ECHO_LIBRARY=0
sh start.sh --setup
for f in static/*.js tests/*.cjs; do node --check "$f"; done
.core-venv/bin/python -m unittest discover -s tests -v
node tests/first_song.cjs
node tests/languages.cjs
node tests/tv_polling.cjs
