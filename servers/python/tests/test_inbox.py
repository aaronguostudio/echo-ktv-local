"""Only the Mac owner's dedicated import folder may supply a phone request."""

import unittest
import tempfile
import subprocess
import os
from pathlib import Path
from unittest.mock import patch
from home import build


class Inbox(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.root = Path(t.name)
        self.inbox = self.root / "media" / "待导入"
        self.inbox.mkdir(parents=True)
        self.file = self.inbox / "Artist - New tune [伴奏].wav"
        self.file.write_bytes(b"fixture")
        self.app = build(self.root, self.root / "media", "127.0.0.1", 18817, False)
        self.c = self.app.test_client()

    def items(self):
        r = self.c.get("/api/inbox")
        self.assertEqual(r.status_code, 200)
        return r.get_json()["items"]

    def request(self, vid, code=200):
        r = self.c.post(
            "/api/prepare",
            json={"source": "inbox", "id": vid, "filename": "../outside.mp4", "artist": "forged"},
        )
        self.assertEqual(r.status_code, code, r.data)
        return r.get_json()

    def test_only_owner_staged_regular_files(self):
        secret = self.root / "unlisted.mp4"
        secret.write_bytes(b"not a song")
        (self.inbox / "Another - Linked.mp4").symlink_to(secret)
        (self.inbox / "Other - Directory.mp4").mkdir()
        (self.inbox / "Unlabelled.mp4").write_bytes(b"bad")
        (self.inbox / "not a song.txt").write_bytes(b"ignored")
        (self.inbox / ".hidden - demo.mp4").write_bytes(b"ignored")
        rows = self.items()
        self.assertEqual(len(rows), 1)
        self.assertEqual(
            [rows[0][k] for k in ("artist", "title", "kind")], ["Artist", "New tune", "伴奏"]
        )
        self.assertNotIn(str(self.root), str(rows))
        self.request("..", 409)
        self.request("0000000000a", 409)
        self.inbox.rename(self.inbox.with_name("other"))
        self.inbox.symlink_to(self.root / "media" / "other")
        self.assertFalse(self.items())
        self.request(rows[0]["id"], 409)

    def test_same_name_replacement_does_not_run_and_duplicate_joins_once(self):
        vid = self.items()[0]["id"]
        for _ in range(2):
            self.assertEqual(len(self.request(vid)["jobs"]), 1)
        self.file.write_bytes(b"new recording with a different size")
        self.app.config["JOBS"].work_one(vid)
        state = self.c.get("/api/state").get_json()
        self.assertIsNone(state["current"])
        self.assertTrue(state["jobs"][0]["failed"])
        self.assertNotEqual(vid, self.items()[0]["id"])

    def test_device_import_real_media_offline_and_cached(self):
        self.file.unlink()
        subprocess.run(
            [
                "ffmpeg",
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=350:duration=9",
                str(self.file),
            ],
            check=True,
        )
        self.file.with_suffix(".lrc").write_text("[00:01.20]First\n[00:04.00]Second\n")
        with patch.dict(os.environ, ECHO_YOUTUBE="0"):
            vid = self.items()[0]["id"]
            first = None
            for i in range(2):
                self.request(vid)
                self.app.config["JOBS"].work_one(vid)
                state = self.c.get("/api/state").get_json()
                self.assertFalse(state["jobs"])
                self.assertFalse(state["queue"])
                song = state["current"]
                self.assertEqual(song["title"], "New tune")
                self.assertEqual(song["artist"], "Artist")
                self.assertTrue(song["lyrics"])
                self.assertNotEqual(vid, song["id"])
                if i:
                    self.assertEqual(song["key"], first)
                first = song["key"]
        self.assertTrue(self.file.is_file())
        self.assertEqual(
            self.c.get("/api/lyrics/" + song["id"]).get_json()["lines"][0]["start"], 1.2
        )

        def command(**data):
            reply = self.c.post("/api/command", json=data)
            self.assertEqual(reply.status_code, 200, reply.data)
            return reply.get_json()

        command(action="skip", key=song["key"])
        command(action="report", id=song["id"], category="wrong")
        self.request(vid)
        self.app.config["JOBS"].work_one(vid)
        state = self.c.get("/api/state").get_json()
        self.assertIsNone(state["current"])
        self.assertEqual(state["jobs"][0]["code"], "reported")
        self.assertFalse(state["jobs"][0]["retryable"])
        self.assertEqual(state["jobs"][0]["readyId"], song["id"])
        self.assertTrue(self.file.is_file())

    def test_scan_cannot_erase_concurrent_import(self):
        import json
        import room
        import threading

        ident = "1111111111a"

        def publish(item, title):
            directory = self.root / "media" / item
            directory.mkdir()
            for name in ["original", "instrumental"]:
                (directory / (name + ".mp4")).write_bytes(b"clip")
            (directory / "metadata.json").write_text(
                json.dumps(dict(id=item, artist="Singer", title=title, duration=10))
            )

        publish(ident, "Existing")
        service = self.app.config["ROOM"]
        service.scan()
        started = threading.Event()
        ready = threading.Event()
        read = room.metadata

        def staggered(folder, vid):
            result = read(folder, vid)
            if vid == ident and threading.current_thread().name == "scan-test":
                started.set()
                if not ready.wait(5):
                    raise TimeoutError("room lock held during scan")
            return result

        new = "1111111111b"
        with patch("room.metadata", side_effect=staggered):
            th = threading.Thread(name="scan-test", target=service.scan)
            th.start()
            try:
                self.assertTrue(started.wait(3))
                publish(new, "New")
                with service.lock:
                    service.library[new] = read(service.media, new)
                    service.version += 1
                service.command("add", dict(id=new))
            finally:
                ready.set()
                th.join(5)
        self.assertEqual(service.snapshot()["current"]["title"], "New")
        self.assertEqual(set(service.library), {new, ident})
