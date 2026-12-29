"""Guard the private missing-song list against wrong versions, stale phones and false queueing."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from home import build


class Missing(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.data = Path(tmp.name)
        self.media = self.data / "media"
        self.staged = self.media / "待导入"
        self.staged.mkdir(parents=True)
        self.open()

    def open(self):
        self.app = build(self.data, self.media, "127.0.0.1", 18863, False)
        self.client = self.app.test_client()
        self.room = self.app.config["ROOM"]

    def call(self, action="wish", **kwargs):
        return self.client.post("/api/command", json={"action": action, **kwargs})

    def wishes(self):
        ans = self.client.get("/api/wishes")
        self.assertEqual(ans.status_code, 200)
        return ans.get_json()["items"]

    def request(self, artist="歌手甲", name="原来的歌", lang="国语"):
        result = self.call(artist=artist, title=name, lang=lang)
        self.assertEqual(result.status_code, 200)
        return result.get_json()

    def add_local(self, vid, artist="歌手甲", title="原来的歌", lang="国语"):
        folder = self.media / vid
        folder.mkdir()
        (folder / "metadata.json").write_text(
            json.dumps(dict(id=vid, artist=artist, title=title, lang=lang, duration=30))
        )
        for f in ("instrumental.mp4", "original.mp4"):
            (folder / f).write_bytes(b"record")
        self.room.scan()

    def test_save_does_not_download_or_queue_and_survives_restart(self):
        self.room.s["jobs"] = [
            dict(id="failed____1", failed=True, artist="歌手甲", title="原来的歌")
        ]
        self.room.file.write_text(json.dumps(self.room.s))
        before = self.room.snapshot()
        self.request()
        self.open()
        state = self.room.snapshot()
        for prop in ["current", "jobs", "queue", "history", "favorites", "paused"]:
            self.assertEqual(state[prop], before[prop])
        self.assertEqual(state["wishCount"], 1)
        self.assertEqual(self.wishes()[0]["title"], "原来的歌")
        self.assertNotIn("wishCount", self.room.snapshot(screen=True))

    def test_merge_script_variants_but_keep_duets_and_dialects(self):
        self.request()
        self.request(name="原來的歌")
        self.request(artist="歌手甲 & 歌手乙")
        self.request(lang="粤语")
        self.request(artist="歌手丙")
        self.assertCountEqual(
            [(s["artist"], s["lang"]) for s in self.wishes()],
            [
                ("歌手甲", "国语"),
                ("歌手甲 & 歌手乙", "国语"),
                ("歌手甲", "粤语"),
                ("歌手丙", "国语"),
            ],
        )

    def test_staged_arrival_only_suggests_exact_title_and_artist(self):
        self.request()
        self.assertFalse(self.wishes()[0]["incoming"])
        for name in [
            "歌手乙 - 原来的歌",
            "歌手甲 - 原來的歌",
            "歌手甲 - 原来的歌 (Live)",
            "歌手甲 - 原来的歌2",
        ]:
            (self.staged / (name + " [伴奏].wav")).write_bytes(b"a")
        matches = self.wishes()[0]["incoming"]
        self.assertEqual(
            [(x["artist"], x["title"]) for x in matches], [("歌手甲", "原来的歌")]
        )
        for f in self.staged.iterdir():
            f.unlink()
        self.assertFalse(self.wishes()[0]["incoming"])

    def test_hide_wrong_language_and_reported_keep_unconfirmed_separate(self):
        self.add_local("mandarin__1")
        self.add_local("cantonese_1", lang="粤语")
        self.add_local("unverified1", lang="")
        self.add_local("different_1", artist="歌手乙")
        self.add_local("reported__1")
        self.assertEqual(
            self.call("report", id="reported__1", category="singer").status_code, 200
        )
        self.request()
        self.request(lang="粤语")
        bylang = {r["lang"]: r for r in self.wishes()}
        for lang, expected in [("国语", "mandarin__1"), ("粤语", "cantonese_1")]:
            self.assertEqual([s["id"] for s in bylang[lang]["ready"]], [expected])
            self.assertEqual(
                [s["id"] for s in bylang[lang]["unconfirmed"]], ["unverified1"]
            )

    def test_old_remove_cannot_remove_a_new_request_or_neighbor(self):
        self.request()
        token = self.wishes()[0]["token"]
        self.request(artist="Second")
        self.assertEqual(self.call("unwish", token=token).status_code, 200)
        self.assertEqual([x["artist"] for x in self.wishes()], ["Second"])
        self.request()
        self.assertEqual(self.call("unwish", token=token).status_code, 409)
        self.assertCountEqual(
            [x["artist"] for x in self.wishes()], ["Second", "歌手甲"]
        )

    def test_do_not_merge_empty_or_truncated_queries(self):
        self.request()
        for k, val in [
            ("artist", "  "),
            ("title", None),
            ("title", ""),
            ("title", "b" * 129),
            ("artist", "c" * 101),
            ("lang", []),
            ("lang", "d" * 25),
            ("artist", "b\nx"),
        ]:
            args = dict(artist="Folk", title="Summer", lang="国语")
            args[k] = val
            self.assertEqual(self.call(**args).status_code, 400)
        self.assertEqual(len(self.wishes()), 1)

    def test_reviewed_language_tied_to_same_recording_and_artist(self):
        self.add_local("audited___1", lang="")
        self.add_local("audited___2", lang="")
        self.add_local("audited___3", lang="国语")
        mapping = {}
        for idx in (1, 2, 3):
            key = f"audited___{idx}"
            stat = (self.media / key / "instrumental.mp4").stat()
            mapping[key] = dict(
                artist="歌手乙" if idx == 2 else "歌手甲",
                title="原来的歌",
                lang="粤语",
                size=stat.st_size,
                mtime_ns=stat.st_mtime_ns,
            )
        (self.data / "verified-languages.json").write_text(json.dumps(mapping))
        self.room.scan()
        self.assertEqual(
            [self.room.library[k].get("lang", "") for k in mapping],
            ["粤语", "", "国语"],
        )
        (self.media / "audited___1" / "instrumental.mp4").write_bytes(b"changed")
        self.room.scan()
        self.assertFalse(self.room.library["audited___1"].get("lang"))
