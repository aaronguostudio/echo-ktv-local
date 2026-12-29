"""A short original song for an empty, offline room. All sounds are synthesized locally."""

import wave
from pathlib import Path
from tempfile import TemporaryDirectory

TRACK = dict(id="EchoTrial01", source="practice", title="灯火亮起来", artist="Echo KTV", kind="伴奏")
# Eight two-bar phrases in D at 120 BPM. The displayed times and guide share a clock.
PHRASES = (
    ("窗外的灯火亮起来", (66, 66, 69, 71, 69, 66, 64, 62)),
    ("跟着晚风轻轻摇摆", (64, 66, 69, 66, 64, 62, 61, 64)),
    ("等你开口唱第一拍", (66, 66, 69, 71, 73, 71, 69, 66)),
    ("让整个房间醒过来", (64, 62, 64, 66, 69, 66, 64, 62)),
    ("Meet me in the city lights", (69, 71, 73, 74, 73, 71, 69, 0)),
    ("Keep the beat and hold it tight", (66, 69, 71, 69, 66, 64, 64, 0)),
    ("All our voices fill the sky", (62, 66, 69, 71, 73, 71, 69, 0)),
    ("Sing beneath the city lights", (66, 64, 62, 64, 66, 64, 62, 0)),
)


def compose(path):
    """Render piano, bass, a bell guide and a quiet backbeat into one stereo WAV."""
    import numpy as np

    rate = 24000
    mix = np.zeros((rate * 36, 2))
    time = np.arange(rate * 2) / rate

    def note(beat, pitch, length, gain, pan=0.0, decay=3.0):
        start = round(beat * rate / 2)
        size = min(round(length * rate / 2), len(mix) - start)
        t = time[:size]
        phase = 2 * np.pi * 440 * 2 ** ((pitch - 69) / 12) * t
        tone = np.sin(phase) + 0.16 * np.sin(2.005 * phase) + 0.06 * np.sin(3 * phase)
        envelope = (
            np.minimum(1.0, 150 * t) * np.exp(-decay * t) * np.minimum(1.0, (size / rate - t) * 19)
        )
        mix[start : start + size] += (gain * tone * envelope)[:, None] * [1 - pan, 1 + pan]

    chords = (
        (43, 54, 59, 62, 69),
        (45, 52, 57, 61, 66),
        (42, 54, 57, 61, 64),
        (47, 54, 57, 62, 66),
        (43, 54, 59, 62, 69),
        (45, 52, 57, 62, 64),
        (38, 54, 57, 62, 64),
        (38, 52, 57, 62, 66),
    )
    noise = np.random.default_rng(47).uniform(-1, 1, rate // 4)
    t = time[: len(noise)]
    kick = np.sin(2 * np.pi * (54 * t + 1.8 * (1 - np.exp(-31 * t)))) * np.exp(-21 * t)
    for bar in range(18):
        beat = bar * 4
        chord = chords[(bar - 2) % len(chords)]
        for i, key in enumerate(chord[1:]):
            note(beat + i * 0.025, key, 3.85, 0.09, (i - 1.5) * 0.25, 1.4)
            note(beat + 1.5 + i * 0.5, key + 12, 0.8, 0.05, (0.5 - i) * 0.18, 5.0)
        for delay in [0, 2.5]:
            note(beat + delay, chord[0] - 12, 2, 0.21, decay=1.8)
        for step in range(8):
            start = (beat * 2 + step) * rate // 4
            drum = np.diff(noise, prepend=0.0) * np.exp(-80 * t) * (0.026 if step % 2 else 0.011)
            if step in (0, 5):
                drum += 0.23 * kick
            if step in (2, 6):
                drum += 0.063 * noise * np.exp(-27 * t)
            mix[start : start + len(drum)] += drum[:, None]
    for n, (_, melody) in enumerate(PHRASES):
        for step, key in enumerate(melody):
            if key:
                note(8 + n * 8 + step, key, 1.7 if step >= 6 else 0.94, 0.15, decay=2.4)
    mix[-rate:] *= np.linspace(1, 0, rate)[:, None]
    with wave.open(str(path), "wb") as audio:
        audio.setparams((2, 2, rate, 0, "NONE", "NONE"))
        audio.writeframes((np.tanh(mix) * 29000).astype("<i2").tobytes())


def install(root: Path, stage):
    from local_import import import_file
    from media import _space

    _space(root)
    with TemporaryDirectory(dir=root, prefix=".practice-") as tmp:
        song = Path(tmp) / f"{TRACK['artist']} - {TRACK['title']} [伴奏].wav"
        stage("正在准备试唱伴奏")
        compose(song)
        song.with_suffix(".lrc").write_text(
            "".join(f"[00:{4 + i * 4:02}.00]{text}\n" for i, (text, _) in enumerate(PHRASES)),
            encoding="utf-8",
        )
        return import_file(song, root, practice=True)["id"]
