"""A failed remote search should only disappear once the exact chosen replacement plays."""

from pathlib import Path
from tempfile import TemporaryDirectory
import os, unittest, subprocess
from unittest.mock import patch
from home import build


class Recovery(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.files = self.root / "media" / "待导入"
        self.files.mkdir(parents=True)
        self.file = self.files / "Folk - Rainbow [伴奏].wav"
        self.file.write_bytes(b"old")
        (self.files / "Different - Rainbow [伴奏].wav").write_bytes(b"other")
        (self.files / "Folk - Vocal.wav").write_bytes(b"vocal")
        app = build(self.root, self.root / "media", "127.0.0.1", 18885, False)
        self.client = app.test_client()
        self.jobs = app.config["JOBS"]
        self.room = app.config["ROOM"]
        self.target = "remotetestA"
        self.other = "remotetestB"
        self.room.s["jobs"] = [
            dict(
                id=v,
                artist=artist,
                title="Rainbow",
                failed=True,
                stage="登录验证",
                retryable=False,
            )
            for v, artist in [(self.target, "Folk"), (self.other, "Other")]
        ]

    def query(self, text):
        return (
            self.client.get("/api/search", query_string={"q": text})
            .get_json()
            .get("incoming", [])
        )

    def entry(self):
        return next(
            t
            for t in self.client.get("/api/inbox").get_json()["items"]
            if t["artist"] == "Folk" and t["title"] == "Rainbow"
        )

    def start(self, vid, target):
        return self.client.post(
            "/api/prepare", json=dict(id=vid, source="inbox", replaces=target)
        )

    def record(self):
        self.file.unlink()
        subprocess.run(
            [
                "ffmpeg",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=367:d=8",
                str(self.file),
            ],
            check=True,
        )
        self.file.with_suffix(".lrc").write_text("[00:00.9]A\n[00:04.0]B\n")

    def test_catalog_can_see_owner_staged_songs_and_match_only_same_artist(self):
        with patch.dict(os.environ, ECHO_YOUTUBE="0"):
            rows = self.query("RAINBOW")
            self.assertEqual(len(rows), 2)
            self.assertEqual(
                [(t["artist"], t.get("replaces")) for t in rows],
                [("Different", None), ("Folk", self.target)],
            )
            self.assertNotIn(str(self.root), str(rows))
            self.assertEqual(self.query("Other Rainbow"), [])
            self.assertEqual(self.query("folk rainbow"), [self.entry()])
            self.assertEqual(len(self.query("vocal")), 1)
        with patch.dict(os.environ, ECHO_CORE="1"):
            self.assertEqual(self.query("vocal"), [])
            self.assertEqual(len(self.query("rainbow")), 2)
        self.room.s["jobs"].append(
            dict(id="remotetestC", artist="Folk", title="Rainbow", failed=True)
        )
        self.assertNotIn("replaces", self.entry())

    def test_replacement_is_explicit_and_only_commits_when_successful(self):
        self.record()
        item = self.entry()["id"]
        self.assertEqual(self.start(item, self.other).status_code, 409)
        for _ in range(2):
            self.assertEqual(self.start(item, self.target).status_code, 200)
        self.assertEqual(len(self.room.s["jobs"]), 3)
        self.jobs.work_one(item)
        now = self.room.snapshot()
        self.assertEqual([j["id"] for j in now["jobs"]], [self.other])
        self.assertEqual(now["current"]["artist"], "Folk")
        self.assertTrue(now["current"]["lyrics"])
        self.assertEqual(now["queue"], [])
        self.assertTrue(self.file.is_file())

    def test_untargeted_failed_or_stale_import_never_removes_a_new_failure(self):
        item = self.entry()["id"]
        self.assertEqual(self.start(item, self.target).status_code, 200)
        self.file.write_bytes(b"replaced")
        self.jobs.work_one(item)
        self.assertEqual([t["failed"] for t in self.room.s["jobs"]], [True, True, True])
        self.record()
        other = self.entry()["id"]
        self.assertEqual(self.start(other, self.target).status_code, 200)
        first = self.room.s["jobs"].pop(0)
        self.room.s["jobs"].append(
            dict(
                id=first["id"],
                artist="Folk",
                title="Rainbow",
                stage="第二次失败",
                failed=True,
            )
        )
        self.jobs.work_one(other)
        self.assertIsNotNone(
            self.jobs.find(self.target),
            "completion must not erase the replacement failure",
        )
        self.assertEqual(self.jobs.find(self.target)["stage"], "第二次失败")
        self.assertIsNone(self.jobs.find(other))

    def test_late_sidecar_retires_only_the_same_source_failed_attempt(self):
        self.record()
        caption = self.file.with_suffix(".lrc")
        caption.unlink()
        first = self.entry()["id"]
        self.assertEqual(self.start(first, self.target).status_code, 200)
        caption.write_text("[00:00.9]A\n[00:04.0]B\n")
        self.jobs.work_one(first)
        old = self.jobs.find(first)
        self.assertTrue(old["failed"])
        old_id = "otherRetry1"
        self.room.s["jobs"].append(
            dict(old, id=old_id, recording="different", failure="old")
        )
        new = self.entry()["id"]
        self.assertNotEqual(first, new)
        self.assertEqual(self.start(new, self.target).status_code, 200)
        self.assertIsNotNone(self.jobs.find(first))
        self.jobs.work_one(new)
        self.assertEqual(
            [j["id"] for j in self.room.snapshot()["jobs"]], [self.other, old_id]
        )
        self.assertTrue(self.room.snapshot()["current"]["lyrics"])

    def test_same_filename_replaced_audio_and_later_failure_stay_visible(self):
        self.record()
        side = self.file.with_suffix(".lrc")
        side.write_text("invalid")
        one = self.entry()["id"]
        self.start(one, self.target)
        self.jobs.work_one(one)
        self.assertTrue(self.jobs.find(one)["failed"])
        self.record()
        side.write_text("invalid")
        two = self.entry()["id"]
        self.start(two, self.target)
        self.jobs.work_one(two)
        self.assertTrue(self.jobs.find(two)["failed"])
        side.write_text("[00:01]A\n[00:07]B")
        final = self.entry()["id"]
        self.start(final, self.target)
        self.jobs.find(two).update(failure="a new attempt")
        self.jobs.work_one(final)
        self.assertEqual(
            [j["id"] for j in self.room.snapshot()["jobs"]], [self.other, one, two]
        )
        self.assertTrue(self.room.snapshot()["current"]["lyrics"])

    def test_same_recording_with_conflicting_name_cannot_replace_failure(self):
        from local_import import import_file

        self.record()
        older = self.files / "Other - Rainbow [伴奏].wav"
        older.write_bytes(self.file.read_bytes())
        import_file(older, self.root / "media")
        self.room.scan()
        wanted = self.entry()["id"]
        self.start(wanted, self.target)
        self.jobs.work_one(wanted)
        self.assertIsNone(self.room.snapshot()["current"])
        self.assertTrue(self.jobs.find(wanted)["failed"])
        self.assertTrue(self.jobs.find(self.target)["failed"])

    def test_first_caption_refreshes_the_playing_recording_without_restart(self):
        self.record()
        side = self.file.with_suffix(".lrc")
        side.unlink()
        wanted = self.entry()["id"]
        self.start(wanted, self.target)
        self.jobs.work_one(wanted)
        first = self.room.snapshot()
        self.assertFalse(first["current"]["lyrics"])
        key = first["current"]["key"]
        self.room.command("pause", dict(key=key, value=True))
        self.room.command("seek", dict(key=key, value=3.4))
        before = self.room.snapshot()
        side.write_text("[00:01]A\n[00:05.20]B\n")
        second = self.entry()["id"]
        self.start(second, "")
        self.jobs.work_one(second)
        now = self.room.snapshot()
        self.assertTrue(now["current"]["lyrics"])
        self.assertGreater(now["timing"], before["timing"])
        self.assertEqual(now["current"]["key"], key)
        for f in ("pos", "seq", "queue", "paused", "jobs"):
            self.assertEqual(before[f], now[f])
        self.start(second, "")
        self.jobs.work_one(second)
        self.assertEqual(self.room.snapshot()["timing"], now["timing"])
