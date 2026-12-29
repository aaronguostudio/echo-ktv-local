"""A removable library must never silently become another room or an empty one."""

import json
import os
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from home import build

SONG, NEXT = "0000000000a", "0000000000b"


def tracks(root, payload):
    for vid in (SONG, NEXT):
        folder = root / vid
        folder.mkdir(parents=True)
        (folder / "metadata.json").write_text(
            json.dumps({"id": vid, "title": vid, "artist": "Test", "duration": 60})
        )
        for name in ("instrumental", "original"):
            (folder / (name + ".mp4")).write_bytes(payload)


class RemovableLibrary(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        env = patch.dict(
            os.environ, ECHO_CORE="1", ECHO_YOUTUBE="0", ECHO_BILIBILI="0", ECHO_LIBRARY="0"
        )
        env.start()
        self.addCleanup(env.stop)
        self.root = Path(tmp.name)
        self.data, self.media = self.root / "state", self.root / "songs"
        self.parked = self.root / "removed"
        tracks(self.media, b"right")
        self.client = self.open()
        first = self.command("add", id=SONG)
        self.key = first["current"]["key"]
        self.command("add", id=NEXT)
        self.command("favorite", id=NEXT, value=True)
        self.before = self.command("seek", key=self.key, value=17)
        self.saved = (self.data / "room.json").read_bytes()

    def open(self, data=None, media=None):
        return build(
            data or self.data, media or self.media, "127.0.0.1", 18910, worker=False
        ).test_client()

    def command(self, action, **body):
        response = self.client.post("/api/command", json=dict(action=action, **body))
        self.assertEqual(response.status_code, 200)
        return response.get_json()

    def check_room(self, client):
        restored = client.get("/api/state").get_json()
        for field in ("current", "queue", "history", "favorites", "paused", "pos"):
            self.assertEqual(restored[field], self.before[field], field)
        response = client.get(f"/media/{SONG}/instrumental", headers={"Range": "bytes=0-4"})
        with response:
            self.assertEqual((response.status_code, response.data), (206, b"right"))

    def test_missing_library_on_restart_is_not_recreated(self):
        self.media.rename(self.parked)
        with self.assertRaisesRegex(OSError, "ECHO_MEDIA"):
            self.open()
        self.assertFalse(self.media.exists())
        self.assertEqual((self.data / "room.json").read_bytes(), self.saved)
        self.parked.rename(self.media)
        self.check_room(self.open())

    def test_missing_state_cannot_reset_the_room(self):
        self.data.rename(self.parked)
        with self.assertRaisesRegex(OSError, "ECHO_DATA"):
            self.open()
        self.assertFalse(self.data.exists())
        self.parked.rename(self.data)
        self.check_room(self.open())

    def test_relocated_pair_and_foreign_pair_with_identical_song_ids(self):
        self.media.rename(self.parked)
        other_state = self.root / "other"
        tracks(self.media, b"wrong")
        neighbor = self.open(other_state)
        with self.assertRaisesRegex(OSError, "ECHO_MEDIA"):
            self.open()
        self.assertEqual(neighbor.get("/api/state").status_code, 200)
        self.data.rename(self.root / "moved")
        self.check_room(self.open(self.root / "moved", self.parked))

    def test_unplugged_end_report_cannot_skip_when_the_drive_returns(self):
        reply = self.client.post("/api/screen", json={"screen": "tv", "claim": True}).get_json()
        late = {"screen": "tv", "seq": reply["seq"], "key": self.key, "pos": 60, "ended": True}
        self.media.rename(self.parked)
        self.assertEqual(self.client.get("/api/state").status_code, 503)
        self.parked.rename(self.media)
        self.client.post("/api/screen", json=late)
        self.check_room(self.client)

    def test_wrong_disk_during_playback_blocks_reads_and_writes(self):
        self.media.rename(self.parked)
        tracks(self.media, b"wrong")
        for url, payload in (
            ("/api/state", None),
            (f"/media/{SONG}/instrumental", None),
            (f"/api/lyrics/{SONG}", None),
            ("/api/rescan", {}),
            ("/api/command", {"action": "skip", "key": self.key}),
            ("/api/screen", {"screen": "tv", "claim": True}),
            ("/api/prepare", {"id": SONG}),
        ):
            with self.subTest(url=url):
                response = (
                    self.client.get(url) if payload is None else self.client.post(url, json=payload)
                )
                with response:
                    self.assertEqual(response.status_code, 503)
                    self.assertEqual(response.get_json()["code"], "storage_offline")
                    self.assertNotIn(str(self.root), response.get_data(as_text=True))
        for url in ("/", "/tv"):
            with self.client.get(url) as page:
                self.assertEqual(page.status_code, 200)
        self.assertEqual((self.data / "room.json").read_bytes(), self.saved)
        self.assertEqual(sorted(p.name for p in self.media.iterdir()), [SONG, NEXT])
        self.media.rename(self.root / "wrong")
        self.parked.rename(self.media)
        self.check_room(self.client)

    def test_old_room_with_absent_disk_must_not_initialize_on_upgrade(self):
        previous = self.root / "old-room"
        previous.mkdir()
        (previous / "room.json").write_bytes(self.saved)
        with self.assertRaisesRegex(OSError, "ECHO_MEDIA"):
            self.open(previous, self.root / "old-songs")
        self.assertEqual([p.name for p in previous.iterdir()], ["room.json"])

    def test_waiting_import_survives_disconnect_without_becoming_failed(self):
        import practice

        app = self.open().application
        jobs = app.config["JOBS"]
        client = app.test_client()
        vid = practice.TRACK["id"]
        response = client.post("/api/prepare", json={"id": vid, "source": "practice"})
        self.assertEqual(response.status_code, 200)
        queued = (self.data / "room.json").read_bytes()
        self.media.rename(self.parked)
        with self.assertRaisesRegex(OSError, "ECHO_MEDIA"):
            jobs.work_one(vid)
        self.assertEqual((self.data / "room.json").read_bytes(), queued)
        self.assertFalse(self.media.exists())
        self.parked.rename(self.media)
        jobs.work_one(vid)
        restored = client.get("/api/state").get_json()
        self.assertEqual(restored["jobs"], [])
        self.assertEqual([song["title"] for song in restored["queue"]], [NEXT, "灯火亮起来"])

    def test_missing_drive_cannot_be_created_by_the_import_command(self):
        import local_import

        self.media.rename(self.parked)
        with patch.dict(os.environ, ECHO_DATA=str(self.data), ECHO_MEDIA=str(self.media)):
            self.assertNotEqual(local_import.main([]), 0)
        self.assertFalse(self.media.exists())

    def test_upgrade_needs_evidence_of_the_existing_local_queue(self):
        # A pre-marker room must not be paired permanently with an empty mount.
        legacy = self.root / "older"
        legacy.mkdir()
        (legacy / "room.json").write_bytes(self.saved)
        empty = self.root / "shadow"
        empty.mkdir()
        with self.assertRaisesRegex(OSError, "ECHO_MEDIA"):
            self.open(legacy, empty)
        self.assertEqual(list(empty.iterdir()), [])
        original = self.root / "original"
        tracks(original, b"right")
        self.check_room(self.open(legacy, original))

    def test_malformed_or_linked_marker_is_not_an_invitation_to_initialize(self):
        marker = self.media / ".echo-library-id"
        before = marker.read_bytes()
        for bad in (b"", before + b"0"):
            with self.subTest(bad_size=len(bad)):
                marker.write_bytes(bad)
                with self.assertRaises(OSError):
                    self.open()
                self.assertEqual(marker.read_bytes(), bad)
        marker.unlink()
        marker.symlink_to(self.data / ".echo-room-id")
        with self.assertRaises(OSError):
            self.open()
        self.assertTrue(marker.is_symlink())
        self.assertEqual((self.data / ".echo-room-id").read_bytes(), before)
