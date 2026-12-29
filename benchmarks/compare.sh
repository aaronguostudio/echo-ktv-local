#!/bin/sh
# Write raw measurements to a new, private directory outside the checkout.
set -eu
umask 077
if [ "$#" -ne 1 ]; then echo 'Usage: sh benchmarks/compare.sh NEW_OUTPUT_DIRECTORY' >&2; exit 2; fi
root=$(cd "$(dirname "$0")/.." && pwd -P)
parent=$(cd "$(dirname "$1")" && pwd -P)
case "$parent/" in "$root/"*) echo 'Choose a directory outside the checkout.' >&2; exit 2 ;; esac
out="$parent/$(basename "$1")"
mkdir -m 700 "$out"
cd "$root"
unset ECHO_EXE ECHO_PYTHON ECHO_DATA ECHO_MEDIA ECHO_RUST_DATA ECHO_RUST_MEDIA ECHO_PORT ECHO_ENGINE
export PYTHONDONTWRITEBYTECODE=1 PYTHONNOUSERSITE=1
export PYTHONPATH="$root/tests/contracts"
sh start.sh --engine python --setup
sh start.sh --engine rust --setup
uv pip install --target "$out/ws-only" --no-deps 'websockets==15.0.1'
base="$root/servers/python"
ECHO_EXE="$base/home.py" python3 -B tests/contracts/contracts.py
python3 -B tests/contracts/contracts.py
python3 -B benchmarks/measure.py "$base" > "$out/backend.jsonl"
PYTHONPATH="$out/ws-only" node benchmarks/display.mjs "$root" > "$out/display.jsonl"
python3 -B benchmarks/prepare_trial.py "$base" > "$out/practice.jsonl"
python3 -B benchmarks/bursts.py "$base" > "$out/bursts.jsonl" 2> "$out/bursts.log" || { tail -20 "$out/bursts.log" >&2; exit 1; }
python3 -B benchmarks/results.py "$out"
