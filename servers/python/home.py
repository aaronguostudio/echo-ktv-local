"""Home KTV. One process owns a private LAN room and its preparation queue."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import math
import ipaddress
import importlib.util
import logging
import os
from pathlib import Path
import queue
import http.client
import secrets
import sqlite3
import inbox
import socket
import subprocess
import threading
import time
import atexit
import open_songs
import practice

from flask import Flask, abort, jsonify, request, send_file
import qrcode
import io
from room import Room, Problem, VIDEO_ID, metadata
from library_storage import LibraryStorage, StorageOffline
from recordings import BVID, watch_url

BASE = Path(__file__).resolve().parent
PROJECT = BASE.parents[1]
DATA = Path.home() / "Library/Application Support/HomeKTV"
MEDIA = Path.home() / "Music/HomeKTV"
log = logging.getLogger("echo")


def suggest(artist, title, lang):
    from catalog import online

    return online(artist, title, lang)


def process(vid, title, artist, root, progress, kind, embedded=False, *, load=None):
    from media import prepare

    prepare(vid, title, artist, root, progress, kind=kind, embedded=embedded, load=load)


def field(body, k, limit=80):
    v = body.get(k, "")
    if not isinstance(v, str) or len(v) > limit or any(ord(c) < 32 for c in v):
        raise Problem("请检查输入内容")
    return v.strip()


class Jobs:
    def __init__(self, room, enabled):
        from catalog import Catalog, recording_language
        from ready_search import ReadyIndex

        self.room = room
        self.catalog = Catalog(room.data / "catalog.sqlite")
        self.prepared = ReadyIndex(self.catalog)
        self.q = queue.Queue()
        self.choices = {}
        self._log_lock = threading.Lock()
        self.room.job_status = self._phone_jobs
        for job in room.s["jobs"]:
            if job.get("source") == "auto":
                job["lang"] = recording_language(job["artist"], job["title"], job.get("lang", ""))
        self.screen_review = None
        if os.getenv("ECHO_CORE") != "1" and (BASE / "screen_review.py").is_file():
            from screen_review import ScreenReview

            self.screen_review = ScreenReview(room)
        # The offline edition ships without the player integration. A workerless
        # room may use reviewed picks, but must never fetch search results.
        self.instant = None
        self.stream_search = None
        if self.availability(True)["enabled"] and (BASE / "online_sing.py").is_file():
            import online_sing

            self.instant = online_sing
            if enabled:
                self.stream_search = online_sing.search
        self.enabled = enabled
        self.processing = threading.Lock()
        self.library = None
        if (os.getenv("ECHO_CORE") != "1" and os.getenv("ECHO_LIBRARY", "1") != "0"
                and (BASE / "library_worker.py").is_file()):
            from library_worker import LibraryWorker

            try:
                self.library = LibraryWorker(self)
            except (OSError, sqlite3.Error):
                log.warning("Offline library queue unavailable. Playback remains enabled.")
        if enabled:
            for job in room.s["jobs"]:
                if not job["failed"]:
                    self.q.put(job["id"])
            threading.Thread(target=self.run, daemon=True).start()
            if self.library:
                threading.Thread(target=self.library.run, daemon=True, name="echo-library").start()

    def availability(self, secondary=False):
        enabled = os.getenv("ECHO_YOUTUBE", "1") != "0"
        if secondary:
            enabled = os.getenv("ECHO_BILIBILI", "1" if enabled else "0") != "0"
        core = os.getenv("ECHO_CORE") == "1"
        enabled = (
            enabled and not core and importlib.util.find_spec("yt_dlp") is not None
        )
        with self.room.lock:
            held = self._until(secondary) > time.time()
            return dict(
                enabled=enabled,
                blocked=held,
                reason="此版本暂时无法准备，请换一版" if held else "",
                core=core,
            )

    @staticmethod
    def provider(secondary):
        return "bilibili" if secondary else "youtube"

    def _until(self, secondary):
        return self.room.s.get("sourceHolds", {}).get(self.provider(secondary), 0)

    def pause_source(self, secondary):
        # Absolute deadlines survive process restarts. Never extend a hold on a phone tap.
        def pause():
            self.room.s.setdefault("sourceHolds", {})[self.provider(secondary)] = time.time() + 900

        self.room.change(pause)

    def _next_opening(self, *, exhausted=False):
        # A fresh song can try any active provider. An unsuccessful song has
        # already tried the other index and can wait for the first one to reopen.
        if not self.room.s.get("sourceHolds"):
            return 0
        times = []
        for secondary in (False, True):
            status = self.availability(secondary)
            if status["blocked"] and status["enabled"]:
                times.append(self._until(secondary))
            elif status["enabled"] and not exhausted:
                return 0
        return min(times, default=0)

    @staticmethod
    def _minutes(until):
        return max(0, math.ceil((until - time.time()) / 60))

    def _can_resume(self, job):
        if not job or os.getenv("ECHO_CORE") == "1":
            return False
        import stem_cache
        from repairs import flagged

        r = self.room
        excluded = set(r.library).union(flagged(r.s["reports"]))
        excluded.update(j["id"] for j in r.s["jobs"] if j.get("failed"))
        return stem_cache.available(r.media, job, excluded)

    def _reviewed(self, song):
        if self.instant:
            from repairs import flagged

            return self.instant.reviewed(song, flagged(self.room.s["reports"]))

    def _phone_jobs(self, snapshot):
        # Project on a copy, so expiry requires neither a write nor a timer.
        until = self._next_opening()
        minutes = self._minutes(until)
        if minutes:
            snapshot["onlineWait"] = minutes
        for job in snapshot["jobs"]:
            if job.get("source") != "auto" or not job["failed"]:
                continue
            deadline = job.pop("retryAt", 0)
            if self._reviewed(job):
                job.update(instant=True, retryable=True, stage="可以点唱")
                continue
            if until and deadline <= time.time() and self._can_resume(job):
                job["resumeLocal"] = True
                continue
            minutes = self._minutes(max(until, deadline))
            if minutes:
                job.update(retryMinutes=minutes, retryable=False, stage=f"约 {minutes} 分钟后可重试")

    def record(self, job, event, *, secondary=None, code=None, count=None):
        """Local diagnostics only. Never store free text, video ids, URLs or raw errors."""
        key = json.dumps([job["artist"], job["title"], job.get("lang", "")], ensure_ascii=False)
        row = dict(
            time=datetime.now(timezone.utc).isoformat(timespec="milliseconds"),
            event=event,
            job=job.get("id"),
            attempt=job.get("attempt", 0),
            song=hashlib.sha256(key.encode()).hexdigest()[:16],
        )
        if secondary is not None:
            row["provider"] = self.provider(secondary)
        if code:
            row["code"] = (
                code
                if code
                in {
                    "login_required",
                    "bot_check",
                    "rate_limited",
                    "held",
                    "verification",
                    "restricted",
                    "unavailable",
                    "service",
                    "network",
                    "language",
                    "missing",
                    "uncertain",
                    "mismatch",
                    "storage",
                    "dependency",
                    "processing",
                    "download",
                    "model_busy",
                    "reported",
                }
                else "unknown"
            )
        if count is not None:
            row["count"] = count
        path = self.room.data / "preparation.jsonl"
        try:
            with self._log_lock:
                if path.exists() and path.stat().st_size >= 1024 * 1024:
                    path.replace(path.with_suffix(".jsonl.1"))
                with open(
                    path, "a", encoding="utf-8", opener=lambda p, flags: os.open(p, flags, 0o600)
                ) as out:
                    out.write(json.dumps(row, separators=(",", ":")) + "\n")
        except OSError:
            log.warning("Could not write preparation diagnostics")

    def phone_status(self):
        primary = self.availability()
        return primary if primary["enabled"] else self.availability(True)

    def register(self, choices, title, artist, lang=""):
        registered = []
        with self.room.lock:
            from repairs import flagged

            reported = set(flagged(self.room.s["reports"]))
            for candidate in sorted(choices, key=lambda c: c["id"] in reported):
                vid = candidate["id"]
                if vid in reported:
                    candidate = dict(
                        candidate,
                        flagged=True,
                        confidence="review",
                        reason="家人报告过歌手、语种或版本错误",
                    )
                if VIDEO_ID.fullmatch(vid):
                    key = secrets.token_urlsafe(12)
                    self.choices[key] = (
                        vid,
                        dict(
                            title=title,
                            lang=lang,
                            artist=artist or candidate.get("channel", "")[:70],
                            kind=candidate.get("kind", "MV"),
                            embedded=candidate.get("embedded") is True,
                        ),
                    )
                    registered.append(dict(candidate, choice=key, page=watch_url(vid)))
            while len(self.choices) > 1200:
                del self.choices[next(iter(self.choices))]
        return registered

    def find(self, vid):
        return next((x for x in self.room.s["jobs"] if x["id"] == vid), None)

    def replacement(self, pending, attempts):
        legacy = inbox.replacement(pending, attempts)
        if legacy:
            return legacy
        matches = [
            task
            for task in attempts
            if task.get("source") == "auto"
            and task["failed"]
            and task.get("code") != "reported"
            and inbox.same_song(task, pending)
            and self.prepared.match("", [pending], [task])[1][0]["ready"]
        ]
        return matches[0] if len(matches) == 1 else None

    def require_capacity(self):
        if sum(not j["failed"] for j in self.room.s["jobs"]) >= 12:
            raise Problem("准备中的歌较多，请稍后再点", 409)

    def enqueue(self, vid, discard=False, choice="", source="", replaces=""):
        r = self.room
        if source == "practice" and (vid != practice.TRACK["id"] or os.getenv("ECHO_CORE") != "1"):
            raise Problem("请从列表选择歌曲", 409)
        pending = (
            inbox.lookup(r.media, vid)[0] if source == "inbox" and not discard else None
        )
        with r.lock:
            job = self.find(vid)
            if choice and self.choices.get(choice, (None,))[0] != vid:
                raise Problem("版本列表已过期，请重新选择", 409)
            replacing = None
            if replaces:
                if pending:
                    replacing = self.replacement(pending, r.s["jobs"])
                elif choice and not source and not job:
                    old = self.find(replaces)
                    requested = self.choices[choice][1]
                    if (
                        old
                        and old["failed"]
                        and not old.get("source")
                        and old.get("code") != "reported"
                        and old.get("lang", "") == requested["lang"]
                        and inbox.same_song(old, requested)
                    ):
                        replacing = old
                if (
                    discard
                    or not replacing
                    or replacing["id"] != replaces
                    or vid in r.library
                ):
                    raise Problem("这条任务已变化，请重新核对歌曲", 409)
            if discard:
                if not job or not job["failed"]:
                    raise Problem("只可移除未成功的任务")
                r.change(lambda: r.s["jobs"].remove(job))
            elif vid in r.library:

                def reuse():
                    r._add(vid)
                    if job and job.get("failed"):
                        r.s["jobs"].remove(job)

                r.change(reuse)
            elif not job or job["failed"]:
                provider = job.get("source", "") if job else source
                if provider not in ("open", "inbox", "practice", ""):
                    raise Problem("请从列表选择歌曲", 409)
                restored = (
                    pending
                    and job
                    and provider == "inbox"
                    and job.get("code") == "unavailable"
                    and job.get("recording") == pending["recording"]
                )
                if job and job.get("retryable") is False and not restored:
                    raise Problem("请移除这条记录并换版，或导入已有文件", 409)
                if not provider:
                    status = self.availability(bool(BVID.fullmatch(vid)))
                    if not status["enabled"] or status["blocked"]:
                        raise Problem(
                            status["reason"] or "在线选版未开启，请先点本地歌曲", 409
                        )
                self.require_capacity()
                if not job:
                    if provider == "inbox":
                        if (
                            pending
                            and os.getenv("ECHO_CORE") == "1"
                            and pending["kind"] != "伴奏"
                        ):
                            raise Problem("独立版请使用已制作好的 [伴奏] 文件", 409)
                        picked = (vid, pending) if pending else None
                    elif provider == "practice":
                        picked = (vid, practice.TRACK)
                    elif provider == "open":
                        info = open_songs.track(vid)
                        picked = (vid, info) if info else None
                    elif choice:
                        picked = self.choices.get(choice)
                    else:
                        # An older phone may not have a choice key. Only accept an unambiguous version.
                        available = [v for v in self.choices.values() if v[0] == vid]
                        picked = (
                            available[0]
                            if available and all(v == available[0] for v in available)
                            else None
                        )
                    if not picked or picked[0] != vid:
                        raise Problem("版本列表已过期，请重新选择", 409)
                    job = dict(picked[1], id=vid)

                def add():
                    if not self.find(vid):
                        r.s["jobs"].append(job)
                    job.pop("recovery", None)
                    job.pop("failure", None)
                    if provider == "inbox":
                        job["earlier"] = [
                            old["failure"]
                            for old in r.s["jobs"]
                            if old.get("source") == "inbox"
                            and old.get("failed")
                            and old.get("failure")
                            and old.get("code") in ("unavailable", "processing")
                            and old.get("recording") == job.get("recording")
                            and job.get("recording")
                        ]
                    if replacing:
                        nonce = secrets.token_hex(8)
                        replacing["recovery"] = nonce
                        job["replaces"] = replaces
                        job["receipt"] = nonce
                    job.pop("code", None)
                    job.pop("retryable", None)
                    job.update(stage="等待准备", failed=False)

                r.change(add)
                if self.enabled:
                    self.q.put(vid)
            return r.snapshot()

    def sing(self, song, choices):
        if self.library and choices["ready"]:
            preferred = self.library.preferred(song, choices["ready"])
            if preferred:
                choices["ready"] = list(dict.fromkeys(preferred + choices["ready"]))
        # Save only accepted demand. Preserve a currently playing online edition
        # even if the background worker has published the original since then.
        with self.room.lock:
            result = self._sing(song, choices)
            if self.library:
                self.library.note(song, ready=choices["ready"])
            return result

    def _sing(self, song, choices):
        """One household request, regardless of how many recordings we try."""
        r = self.room
        ready = choices["ready"]
        incoming = choices["incoming"]
        free = choices["openSongs"]
        if not (ready or incoming or free) and not self.catalog.contains(**song):
            raise Problem("请从曲库中点歌", 409)
        with r.lock:
            tasks = r.s["jobs"]
            current = next(
                (
                    j
                    for j in tasks
                    if j.get("source") == "auto"
                    and all(j[k] == v for k, v in song.items())
                ),
                None,
            )
            if current and not current["failed"]:
                return r.snapshot()
            if self.instant and any(
                i.get("stream") and self.instant.identity(i["stream"]) == self.instant.identity(song)
                for i in r.s["items"]
            ):
                return r.snapshot()
            if ready:

                def play():
                    # An exact queued edition beats another eligible copy.
                    queued = next(
                        (i["id"] for i in r.s["items"] if i["id"] in ready), None
                    )
                    r._add(queued or ready[0])
                    if current:
                        tasks.remove(current)

                r.change(play)
                return r.snapshot()
            if incoming or free:
                item = (incoming or free)[0]
                return self.enqueue(
                    item["id"],
                    source="inbox" if incoming else "open",
                    replaces=item.get("replaces", ""),
                )
            if self.instant:
                stream = self._reviewed(song)
                if stream:
                    def immediate():
                        r._add_stream(stream)
                        if current:
                            tasks.remove(current)

                    r.change(immediate)
                    return r.snapshot()
            if not self.phone_status()["enabled"]:
                raise Problem("这首歌暂不可用", 409)
            # Respect a per-song refusal. A hold on other songs does not
            # prevent local work. The worker still checks each source separately.
            until = self._next_opening()
            if until and self._can_resume(current):
                until = 0
            minutes = self._minutes(max(until, (current or {}).get("retryAt", 0)))
            if minutes:
                self.record(current or song, "deferred", code="held")
                raise Problem(f"约 {minutes} 分钟后可重试，先唱本地歌曲吧", 429)
            self.require_capacity()
            task = current or dict(song, source="auto", id="~" + secrets.token_hex(5))

            def schedule():
                if not current:
                    # Stale failure notices must not consume active preparation slots.
                    old = [
                        j for j in tasks if j.get("source") == "auto" and j["failed"]
                    ]
                    if len(old) >= 12:
                        tasks.remove(old[0])
                    tasks.append(task)
                task.pop("code", None)
                task.pop("retryable", None)
                task.pop("retryAt", None)
                task.update(stage="准备中", failed=False, attempt=task.get("attempt", 0) + 1)

            r.change(schedule)
            self.record(task, "scheduled")
            if self.enabled:
                self.q.put(task["id"])
            return r.snapshot()

    def run(self):
        while True:
            vid = self.q.get()
            try:
                while True:
                    try:
                        self.work_one(vid)
                        break
                    except StorageOffline:
                        # Leave the durable job pending. Do not burn a retry or
                        # write a permanent failure while the volume is away.
                        time.sleep(1)
            except Exception:
                log.exception("job queue failure %s", vid)
            finally:
                self.q.task_done()

    def _try_stream(self, job, stage):
        """Return True if the request is satisfied or cancelled. Never hold the room over I/O."""
        if not self.instant or not self.stream_search:
            return False
        from catalog import SearchPaused
        from repairs import flagged

        r = self.room
        def local(excluded):
            songs = [x for x in r.songs() if x["id"] not in excluded]
            return self.prepared.match("", songs, [job])[1][0]["ready"]

        with r.lock:
            if local(flagged(r.s["reports"])):
                return False  # The original worker already recovers published files.
            stream = self._reviewed(job)
        rows = []
        if not stream:
            status = self.availability(True)
            if status["blocked"] or not status["enabled"]:
                return False
            stage("正在找带歌词的伴奏")
            try:
                rows = self.stream_search(job)
            except SearchPaused as exc:
                self.pause_source(True)
                self.record(job, "instant_paused", secondary=True, code=exc.diagnostic)
                return False
            except (OSError, ValueError, RuntimeError, http.client.HTTPException):
                self.record(job, "instant_failed", secondary=True, code="network")
                return False

        with r.lock:
            active = self.find(job["id"])
            if not active or active["failed"]:
                return True
            excluded = flagged(r.s["reports"])
            ready = local(excluded)
            stream = self._reviewed(job) or self.instant.choose(job, rows, excluded)
            if not ready and not stream:
                self.record(job, "instant_miss", secondary=True, count=len(rows))
                return False

            def complete():
                if ready:
                    r._add(ready[0])
                else:
                    r._add_stream(stream)
                r.s["jobs"].remove(active)

            r.change(complete)
        if self.library and not ready:
            self.library.note(job, repeat=False)
        self.record(job, "local_ready" if ready else "instant_ready")
        return True

    def work_one(self, vid):
        r = self.room
        r.require_storage()
        with r.lock:
            job = self.find(vid)
            if not job or job["failed"]:
                return

        def stage(text):
            r.require_storage()
            with r.lock:
                # A failed phone command can roll back to an equivalent copy
                # of the room state while the subprocess is still working.
                active = self.find(vid)
                if active and not active["failed"]:
                    active["stage"] = str(text)[:70]

        try:
            stage("正在准备")
            ready_id = vid
            if job.get("source") == "auto":
                if self._try_stream(job, stage):
                    return
                from auto_prepare import resolve
                with self.processing:
                    ready_id = resolve(self, job, stage, suggest, process)
            elif job.get("source") == "inbox":
                with self.processing:
                    ready_id = inbox.install(vid, r.media, stage)
            elif job.get("source") == "open":
                open_songs.install(vid, r.media, stage)
            elif job.get("source") == "practice":
                with self.processing:
                    ready_id = practice.install(r.media, stage)
            else:
                from media import MediaError

                status = self.availability(bool(BVID.fullmatch(vid)))
                if not status["enabled"] or status["blocked"]:
                    raise MediaError(
                        "held", status["reason"] or "当前仅使用本地和授权曲库"
                    )
                with self.processing:
                    process(
                        vid,
                        job["title"],
                        job["artist"],
                        r.media,
                        stage,
                        job.get("kind", "MV"),
                        **({"embedded": True} if job.get("embedded") else {}),
                    )
            r.require_storage()
            meta = metadata(r.media, ready_id)
            if not meta:
                raise Problem("视频尚未完成处理")
            if job.get("source") == "inbox" and not inbox.same_song(meta, job):
                from media import MediaError

                raise MediaError(
                    "processing", "同一录音已用另一歌名或歌手保存，请核对原文件"
                )
            warning = ""
            if (
                self.enabled
                and self.screen_review
                and not job.get("source")
                and job.get("lang")
            ):
                warning = self.screen_review.inspect(ready_id, job["lang"], stage)
            with r.lock:
                previous = r.library.get(ready_id)
                new_words = previous and not previous.get("lyrics") and meta["lyrics"]
                r.library[ready_id] = meta
                r.version += 1

                def done():
                    active = self.find(vid)
                    if active is None:
                        return
                    from repairs import flagged

                    if warning:
                        from repairs import review

                        review(
                            r,
                            "report",
                            dict(
                                id=ready_id,
                                category="language",
                                note="画面自动检查 · " + warning,
                            ),
                        )
                    if ready_id in flagged(r.s["reports"]):
                        active.update(
                            failed=True,
                            code="reported",
                            readyId=ready_id,
                            retryable=False,
                            stage=warning or "这版有报错，已暂停入队",
                        )
                        return
                    r._add(ready_id)
                    if new_words:
                        timing = r.s["timing"]
                        timing[ready_id] = timing.get(ready_id, 0) + 1
                    if active.get("source") == "inbox" and active.get("earlier"):
                        for old in list(r.s["jobs"]):
                            if (
                                old.get("source") == "inbox"
                                and old.get("failed")
                                and old.get("recording") == active["recording"]
                                and old.get("failure") in active["earlier"]
                                and old.get("code") in ("unavailable", "processing")
                            ):
                                r.s["jobs"].remove(old)
                    if active.get("receipt"):
                        old = self.find(active["replaces"])
                        if (
                            old
                            and old.get("failed")
                            and old.get("recovery") == active["receipt"]
                            and inbox.same_song(meta, old)
                        ):
                            r.s["jobs"].remove(old)
                    r.s["jobs"].remove(active)

                try:
                    r.change(done)
                except StorageOffline:
                    if previous is None:
                        r.library.pop(ready_id, None)
                    else:
                        r.library[ready_id] = previous
                    r.version += 1
                    raise
                if job.get("source") == "auto":
                    self.record(job, "ready" if not self.find(vid) else "reported")
        except StorageOffline:
            raise
        except Exception as exc:
            r.require_storage()
            from media import MediaError

            code = getattr(exc, "code", "unknown")
            log.error("prepare %s failed (%s)", vid, type(exc).__name__)
            retry = getattr(exc, "retryable", True)
            hint = (
                str(exc)
                if isinstance(exc, MediaError)
                else "准备失败，请重试或换一个版本"
            )
            if job.get("source") == "auto":
                retry, hint = True, "暂不可用"
            if not r.media.is_dir():
                code, retry, hint = "storage", False, "歌曲硬盘已断开，请检查连接"

            first = getattr(exc, "first_code", code)

            def failed():
                if code in (
                    "login_required",
                    "rate_limited",
                    "verification",
                ) and not job.get("source"):
                    self.pause_source(bool(BVID.fullmatch(vid)))
                current = self.find(vid)
                if current.get("source") == "inbox":
                    current["failure"] = secrets.token_hex(10)
                if current.get("source") == "auto":
                    current.setdefault("firstCode", first)
                    paused = {"login_required", "rate_limited", "verification", "held"}
                    if (code in paused or code == "unavailable" or first in paused) and code not in (
                        "network", "service", "storage", "dependency", "model_busy"
                    ):
                        until = self._next_opening(exhausted=True)
                        if until:
                            current["retryAt"] = until
                current.update(failed=True, stage=hint, code=code, retryable=retry)

            # The background worker can claim immediately after the last active
            # room job disappears. Store its deadline before exposing the failure.
            if self.library and job.get("source") == "auto":
                self.library.defer_foreground(job, code, first)
            r.change(failed)
            if job.get("source") == "auto":
                self.record(job, "failed", code=code)


def png_qr(url):
    qr = qrcode.QRCode(border=3, box_size=8)
    qr.add_data(url)
    qr.make(fit=True)
    buf = io.BytesIO()
    qr.make_image().save(buf, format="PNG")
    buf.seek(0)
    return buf


def host_ip():
    try:
        return subprocess.check_output(
            ["/usr/sbin/ipconfig", "getifaddr", "en0"],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
    except (FileNotFoundError, subprocess.CalledProcessError):
        return "127.0.0.1"


class ActiveDisplay:
    """Short renewable assertion. A disconnected television releases it within 90 seconds."""

    def __init__(self):
        self.proc = None
        self.since = 0.0
        self.lock = threading.RLock()

    def stop(self):
        with self.lock:
            if self.proc is not None and self.proc.poll() is None:
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=0.4)
                except subprocess.TimeoutExpired:
                    pass
            self.proc = None

    def reconcile(self, reply):
        if not reply["master"]:
            return
        if not reply["current"] or reply["paused"]:
            self.stop()
            return
        with self.lock:
            if self.proc is None or time.monotonic() - self.since >= 75:
                self.stop()
                self.since = time.monotonic()
                try:
                    self.proc = subprocess.Popen(
                        ["/usr/bin/caffeinate", "-i", "-t", "90"],
                        stdin=subprocess.DEVNULL,
                    )
                except OSError:
                    pass


def build(data, media, host, port, worker=True, *, claim_writer=False):
    app = Flask("echo", static_folder=str(PROJECT / "clients/web"), static_url_path="/static")
    app.config.update(MAX_CONTENT_LENGTH=10000, SEND_FILE_MAX_AGE_DEFAULT=0)
    app.json.ensure_ascii = False
    storage = LibraryStorage(data, media) if os.getenv("ECHO_CORE") == "1" else None
    if storage is not None and claim_writer:
        storage.claim_writer()
    room = Room(data, media, storage=storage)
    jobs = Jobs(room, worker)
    audit = None
    if worker and os.getenv("ECHO_CORE") != "1" and (BASE / "voice_check.py").is_file():
        from voice_check import VoiceCheck

        audit = VoiceCheck(room)
    app.config["AUDIT"] = audit
    app.config.update(JOBS=jobs, ROOM=room)
    catalog, prepared = jobs.catalog, jobs.prepared
    base = f"http://{host}:{port}"
    allowed = {
        host,
        "localhost",
        "127.0.0.1",
        socket.gethostname().split(".")[0].lower() + ".local",
    }
    try:
        allowed.add(
            subprocess.check_output(
                ["/usr/sbin/scutil", "--get", "LocalHostName"], text=True
            )
            .strip()
            .lower()
            + ".local"
        )
    except Exception:
        pass
    cover_pool = threading.BoundedSemaphore(3)
    search_pool = threading.BoundedSemaphore(2)
    cache = data / "art"
    cache.mkdir(exist_ok=True)

    @app.before_request
    def scope():
        peer = ipaddress.ip_address(request.remote_addr or "127.0.0.1")
        if (
            not (peer.is_private or peer.is_loopback)
            or request.host.split(":")[0].lower() not in allowed
        ):
            abort(403)
        if request.method == "POST":
            origin = request.headers.get("Origin")
            if origin and origin != request.host_url.rstrip("/"):
                abort(403)
            if not request.is_json or not isinstance(
                request.get_json(silent=True), dict
            ):
                raise Problem("请求格式不正确")
        if request.path != "/api/capabilities" and request.path.startswith(("/api/", "/media/", "/art/")):
            room.require_storage()

    @app.after_request
    def cache_control(resp):
        if not request.path.startswith(("/media/", "/art/", "/static/")):
            resp.headers["Cache-Control"] = "no-store"
        resp.headers["X-Content-Type-Options"] = "nosniff"
        resp.headers["X-Frame-Options"] = "DENY"
        resp.headers["Referrer-Policy"] = "no-referrer"
        resp.headers["Content-Security-Policy"] = (
            "default-src 'self'; media-src 'self' blob:; img-src 'self' data:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'"
        )
        if jobs.instant and request.endpoint == "display":
            resp.headers["Content-Security-Policy"] += "; frame-src https://player.bilibili.com"
        return resp

    @app.errorhandler(Problem)
    def error(e):
        return jsonify(error=e.message), e.status

    @app.errorhandler(StorageOffline)
    def storage_offline(e):
        return jsonify(code="storage_offline", error="请接回原来的曲库硬盘"), 503, {"Cache-Control": "no-store"}

    @app.get("/")
    def phone():
        return app.send_static_file("index.html")

    @app.get("/tv")
    @app.get("/tv/")
    def display():
        return app.send_static_file("tv.html")

    @app.get("/qr.png")
    def qr():
        return send_file(png_qr(base + "/"), mimetype="image/png")

    info = json.loads((PROJECT / "protocol/capabilities.json").read_text(encoding="utf-8"))
    info.update(engine="python", version=json.loads((PROJECT / "package.json").read_text())["version"])

    @app.get("/api/capabilities")
    def capabilities():
        return jsonify(info)

    @app.get("/api/state")
    def state():
        return jsonify(room.snapshot())

    def staged():
        with room.lock:
            attempts = [dict(j) for j in room.s["jobs"] if j.get("failed")]
        result = []
        for record, _ in inbox.entries(room.media):
            if os.getenv("ECHO_CORE") == "1" and record["kind"] != "伴奏":
                continue
            missing = jobs.replacement(record, attempts)
            if missing:
                record["replaces"] = missing["id"]
            result.append(record)
        return result

    @app.get("/api/inbox")
    def incoming():
        return jsonify(items=staged())

    @app.get("/api/wishes")
    def wishes():
        from repairs import flagged

        with room.lock:
            requested = list(room.s["wishes"])
            songs = room.songs() if requested else []
            excluded = set(flagged(room.s["reports"]))
        return jsonify(
            items=inbox.options(
                requested, songs, staged() if requested else [], excluded
            )
        )

    @app.get("/api/reports")
    def reports():
        return jsonify(room.journal())

    def featured(songs):
        if not jobs.instant:
            return []
        from repairs import flagged

        with room.lock:
            excluded = flagged(room.s["reports"])
        rows = jobs.instant.featured(catalog)
        usable = [song for song in songs if song["id"] not in excluded]
        rows = prepared.match("", usable, rows)[1]
        return [dict(t, instant=True) for t in rows if t["ready"] or jobs.instant.reviewed(t, excluded)]

    @app.get("/api/library")
    def library():
        stats = catalog.stats()
        with room.lock:
            songs = room.songs()
            version = room.version
        if jobs.library:
            jobs.library.ordered(songs)
        if jobs.screen_review:
            jobs.screen_review.annotate(songs)
        ready = {t["id"] for t in songs}
        for item in songs:
            if item["id"] in open_songs.MANIFEST:
                item.update(source="open", license="CC BY 4.0", lang="英语")
        return jsonify(
            items=songs,
            importFolder="EchoKTV" if media == Path.home() / "Music/EchoKTV" else "custom",
            instantPicks=featured(songs),
            practice=practice.TRACK if os.getenv("ECHO_CORE") == "1" and not songs else None,
            version=version,
            base=base,
            stats=stats,
            source=jobs.phone_status(),
            openSongs=[
                open_songs.track(vid) for vid in open_songs.MANIFEST if vid not in ready
            ],
        )

    @app.post("/api/rescan")
    def rescan():
        room.scan()
        return library()

    @app.post("/api/cue")
    def cue():
        from repairs import capture

        with room.lock:
            return jsonify(
                pos=round(capture(room, {**request.json, "mode": "anchor"}), 3)
            )

    @app.post("/api/command")
    def control():
        action = field(request.json, "action", 20)
        if jobs.library and action == "add" and isinstance(request.json.get("id"), str):
            # The search page sends a recording id directly. A second phone may
            # already see the new original while the first still sings online.
            with room.lock:
                track = room.library.get(request.json["id"])
                if track and jobs.library.playing_online(track):
                    return jsonify(room.snapshot())
        result = room.command(action, request.json)
        if jobs.library and action in ("add", "replaceFailure"):
            with room.lock:
                track = room.library.get(request.json.get("id"))
            if track and track["id"] not in result["flagged"]:
                jobs.library.note(track)
        return jsonify(result)

    keeper = (
        ActiveDisplay() if worker and Path("/usr/bin/caffeinate").is_file() else None
    )
    if keeper is not None:
        atexit.register(keeper.stop)

    @app.post("/api/screen")
    def screen():
        result = room.heartbeat(request.json)
        if keeper is not None:
            keeper.reconcile(result)
        return jsonify(result)

    @app.get("/api/search")
    def search():
        q = field(request.args, "q")
        if not q:
            return jsonify(items=[], local=[])
        songs = room.songs()
        if jobs.library:
            jobs.library.ordered(songs)
        local, items = prepared.match(q, songs, catalog.search(q, limit=75))
        if jobs.instant:
            with room.lock:
                for item in items:
                    if jobs._reviewed(item):
                        item["instant"] = True
        incoming = staged()
        by_id = {item["id"]: item for item in incoming}
        matches = prepared.match(q, incoming, [])[0] if incoming else []
        return jsonify(
            items=items, local=local, incoming=[by_id[vid] for vid in matches[:30]]
        )

    def home_versions(song, excluded):
        # Text search is deliberately broad. A one-tap choice must satisfy the
        # same artist, language and edition check as a specific catalog row.
        choices = dict(ready=[], incoming=[], openSongs=[])
        if not song["artist"]:
            return choices
        songs = [s for s in room.songs() if s["id"] not in excluded]
        ready = prepared.match("", songs, [song])[1][0]["ready"]
        if ready:
            choices["ready"] = ready
            return choices
        files = [
            s for s in staged() if s["id"] not in excluded and inbox.same_song(s, song)
        ]
        if files:
            matches = prepared.match("", files, [song])[1][0]["ready"]
            choices["incoming"] = [s for s in files if s["id"] in matches]
        if not choices["incoming"] and song["lang"] in ("", "英语"):
            for vid in open_songs.MANIFEST:
                track = open_songs.track(vid)
                if vid not in excluded and inbox.same_song(track, song):
                    choices["openSongs"].append(track)
        return choices

    @app.post("/api/sing")
    def sing():
        from catalog import recording_language
        from repairs import flagged

        song = dict(artist=field(request.json, "artist", 100),
                    title=field(request.json, "title", 128),
                    lang=field(request.json, "lang", 24))
        if not song["artist"] or not song["title"]:
            raise Problem("请从曲库中点歌", 409)
        with room.lock:
            excluded = set(flagged(room.s["reports"]))
        song["lang"] = recording_language(**song)
        return jsonify(jobs.sing(song, home_versions(song, excluded)))

    @app.post("/api/versions")
    def versions():
        from catalog import SearchPaused
        from repairs import flagged

        smart = request.json.get("smart") is True
        expand = request.json.get("expand") is True
        primary = jobs.availability()
        if not smart and not primary["enabled"]:
            raise Problem("当前仅使用本地和授权曲库", 409)
        artist = field(request.json, "artist")
        title = field(request.json, "title")
        lang = field(request.json, "lang", 24)
        if not title:
            raise Problem("请输入歌名")
        song = dict(artist=artist, title=title, lang=lang)
        with room.lock:
            if primary["blocked"] and not smart:
                # An older phone can still display the previously chosen
                # recording. Do not contact a paused index on its behalf.
                seen = {}
                for key, (vid, entry) in jobs.choices.items():
                    if not BVID.fullmatch(vid) and all(
                        entry[k] == x for k, x in song.items()
                    ):
                        seen[vid] = dict(
                            entry,
                            id=vid,
                            choice=key,
                            channel=artist,
                            confidence="review",
                            reason=primary["reason"],
                        )
                return jsonify(items=list(seen.values()), source=primary)
            excluded = set(flagged(room.s["reports"]))
            excluded.update(
                j["id"]
                for j in room.s["jobs"]
                if j.get("failed") and j["id"] not in room.library
            )
        local = home_versions(song, excluded) if smart else {}
        if not expand and any(local.values()):
            return jsonify(**local, items=[], source=jobs.phone_status())
        if not search_pool.acquire(blocking=False):
            raise Problem("正在为家人查找歌曲，请稍后再试", 429)
        try:
            choices = []
            unavailable = False
            for secondary in (False, True):
                if secondary and (
                    not smart
                    or (not expand and any(v["confidence"] == "high" for v in choices))
                ):
                    break
                availability = jobs.availability(secondary)
                if not availability["enabled"]:
                    continue
                if availability["blocked"]:
                    unavailable = True
                    continue
                try:
                    if secondary:
                        # This provider is absent from the local distribution.
                        from catalog import bilibili

                        found = bilibili(artist, title, lang)
                    else:
                        found = suggest(artist, title, lang)
                except SearchPaused:
                    jobs.pause_source(secondary)
                    unavailable = True
                    continue
                except (OSError, ValueError, RuntimeError, http.client.HTTPException):
                    unavailable = True
                    continue
                if smart:
                    # Filter before deciding whether a second index is needed.
                    # A confident online label must not overrule a different
                    # known language or a report from the household.
                    with room.lock:
                        found = [
                            v
                            for v in found
                            if v["id"] not in excluded
                            and (
                                v["id"] not in room.library
                                or v["id"] in local["ready"]
                                or not artist
                            )
                        ]
                choices.extend(found)
            if not smart and unavailable and not choices:
                raise Problem("暂时无法连接歌源，请检查网络或先点本地歌曲", 502)
            choices = jobs.register(choices, title, artist, lang)
            return jsonify(
                **local,
                items=choices,
                source=jobs.phone_status(),
                unavailable=unavailable,
            )
        finally:
            search_pool.release()

    @app.post("/api/prepare")
    def prepare():
        vid = field(request.json, "id", 12)
        discard = request.json.get("discard") is True
        result = jobs.enqueue(
            vid, discard, field(request.json, "choice", 40),
            field(request.json, "source", 20), field(request.json, "replaces", 12),
        )
        if jobs.library and not discard:
            with room.lock:
                track = jobs.find(vid) or room.library.get(vid)
            if track:
                jobs.library.note(track)
        return jsonify(result)

    def require(vid):
        with room.lock:
            if vid not in room.library:
                abort(404)
            return room.library[vid]

    @app.get("/api/lyrics/<vid>")
    def lyrics(vid):
        song = require(vid)
        from repairs import timeline_for, edited

        result = timeline_for(media / vid, song)
        with room.lock:
            record = room.s["edits"].get(vid)
        response = edited(result, record)
        if audit and (state := audit.view(song)):
            response["audit"] = state
        return jsonify(response)

    @app.post("/api/audit")
    def audit_start():
        if not audit:
            raise Problem("当前版本未启用本机人声分析", 409)
        return jsonify(audit.start(request.json))

    @app.get("/api/audit/<vid>")
    def audit_read(vid):
        song = require(vid)
        return jsonify(audit.view(song) if audit else None)

    @app.get("/media/<vid>/<variant>")
    def video(vid, variant):
        require(vid)
        if variant not in ("original", "instrumental"):
            abort(404)
        p = media / vid / (variant + ".mp4")
        if not p.exists():
            abort(404)
        return send_file(p, mimetype="video/mp4", conditional=True, max_age=3600)

    @app.get("/art/<vid>.jpg")
    def art(vid):
        song = require(vid)
        dest = cache / (vid + "-cover2.jpg")
        if song["embedded"]:
            return app.send_static_file("record.svg")
        if not dest.exists():
            with cover_pool:
                if not dest.exists():
                    # Sample well inside the recording, away from the opening slate and subtitles.
                    from room import COVERS

                    seek = COVERS.get(vid, min(55, song["duration"] * 0.34))
                    tmp = cache / (vid + secrets.token_hex(4) + ".jpg")
                    try:
                        subprocess.run(
                            [
                                "ffmpeg",
                                "-nostdin",
                                "-loglevel",
                                "error",
                                "-ss",
                                str(seek),
                                "-i",
                                str(media / vid / "original.mp4"),
                                "-frames:v",
                                "1",
                                "-vf",
                                "scale=720:480:force_original_aspect_ratio=increase,crop=720:480",
                                "-q:v",
                                "3",
                                str(tmp),
                            ],
                            check=True,
                            timeout=15,
                        )
                        os.replace(tmp, dest)
                    except (OSError, subprocess.SubprocessError):
                        tmp.unlink(missing_ok=True)
                        return app.send_static_file("record.svg")
        return send_file(dest, max_age=86400)

    return app


def main():
    from waitress import serve

    # Invoking an extracted tree directly must stay out of the full host's state.
    standalone = not (BASE / "media_worker.py").is_file()
    direct = standalone and os.getenv("ECHO_CORE") != "1"
    if standalone:
        os.environ.update(ECHO_CORE="1", ECHO_YOUTUBE="0", ECHO_BILIBILI="0")
    data = Path.home() / ".local/share/echo-ktv" if standalone else DATA
    media = Path.home() / "Music/EchoKTV" if standalone else MEDIA
    p = argparse.ArgumentParser()
    p.add_argument("--local", action="store_true", default=direct)
    p.add_argument("--port", type=int, default=8789 if standalone else 8787)
    p.add_argument(
        "--media", type=Path, default=Path(os.environ.get("ECHO_MEDIA", str(media)))
    )
    p.add_argument("--data", type=Path, default=Path(os.environ.get("ECHO_DATA", str(data))) if standalone else data)
    p.add_argument("--no-worker", action="store_true")
    opts = p.parse_args()
    os.umask(0o077)
    host = "127.0.0.1" if opts.local else host_ip()
    addr = [f"127.0.0.1:{opts.port}"]
    if host != "127.0.0.1" and ipaddress.ip_address(host).is_private:
        addr.append(f"{host}:{opts.port}")
    try:
        app = build(opts.data, opts.media, host, opts.port, not opts.no_worker, claim_writer=True)
        if app.config["ROOM"].storage:
            app.config["ROOM"].require_storage()
            (opts.media / "待导入").mkdir(exist_ok=True)
    except (StorageOffline, BlockingIOError) as exc:
        raise SystemExit(str(exc)) from None
    print(
        f"Echo  http://{host}:{opts.port}/    TV  http://{host}:{opts.port}/tv",
        flush=True,
    )
    serve(
        app,
        listen=" ".join(addr),
        threads=12,
        channel_timeout=40,
        outbuf_high_watermark=512 * 1024,
        max_request_body_size=12000,
        clear_untrusted_proxy_headers=True,
    )


if __name__ == "__main__":
    main()
