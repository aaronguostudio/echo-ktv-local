"""Local, per-version reports and reversible lyric corrections.

All mutations run inside Room.change. Never write media, rewrite a timeline,
or hold the room lock while measuring vocals.
"""

import hashlib
import json
import secrets
import time

from room import Problem, flag, number

WRONG = ("language", "singer", "wrong")
TYPES = WRONG + ("early", "late", "drift", "words", "vocals", "playback", "other")


def flagged(records):
    bad = {v["id"] for v in records if not v["resolved"] and v["category"] in WRONG}
    # A rejected embed and the same recording from a download share a source ID.
    return sorted(bad | {vid[4:] for vid in bad if vid.startswith("web:")})


def timeline_for(folder, song):
    from lyrics import timeline

    return timeline(
        folder / "lyrics.ass",
        folder / "vocals.m4a",
        song["duration"],
        song["artist"],
        song["title"],
    )


def suggestion(data):
    """A global offset cannot fix a drift, silence or ambiguous match."""
    q = data.get("quality") or {}
    delta = q.get("adjustment")
    drift = q.get("drift")
    if (
        (
            (q.get("confidence") == "high" and q.get("anchors", 0) >= 3)
            or (q.get("confidence") == "medium" and q.get("anchors", 0) >= 8 and drift is not None)
        )
        and type(delta) in (int, float)
        and 0.1 <= abs(delta) <= 10
        and (drift is None or (type(drift) in (int, float) and abs(drift) <= 0.5))
        and data.get("lines")
    ):
        return round(delta, 3)
    return None


def current(room, d):
    q = room.s["items"]
    if not q or q[0]["key"] != d.get("key") or d.get("id") != q[0]["id"]:
        raise Problem("已经换歌，请重新选择", 409)


def capture(room, d):
    """Take the playhead at receipt, before disk IO or alignment work."""
    current(room, d)
    if d.get("mode") not in ("anchor", "line"):
        return None
    s = room.s
    if s["paused"]:
        return s["pos"]
    age = time.monotonic() - room.sample_at
    if not 0 <= age <= 1.25 or room.sample_seq != s["seq"] or room.health != "playing":
        raise Problem("等电视开始播放后再点，或暂停在这句开头", 409)
    return min(s["pos"] + age, room.library[d["id"]]["duration"])


def signature(lines):
    data = [(r.get("start"), r.get("end"), r.get("text")) for r in lines]
    return hashlib.sha256(json.dumps(data, ensure_ascii=False).encode()).hexdigest()[:20]


def _warp(lines, drift):
    """Vary only BETWEEN two cues. Outside, keep the nearest measured delay."""
    (lo, left), (hi, right) = drift

    def mapped(t):
        progress = min(1, max(0, (t - lo) / (hi - lo)))
        return round(t + left + (right - left) * progress, 3)

    def retime(row):
        start = mapped(row["start"])
        end = mapped(row["end"])
        if start < 0 or end <= start:
            raise ValueError("Cue outside audio")
        return {**row, "start": start, "end": end}

    return [{**retime(r), "words": [retime(w) for w in r["words"]]} for r in lines]


def _compose(lines, record):
    from lyrics_alignment import _retime

    if record.get("drift"):
        lines = _warp(lines, record["drift"])
    if record.get("points"):
        # An existing manual cue is absolute. Removing the drift correction
        # can move its reference by up to 6s, but must not move that cue.
        lines = _retime(lines, [(int(i), t) for i, t in record["points"].items()], max_shift=7.25)
    return lines


def _drift_pairs(raw, lines, manual, base, duration):
    if not isinstance(raw, list) or len(raw) != 2:
        raise Problem("请在前后两个唱段各选一句")
    cues = []
    for item in raw:
        i = item.get("line") if isinstance(item, dict) else None
        if type(i) != int or not 0 <= i < len(lines):
            raise Problem("请重新选择这句歌词")
        if str(i) in manual:
            raise Problem("这句已经单独调过，请改选另一句")
        when = number(item.get("pos"), 0, duration)
        start = lines[i]["start"]
        diff = round(when - base - start, 3)
        if abs(diff) > 6:
            raise Problem("偏差超过 6 秒，请先整首对齐")
        cues.append([start, diff])
    cues.sort()
    gap = round(cues[1][0] - cues[0][0], 3)
    if gap < 30:
        raise Problem("请选择相距至少 30 秒的两句")
    if round(abs(cues[1][1] - cues[0][1]), 3) > gap * 0.03 + 1e-8:
        raise Problem("两句速度相差过大，请核对是否有剪辑或选错行")
    return cues


def edited(data, record):
    lines = data["lines"]
    effective = {}
    if lines and record and record.get("hash") == signature(lines):
        try:
            lines = _compose(lines, record)
            effective = record
        except (ValueError, IndexError, TypeError, KeyError, AttributeError, ZeroDivisionError):
            pass
    return dict(
        data,
        lines=lines,
        stamp=signature(lines),
        edits=sorted(int(i) for i in effective.get("points", {})),
        drift=effective.get("drift", []),
        suggestedOffset=None if effective else suggestion(data),
    )


def review(room, action, d, captured=None, data=None, revision=None):
    s = room.s
    records = s["reports"]
    if action == "resolve":
        rec = next((x for x in records if x["token"] == d.get("token")), None)
        if not rec:
            raise Problem("没有找到这条记录", 404)
        if rec.get("repair"):
            raise Problem("请使用歌词调整里的撤销")
        rec.update(resolved=flag(d), updated=int(time.time()))
        if rec["resolved"] and rec["id"] not in flagged(records):
            s["jobs"] = [
                j
                for j in s["jobs"]
                if not (j.get("code") == "reported" and j.get("readyId") == rec["id"])
            ]
        return
    vid = d.get("id")
    song = room.library.get(vid) if isinstance(vid, str) else None
    if not song and action == "report" and s["items"] and s["items"][0].get("stream"):
        current(room, d)
        song = room._song(s["items"][0])
    if not song:
        raise Problem("没有找到这个本地版本", 404)
    if d.get("key") is not None or action != "report":
        current(room, d)
    base = s["offsets"].get(vid, 0)
    now = int(time.time())
    if action == "report":
        cat = d.get("category")
        note = d.get("note", "")
        if (
            cat not in TYPES
            or not isinstance(note, str)
            or len(note) > 240
            or any(ord(c) < 32 and c not in "\n\t\r" for c in note)
        ):
            raise Problem("请选择问题类型，说明最多 240 个字")
        at = s["pos"] if s["items"] and s["items"][0]["id"] == vid else None
        if d.get("position") is not None and d.get("key") is not None:
            at = number(d["position"], 0, song["duration"])
        prior = next(
            (
                x
                for x in reversed(records)
                if x["id"] == vid
                and x["category"] == cat
                and not x["resolved"]
                and x["note"] == note.strip()
            ),
            None,
        )
        if prior:
            prior.update(updated=now, pos=at, offset=base)
            return
        records.append(
            dict(
                token=secrets.token_hex(10),
                id=vid,
                artist=song["artist"],
                title=song["title"],
                category=cat,
                note=note.strip(),
                pos=at,
                offset=base,
                created=now,
                updated=now,
                resolved=False,
            )
        )
        return
    if not song["lyrics"]:
        raise Problem("画面里的字不能单独移动，请换版或记录问题")
    if number(d.get("base"), -90, 90) != base or (revision is not None and revision != s["seq"]):
        raise Problem("播放状态已经变化，请重新校准", 409)
    if "expected" in d and d["expected"] != s["fixes"].get(vid, {}).get("token", ""):
        raise Problem("另一台手机已经校准，请重新打开", 409)
    if action == "undo":
        old = s["fixes"].pop(vid, None)
        if not old or old["after"] != base:
            raise Problem("没有可以撤销的校准", 409)
        if "lines" in old:
            if old["lines"] is not None:
                s["edits"][vid] = old["lines"]
            else:
                s["edits"].pop(vid, None)
            s["timing"][vid] = s["timing"].get(vid, 0) + 1
        target = old["before"]
        mode = "undo"
    else:
        mode = d.get("mode")
        if mode in ("early", "late"):
            target = base + (0.2 if mode == "early" else -0.2)
        elif mode in ("anchor", "line", "drift", "clearDrift", "clearLines"):
            line = d.get("line")
            prior = s["edits"].get(vid)
            entry = edited(data, prior)
            lines = entry["lines"]
            if (mode in ("line", "drift", "clearDrift") or "stamp" in d) and d.get(
                "stamp"
            ) != entry["stamp"]:
                raise Problem("歌词已更新，请重新选择", 409)
            if mode in ("anchor", "line") and (type(line) != int or not 0 <= line < len(lines)):
                raise Problem("请重新选择一句歌词")
            if mode == "anchor":
                target = captured - lines[line]["start"]
            else:
                points = dict(prior["points"]) if entry["edits"] else {}
                drift = entry["drift"]
                if mode == "line":
                    source = _warp(data["lines"], drift) if drift else data["lines"]
                    point = round(captured - base, 3)
                    if abs(point - source[line]["start"]) > 1.250001:
                        raise Problem("单句最多调整 1.25 秒，请先整首对齐")
                    points[str(line)] = point
                elif mode == "drift":
                    drift = _drift_pairs(
                        d.get("points"), data["lines"], points, base, song["duration"]
                    )
                elif mode == "clearDrift":
                    if not drift:
                        raise Problem("这版还没有分段校准", 409)
                    drift = []
                else:
                    if not points:
                        raise Problem("这版没有单句校准", 409)
                    points = {}
                record = dict(hash=signature(data["lines"]), points=points, drift=drift)
                try:
                    shifted = _compose(data["lines"], record)
                    if mode == "drift" and (
                        shifted[0]["start"] + base < 0
                        or shifted[-1]["end"] + base > song["duration"] + 0.001
                    ):
                        raise ValueError("outside")
                except (ValueError, IndexError):
                    raise Problem(
                        "这次校准会让歌词越界或与已有单句校准冲突，请换一句或先清除单句校准"
                    )
                if points or drift:
                    s["edits"][vid] = record
                else:
                    s["edits"].pop(vid, None)
                target = base
        elif mode == "auto":
            target = None if s["edits"].get(vid) else suggestion(data or {})
            if target is None or base != 0:
                raise Problem("无法可靠地整体校准，请按第一声对齐", 409)
        else:
            raise Problem("请选择校准方式")
        target = number(target, -90, 90)
        if mode in ("line", "clearLines", "drift", "clearDrift"):
            s["fixes"][vid] = dict(before=base, after=target, lines=prior)
            s["timing"][vid] = s["timing"].get(vid, 0) + 1
        elif base == target:
            return
        else:
            s["fixes"][vid] = dict(before=base, after=target)
        s["fixes"][vid]["token"] = secrets.token_hex(8)
    s["offsets"][vid] = target
    # One compact per-song record, independent from user-submitted tickets.
    s["lastRepairs"][vid] = dict(
        id=vid,
        artist=song["artist"],
        title=song["title"],
        category=mode,
        note="",
        offset=target,
        previous=base,
        pos=captured if captured is not None else s["pos"],
        created=now,
        updated=now,
        resolved=True,
        repair=True,
    )
