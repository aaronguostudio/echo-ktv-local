#!/bin/sh
set -eu
umask 077
cd "$(dirname "$0")"
if [ -f ../home.py ] && [ ! -f home.py ]; then cd ..; fi
for program in uv curl ffmpeg ffprobe; do
  command -v "$program" >/dev/null || { echo "Missing $program. See the install section in README.md." >&2; exit 1; }
done
if ! test -x .core-venv/bin/python; then uv venv --python 3.12 .core-venv; fi
if ! cmp -s requirements-core.lock .core-venv/installed.lock; then
  uv pip install --python .core-venv/bin/python --require-hashes -r requirements-core.lock
  cp requirements-core.lock .core-venv/installed.lock
fi
export ECHO_YOUTUBE=0 ECHO_BILIBILI=0 ECHO_CORE=1 PYTHONNOUSERSITE=1
if [ "${1:-}" = "--setup" ]; then
  .core-venv/bin/python -c 'import home, numpy, waitress, PIL, flask, opencc, pypinyin, qrcode'
  echo "Echo KTV dependencies ready"
  exit 0
fi
export ECHO_MEDIA="${ECHO_MEDIA:-$HOME/Music/EchoKTV}"
exec .core-venv/bin/python -u home.py --data "${ECHO_DATA:-$HOME/.local/share/echo-ktv}" --media "$ECHO_MEDIA" --port "${ECHO_PORT:-8789}" "$@"
