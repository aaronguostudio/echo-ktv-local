# Connecting a controller or display

Use the address the host prints. Keep the port and origin for every request. The [OpenAPI file](openapi.yaml) describes the v1 playback subset and points to [JSON Schemas](schemas/). The controller also has library management, song matching, reporting, wishes and timing corrections. Those extensions can evolve separately. A display only needs discovery, the display heartbeat, lyrics and HTTP media. Use commands for remote keys.

## Connect

1. Read `GET /api/capabilities`. Look for `product` equal to `Echo KTV` and a string `protocol` matching `1.<digits>`. The product `version` is a build label. The `engine` is useful for diagnostics. Inspect individual capability flags to enable features. Ignore new fields and require a boolean `true` before enabling an optional feature.
2. If discovery fails or the host has an unknown protocol, the shared web display keeps its HTTP heartbeat without enabling extensions. A new native client should show an incompatible host message if it cannot understand the basic screen reply.
3. Give each display session its own opaque `screen` token. Send `POST /api/screen` with `Content-Type: application/json`. A normal first request looks like the following.

```json
{"screen":"living_room_4c6a","join":true}
```

`join` can take a vacant room after the previous display has been silent for five seconds. A reply with `master: false` means stop playback and remain passive. Use `claim: true` for an explicit takeover. A secondary display must never keep claiming. When an active display receives `master: true`, apply its playback snapshot and keep reporting progress.

## Play a recording

- An empty `current` means idle. A recording `id` identifies media. A `key` identifies one queue entry, even when the same recording plays again. `seq` identifies a playback revision. Treat it as a 64-bit integer. A room's numeric `version` tracks library refreshes.
- Play `/media/{id}/instrumental` or `/media/{id}/original` according to `original`. Handle single byte ranges, seek to `pos`, apply `volume` and honor `paused`. An accompaniment-only track has no original vocal option. Do not play a `missing` recording.
- Fetch `/api/lyrics/{id}` when the recording or `timing` changes. Apply the line and word cues at `media time - offset` in seconds. Empty lines are valid. Keep the original text in every UI language.
- Send the latest `key` and `seq` with progress and end reports. Do not send positions while seeking. Report `ended: true` with the final position only after the media actually finishes. The server decides whether to advance. Never submit an extra skip for that same end event.

```json
{"screen":"living_room_4c6a","join":true,"key":"abc123","seq":1740000000001,"pos":14.2,"health":"playing"}
```

The web display polls every 180 ms during a song, including while paused, and every 375 ms when idle, disconnected or passive. Keep one heartbeat in flight. If heartbeats fail, pause before the lease expires. On HTTP 503 with `code: storage_offline`, release the media and wait for the original drive. Refresh the snapshot before sending more progress. An older screen, stale key or prior revision must never advance the next song.

## Commands and optional notifications

A phone adds a track using `{"action":"add","id":"echo0000000"}`. A TV's play/pause key can send `{"action":"pause","key":"abc123","value":true}`. The next key sends `{"action":"skip","key":"abc123"}`. Use `POST /api/command`. On HTTP 409, refresh the room before taking another action. If an acknowledgment is lost, reconcile with the server before repeating any action.

Only when `capabilities.websocket` is true, connect to `/events` on the host using WebSocket. Each text message `changed` asks the display to refresh `/api/screen`. It carries no playback state or authority. Ignore unknown messages and coalesce notifications received during a refresh. There is no durable delivery or replay guarantee. Keep polling even while connected. On loss, retry with increasing delays from one second up to 30 seconds. The Rust preview enables this with `--push`.

## Android TV client boundary

A future TV client can accept a room address, use the same protocol, map remote keys to commands and feed HTTP media into its platform player. Keep imports, the queue, disk checks and preparation on the host. On backgrounding, stop the player and heartbeat. Rejoin when foregrounded and request a takeover only through a deliberate user action. Check focus navigation, codecs, timeline rendering, reconnects, sound, sleep and resume on physical devices before advertising support.

The repository includes [executable compatibility checks](../tests/compatibility/) for the protocol and the browser display. It does not currently ship an Android application.
