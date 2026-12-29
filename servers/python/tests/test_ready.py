"""A prepared track must be discoverable without a private catalog or an online lookup."""

import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from home import build


class LocalLookup(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.vid = []
        for n, (a, t, lang) in enumerate(
            [
                ("张学友 · 高慧君", "你最珍贵（和声版）", "国语"),
                ("张惠妹", "姊妹", "国语"),
                ("Taylor Swift", "Love Story", "英语"),
                ("Sample", "For He's a Jolly Good Fellow", "英语"),
                ("海风乐队", "星河试音", ""),
                ("歌手", "曲名", "粤语"),
                ("歌手", "曲名", "国语"),
            ]
        ):
            key = f"xxLocal{n:04d}"
            self.vid.append(key)
            p = root / "media" / key
            p.mkdir(parents=True)
            (p / "metadata.json").write_text(
                json.dumps({"artist": a, "title": t, "id": key, "lang": lang, "duration": 56})
            )
            for variant in ("original", "instrumental"):
                (p / (variant + ".mp4")).write_bytes(b"video")
        self.app = build(root, root / "media", "127.0.0.1", 18879, False)
        self.c = self.app.test_client()

    def search(self, q):
        r = self.c.get("/api/search", query_string={"q": q})
        self.assertEqual(r.status_code, 200)
        return r.get_json()

    def test_title_initials_and_duet_members(self):
        for q, idx in [
            ("張學友 你最珍貴", 0),
            ("你最珍贵 高慧君", 0),
            ("zxy nzzg", 0),
            ("張惠妹 姊妹", 1),
            ("XHSY", 4),
            ("hfyd", 4),
            ("English Love Story", 2),
            ("霉霉 Love Story", 2),
            ("Taylór Swift love story", 2),
            ("For He’s a Jolly Good Fellow", 3),
        ]:
            with self.subTest(q=q):
                self.assertIn(self.vid[idx], self.search(q).get("local", []))

    def test_dialect_and_wrong_artist_never_coerce_to_same_song(self):
        for q, indices in [
            ("中文 Love Story", []),
            ("王菲 你最珍贵", []),
            ("英語", [2, 3]),
            ("曲名 国语", [6]),
            ("歌手 曲名 粤语", [5]),
        ]:
            with self.subTest(q=q):
                self.assertEqual(
                    set(self.search(q).get("local", ["missing"])), {self.vid[i] for i in indices}
                )

    def test_picker_maps_duet_but_not_a_different_recording(self):
        items = [
            {"title": "你最珍贵", "artist": artist, "lang": "国语"}
            for artist in ("张学友 / 高慧君", "张学友", "张学友 / 另一位", "王菲")
        ]
        with patch("catalog.Catalog.search", return_value=items):
            result = self.search("你最珍贵")
        self.assertEqual(
            [row.get("ready", []) for row in result["items"]],
            [[self.vid[0]], [self.vid[0]], [], []],
        )

    def test_explicit_empty_list_prevents_the_ui_guessing_a_local_version(self):
        # Two different singers share a title. An empty "ready" list tells the
        # picker to respect the server decision even when the titles coincide.
        cases = [
            {"title": "Love Story", "artist": "Mariah Carey", "lang": "英语"},
            {"title": "Love Story", "artist": "Taylor Swift", "lang": "英语"},
            {"title": "Love Story(劲嗨版)", "artist": "Taylor Swift", "lang": "英语"},
        ]
        with patch("catalog.Catalog.search", return_value=cases):
            rows = self.search("Love Story")["items"]
        self.assertEqual([[], [self.vid[2]], []], [r.get("ready") for r in rows])


class PickerIdentity(unittest.TestCase):
    """Replay real selection conflicts without media, the full index or a network."""

    def setUp(self):
        from catalog import Catalog
        from ready_search import ReadyIndex

        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "catalog.sqlite"
        self.path.touch()
        self.index = ReadyIndex(Catalog(self.path))

    def test_untagged_local_does_not_choose_both_dialects_or_the_only_visible_one(self):
        versions = [
            {"title": "容易受伤的女人", "artist": "王菲", "lang": lang} for lang in ("粤语", "国语")
        ]
        local = [{"artist": "王菲", "title": "容易受伤的女人", "id": "local"}]
        with patch.object(self.index.catalog, "search", return_value=versions):
            for subset in (versions, versions[::-1], versions[:1], versions[1:]):
                with self.subTest(subset=subset):
                    hits, rows = self.index.match("王菲 容易受伤的女人", local, subset)
                    self.assertEqual(["local"], hits)
                    self.assertEqual([[] for _ in subset], [r.get("ready") for r in rows])

    def test_verified_language_and_explicit_filter_override_duplicate_titles(self):
        rows = [{"artist": "王菲", "title": "容易受伤的女人", "lang": lang} for lang in ("粤语", "国语")]
        local = [dict(r, id=r["lang"]) for r in reversed(rows)]
        for language in ("国语", "粤语"):
            with self.subTest(language=language):
                hits, results = self.index.match(language + " 王菲 容易受伤的女人", local, rows)
                self.assertEqual([language], hits)
                self.assertEqual(
                    [[r["lang"]] if r["lang"] == language else [] for r in rows],
                    [r.get("ready") for r in results],
                )

    def test_qualification_distinguishes_dance_and_original_in_both_directions(self):
        base = {"artist": "刘德华", "lang": "国语"}
        songs = [
            dict(base, title="忘情水（现场画面）", id="plain"),
            dict(base, title="忘情水（DJR7版）", id="remix"),
            dict(base, title="忘情水", edition="慢四版", id="dance"),
        ]
        rows = [
            dict(base, title="忘情水" + suffix) for suffix in ("", "(DJR7版)", "(慢四版)", "(DJ子平版)")
        ]
        for sources in (songs, songs[::-1]):
            with self.subTest(first=sources[0]["id"]):
                _, selected = self.index.match("刘德华 忘情水", sources, rows)
                self.assertEqual(
                    [["plain"], ["remix"], ["dance"], []], [r.get("ready") for r in selected]
                )

    def test_untagged_but_unambiguous_song_can_still_offer_a_local_copy(self):
        song = {"artist": "陈奕迅", "title": "十年（拼音版）", "id": "pinyin"}
        rows = [{"artist": "陈奕迅", "title": "十年", "lang": "国语"}]
        with patch.object(self.index.catalog, "search", return_value=rows):
            hits, selected = self.index.match("CYX SN", [song], rows)
        self.assertEqual(["pinyin"], hits)
        self.assertEqual(["pinyin"], selected[0].get("ready"))

    def test_unavailable_catalog_does_not_hide_local_search(self):
        self.path.unlink()
        songs = [{"artist": "陈奕迅", "title": "十年（拼音版）", "id": "pinyin"}]
        hits, rows = self.index.match("陳奕迅 十年", songs, [])
        self.assertEqual((["pinyin"], []), (hits, rows))
