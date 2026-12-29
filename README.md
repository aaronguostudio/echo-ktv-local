# Echo KTV

[**▶ Try the 36-second demo**](https://aaronguostudio.github.io/echo-ktv-local/?lang=en) · [简体中文](README.zh-CN.md) · [Install on macOS](#start-on-macos) · [Credits](THIRD_PARTY_NOTICES.md) · [Release notes](CHANGELOG.md)

Queue songs from your phone and sing along on the TV. One Mac hosts the room. Friends can scan a QR code to join the queue, and each screen can use English or Simplified Chinese.

**[v0.3.0 developer preview](CHANGELOG.md)** · Python remains the default. Try [the optional Rust host](#choose-a-host) with the same phone and TV pages, or [compare performance](#python-and-rust-performance).

[![City Lights on the TV with the current words highlighted and the next line below](docs/screens/en-tv.png)](https://aaronguostudio.github.io/echo-ktv-local/?lang=en)

**Try City Lights.** [Open the demo](https://aaronguostudio.github.io/echo-ktv-local/?lang=en), press play, then tap a line to jump to it. The remote and TV share one browser tab. No install, account or microphone required. For a real room with multiple phones, install the local player below.

### On your phone

| Pick a song | Reorder the queue | Control playback |
| --- | --- | --- |
| ![Song picker](docs/screens/en-home.png) | ![Queue](docs/screens/en-queue.png) | ![Playback controls](docs/screens/en-control.png) |

<details>
<summary>See the library and lyric timing tools</summary>

| Browse local tracks | Adjust the timing of one line |
| --- | --- |
| ![Local library](docs/screens/en-library.png) | ![Lyric sync](docs/screens/en-timing.png) |

</details>

Screenshots show the running app with an original practice track and a fictional sample library. The code is licensed under [MIT](LICENSE). Icons and optional music have [separate terms](THIRD_PARTY_NOTICES.md). No external video search or downloader is included.

## Start on macOS

Install uv, curl and an FFmpeg build with ffprobe, libx264, AAC, gradients and loop. From the extracted echo directory, run

```sh
sh start.sh --local
```

The script uses uv to provision an isolated Python 3.12 environment on the first run. Open [the controller](http://127.0.0.1:8789/?lang=en) and [the display](http://127.0.0.1:8789/tv?lang=en). For a trusted home LAN, omit `--local`. Visit the address printed on startup and add `/tv` on the display. Scan its QR code to join on a phone. Press Control-C to stop. There are no accounts. Anyone who can reach the private server can change the room, start imports and read reports. Do not expose it to the internet.

## Choose a host

The standard Python host keeps the existing setup and folders. The Rust preview uses the same phone and TV pages. Install stable Rust with Cargo, curl and the same FFmpeg tools to try it. The first run compiles a release binary. No Python environment is needed to run it.

| Host | Local command | Controller | Display |
| --- | --- | --- | --- |
| Python · default | `sh start.sh --local` | [Open phone](http://127.0.0.1:8789/?lang=en) | [Open TV](http://127.0.0.1:8789/tv?lang=en) |
| Rust · preview | `sh start.sh --engine rust --local` | [Open phone](http://127.0.0.1:8790/?lang=en) | [Open TV](http://127.0.0.1:8790/tv?lang=en) |

Use `sh start.sh --engine rust --local --push` to try faster display updates. The TV keeps polling if the WebSocket drops. Omit `--local` only on a trusted LAN. `ECHO_ENGINE` sets a preference and an explicit `--engine python` or `--engine rust` overrides it. Use `--setup` to install or build without opening a room.

**Trying Rust keeps your existing room separate.** Its defaults are `~/Music/EchoKTV-RS` and `~/.local/share/echo-ktv-rs`. Use `ECHO_RUST_MEDIA` and `ECHO_RUST_DATA` to change them. Either host accepts `--media`, `--data`, `--port` and `ECHO_PORT`. Use a separate pair of folders for each host. No automatic migration occurs. Stop the preview and run the usual Python command to return to your original room.

The TV client runs in a browser. See [the playback protocol](protocol/events.md) for future clients.

## Python and Rust performance

Rust used less memory and CPU time under load. For faster pause and resume on the TV, try `--engine rust --push`. With polling alone, the two hosts had similar display latency.

We ran each configuration **three times** on the same Apple M5 Max with a synthetic library and loopback networking. Each cell shows the **median (min–max)** of the three runs. The load test sent 800 room state requests per second for five seconds, plus 40 playback commands.

| Measurement | Python | Rust | Reduction |
| --- | ---: | ---: | ---: |
| Startup with 1,000 tracks, ms | 184.46 (174.87–220.69) | 40.26 (37.33–48.72) | 78.2% |
| CPU time under load, s | 1.62 (1.52–1.66) | 0.54 (0.45–0.57) | 66.7% |
| Resident memory under load, MiB | 117.00 (116.14–117.78) | 44.61 (44.61–44.86) | 61.9% |
| State read p95 under load, ms | 1.22 (1.17–1.28) | 0.43 (0.41–0.43) | 64.8% |
| 64 simultaneous reads, median batch time, ms | 21.89 (21.08–21.97) | 4.11 (3.87–4.62) | 81.2% |
| Pause/resume with polling, median, ms | 91.00 (88.95–91.55) | 89.90 (89.60–90.85) | No measurable difference |

With WebSocket notifications, Rust's median pause/resume delay fell to **2.30 ms (2.20–2.40)**. A benchmark-only Python adapter also reached **3.25 ms (3.10–3.35)**. Most of the improvement came from notifications. These timings end at Chrome's video event and exclude Wi-Fi, TV hardware and speakers. [Full results and reproduction steps](benchmarks/README.md)

## Your first song

On an empty installation tap **Try 36 seconds** (试唱 36 秒). The host generates the bilingual song 灯火亮起来 (City Lights). No account, media library or network song request is required. If a new tab is blocked, open the display link yourself. Tap the display once if the browser asks for playback permission. After a four-second intro, sing the highlighted line and watch the next cue underneath. Return to the controller to pause or skip. On the next startup the track is in **Library**.

To switch languages, choose **EN** or **中文** in the header or on the idle player. Each browser remembers the two choices separately when storage is available. An explicit `?lang=en` or `?lang=zh` link takes precedence. Unset screens start in Chinese. Switching languages keeps the page open, the shared queue intact and the original song text unchanged.

| Phone control | Purpose |
| --- | --- |
| Sing · Library | Choose a song or browse the library |
| Queue · Saved | Check the queue or revisit favorites |
| Controls · Skip | Adjust playback or skip to the next song |
| Import · Report a problem | Import a file or report a problem |

## Bring a backing track

- Place an authorized video or audio recording in `~/Music/EchoKTV/待导入` (Rust uses `~/Music/EchoKTV-RS/待导入`) using `Artist - Title [backing].mp4` or `歌手 - 歌名 [伴奏].mp4`. MP3, WAV, M4A, FLAC, MOV and M4V work too. Add matching `.lrc` or `.ass` timed lyrics before the first import. Use the exact same stem, including the backing marker.
- In **Library**, tap **Import**. Tap the file. Queued items survive closing the controller. Repeated import of identical contents reuses the original, including its initial captions. On Python, use `ECHO_MEDIA` to change the music folder, `ECHO_DATA` for room state (default `~/.local/share/echo-ktv`) and `ECHO_PORT` for the port (default 8789).
- Tap **Controls** to pause, seek, skip or edit timing. For a whole-track or a single-line correction, tap **Sync lyrics**, select **Whole song** or **One line**, then tap the relevant line at the first syllable. For gradual timing drift, choose **Drift**, mark two cues at least 30 seconds apart, review the proposed changes and listen to the middle of the track. Use individual corrections for a jump cut. Corrections are reversible. Use **Report a problem** to record an issue and **Library → Reports** to revisit it. All history and reports stay on the host.
- A clean setup has no personal catalog, media, credentials, model or third-party project. It runs without a YouTube downloader. The full installation's voice separation and speech recognition are optional integrations and are not included. This preview imports ready-made backing tracks only.

If the backing was imported without timed lyrics, keep the same recording and filename. Place a matching UTF-8 LRC or ASS alongside it, then select that file again. The importer fills missing lyrics and leaves existing lyrics or manual corrections intact. Enhanced LRC files use line timing. Select **Library → Timed lyrics** for the versions with adjustable text.

## Move or reconnect a library

Before the first start, choose dedicated writable folders for media and room state. The example uses the Python settings. Leave the state on the computer if the music lives on a removable drive. For example, with a mounted volume named Music:

```sh
export ECHO_MEDIA="/Volumes/Music/EchoKTV"
sh start.sh --local
```

Use the same settings every time. The first start pairs the folders with two hidden files, `.echo-library-id` in the music folder and `.echo-room-id` in the state folder. When upgrading an older installation, connect the original drive first. Old versions have no library ID. The upgrade looks for a familiar recording when there is a local queue or history.

If the drive disconnects, leave both pages open. Restore the original drive at the same path. The player returns to its last reported position. A paused song stays paused. If startup stopped, check both paths and run the command again. Keep the two folders together when backing up or moving to another Mac. Stop the server before copying them, include hidden files and restore a matching pair. If either ID is missing, use a matching backup. Do not remove IDs to pair an unrelated library. For a separate room, choose **two** new folders.

## Optional English starter songs

Choose an English backing on the empty home screen or select **Pop classics** after the first import. Only after selection, the host requests the corresponding backing and LRC directly from the [RocketKaraoke song collection](https://rocketkaraoke.com/songs/). These arrangements and recordings are by RocketKaraoke under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The app creates a display video, transcodes the backing and estimates the word sweep from line times. The source, credit and license are available in the song details. Attribution is not an endorsement. No media, subtitles or recordings are in this source preview. See the [Lucide credits](clients/web/LUCIDE-LICENSE.txt). Check dependencies and licenses before distributing your own build.

## Check the local core

With Node 22, Python 3 and Google Chrome installed, run `npm ci --ignore-scripts` in the extracted folder. Run `sh check.sh` for Python, `sh check.sh rust` for Rust or `sh check.sh all` for both hosts and protocol compatibility. See the [test workflow](CONTRIBUTING.md) and [architecture](ARCHITECTURE.md). These tests use temporary files and contain no private media. The production host, real TV, regional catalog coverage and speaker latency are outside their scope.
