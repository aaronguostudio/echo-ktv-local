#!/bin/sh
# Both hosts use the same client. Python remains the default for existing installations.
set -eu
umask 077
cd "$(dirname "$0")"
engine=${ECHO_ENGINE:-python}
selected=false
setup=false
push=false
usage() {
  echo 'Usage: sh start.sh [--engine python|rust] [--setup] [--local] [--port N] [--data DIR] [--media DIR] [--no-worker] [--push (Rust)]'
}
# Rotate only the original arguments, keeping whitespace and flag values intact.
left=$#
while [ "$left" -gt 0 ]; do
  flag=$1
  shift
  left=$((left - 1))
  case "$flag" in
    --engine|--engine=*)
      if [ "$selected" = true ]; then echo 'Use --engine only once.' >&2; exit 2; fi
      selected=true
      if [ "$flag" = --engine ]; then
        if [ "$left" -eq 0 ]; then usage >&2; exit 2; fi
        engine=$1
        shift
        left=$((left - 1))
      else
        engine=${flag#--engine=}
      fi ;;
    --setup) setup=true ;;
    --help|-h) usage; exit 0 ;;
    --push) push=true; set -- "$@" "$flag" ;;
    --port=*|--data=*|--media=*)
      value=${flag#*=}
      case "$value" in ''|--*) usage >&2; exit 2 ;; esac
      set -- "$@" "${flag%%=*}" "$value" ;;
    --port|--data|--media)
      if [ "$left" -eq 0 ]; then usage >&2; exit 2; fi
      case "$1" in ''|--*) usage >&2; exit 2 ;; esac
      value=$1
      shift
      left=$((left - 1))
      set -- "$@" "$flag" "$value" ;;
    --local|--no-worker) set -- "$@" "$flag" ;;
    *) echo "Unknown option $flag" >&2; usage >&2; exit 2 ;;
  esac
done
case "$engine" in
  python)
    if [ "$push" = true ]; then echo 'Use --engine rust --push for WebSocket notifications.' >&2; exit 2; fi ;;
  rust) ;;
  *) echo 'Choose --engine python or --engine rust.' >&2; exit 2 ;;
esac
for program in curl ffmpeg ffprobe; do
  command -v "$program" >/dev/null || { echo "Missing $program. See README.md." >&2; exit 1; }
done

# Empty environment variables should never select the checkout as storage.
if [ -z "${ECHO_PORT:-}" ]; then unset ECHO_PORT; fi
if [ "$engine" = rust ]; then
  if [ -z "${ECHO_RUST_DATA:-}" ]; then unset ECHO_RUST_DATA; fi
  if [ -z "${ECHO_RUST_MEDIA:-}" ]; then unset ECHO_RUST_MEDIA; fi
  rust=servers/rust
  exe=$rust/target/release/echo-ktv-rs
  if [ "$setup" = true ] || [ ! -x "$exe" ] ||
     [ -n "$(find "$rust/src" "$rust"/crates/*/src "$rust"/crates/*/Cargo.toml "$rust"/build.rs "$rust"/Cargo.* clients/web protocol/capabilities.json package.json -newer "$exe" -print -quit)" ]; then
    . "$rust/toolchain.sh"
    command -v cargo >/dev/null || { echo 'Install stable Rust and Cargo or run sh start.sh --engine python.' >&2; exit 1; }
    cargo build --manifest-path "$rust/Cargo.toml" --target-dir "$rust/target" --locked --release
  fi
  if [ "$setup" = true ]; then exit 0; fi
  exec "$exe" "$@"
fi

command -v uv >/dev/null || { echo 'Missing uv. See README.md.' >&2; exit 1; }
lock=servers/python/requirements-core.lock
if ! test -x .core-venv/bin/python; then uv venv --python 3.12 .core-venv; fi
if ! cmp -s "$lock" .core-venv/installed.lock; then
  uv pip install --python .core-venv/bin/python --require-hashes -r "$lock"
  cp "$lock" .core-venv/installed.lock
fi
export ECHO_YOUTUBE=0 ECHO_BILIBILI=0 ECHO_CORE=1 PYTHONNOUSERSITE=1
if [ "$setup" = true ]; then
  .core-venv/bin/python -c 'import sys; sys.path.insert(0, "servers/python"); import home, numpy, waitress, PIL, flask, opencc, pypinyin, qrcode'
  echo "Echo KTV dependencies ready"
  exit 0
fi
export ECHO_MEDIA="${ECHO_MEDIA:-$HOME/Music/EchoKTV}"
exec .core-venv/bin/python -u servers/python/home.py --data "${ECHO_DATA:-$HOME/.local/share/echo-ktv}" --media "$ECHO_MEDIA" --port "${ECHO_PORT:-8789}" "$@"
