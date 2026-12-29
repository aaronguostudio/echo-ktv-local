"""Independent room examples. Disposable media never point to family state."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest, json, concurrent.futures
from room import Room, Problem

A, B, C = "0000000000a", "0000000000b", "0000000000c"


class RoomFlow(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.data = Path(tmp.name)
        self.media = self.data / "songs"
        for i in (A, B, C):
            d = self.media / i
            d.mkdir(parents=True)
            (d / "metadata.json").write_text(
                json.dumps(dict(id=i, title="Same", artist=i, duration=125, lyrics=True))
            )
            for v in ("original", "instrumental"):
                (d / (v + ".mp4")).write_bytes(b"test")
        self.r = Room(self.data, self.media)

    def play3(self):
        for i in (A, B, C):
            self.r.command("add", dict(id=i))
        return self.r.snapshot()["current"]["key"]

    def test_advance_and_old_skip(self):
        key = self.play3()
        self.r.command("skip", dict(key=key))
        with self.assertRaises(Problem):
            self.r.command("skip", dict(key=key))
        s = self.r.snapshot()
        self.assertEqual(s["current"]["id"], B)
        self.assertEqual([x["id"] for x in s["queue"]], [C])
        self.assertEqual(s["history"][0], A)
        self.r.command("skip", dict(key=s["current"]["key"]))
        self.r.command("skip", dict(key=self.r.snapshot()["current"]["key"]))
        self.assertIsNone(self.r.snapshot()["current"])

    def test_one_screen_and_failed_seek(self):
        key = self.play3()
        one = self.r.heartbeat(dict(screen="one", claim=True))
        rev = one["seq"]
        self.assertFalse(
            self.r.heartbeat(dict(screen="two", key=key, seq=rev, pos=125, ended=True))["master"]
        )
        self.r.command("seek", dict(key=key, value=42.5))
        self.r.heartbeat(dict(screen="one", key=key, seq=rev, pos=124, ended=True))
        self.assertEqual(self.r.snapshot()["pos"], 42.5)
        self.assertEqual(self.r.snapshot()["current"]["id"], A)
        self.assertTrue(self.r.heartbeat(dict(screen="two", claim=True))["master"])
        self.assertFalse(self.r.heartbeat(dict(screen="one"))["master"])
        self.r.heartbeat(
            dict(screen="two", key=key, seq=self.r.snapshot()["seq"], pos=125, ended=True)
        )
        self.assertEqual(self.r.snapshot()["current"]["id"], B)

    def test_queue_isolation_persistence(self):
        key = self.play3()
        q = self.r.snapshot()["queue"]
        self.r.command("top", dict(key=q[1]["key"]))
        self.assertEqual([v["id"] for v in self.r.snapshot()["queue"]], [C, B])
        self.r.command("remove", dict(key=q[0]["key"]))
        self.r.command("offset", dict(key=key, value=-0.6))
        self.r.command("favorite", dict(id=B, value=True))
        self.r.command("favorite", dict(id=B, value=True))
        self.r.command("pause", dict(key=key, value=True))
        self.r = Room(self.data, self.media)
        s = self.r.snapshot()
        self.assertEqual((s["offset"], s["paused"], s["favorites"]), (-0.6, True, [B]))
        self.r.command("pause", dict(key=key, value=False))
        self.assertFalse(self.r.snapshot()["paused"])
        self.r.command("skip", dict(key=key))
        s = self.r.snapshot()
        self.assertEqual((s["offset"], s["current"]["id"], s["queue"]), (0, C, []))
        self.r.command("favorite", dict(id=B, value=False))
        self.assertEqual(self.r.snapshot()["favorites"], [])

    def test_simultaneous_add(self):
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as t:
            list(t.map(lambda i: self.r.command("add", dict(id=i)), [A, B, A, C, B, C] * 4))
        s = self.r.snapshot()
        self.assertCountEqual([s["current"]["id"]] + [x["id"] for x in s["queue"]], [A, B, C])

    def test_no_ghost_local_and_no_invalid_number(self):
        with self.assertRaises(Problem):
            self.r.command("add", dict(id="../song.mp4"))
        k = self.play3()
        for v in [float("nan"), -1, 200]:
            with self.assertRaises(Problem):
                self.r.command("seek", dict(key=k, value=v))
        self.assertEqual(self.r.snapshot()["pos"], 0)
