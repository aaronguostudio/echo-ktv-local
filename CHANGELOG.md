# Release notes

## v0.3.0 · Developer preview · 2026-12-29

- Keep `sh start.sh` on the Python host. Try the Rust preview with `sh start.sh --engine rust --local`. Its default port, state directory and music folder are separate.
- Use the same phone and display assets with either host. Both advertise the [v1 playback protocol](protocol/events.md) and block a second writer in the same state directory.
- Add optional Rust `--push` notifications, browser fallback checks, a cross-host test suite and [repeatable comparisons](benchmarks/README.md).

- The active TV checks for commands every 180 ms during songs, including while paused. Idle, disconnected and secondary screens keep the 375 ms interval. Phone refresh timing is unchanged.

## 0.2.0-dev.0 · Local preview

This candidate is for a Mac and a browser, with optional access from a trusted home network. It uses a separate media folder and room. Run `sh start.sh --local` and tap 试唱 36 秒 (Try 36 seconds) to sing without an existing library.

- Switch the phone and idle display independently between English and Simplified Chinese. Song text, lyric timing and the room stay shared across languages.
- Keep the playback position and queue when a library drive disappears. Reconnect the original drive to recover. Copy both folders including hidden files when migrating.
- Start with City Lights, a locally generated bilingual exercise with the current and next lines on screen. Pause, seek in either direction and replay from the library offline.
- Keep the selected playback time when WebKit hands a tap to its native slider. A cancelled touch leaves the playback position unchanged.
- Open the player on the same computer in local-only mode. On a home LAN, the display offers a QR code to join from a phone.
- Import a prepared backing using `[backing]` or `[伴奏]` at the end of the filename. Add missing timed captions later, keep existing corrections and review reports locally.
- Check a clean install and offline replay using `sh check.sh` after installing the [test dependencies](CONTRIBUTING.md).

Source selection, background original acquisition and AI workers from the development build are outside this package. Hardware timing and speaker latency depend on the setup. Original standalone code is available under [MIT](LICENSE). See [credits](THIRD_PARTY_NOTICES.md) for other materials. To stop, press Control-C. Keep the state and media folders when moving or updating the player.
