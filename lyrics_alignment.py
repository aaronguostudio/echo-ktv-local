"""Compare first-syllable evidence to a subtitle clock without running ASR in a request.

A local *.anchors.json contains line indices and media seconds, not audio or words.
Recognition may compare a changed clock to identical text. A listening review and
its optional cue edits apply only to the exact clock and recording that were heard.
"""

from __future__ import annotations

import hashlib
import json
from bisect import bisect_right
from itertools import pairwise
from statistics import median


def _digest(data):
    encoded = json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()
    return hashlib.sha256(encoded).hexdigest()


def identity(lines, vocals):
    """Fields used by the offline evidence writer and by the local reader."""
    with vocals.open("rb") as stream:
        audio = hashlib.file_digest(stream, "sha256").hexdigest()
    return {
        "version": 1,
        "voice": audio,
        "text": _digest([r["text"] for r in lines]),
        "clock": _digest([[r["start"], r["end"]] for r in lines]),
    }


def _pairs(items, lines, duration):
    """Refuse ambiguous or reordered references instead of treating them as votes."""
    if not isinstance(items, list) or len(items) > min(512, len(lines)):
        raise ValueError("Invalid cue count")
    prev_i, prev_t = -1, -1
    for index, seconds in items:
        if (
            type(index) is not int
            or not prev_i < index < len(lines)
            or type(seconds) not in (float, int)
            or not prev_t < seconds < duration
            or seconds < 0
        ):
            raise ValueError("Out of range or unordered cue")
        yield index, seconds
        prev_i, prev_t = index, seconds


def _distributed(indices, size):
    return (
        isinstance(indices, list)
        and all(type(i) is int and 0 <= i < size for i in indices)
        and len(set(indices)) >= 5
        and min(indices) < size * 0.25
        and max(indices) >= size * 0.75
        and any(0.33 * size <= i <= 0.67 * size for i in indices)
    )


def _retime(lines, changes, *, max_shift=1.25):
    """Map line and word clocks together. Do not move unchanged neighbors' onsets."""
    old = [r["start"] for r in lines]
    new = old.copy()
    for i, t in changes:
        new[i] = t
    if (
        new[0] < 0
        or new[-1] >= lines[-1]["end"]
        or any(abs(a - b) > max_shift for a, b in zip(old, new))
        or any(b - a < 0.10 for a, b in pairwise(new))
    ):
        raise ValueError("Unsafe timing adjustment")
    old.append(lines[-1]["end"])
    new.append(old[-1])

    def mapped(t):
        j = min(bisect_right(old, t) - 1, len(old) - 2)
        scale = (new[j + 1] - new[j]) / (old[j + 1] - old[j])
        return round(new[j] + scale * (t - old[j]), 3)

    def shift(r):
        start, end = mapped(r["start"]), mapped(r["end"])
        if end <= start:
            raise ValueError("Collapsed word")
        return {**r, "start": start, "end": end}

    return [{**shift(r), "words": [shift(w) for w in r["words"]]} for r in lines]


def estimate(lines, points):
    """Robust signed offset and end-minus-start error from independent word onsets.

    Positive seconds mean the highlighted lyric should be delayed. Compare distant
    pairs to avoid amplifying local syllable jitter. Withhold a uniform adjustment
    when timing changes across sections or the evidence has no consistent trend.
    """
    if len(points) < 6:
        return None
    start, span = lines[0]["start"], lines[-1]["start"] - lines[0]["start"]
    if span < 10:
        return None
    xy = [
        ((lines[i]["start"] - start) / span, time - lines[i]["start"])
        for i, time in points
    ]
    if xy[0][0] > 0.33 or xy[-1][0] < 0.67 or xy[-1][0] - xy[0][0] < 0.5:
        return None
    # A repeated opening and outro alone cannot validate a shift across an edited verse.
    if not any(1 / 3 <= x < 2 / 3 for x, _ in xy):
        return None
    slopes = [
        (b - a) / (y - x)
        for j, (x, a) in enumerate(xy)
        for y, b in xy[j + 1 :]
        if y - x >= 0.35
    ]
    if not slopes:
        return None
    drift = median(slopes)
    center = median(err - drift * (t - 0.5) for t, err in xy)
    residuals = [abs(err - center - drift * (t - 0.5)) for t, err in xy]
    if median(residuals) > 0.35 or sum(r > 0.65 for r in residuals) > 0.25 * len(
        points
    ):
        return None
    if abs(drift) >= 0.8:
        return {
            "confidence": "low",
            "reason": "前后段偏移不同，请核对版本",
            "drift": round(drift, 2),
            "adjustment": None,
        }
    offset = median(err for _, err in xy)
    if abs(offset) >= 0.40:
        action = "延后" if offset > 0 else "提前"
        return {
            "confidence": "medium",
            "reason": f"建议将歌词{action} {abs(offset):.2f} 秒",
            "drift": round(drift, 2),
            "adjustment": round(offset, 2),
        }
    return {
        "confidence": "medium",
        "reason": "已对照多处人声起点",
        "drift": round(drift, 2),
        "adjustment": None,
    }


def assess(lines, status, note, source, document, vocals, duration):
    """Attach advice or a checked, reversible per-recording timing correction."""
    q = {
        "source": source,
        "confidence": {"missing": "unknown", "review": "low"}.get(status, "medium"),
        "reason": note,
        "adjustment": None,
        "drift": None,
        "anchors": 0,
    }
    original = {"lines": lines, "status": status, "note": note, "quality": q}
    if source == "reviewed":  # Explicit user-supplied LRC always wins.
        q["confidence"] = "high"
        return original
    if not lines or not document or not vocals or len(document) > 65536:
        return original
    try:
        data = json.loads(document)
        if not isinstance(data, dict) or data.get("version") != 1:
            return original
        actual = identity(lines, vocals)
        if any(actual[field] != data.get(field) for field in ("voice", "text")):
            return original
        points = list(_pairs(data.get("anchors", []), lines, duration))
        verified = actual["clock"] == data.get("clock") and _distributed(
            data.get("listened"), len(lines)
        )
        if verified and data.get("edits"):
            edits = list(_pairs(data["edits"], lines, duration))
            lines = _retime(lines, edits)
            # Edited timestamps cannot independently validate their own accuracy.
            changed = {index for index, _ in edits}
            points = [(i, t) for i, t in points if i not in changed]
    except (ValueError, TypeError, RecursionError, OSError, OverflowError):
        return original
    q["anchors"] = len(points)
    inference = estimate(lines, points)
    if inference:
        q.update(inference)
    if inference and (
        inference["adjustment"] is not None or inference["confidence"] == "low"
    ):
        if status != "fallback":
            status = "review"
        note = q["reason"]
    elif verified:
        note = "已抽听并微调句界" if data.get("edits") else "已分段抽听核对"
        q.update(source="reviewed", confidence="high", reason=note)
        if status == "review":
            status = "ready"
    return {"lines": lines, "status": status, "note": note, "quality": q}
