"""No account or model. Exercise sidecars with a local, synthesized instrumental."""

import json
import shutil
import subprocess
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import local_import
import lyrics
import media

LRC = "[00:00.42]风吹过山坡\r\n[00:01.60]夜空很蓝\r\n"
ASS = "[Events]\r\nDialogue: 0,0:00:00.26,0:00:01.86,Default,,0,0,0,,星光闪烁\r\n"


def cues(folder):
    lines = lyrics.timeline(folder / "lyrics.ass", None, 2)["lines"]
    return [(row["start"], row["text"]) for row in lines]


def files(folder):
    return {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in folder.iterdir()}


class LocalSidecars(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.root = self.base / "库"
        self.song = self.base / "海风 - 山坡 [伴奏].wav"
        subprocess.run(
            ["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "sine=d=2:f=619", self.song],
            check=True,
        )

    def ingest(self, song=None, root=None):
        return local_import.import_file(song or self.song, root or self.root)

    def test_two_late_submissions_add_once_without_touching_video_or_other_songs(self):
        first = self.ingest()
        folder = self.root / first["id"]
        neighbor = self.base / "邻居 - 留下 [伴奏].wav"
        neighbor.write_bytes(self.song.read_bytes() + b"new take")
        other = self.root / self.ingest(neighbor)["id"]
        prior = files(other)
        unchanged = files(folder)
        del unchanged["metadata.json"]
        caption = self.song.with_suffix(".LRC")
        caption.write_bytes(LRC.encode("gb18030"))
        with (
            patch.object(media, "local_audio", side_effect=AssertionError("reprocessed audio")),
            ThreadPoolExecutor(max_workers=2) as pool,
        ):
            results = list(pool.map(self.ingest, [self.song, self.song]))
        self.assertEqual(cues(folder), [(0.42, "风吹过山坡"), (1.6, "夜空很蓝")])
        self.assertTrue(json.loads((folder / "metadata.json").read_bytes())["lyrics"])
        self.assertEqual(sum(bool(r.get("captions_added")) for r in results), 1)
        self.assertEqual({(r["status"], r["id"]) for r in results}, {("existing", first["id"])})
        self.assertEqual(caption.read_bytes(), LRC.encode("gb18030"))
        self.assertEqual(files(other), prior)
        self.assertEqual({k: v for k, v in files(folder).items() if k in unchanged}, unchanged)
        self.assertEqual(len(list(self.root.glob("*/metadata.json"))), 2)

    def test_arrival_during_conversion_is_seen_on_first_import(self):
        convert = media.local_audio

        def during(*args, **kwargs):
            result = convert(*args, **kwargs)
            self.song.with_suffix(".ass").write_text(ASS, encoding="utf-16-be")
            return result

        with patch.object(media, "local_audio", side_effect=during):
            row = self.ingest()
        self.assertEqual(cues(self.root / row["id"]), [(0.26, "星光闪烁")])
        self.assertTrue(row["lyrics"])

    def test_repair_only_missing_tracks_and_never_replace_manual_work(self):
        folder = self.root / self.ingest()["id"]
        side = self.song.with_suffix(".ass")
        side.write_text(ASS)
        for label in ("其他 - 山坡", "海风 - 其他"):
            with self.subTest(label=label):
                other = self.base / f"{label} [伴奏].wav"
                shutil.copyfile(self.song, other)
                other.with_suffix(".ass").write_text(ASS)
                before = files(folder)
                self.ingest(other)
                self.assertEqual(files(folder), before)
        for filename in ("lyrics.lrc", "lyrics.ass", "lyrics.reviewed.lrc", "lyrics.anchors.json"):
            with self.subTest(protected=filename):
                protected = folder / filename
                protected.write_text("人工记录")
                before = files(folder)
                self.ingest()
                self.assertEqual(files(folder), before)
                protected.unlink()
        self.ingest()
        self.assertEqual(cues(folder), [(0.26, "星光闪烁")])
        before = files(folder)
        side.write_text(ASS.replace("星光闪烁", "不同歌词"))
        self.song.with_suffix(".lrc").write_text(LRC)
        self.ingest()
        self.assertEqual(files(folder), before)

    def test_bad_late_timing_rejected_and_corrected_file_can_retry(self):
        folder = self.root / self.ingest()["id"]
        initial = files(folder)
        side = self.song.with_suffix(".lrc")
        for broken in (b"\xff\xfeA", b"[04:20.01]outside the song", b"not timed"):
            with self.subTest(data=broken):
                side.write_bytes(broken)
                with self.assertRaises(ValueError):
                    self.ingest()
                self.assertEqual(files(folder), initial)
        side.write_text(LRC)
        self.ingest()
        self.assertEqual(cues(folder)[0:1], [(0.42, "风吹过山坡")])

    def test_disk_error_while_publishing_keeps_previous_state_and_retry_works(self):
        folder = self.root / self.ingest()["id"]
        before = files(folder)
        self.song.with_suffix(".ass").write_text(ASS)
        self.song.with_suffix(".lrc").write_text(LRC)
        replace = Path.replace

        def full(path, target):
            if Path(target).resolve() == (folder / "metadata.json").resolve():
                raise OSError("disk full")
            return replace(path, target)

        with patch.object(Path, "replace", full), self.assertRaises(media.MediaError) as error:
            self.ingest()
        self.assertEqual(error.exception.code, "storage")
        self.assertEqual(files(folder), before)
        self.assertTrue(media._ready(folder))
        self.ingest()
        self.assertEqual(cues(folder)[0:1], [(0.26, "星光闪烁")])
        self.assertEqual((folder / "lyrics.lrc").read_bytes(), LRC.encode())

    def test_encoding_and_lrc_variants_reach_tv_as_plain_text_at_the_right_times(self):
        variants = [
            (".lrc", LRC.encode("utf-16-le"), "风吹过山坡", 0.42),
            (".ass", ASS.encode("utf-16-be"), "星光闪烁", 0.26),
            (".ass", ASS.encode("gbk"), "星光闪烁", 0.26),
            (
                ".lrc",
                "[00:00.45]風吹向海邊\r[00:01.25]今夜的星光".encode("big5"),
                "風吹向海邊",
                0.45,
            ),
            (".lrc", "[00:00.30]L’été au café".encode("cp1252"), "L’été au café", 0.30),
            (".lrc", b"[00:00:54]Blue sky", "Blue sky", 0.54),
            (".lrc", b"[00:00.28]<00:00.28>Blue <00:00.81>sky", "Blue sky", 0.28),
        ]
        for index, (ext, binary, line, start) in enumerate(variants):
            with self.subTest(index=index, ext=ext, expected=line):
                root = self.base / str(index)
                side = self.song.with_suffix(ext)
                side.write_bytes(binary)
                try:
                    folder = root / self.ingest(root=root)["id"]
                    self.assertEqual(cues(folder)[0:1], [(start, line)])
                    self.assertEqual(side.read_bytes(), binary)
                finally:
                    side.unlink()

    def test_one_bad_sibling_cannot_block_or_masquerade_as_a_good_sidecar(self):
        for good, content, bad, expected in [
            (".ass", ASS, ".lrc", (0.26, "星光闪烁")),
            (".lrc", LRC, ".ass", (0.42, "风吹过山坡")),
        ]:
            for invalid in (b"\xff\xfeA", b"not timed"):
                with self.subTest(good=good, invalid=invalid):
                    root = self.base / (good + str(len(invalid)))
                    self.song.with_suffix(good).write_text(content)
                    self.song.with_suffix(bad).write_bytes(invalid)
                    folder = root / self.ingest(root=root)["id"]
                    self.assertEqual(cues(folder)[0:1], [expected])
                    self.assertFalse((folder / ("lyrics" + bad)).exists())
