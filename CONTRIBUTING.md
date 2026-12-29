# Contributing to Echo KTV

Submit a focused pull request against the standalone player. Only contribute work you have permission to share under the [MIT](LICENSE) license. Identify third-party assets and keep their notices. For sensitive problems, follow [private reporting](SECURITY.md).

## Reproduce a change

The [architecture](ARCHITECTURE.md) maps both hosts and the shared web client. For all checks, install uv, Python 3, stable Rust with Cargo and rustfmt, curl, FFmpeg with ffprobe, Node.js 22 and Google Chrome. From the checkout root, run

```sh
npm ci --ignore-scripts
sh check.sh all
```

The first run needs network access for dependencies. The tests use temporary rooms, synthetic recordings, loopback sockets and muted browsers. Choose a free `ECHO_TEST_PORT` from 18001 through 22999 if needed. Set `ECHO_TEST_OUT` to a private directory outside the checkout for browser screenshots.

| Change | Check |
| --- | --- |
| Python host | `sh check.sh` or `sh check.sh python` |
| Rust host | `sh check.sh rust` |
| Shared client, launcher, storage or protocol | `sh check.sh all` |
| Python storage handling only | `sh start.sh --setup` then `(cd servers/python && ../../.core-venv/bin/python -m unittest discover -s tests -p test_storage.py -v)` |
| Rust units and integration tests only | `(cd servers/rust && cargo test --workspace --locked)` |
| Playback schema against both prepared hosts | `uv run --script tests/compatibility/protocol.py` |
| Browser flows after setup | `npm run test:e2e` or `ECHO_ENGINE=rust npm run test:e2e` |
| Performance | Follow [the comparison procedure](benchmarks/README.md) |

Single-host checks use Python 3 for the test harness. The Rust host itself runs without Python. The full check provisions the Python virtual environment, builds the Rust release executable, checks cross-host locking in both directions, verifies [OpenAPI](protocol/openapi.yaml) against real replies and exercises the same client with both hosts. Protocol validation installs its own test dependencies through uv. The [workflow](.github/workflows/check.yml) runs the full check without publishing.

## What to send

Describe one user action and its expected result. Start with a failing example. Check the opposite direction, an unaffected recording and a realistic interruption such as restarting during preparation. Include commands, observations and anything you could not test on a device. Label physical TV and speaker tests separately from browser results.

- Keep user-facing labels in `clients/web/i18n.js`. Preserve song text, issue notes and API values. `tests/languages.cjs` exercises both languages, independent preferences, a guest browser and keyboard input.
- For shared behavior, add a scenario to `tests/contracts/`. Use `tests/compatibility/` for launcher, protocol and client boundaries. Keep engine-specific tests alongside the implementation.
- `tests/first_song.cjs` swaps a temporary library, checks missing-drive startup, restores playback and replays offline. Leave real drives and rooms untouched.
- Report the host, push setting, OS, browser and last useful error with local identifiers removed. For timing issues, describe whether the gap grows. Keep songs, paths, exports and raw screenshots private.

## Maintaining the build

Keep Python dependencies in `servers/python/requirements-core.txt`. From that directory run `uv pip compile --python-version 3.12 --universal --generate-hashes --no-header --no-annotate requirements-core.txt -o requirements-core.lock` and review changes. Keep the Rust workspace lock in `servers/rust/Cargo.lock`. Commit npm manifest and lock changes together. Review notices when adding dependencies or assets. Verify an extracted source archive before tagging.

## Browser demo

GitHub Pages serves only `docs/` from `main`. Run `node tests/showcase.cjs` after installing the browser test dependencies. The test serves demo assets inside Playwright, blocks other requests and checks playback on two screen sizes. To preview locally, run `python3 -m http.server 8000 --bind 127.0.0.1 --directory docs` and visit [the demo](http://127.0.0.1:8000/).

Keep the lyrics in `docs/song.mjs` aligned with `servers/python/practice.py` and `servers/rust/crates/media/src/practice.rs`. The MP3 is a 128 kbps encoding of the stereo WAV from `practice.compose`. The three SVG files in `docs/assets/` are copies of the originals in `clients/web/`. Use isolated rooms and synthetic fixtures for screenshots.
