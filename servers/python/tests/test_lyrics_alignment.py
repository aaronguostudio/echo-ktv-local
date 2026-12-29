"""Trusted local word-onset evidence must be version-specific, reversible and conservative."""

import hashlib
import json
import tempfile
import unittest
import wave
from pathlib import Path

from lyrics import timeline


class RecordedEvidence(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.base = Path(temp.name)
        self.ass = self.base / "lyrics.ass"
        self.vocals = self.base / "vocals.wav"
        self.review = self.base / "lyrics.anchors.json"
        self.times = [5 + 4 * i for i in range(12)]
        with wave.open(str(self.vocals), "wb") as track:
            track.setparams((1, 2, 8000, 0, "NONE", ""))
            track.writeframes(bytes(16000))
        self.write(self.times)

    def write(self, times, lang="zh"):
        names = ["春风" if lang == "zh" else "Springtime "] * 12
        text = "; vocal-aligned: fit=shift shift=+0.45 anchors=2/12\n"
        for n, start in enumerate(times):
            end = start + 3
            text += (
                f"Dialogue: 0,0:00:{start:05.2f},0:00:{end:05.2f},Current,,0,0,0,,"
                f"{{\\kf150}}{names[n]}{{\\kf150}}{n}\n"
            )
        self.ass.write_text(text)

    def data(self):
        return timeline(self.ass, self.vocals, 58)

    def document(self, **meta):
        # Written from the tested file format, independently of the production writer.
        def digest(data):
            return hashlib.sha256(data).hexdigest()

        def stamp(obj):
            return digest(
                json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()
            )

        source = self.data()["lines"]
        reference = {
            "version": 1,
            "voice": digest(self.vocals.read_bytes()),
            "text": stamp([r["text"] for r in source]),
            "clock": stamp([[r["start"], r["end"]] for r in source]),
            "anchors": [[i, t] for i, t in enumerate(self.times)],
        }
        reference.update(meta)
        self.review.write_text(json.dumps(reference))

    def test_status_without_evidence_or_lyrics_does_not_invent_confidence(self):
        first = self.data()
        self.assertEqual(first["quality"]["source"], "ass")
        self.assertIsNone(first["quality"]["adjustment"])
        self.assertEqual(first["quality"]["anchors"], 0)
        self.ass.unlink()
        empty = self.data()["quality"]
        self.assertEqual((empty["source"], empty["confidence"]), ("none", "unknown"))

    def test_english_and_chinese_opposite_shifts_use_tv_sign_and_keep_neighbor(self):
        for lang in ("en", "zh"):
            self.review.unlink(missing_ok=True)
            self.write(self.times, lang)
            self.document()
            original = self.data()["quality"]
            self.assertIsNone(original["adjustment"])
            for delta in (1.25, -1.25):
                with self.subTest(lang=lang, delta=delta):
                    self.write([t + delta for t in self.times], lang)
                    out = self.data()
                    quality = out["quality"]
                    self.assertAlmostEqual(quality["adjustment"], -delta, delta=0.06)
                    self.assertAlmostEqual(quality["drift"], 0, delta=0.03)
                    self.assertEqual(out["lines"][2]["start"], self.times[2] + delta)
            self.write(self.times, lang)
            self.assertEqual(self.data()["quality"], original)

    def test_stretch_and_compress_require_separate_timing_not_a_blanket_shift(self):
        self.document()
        for direction in [1, -1]:
            self.write(
                [t + direction * (2.4 * i / 11 - 1.2) for i, t in enumerate(self.times)]
            )
            q = self.data()["quality"]
            self.assertIsNotNone(q["drift"])
            self.assertAlmostEqual(q["drift"], -direction * 2.4, delta=0.03)
            self.assertIsNone(q["adjustment"])
            self.assertEqual(q["confidence"], "low")

    def test_manual_cue_preserves_word_ratios_and_expires_when_clock_or_media_changes(
        self,
    ):
        self.document(listened=[0, 2, 5, 8, 11], edits=[[3, 17.6]])
        out = self.data()
        self.assertEqual(out["status"], "ready")
        self.assertEqual(out["quality"]["source"], "reviewed")
        self.assertEqual(out["quality"]["confidence"], "high")
        self.assertEqual(out["lines"][3]["start"], 17.6)
        self.assertAlmostEqual(out["lines"][3]["words"][0]["end"], 18.875, delta=0.001)
        self.assertEqual((out["lines"][0]["start"], out["lines"][7]["start"]), (5, 33))
        self.write([t + 0.1 for t in self.times])
        self.assertEqual(self.data()["lines"][3]["start"], 17.1)
        self.write(self.times)
        # Different media with coincidentally identical words must not inherit edits.
        self.vocals.write_bytes(b"changed voice")
        untouched = self.data()
        self.assertEqual(untouched["quality"]["anchors"], 0)
        self.assertEqual(untouched["lines"][3]["start"], 17)

    def test_reviewed_lrc_wins_even_against_valid_ass_anchors(self):
        self.document(listened=[0, 2, 6, 8, 11], edits=[[3, 17.6]])
        self.ass.with_suffix(".reviewed.lrc").write_text(
            "[00:04]亲自复核\n[00:12]下一句\n"
        )
        out = self.data()
        self.assertEqual(out["quality"]["source"], "reviewed")
        self.assertEqual(out["quality"]["confidence"], "high")
        self.assertEqual(out["lines"][0]["text"], "亲自复核")
        self.assertEqual(out["quality"]["anchors"], 0)

    def test_missing_spread_unstable_measurements_and_tampered_data_abstain(self):
        for points in (
            [[i, t + 0.9] for i, t in enumerate(self.times[:4])],
            [[i, t + (-1) ** i] for i, t in enumerate(self.times)],
            [[1, 8.8]] * 10,
            [[-1, 3.5], [0, float("nan")]],
        ):
            self.document(anchors=points)
            quality = self.data()["quality"]
            self.assertIsNone(quality["adjustment"])
            self.assertIsNone(quality["drift"])
        self.review.write_text("{bad")
        self.assertEqual(self.data()["quality"]["anchors"], 0)
        self.document(listened=[0, 3, 5, 8, 11], edits=[[3, 25]])
        self.assertEqual(self.data()["lines"][3]["start"], 17)

    def test_matching_ends_cannot_authorize_an_offset_across_an_unheard_middle(self):
        # Fault: an eight-point chorus at the ends hides an edited or missing middle verse.
        for delta in (-0.55, 0.55):
            for middle in (False, True):
                with self.subTest(delta=delta, middle=middle):
                    indices = [0, 1, 2, 3, 8, 9, 10, 11]
                    if middle:
                        indices[3] = 5  # same count, but now includes the middle of the vocal span
                    self.document(anchors=[[i, self.times[i] + delta] for i in indices])
                    quality = self.data()["quality"]
                    if middle:
                        self.assertAlmostEqual(quality["adjustment"], delta, delta=0.01)
                    else:
                        self.assertIsNone(quality["adjustment"])
                        self.assertIsNone(quality["drift"])

    def test_new_song_or_abandoned_review_cannot_be_promoted(self):
        self.document(listened=[0, 1, 2, 3, 4], edits=[[3, 17.6]])
        self.assertEqual(self.data()["status"], "review")
        self.assertEqual(self.data()["lines"][3]["start"], 17)
        self.write(self.times, "en")
        self.assertEqual(self.data()["quality"]["anchors"], 0)
