# Host and display comparison

Rust used less CPU time and memory under load. With the same polling schedule, switching hosts made no measurable difference to pause and resume on the display. Enabling WebSocket notifications reduced that delay on both implementations. Only the Rust host ships a push option.

## Reproduce

Install [the full test dependencies](../CONTRIBUTING.md) on macOS. Run from the project root and give the script a new directory outside the checkout.

```sh
npm ci --ignore-scripts
out="$(mktemp -d)/results"
sh benchmarks/compare.sh "$out"
python3 benchmarks/results.py "$out"
```

The script builds the hosts, verifies both against the same HTTP scenarios, then starts fresh loopback rooms with generated inputs. It installs a Python WebSocket test adapter under the output directory. Keep the raw JSONL and logs private. No household library, external track or physical display is required.

## Results from the integrated preview

The comparison ran on an Apple M5 Max with macOS 26.6, Python 3.12.13 and Waitress, a release build from Rust 1.101.0, FFmpeg 8.1.1 and muted Chrome 159. Host order alternated between rounds. Other machine activity was not controlled.

Each cell shows the **median (minimum–maximum) over three rounds per configuration**. Lower is better. The last column compares the medians only where the two observed ranges do not overlap. An overlap is reported as no measurable difference. This conservative rule does not establish statistical significance.

| Measurement | Python | Rust | Reduction |
| --- | ---: | ---: | ---: |
| Empty room startup, ms | 114.05 (111.19–120.76) | 23.74 (23.21–26.32) | 79.2% |
| Startup with 1,000 recordings, ms | 184.46 (174.87–220.69) | 40.26 (37.33–48.72) | 78.2% |
| First pinyin search, ms | 86.02 (75.46–88.75) | 19.39 (19.28–23.86) | 77.5% |
| Warm search median, ms | 1.18 (1.04–1.37) | 0.33 (0.31–0.38) | 72.3% |
| Practice request to first MP4 range, s | 1.10 (1.02–1.19) | 1.07 (1.06–1.16) | No measurable difference |
| 64 simultaneous readers, median batch time, ms | 21.89 (21.08–21.97) | 4.11 (3.87–4.62) | 81.2% |
| 4 state reads/s, command p95, ms | 1.88 (1.57–4.53) | 1.18 (1.05–2.37) | No measurable difference |
| 80 state reads/s, state p95, ms | 0.92 (0.88–0.98) | 0.54 (0.54–0.59) | 40.7% |
| 800 state reads/s, state p95, ms | 1.22 (1.17–1.28) | 0.43 (0.41–0.43) | 64.8% |
| 800 state reads/s, command p95, ms | 3.54 (1.98–5.30) | 1.06 (0.99–1.08) | 70.1% |
| 800 state reads/s, process CPU time over 5 s, s | 1.62 (1.52–1.66) | 0.54 (0.45–0.57) | 66.7% |
| 800 state reads/s, process RSS, MiB | 117.00 (116.14–117.78) | 44.61 (44.61–44.86) | 61.9% |

[Startup and load](measure.py) time the service process through its first valid state. Setup, dependency downloads and compilation are excluded. Each five-second load interval includes 40 additional pause and resume commands. Up to eight persistent readers generate the scheduled requests. Each response must preserve the current track and queue. The rates describe requests, not simultaneous users or agents. [The burst test](bursts.py) measures ten batches per round after warming 64 connections. [The practice test](prepare_trial.py) also checks cue times, decoded duration and audible samples. The decoded 8 kHz mono checksums matched across all six practice renders.

## Display latency

[The display test](display.mjs) times a controller request through the corresponding HTML video `pause` or `playing` event in Chrome. It exercises 20 alternating commands per round, spread over the polling interval. Each endpoint and each delivery mode runs three times. Both push tests retain the 180 ms heartbeat. The Python push comparison uses a [loopback-only adapter](python_push.py) on a second port. Rust uses its built-in `--push` setting.

| Delivery and statistic | Python, ms | Rust, ms | Reduction between hosts |
| --- | ---: | ---: | ---: |
| Polling, median | 91.00 (88.95–91.55) | 89.90 (89.60–90.85) | No measurable difference |
| Polling, p95 | 167.20 (166.30–168.50) | 165.60 (164.90–167.20) | No measurable difference |
| Notifications, median | 3.25 (3.10–3.35) | 2.30 (2.20–2.40) | 29.2% |
| Notifications, p95 | 3.60 (3.60–3.90) | 2.60 (2.60–2.60) | 27.8% |

On Rust, notifications reduced the median by 97.4% relative to polling. The Python adapter reduced it by 96.4%. Wi-Fi, a physical remote, the TV decoder, audio hardware and microphone monitoring were outside this experiment.
