# One room, two hosts and a shared client

Pick one host per room. `start.sh` defaults to Python and selects Rust with `--engine rust`. Both serve the same controller at `/` and display at `/tv`. A phone sends commands to the host. The active display plays the selected recording and reports its position. Reloading a controller must never add a second queue entry.

| Responsibility | Python in `servers/python/` | Rust in `servers/rust/` |
| --- | --- | --- |
| HTTP and startup | `home.py` with Flask and Waitress | `src/main.rs`, `src/api.rs` and `src/files.rs` with Axum and Tokio |
| Room, events and playback revisions | `room.py` and `recordings.py` | `src/room.rs` |
| Removable storage, pairing and writer lock | `library_storage.py` | `src/storage.rs` |
| Matching, pinyin and catalog | `ready_search.py` and `catalog.py` | `crates/lookup` |
| Import, practice and credited starter tracks | `home.py` jobs, `inbox.py`, `local_import.py`, `media.py`, `practice.py` and `open_songs.py` | `src/jobs.rs` and `crates/media` |
| Timed lyrics and corrections | `lyrics.py`, `lyrics_alignment.py` and `repairs.py` | `src/corrections.rs` and `crates/timeline` |

## Client boundary

The only web source lives in [clients/web](clients/web/). Python serves the files directly. Rust embeds them at build time. Both keep the existing `/static/` URLs. The phone uses `app.js` and `care.js`. The TV uses `tv.js` and `events.js`. Both use `shared.js` and `i18n.js`. Resolve the language from the link, then the browser preference, then Chinese. Keep screen preferences independent.

A client discovers host features through `GET /api/capabilities`. [OpenAPI](protocol/openapi.yaml) covers the shared playback subset. [Display ownership and events](protocol/events.md) describes heartbeats and optional WebSocket notifications. Only the room can advance the queue. A notification prompts the display to refresh. Keeping playback on HTTP allows an existing display to work without push.

The product version comes from `package.json`. The protocol version and default capability flags live in [protocol/capabilities.json](protocol/capabilities.json). Each host declares its own active features. Preserve existing fields within a protocol major version. Add a compatible capability before depending on it in a client. A future native client can use this boundary without running either host on the device.

## Follow one song

On a clean start, `GET /api/library` offers the practice recording. The controller sends its ID and source to `POST /api/prepare`. Duplicate requests reuse the job. The worker generates the recording locally and publishes a seekable backing with timed lyrics. The active display loads the media and uses its playback clock to highlight the words. The browser demo under `docs/` is a separate static experience. It never opens a room.

## Storage and recovery

| Host | Room state | Media |
| --- | --- | --- |
| Python | `ECHO_DATA` or `~/.local/share/echo-ktv` | `ECHO_MEDIA` or `~/Music/EchoKTV` |
| Rust preview | `ECHO_RUST_DATA` or `~/.local/share/echo-ktv-rs` | `ECHO_RUST_MEDIA` or `~/Music/EchoKTV-RS` |

Keep each pair separate. Both launchers take an exclusive lock on `.echo-writer` in the state directory before loading the live room. An older host may ignore the lock, and separate state directories do not protect shared media. Stop the host before copying a matching pair, including hidden files. There is no automatic migration or guarantee of interchangeable on-disk formats.

If a paired folder disappears or its ID changes, requests for room state and media return HTTP 503 with `storage_offline`. The web pages and capability endpoint stay available. The display releases its media and both pages retry. The first detected outage invalidates the previous playback revision so a late end report cannot skip a song. Pending work waits for the original pair. On a cold start with a missing drive, the launcher exits before advertising a room. Markers cannot distinguish cloned folders.

See [contributing](CONTRIBUTING.md) for isolated compatibility tests and [benchmarks](benchmarks/README.md) for the comparison.
