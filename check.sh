#!/bin/sh
# Use the real launcher with disposable rooms, loopback sockets and muted browsers.
set -eu
cd "$(dirname "$0")"
export PYTHONDONTWRITEBYTECODE=1 PYTHONNOUSERSITE=1
export ECHO_YOUTUBE=0 ECHO_BILIBILI=0 ECHO_LIBRARY=0
unset ECHO_EXE ECHO_PYTHON ECHO_DATA ECHO_MEDIA ECHO_RUST_DATA ECHO_RUST_MEDIA ECHO_PORT ECHO_ENGINE
case "${1:-python}" in
  all) engines="python rust" ;;
  python|rust) engines=${1:-python} ;;
  *) echo "Usage: sh check.sh [python|rust|all]" >&2; exit 2 ;;
esac
for f in clients/web/*.js tests/*.cjs tests/compatibility/*.mjs benchmarks/*.mjs; do node --check "$f"; done
for engine in $engines; do
  sh start.sh --engine "$engine" --setup
  if [ "$engine" = python ]; then
    (cd servers/python && ../../.core-venv/bin/python -m unittest discover -s tests -v)
  else
    . servers/rust/toolchain.sh
    (cd servers/rust && cargo fmt --all --check && cargo test --workspace --locked)
  fi
done
CHECK_ENGINE="${1:-python}" python3 -B tests/compatibility/launch.py
if [ "$engines" = "python rust" ]; then
  uv run --script tests/compatibility/protocol.py
fi
output=${ECHO_TEST_OUT:-}
for engine in $engines; do
  export ECHO_ENGINE=$engine
  if [ -n "$output" ]; then export ECHO_TEST_OUT="$output/$engine"; fi
  echo "Testing $engine with the shared client and HTTP scenarios"
  if [ "$engine" = python ]; then
    ECHO_EXE="$PWD/servers/python/home.py" python3 -B tests/contracts/contracts.py
  else
    python3 -B tests/contracts/contracts.py
    python3 -B tests/contracts/durability.py
    node tests/compatibility/push_probe.mjs
    python3 -B tests/compatibility/display.py
  fi
  node tests/compatibility/import_hint.mjs
  node tests/first_song.cjs
  node tests/languages.cjs
done
node tests/tv_polling.cjs
node tests/showcase.cjs
