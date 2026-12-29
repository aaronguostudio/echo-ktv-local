"""Cold-start contract. Prove real decoding, timestamp coverage and room isolation."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np

from home import build


class FirstSong(unittest.TestCase):
    def setUp(self):
        self.base = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.media = self.base / "songs"
        self.enterContext(patch.dict(os.environ, ECHO_CORE="1", ECHO_BILIBILI="0", ECHO_YOUTUBE="0"))
        self.enterContext(patch("open_songs._fetch", side_effect=AssertionError("unexpected provider")))
        self.restart()

    def restart(self):
        self.app = build(self.base / "data", self.media, "127.0.0.1", 18780, worker=False)
        self.client = self.app.test_client()

    def library(self):
        return self.client.get("/api/library").get_json()

    def fixture(self):
        track = self.library().get("practice")
        self.assertTrue(track, "a fresh local install needs a song even if the internet is down")
        return track

    def test_empty_room_to_decoded_local_playback_after_restart(self):
        # Fault: disconnected onboarding only shows an external catalog, or queues a silent file.
        song = self.fixture()
        body = dict(id=song["id"], source=song["source"])
        before = self.library()["openSongs"]
        self.assertTrue(before)
        for _ in range(2):
            state = self.client.post("/api/prepare", json=body).get_json()
            self.assertEqual([j["id"] for j in state["jobs"]], [song["id"]])
        self.restart()
        self.app.config["JOBS"].work_one(song["id"])
        state = self.client.get("/api/state").get_json()
        self.assertIsNotNone(state["current"], state["jobs"])
        now = state["current"]
        self.assertTrue(now.get("practice"), "practice should have its own display art")
        self.assertEqual((now["title"], now["kind"]), ("灯火亮起来", "伴奏"))
        self.assertFalse(state["queue"] or state["jobs"])
        self.assertFalse(self.library().get("practice"), "existing rooms keep the regular library")
        self.assertEqual(self.library()["openSongs"], before)
        folder = self.media / now["id"]
        self.assertFalse(
            (folder / "vocals.m4a").exists(), "a backing must never claim a separated vocal"
        )
        samples = np.frombuffer(
            subprocess.check_output(
                [
                    "ffmpeg",
                    "-v",
                    "error",
                    "-xerror",
                    "-i",
                    folder / "instrumental.mp4",
                    "-ar",
                    "8000",
                    "-ac",
                    "1",
                    "-f",
                    "f32le",
                    "-",
                ]
            ),
            dtype="<f4",
        )
        self.assertAlmostEqual(len(samples) / 8000, 36, delta=0.2)
        for second in [2, 16, 32]:
            bar = samples[8000 * second : 8000 * (second + 1)]
            self.assertGreater(np.std(bar), 0.01, f"silent bar at {second}")
            self.assertLess(np.abs(bar).max(), 1, "clipped audio")
        result = self.client.get("/api/lyrics/" + now["id"]).get_json()
        self.assertEqual([row["start"] for row in result["lines"]], list(range(4, 36, 4)))
        self.assertIn("灯火", result["lines"][0]["text"])
        self.assertIn("lights", result["lines"][-1]["text"].lower())
        self.restart()
        self.assertEqual([r["id"] for r in self.library()["items"]], [now["id"]])
        self.assertEqual(self.client.get("/api/state").get_json()["current"]["id"], now["id"])
        self.assertFalse((self.base / "data/library.sqlite").exists())

    def test_song_with_same_title_keeps_its_video(self):
        # Fault: matching by title covers a user's own video with the practice jacket.
        import json

        folder = self.media / "OtherClip01"
        folder.mkdir()
        for name in ("original.mp4", "instrumental.mp4"):
            (folder / name).write_bytes(b"another local clip")
        (folder / "metadata.json").write_text(
            json.dumps(
                dict(id=folder.name, title="灯火亮起来", artist="Echo KTV", kind="伴奏", duration=36)
            )
        )
        self.restart()
        state = self.client.post("/api/command", json=dict(action="add", id=folder.name)).get_json()
        self.assertEqual(state["current"]["id"], folder.name)
        self.assertFalse(state["current"].get("practice"))

    def test_unknown_practice_id_is_not_a_file_or_provider_request(self):
        # Fault: a browser can manufacture an extra fixture or turn another provider id into one.
        song = self.fixture()
        wrong = self.library()["openSongs"][0]["id"]
        for iid, source in [(wrong, "practice"), (song["id"], "open")]:
            request = self.client.post("/api/prepare", json=dict(id=iid, source=source))
            self.assertEqual(request.status_code, 409)
        self.assertFalse(self.client.get("/api/state").get_json()["jobs"])
        self.assertEqual(self.library()["items"], [])

    def test_background_library_is_independent_of_demo(self):
        # Fault: full installs offer a practice track that triggers original search.
        song = self.fixture()
        with patch.dict(os.environ, ECHO_CORE="0", ECHO_LIBRARY="0"):
            self.restart()
            self.assertFalse(self.library().get("practice"))
            response = self.client.post("/api/prepare", json=dict(id=song["id"], source="practice"))
            self.assertEqual(response.status_code, 409)
            self.assertEqual(self.client.get("/api/state").get_json()["jobs"], [])

    def test_english_backing_marker_and_neighbor_are_distinct(self):
        # Fault: an English-speaking user is asked for AI separation for a ready-made backing.
        from inbox import entries

        bucket = self.media / "待导入"
        bucket.mkdir()
        for name in ("Scene [Backing]", "Scene [伴奏]", "Scene", "Scene [Backing] Live"):
            (bucket / ("Band - " + name + ".wav")).write_bytes(b"fixture")
        self.assertCountEqual(
            [(t["title"], t["kind"]) for t, _ in entries(self.media)],
            [("Scene", "伴奏"), ("Scene", "伴奏"), ("Scene", "本地"), ("Scene [Backing] Live", "本地")],
        )
