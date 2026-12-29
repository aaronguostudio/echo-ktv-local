# Contributing to Echo KTV

Submit a focused pull request against the standalone player. Only contribute work you have permission to share under the [MIT](LICENSE) license. Identify third-party assets and keep their notices. For sensitive problems, follow [private reporting](SECURITY.md).

## Reproduce a change

Use a fresh checkout with uv, curl, FFmpeg, ffprobe, Node.js 22 and Google Chrome. From its root run

```sh
npm ci --ignore-scripts
sh check.sh
```

The first install needs network access. The check provisions Python 3.12, checks JavaScript syntax, runs Python tests and drives the phone and display in a muted browser. It uses temporary directories and loopback. Override `ECHO_TEST_PORT` with a free port from 18001 through 22999 if needed. Set `ECHO_TEST_OUT` to a private directory outside the checkout for browser screenshots.

Use `node tests/languages.cjs` to exercise both languages, including a controller and display sharing storage, a guest browser, keyboard input and an English report read in Chinese. Keep new UI copy in `static/i18n.js`. Translate visible status labels only. Never translate song text, issue notes or API values.

For a focused change run `sh start.sh --setup` followed by `.core-venv/bin/python -m unittest discover -s tests -p test_first_song.py -v` or `npm run test:e2e`. Recheck the full suite before sharing. The workflow in `.github/workflows/check.yml` runs the same checks and has no publishing step.

Run `.core-venv/bin/python -m unittest discover -s tests -p test_storage.py -v` for storage recovery. The browser test in `tests/first_song.cjs` renames a temporary library, substitutes an empty folder, restores the original position and checks a restart with the library missing. Leave real drives and rooms untouched.

## What to send

Describe one user action and its expected result. Add a failing example first. Check the opposite direction, an unaffected recording and a realistic failure such as a restart while preparing a song. Use generated sounds, invented lyrics and temporary storage. Include the exact commands, observations and anything you could not test on a device. Label real TV and speaker tests separately from browser emulation.

For setup problems note the OS, browser and the last useful error with local identifiers removed. For timing problems note whether the gap is constant or grows. Avoid sharing songs, private paths, room exports or raw screenshots. See [private reporting](SECURITY.md).

## Maintaining the build

Keep direct dependencies in `requirements-core.txt`. Regenerate the lock with `uv pip compile --python-version 3.12 --universal --generate-hashes --no-header --no-annotate requirements-core.txt -o requirements-core.lock` and review the version and hash changes. Keep npm changes in both package files. Check all notices when updating an icon or other asset. Validate the extracted release on a fresh host before tagging. A passing test run never publishes a release.

## Browser demo

GitHub Pages serves only `docs/` from `main`. Run `node tests/showcase.cjs` after installing the browser test dependencies. The test serves files from the demo folder inside Playwright, blocks other requests and checks playback on two screen sizes. To preview locally, run `python3 -m http.server 8000 --bind 127.0.0.1 --directory docs` and visit [the demo](http://127.0.0.1:8000/).

Keep the lyrics in `docs/song.mjs` aligned with `practice.py`. The MP3 is a 128 kbps encoding of the stereo WAV from `practice.compose`. The three SVG files in `docs/assets/` are copies of the originals in `static/`. Use an isolated room and synthetic fixtures for screenshots.
