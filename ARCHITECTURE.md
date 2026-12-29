# One room, two browser pages

The host owns playback state. The controller at `/` sends commands to the room. The display at `/tv` plays the selected recording and reports its position. Reloading a controller must never create a second queue entry.

| Boundary | Owner | Contract |
| --- | --- | --- |
| HTTP and startup | `start.sh`, `home.py` | Provision a local environment, serve the two pages, validate identifiers and expose room, lyrics and media endpoints |
| Playback | `room.py`, `recordings.py` | Preserve the queue and current recording across restarts. Keep original and backing capabilities distinct |
| Removable storage | `library_storage.py` | Pair state and media using a random local ID. Check both sides before adopting a directory or serving the room |
| Discovery | `ready_search.py`, `catalog.py` | Search available metadata. A match alone cannot make a recording playable |
| Preparation | `inbox.py`, `local_import.py`, `media.py` | Import a selected backing and optional matching lyrics. Keep the existing playable version on failure |
| Practice | `practice.py` | Synthesize the practice audio and timed words locally, then use the normal import path |
| Optional starter songs | `open_songs.py` | Fetch a selected credited recording and lyrics, check the expected contents, preserve attribution |
| Timing | `lyrics.py`, `lyrics_alignment.py`, `repairs.py` | Read timed lyrics and preserve corrections separately from source files |
| Language | `static/i18n.js` | Resolve link, then browser preference, then Chinese. Localize static text before startup and UI labels at render time. Keep each screen independent |
| Browsers | `static/app.js`, `static/tv.js`, `static/shared.js`, `static/care.js` | Keep the controller responsive to room changes. Render the current and next lines using the display clock |

## Follow one song

On a clean start, `GET /api/library` advertises a practice item. The controller submits its id and source to `POST /api/prepare`. Duplicate requests reuse the job. On success, the room can serve a seekable backing and timed lyrics. The demo jacket only covers this recording. Once a song exists, ordinary library controls take over. Restart the server and select the same item offline to check persistence.

Room state lives under `ECHO_DATA`. Imports and prepared recordings live under `ECHO_MEDIA`. Stop the server before copying both directories. Use empty temporary directories for tests. The standalone archive excludes host-only recording search and download implementations. The local service generates the practice track without an external catalog or trained model.

If a paired folder disappears or its ID changes, the API, cover and media routes return HTTP 503 with `storage_offline`. The controller and display remain available. The display releases its media and both pages retry. The first detected outage invalidates the previous playback revision so late end reports cannot skip a song. Pending work waits for the original pair. During a cold start the launcher exits before advertising a room. The marker detects ordinary drive swaps. It cannot distinguish cloned folders or prevent physical damage to writes already in progress.

Read [the checks](CONTRIBUTING.md) before changing a boundary.
