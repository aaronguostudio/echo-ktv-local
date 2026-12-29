"""A single household room. Only the active display advances its playhead."""

import copy
import json
import math
import os
from pathlib import Path
import re
import secrets
import threading
import time

from recordings import VIDEO_ID
from library_storage import StorageOffline

# Personal artwork positions and preferred recordings are optional host configuration.
if os.getenv("ECHO_CORE") != "1" and Path(__file__).with_name("curation.py").is_file():
    from curation import COVERS, PICK
else:
    COVERS, PICK = {}, ()


class Problem(Exception):
    def __init__(self, message, status=400):
        self.message, self.status = message, status
        super().__init__(message)


def number(x, low, high):
    if type(x) not in (float, int) or not low <= x <= high or not math.isfinite(x):
        raise Problem("数值超出范围，请刷新后重试")
    return round(x, 3)


def flag(data):
    if type(data.get("value")) is not bool:
        raise Problem("请选择开或关")
    return data["value"]


def saved(path: Path, value):
    raw = json.dumps(value, ensure_ascii=False, allow_nan=False)
    temp = path.with_suffix(".part")
    with temp.open("w") as f:
        f.write(raw)
        f.flush()
        os.fsync(f.fileno())
    os.replace(temp, path)


def metadata(root, vid):
    if not isinstance(vid, str) or not VIDEO_ID.fullmatch(vid):
        return None
    folder = root / vid
    try:
        if folder.is_symlink():
            return None
        item = json.loads((folder / "metadata.json").read_text())
        if item.get("id") != vid or any(
            (folder / n).is_symlink()
            or not (folder / n).is_file()
            or (item.get("sizes", {}).get(n) not in (None, (folder / n).stat().st_size))
            for n in ("original.mp4", "instrumental.mp4")
        ):
            return None
        return dict(
            id=vid,
            title=str(item["title"])[:128],
            artist=str(item["artist"])[:100],
            duration=number(float(item["duration"]), 0.1, 86400),
            lyrics=(folder / "lyrics.ass").is_file()
            or (folder / "lyrics.lrc").is_file(),
            kind=item.get("kind", "MV"),
            **({"practice": True} if item.get("practice") is True else {}),
            **({"added": item["added"]} if type(item.get("added")) is int else {}),
            embedded=bool(item.get("embedded", False)),
            **({"lang": item["lang"]} if isinstance(item.get("lang"), str) else {}),
        )
    except (KeyError, ValueError, OSError, Problem, TypeError, AttributeError):
        return None


def apply_language(item, folder, note):
    """Manual audio checks are private and valid only for the reviewed file."""
    if not isinstance(note.get("lang"), str) or not 0 < len(note["lang"]) <= 24:
        return
    if any(item[k] != note.get(k) for k in ("artist", "title")):
        return
    try:
        stat = (folder / "instrumental.mp4").stat()
    except OSError:
        return
    if (stat.st_size, stat.st_mtime_ns) == (note.get("size"), note.get("mtime_ns")):
        item["lang"] = note["lang"]


class Room:
    def __init__(self, data: Path, media: Path, *, storage=None):
        self.media, self.data = media, data
        self.storage = storage
        self.disconnected = False
        if storage is None:
            data.mkdir(parents=True, exist_ok=True)
            media.mkdir(parents=True, exist_ok=True)
        self.file = data / "room.json"
        self.lock = threading.RLock()
        self.library = {}
        self.version = 0
        self.scan()
        self.s = dict(
            items=[],
            pos=0,
            paused=False,
            original=False,
            volume=0.8,
            lyrics=True,
            offsets={},
            reports=[],
            wishes=[],
            fixes={},
            lastRepairs={},
            edits={},
            timing={},
            favorites=[],
            history=[],
            seq=0,
            jobs=[],
        )
        if self.file.exists():
            self.s.update(json.loads(self.file.read_text()))
        # Reopen with a new transport revision. Ignore late reports from before restart.
        self.s["seq"] = max(self.s["seq"] + 1, int(time.time() * 1000))
        self.screen = ""
        self.last = -100
        self.checkpoint = 0
        self.sample_seq = -1
        self.sample_at = -100
        self.health = "waiting"
        self.epoch = 0
        self.job_status = None

    def require_storage(self):
        if self.storage is None:
            return
        with self.lock:
            try:
                self.storage.check()
            except StorageOffline:
                if not self.disconnected and hasattr(self, "s"):
                    # A delayed end-of-song report must not advance a restored queue.
                    self._bump()
                    self.health = "waiting"
                    self.disconnected = True
                raise
            self.disconnected = False

    def scan(self):
        # File IO must not hold the transport lock. A newer published snapshot
        # wins if an import completes while the old directory is being read.
        for _ in range(3):
            with self.lock:
                self.require_storage()
                start = self.version
            new = {}
            try:
                verified = json.loads(
                    (self.data / "verified-languages.json").read_text()
                )
            except (OSError, ValueError):
                verified = {}
            for folder in self.media.iterdir():
                item = metadata(self.media, folder.name)
                if item:
                    note = (
                        verified.get(item["id"]) if isinstance(verified, dict) else None
                    )
                    if isinstance(note, dict) and not item.get("lang"):
                        apply_language(item, folder, note)
                    new[item["id"]] = item
            with self.lock:
                self.require_storage()
                if start != self.version:
                    continue
                if new != self.library:
                    self.library = new
                    self.version += 1
                return
        raise Problem("歌曲还在导入，请稍后刷新", 409)

    def songs(self):
        with self.lock:
            rank = {v: i for i, v in enumerate(PICK)}
            return sorted(
                (dict(t) for t in self.library.values()),
                key=lambda s: (rank.get(s["id"], 100), s["artist"], s["title"]),
            )

    def _song(self, item):
        return dict(
            item.get("stream")
            or self.library.get(item["id"])
            or dict(
                id=item["id"],
                title="媒体不可用",
                artist="请检查硬盘",
                duration=0,
                missing=True,
            ),
            key=item["key"],
        )

    def snapshot(self, screen=False):
        with self.lock:
            s = self.s
            q = s["items"]
            now = self._song(q[0]) if q else None
            on = time.monotonic() - self.last < 5
            value = dict(
                current=now,
                pos=s["pos"],
                paused=s["paused"],
                original=s["original"],
                volume=s["volume"],
                lyrics=s["lyrics"],
                seq=s["seq"],
                offset=s["offsets"].get(now["id"], 0) if now else 0,
                timing=s["timing"].get(now["id"], 0) if now else 0,
                online=on,
                health=self.health if on else "offline",
                version=self.version,
                next=self._song(q[1]) if len(q) > 1 else None,
            )
            if not screen:
                from repairs import flagged

                value.update(
                    wishCount=len(s["wishes"]),
                    flagged=flagged(s["reports"]),
                    openReports=sum(not x["resolved"] for x in s["reports"]),
                    undoFix=bool(now and now["id"] in s["fixes"]),
                    repairToken=s["fixes"].get(now["id"], {}).get("token", "")
                    if now
                    else "",
                    queue=[self._song(x) for x in q[1:]],
                    favorites=s["favorites"][:],
                    jobs=copy.deepcopy(s["jobs"]),
                    history=s["history"][:],
                )
                if self.job_status:
                    self.job_status(value)
            return value

    def _bump(self):
        self.s["seq"] += 1

    def _advance(self):
        s = self.s
        removed = s["items"].pop(0)["id"]
        s["history"] = [removed] + [v for v in s["history"] if v != removed][:79]
        s.update(pos=0, paused=False, original=False)
        self.health = "waiting"
        self._bump()

    def _add(self, vid, confirmed=False):
        from repairs import flagged

        if not confirmed and vid in flagged(self.s["reports"]):
            raise Problem("这版待核对，请先确认是否仍然点唱", 409)
        if vid not in self.library:
            raise Problem("这首歌还没有准备好", 404)
        self._append(vid)

    def _add_stream(self, song):
        from recordings import BVID
        from repairs import flagged

        vid = song.get("bvid", "")
        if not BVID.fullmatch(vid) or song["id"] != "web:" + vid:
            raise Problem("在线版本无效")
        if {vid, song["id"]}.intersection(flagged(self.s["reports"])):
            raise Problem("这版伴奏待核对", 409)
        self._append(song["id"], stream=song)

    def _append(self, vid, **extra):
        q = self.s["items"]
        if any(x["id"] == vid for x in q):
            return
        if len(q) >= 200:
            raise Problem("已点列表满了，请先移除几首")
        q.append(dict(id=vid, key=secrets.token_hex(8), **extra))
        if len(q) == 1:
            self.s.update(pos=0, paused=False, original=False)
            self._bump()

    def _apply(self, action, d):
        s = self.s
        q = s["items"]
        key = d.get("key")
        vid = d.get("id")
        if action in ("wish", "unwish"):
            from inbox import update_wishes

            update_wishes(s["wishes"], action, d)
        elif action == "add":
            self._add(vid, confirmed=d.get("confirmed") is True)
        elif action == "replaceFailure":
            failed = next(
                (
                    j
                    for j in s["jobs"]
                    if j["id"] == d.get("failed") and j.get("failed")
                ),
                None,
            )
            if not failed:
                raise Problem("这条任务已更新，请刷新后重试", 409)
            from repairs import flagged

            if vid in flagged(s["reports"]):
                raise Problem("家人报告过这版有误，请重新选歌", 409)
            self._add(vid)
            s["jobs"].remove(failed)
        elif action == "favorite":
            if vid not in self.library:
                raise Problem("没有找到这首歌", 404)
            fav = [x for x in s["favorites"] if x != vid]
            s["favorites"] = ([vid] if flag(d) else []) + fav
        elif action in ("top", "remove"):
            i = next((i for i, item in enumerate(q) if i and item["key"] == key), None)
            if i is None:
                raise Problem("已点列表有变化，请重试", 409)
            item = q.pop(i)
            if action == "top":
                q.insert(1, item)
        elif action == "volume":
            s["volume"] = number(d.get("value"), 0, 1)
        elif action == "lyrics":
            s["lyrics"] = flag(d)
        elif not q or q[0]["key"] != key:
            raise Problem("已经换歌，请刷新", 409)
        elif action == "skip":
            self._advance()
        elif action in ("seek", "restart"):
            s["pos"] = (
                0
                if action == "restart"
                else number(d.get("value"), 0, self._song(q[0])["duration"])
            )
            if action == "restart":
                s["paused"] = False
            self._bump()
        elif action in ("original", "pause"):
            if (
                action == "original"
                and self._song(q[0]).get("kind") == "伴奏"
            ):
                raise Problem("这是纯伴奏版本，没有原唱")
            s["paused" if action == "pause" else action] = flag(d)
            self._bump()
        elif action == "offset":
            s["offsets"][q[0]["id"]] = number(d.get("value"), -90, 90)
            s["fixes"].pop(q[0]["id"], None)
        else:
            raise Problem("没有这个操作")

    def change(self, fn):
        with self.lock:
            self.require_storage()
            old = copy.deepcopy(self.s)
            try:
                fn()
                if self.s != old:
                    self.require_storage()
                    saved(self.file, self.s)
            except StorageOffline:
                self.s = old
                self._bump()
                raise
            except Exception:
                self.s = old
                raise

    def command(self, action, d):
        if action in ("fix", "undo", "report", "resolve"):
            from repairs import capture, timeline_for, review

            at = record = revision = None
            if action == "fix" and d.get("mode") in (
                "anchor",
                "auto",
                "line",
                "drift",
                "clearDrift",
                "clearLines",
            ):
                with self.lock:
                    at = capture(self, d)
                    revision = self.s["seq"]
                    song = self.library.get(d["id"])
                    if not song or not song["lyrics"]:
                        raise Problem("没有可校准的独立歌词")
                record = timeline_for(self.media / song["id"], song)
            with self.lock:
                self.change(lambda: review(self, action, d, at, record, revision))
                return self.snapshot()
        with self.lock:
            self.change(lambda: self._apply(action, d))
            return self.snapshot()

    def journal(self):
        with self.lock:
            key = lambda x: x["updated"]
            return dict(
                items=copy.deepcopy(
                    sorted(reversed(self.s["reports"]), key=key, reverse=True)
                ),
                repairs=copy.deepcopy(
                    sorted(self.s["lastRepairs"].values(), key=key, reverse=True)
                ),
            )

    def heartbeat(self, d):
        token = d.get("screen")
        if not isinstance(token, str) or not re.fullmatch("[a-zA-Z0-9_-]{1,80}", token):
            raise Problem("请重新打开电视播放页")
        with self.lock:
            self.require_storage()
            now = time.monotonic()
            if d.get("claim") is True or (
                now - self.last > 5 and d.get("join") is True
            ):
                if self.screen != token:
                    self.screen = token
                    self.health = "waiting"
                    self._bump()
            if token != self.screen:
                return dict(master=False, online=now - self.last < 5)
            self.last = now
            s = self.s
            current = s["items"][0] if s["items"] else None
            if d.get("seq") == s["seq"] and current and current["key"] == d.get("key"):
                end = self._song(current)["duration"]
                if current.get("stream") and d.get("streamFailed") is True and not s["paused"]:
                    self.change(self._advance)
                elif (
                    d.get("ended") is True
                    and end
                    and not s["paused"]
                    and number(d.get("pos"), 0, end + 2) >= end - 1.5
                ):
                    self.change(self._advance)
                else:
                    if d.get("health") in (
                        "playing",
                        "paused",
                        "blocked",
                        "waiting",
                        "error",
                        "stall",
                    ):
                        self.health = d["health"]
                    if not s["paused"] and end and d.get("pos") is not None:
                        s["pos"] = min(end, number(d["pos"], 0, end + 2))
                        self.sample_seq = s["seq"]
                        self.sample_at = now
                        if now - self.checkpoint > 6:
                            saved(self.file, s)
                            self.checkpoint = now
            elif not current:
                self.health = "waiting"
            return dict(master=True, **self.snapshot(screen=True))
