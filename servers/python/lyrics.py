"""Offline karaoke subtitle validation and conversion to the TV's media clock."""
from __future__ import annotations

import math
import re
import subprocess
from dataclasses import dataclass, replace
from functools import lru_cache
from pathlib import Path

from lyrics_alignment import assess


@dataclass(frozen=True)
class _Line:
    start: float
    end: float
    text: str
    # A duration of zero denotes a plain subtitle without per-word timing.
    parts: tuple[tuple[str, float], ...] = ()


def _fingerprint(path: Path | None):
    if not path:
        return None
    try:
        stat = path.stat()
        if path.is_file():
            return path, stat.st_mtime_ns, stat.st_size
    except OSError:
        pass
    return None


def _read(key) -> str:
    if key and key[2] <= 2_000_000:
        try:
            return key[0].read_text(encoding="utf-8-sig")
        except (OSError, UnicodeError):
            pass
    return ""


def _ass_seconds(value: str) -> float:
    hours, minutes, seconds = value.split(":")
    result = int(hours) * 3600 + int(minutes) * 60 + float(seconds)
    if not 0 <= result <= 86400:
        raise ValueError("Bad ASS timestamp")
    return result


def _clean(text: str) -> str:
    return re.sub(r"\{[^}]*\}", "", text).replace(r"\N", " ").replace(r"\n", " ").replace(r"\h", " ")


_KARAOKE = re.compile(r"\{[^}]*?\\(?:kf|ko|k)(\d{1,6})[^}]*\}", re.I)


def _parse_ass(text: str) -> list[_Line]:
    by_style = {"current": [], "other": []}
    for item in text.splitlines():
        if not item.startswith("Dialogue:"):
            continue
        fields = item.split(",", 9)
        if len(fields) != 10 or fields[3].strip().lower() == "next":
            continue
        try:
            start, end = _ass_seconds(fields[1]), _ass_seconds(fields[2])
        except (ValueError, OverflowError):
            continue
        body = fields[-1]
        plain = _clean(body)
        if end <= start or not plain.strip():
            continue
        sections = _KARAOKE.split(body)
        parts = tuple((_clean(s), int(cs) / 100)
                      for cs, s in zip(sections[1::2], sections[2::2]))
        if _clean(sections[0]):
            # Retain a plain leading syllable that the timed sections don't cover.
            parts = ()
        style = "current" if fields[3].strip().lower() == "current" else "other"
        by_style[style].append(_Line(start, end, plain, parts))
    return sorted(by_style["current"] or by_style["other"], key=lambda x: x.start)


_LRC_TIME = re.compile(r"\[(\d{1,3}):([0-5]?\d(?:\.\d+)?)\]")


def _parse_lrc(text: str) -> list[_Line]:
    offset = re.search(r"\[offset:\s*([+-]?\d{1,8})\]", text, re.I)
    advance = int(offset[1]) / 1000 if offset else 0
    entries = []
    for item in text.splitlines():
        body = _LRC_TIME.sub("", item).strip()
        if not body or re.match(r"^(?:作词|作曲|作詞|编曲|編曲|制作人|製作人)\s*[:：]", body):
            continue
        for m, s in _LRC_TIME.findall(item):
            start = max(0, int(m) * 60 + float(s) - advance)
            if start < 1 and (" - " in body or "：" in body):
                continue
            entries.append(_Line(start, start + 6, body))
    entries.sort(key=lambda x: x.start)
    for i, (a, b) in enumerate(zip(entries, entries[1:])):
        if 6 < b.start - a.start <= 11:
            entries[i] = replace(a, end=b.start)
    return entries


@lru_cache(maxsize=64)
def _voice(vocals):
    """First sustained activity at three sensitivities. Speech can also trigger it."""
    if not vocals:
        return None
    try:
        proc = subprocess.run(
            ["ffmpeg", "-nostdin", "-v", "error", "-i", str(vocals[0]), "-t", "720",
             "-ac", "1", "-ar", "8000", "-f", "f32le", "-"],
            check=True, capture_output=True, timeout=4,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    import numpy as np

    samples = np.frombuffer(proc.stdout, dtype="<f4")
    if samples.size < 8000:
        return None
    frames = samples[:samples.size // 400 * 400].reshape(-1, 400)
    energy = np.mean(frames ** 2, axis=1)
    rms = np.sqrt(energy[:len(energy) // 2 * 2].reshape(-1, 2).mean(axis=1))
    peak = np.percentile(rms[:1800], 95)
    if not math.isfinite(peak) or peak < .002:
        return None
    starts = []
    for strength in (.15, .20, .25):
        active = np.convolve(rms >= peak * strength, np.ones(10), "valid")
        found = np.flatnonzero(active >= 7)
        if not found.size:
            return None
        starts.append(float(found[0] / 10))
    # Require sustained quiet with audible activity on both sides. Keep only
    # the 50ms boundaries, not samples or long-lived handles to a song file.
    quiet = np.sqrt(energy) < max(.0015, .05 * peak)
    marks = np.flatnonzero(np.diff(quiet.astype(np.int8), prepend=0, append=0))
    gaps = []
    for a, b in marks.reshape(-1, 2):
        if (b - a >= 20 and a >= 10 and b + 10 < len(quiet)
                and quiet[a - 10:a].sum() <= 6 and quiet[b:b + 10].sum() <= 6):
            gaps.append((float(a/20), float(b/20)))
    return (min(starts), max(starts)), gaps


def _strip_card(rows):
    if (len(rows) > 1 and rows[1].start - rows[0].start > 12
            and re.fullmatch(r"[\u3400-\u9fff]{1,16}\s+[-–—]\s+[\u3400-\u9fff]{1,16}",
                             rows[0].text.strip())):
        return rows[1:]
    return rows


def _matching_text(a: list[_Line], b: list[_Line]) -> bool:
    def normalized(row):
        return re.sub(r"[\W_]+", "", row.text.casefold())
    return len(a) == len(b) and all(normalized(x) == normalized(y) for x, y in zip(a, b))


def _after_dialogue(rows, raw, pauses, duration):
    """Move a whole matching LRC only when two separate vocal returns support it."""
    if not raw or duration - rows[-1].start < 45 or not _matching_text(rows, raw):
        return None
    for a, b in pauses:
        if (b - a < 10 or not a < raw[0].start < b or
                sum(a < line.start < b for line in raw) < 3):
            continue
        shift = b - raw[0].start
        if not 2 < duration - raw[-1].start - shift < 24:
            continue
        # The original clock starts in silence. A later independent phrase
        # must also start after a pause at the same proposed displacement.
        if any(b + 10 <= stop and stop - start >= 1.4
               and any(abs(line.start + shift - stop) < .4 for line in raw)
               for start, stop in pauses):
            return [replace(r, start=r.start + shift, end=r.end + shift) for r in raw]
    return None


def _select(rows, raw, header, opening, pauses, duration):
    if not rows:
        if raw:
            return raw, "review", "使用原始逐行歌词，字间时间为估算"
        return [], "missing", "暂无独立歌词"

    shift = re.search(r"shift=([+-]?\d{1,4}(?:\.\d+)?)", header)
    delta = float(shift[1]) if shift else 0
    anchors = re.search(r"anchors=(\d{1,6})/(\d{1,6})", header)
    sparse = anchors and int(anchors[1]) < .25 * int(anchors[2])
    stable = opening and opening[1] - opening[0] <= .8

    def opening_matches(t):
        return stable and max(abs(t - x) for x in opening) <= 1.25

    # A large positive/negative shift can be correct for a real MV intro or edit.
    # Only replace a clock when the current version is physically impossible.
    if rows[-1].start >= duration:
        if (raw and raw[-1].start < duration and _matching_text(rows, raw)
                and (not stable or opening_matches(raw[0].start))):
            return raw, "fallback", "校准后超出片尾，已恢复同版原始歌词"
        if (delta and 0 <= rows[0].start - delta and rows[-1].start - delta < duration
                and opening_matches(rows[0].start - delta)):
            adjusted = [replace(r, start=r.start - delta, end=r.end - delta) for r in rows]
            return adjusted, "fallback", "已撤回越界偏移，请试听核对"
        return rows, "review", "歌词超出片尾，请核对版本"
    if delta < -15 and math.isfinite(duration):
        recovered = _after_dialogue(rows, raw, pauses, duration)
        if recovered:
            return recovered, "fallback", "开场含对白，已按两处起唱点调整，请试听"
    if math.isfinite(duration) and abs(delta) > 20 and duration - rows[-1].end > max(45, .2 * duration):
        return rows, "review", "尾段较长，请核对歌词版本"
    if sparse or (opening and not opening_matches(rows[0].start)) or (not opening and abs(delta) > 3):
        return rows, "review", "人声定位不确定，可手动微调"
    return rows, "ready", "逐字歌词" if any(r.parts for r in rows) else "逐行歌词"


def _fit_pause(words, text, pauses):
    """Hold the sweep through one unambiguous sung pause inside a Chinese line."""
    if len(words) < 4 or not re.search(r"[\u3400-\u9fff]", text):
        return
    splits = [i + 1 for i, w in enumerate(words[:-1]) if re.search(r"[\s，。！？、；]", w["text"])]
    if len(splits) != 1 or not 2 <= splits[0] <= len(words) - 2:
        return
    i = splits[0]
    start, split, end = words[0]["start"], words[i]["start"], words[-1]["end"]
    fits = [(a, b) for a, b in pauses if start + .65 <= a <= split <= b <= end - .65]
    if len(fits) != 1:
        return
    a, b = fits[0]
    if (a - start) < .4 * (split - start) or (end - b) < .4 * (end - split):
        return
    for group, t0, t1 in ((words[:i], start, a), (words[i:], b, end)):
        x, y = group[0]["start"], group[-1]["end"]
        for w in group:
            for field in ("start", "end"):
                w[field] = round(t0 + (w[field] - x) / (y - x) * (t1 - t0), 3)


def _render(rows: list[_Line], duration: float, pauses) -> list[dict]:
    lines = []
    for i, row in enumerate(rows):
        next_start = rows[i + 1].start if i + 1 < len(rows) else duration
        start, end = round(row.start, 3), round(min(row.end, next_start, duration), 3)
        if end <= start:
            continue
        parts = row.parts
        total = sum(t for _, t in parts)
        if not total or any(s and not t for s, t in parts):
            # Plain LRC has a line clock only. Divide by syllable, respecting spaces.
            units = re.findall(r"\s*(?:[A-Za-zÀ-ÿ0-9]+(?:['’-][A-Za-zÀ-ÿ0-9]+)*|\S)\s*", row.text)
            parts = [(s, 1) for s in units]
            factor = (end - start) / max(1, len(parts))
        else:
            # ASS \kf durations can end before the line disappears (instrumental break).
            factor = min(1.0, (end - start) / total)
        words, cursor = [], start
        for text, length in parts:
            a = round(cursor, 3)
            cursor += length * factor
            b = min(end, round(cursor, 3))
            if text and b > a:
                words.append({"text": text, "start": a, "end": b})
        if not words or "".join(w["text"] for w in words) != row.text:
            words = [{"text": row.text, "start": start, "end": end}]
        if pauses and row.parts:
            _fit_pause(words, row.text, pauses)
        if row.parts and end - words[-1]["end"] > 6:
            end = round(words[-1]["end"] + .8, 3)
        lines.append({"start": start, "end": end, "text": row.text, "words": words})
    return lines


@lru_cache(maxsize=32)
def _timeline(ass_key, vocal_key, lrc_key, reviewed_key, evidence_key, duration):
    # An explicitly reviewed local sidecar is tied to this exact media file.
    # Prefer it even if a similarly named recording has a different lyric text.
    reviewed = _strip_card(_parse_lrc(_read(reviewed_key)))
    if (reviewed and reviewed[-1].start < duration
            and all(a.start < b.start for a, b in zip(reviewed, reviewed[1:]))):
        return assess(_render(reviewed, duration, ()), "ready", "此版本已抽听校准，字间时间为估算",
                      "reviewed", None, None, duration)
    text = _read(ass_key)
    rows = _strip_card(_parse_ass(text))
    raw = _strip_card(_parse_lrc(_read(lrc_key)))
    profile = _voice(vocal_key) if rows else None
    opening, pauses = profile or (None, ())
    selected, status, note = _select(rows, raw, text[:500], opening, pauses, duration)
    refine = status == "ready" and "; vocal-aligned:" in text[:500]
    lines = _render(selected, duration, pauses if refine else ())
    if not lines:
        return assess([], "missing", "暂无可用的同步歌词", "none", None, None, duration)
    source = "fallback" if status == "fallback" else ("ass" if rows else "lrc")
    if source == "ass" and "; echo-asr-v1" in text[:500]:
        note = "AI 识别歌词，个别字词可能有误" if status == "ready" else "AI 识别歌词，" + note
    return assess(lines, status, note, source, _read(evidence_key),
                  vocal_key[0] if vocal_key else None, duration)


def timeline(ass: Path | None, vocals: Path | None, duration: float,
             artist: str = "", title: str = "", *, raw_lrc: Path | None = None) -> dict:
    """Return read-only lyrics in absolute seconds. No network, writes, or user offsets.

    Cache identity includes subtitle, original LRC and stem file changes. A generated ASS
    can become available while a song is playing. Unknown durations leave the end open.
    """
    path = Path(ass) if ass else None
    if raw_lrc is None and path and path.name:
        raw_lrc = path.with_suffix(".lrc")
    reviewed = path.with_suffix(".reviewed.lrc") if path and path.name else None
    evidence = path.with_suffix(".anchors.json") if path and path.name else None
    if not duration or not math.isfinite(duration) or duration <= 0:
        duration = math.inf
    return _timeline(_fingerprint(path), _fingerprint(Path(vocals) if vocals else None),
                     _fingerprint(Path(raw_lrc) if raw_lrc else None), _fingerprint(reviewed),
                     _fingerprint(evidence), duration)
