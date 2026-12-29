"""Reported versions must stay separate and timing repairs must follow the playing song."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from home import build


class Repairs(unittest.TestCase):
    a, b, c = "0000000000a", "0000000000b", "0000000000c"

    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for i, vid in enumerate((self.a, self.b, self.c)):
            d = self.root / "media" / vid
            d.mkdir(parents=True)
            for name in ("original.mp4", "instrumental.mp4"):
                (d / name).write_bytes(b"clip")
            if i != 2:
                (d / "lyrics.lrc").write_text("[00:10.00]one\n[00:20.00]two\n[00:30.00]three\n")
            (d / "metadata.json").write_text(
                json.dumps(
                    dict(id=vid, title="One", artist="Singer", duration=120, embedded=i == 2)
                )
            )
        self.boot()
        self.key = self.post("add", id=self.a)["current"]["key"]
        self.post("add", id=self.b)

    def boot(self):
        self.app = build(self.root, self.root / "media", "127.0.0.1", 18801, False)
        self.phone = self.app.test_client()

    def post(self, action, status=200, **fields):
        res = self.phone.post("/api/command", json={"action": action, **fields})
        self.assertEqual(res.status_code, status, res.data)
        return res.get_json()

    def journal(self):
        r = self.phone.get("/api/reports")
        self.assertEqual(r.status_code, 200)
        return r.get_json()["items"]

    def test_record_once_per_open_issue_persist_and_clear(self):
        self.post("seek", key=self.key, value=47.22)
        for i in range(2):
            s = self.post(
                "report", id=self.a, key=self.key, category="language", note="Vietnamese cover"
            )
        self.assertEqual(s["flagged"], [self.a])
        self.assertEqual(s["current"]["id"], self.a)
        self.assertEqual(s["queue"][0]["id"], self.b)
        self.boot()
        items = self.journal()
        self.assertEqual(len(items), 1)
        rec = items[0]
        self.assertEqual(
            [rec[x] for x in ("id", "category", "pos", "note", "resolved")],
            [self.a, "language", 47.22, "Vietnamese cover", False],
        )
        self.assertEqual(self.post("resolve", token=rec["token"], value=True)["flagged"], [])
        self.assertTrue(self.journal()[0]["resolved"])
        self.assertEqual(self.post("resolve", token=rec["token"], value=False)["flagged"], [self.a])
        self.post("report", id=self.b, category="vocals")
        self.assertIsNone(self.journal()[0]["pos"])
        self.assertEqual(self.post("resolve", token=rec["token"], value=True)["openReports"], 1)

    def test_late_tap_and_mismatched_versions_are_rejected(self):
        self.post("report", status=409, id=self.b, key=self.key, category="wrong")
        self.post("skip", key=self.key)
        self.post("report", status=409, id=self.a, key=self.key, category="early")
        self.post("fix", status=409, id=self.a, key=self.key, mode="early", base=0)
        self.post("report", status=400, id=self.b, category="nonsense")
        self.post("report", status=400, id=self.b, category="language", note="a" * 241)
        self.post("report", status=404, id="99999999999", category="wrong")
        self.assertEqual(self.journal(), [])

    def test_offset_direction_idempotency_and_reversible_persistence(self):
        for mode, delta in (("early", 0.2), ("late", -0.2)):
            with self.subTest(mode=mode):
                s = self.post("fix", key=self.key, id=self.a, mode=mode, base=0)
                self.assertEqual(s["offset"], delta)
                self.assertTrue(s["undoFix"])
                self.assertFalse(s["flagged"])
                self.post("fix", 409, key=self.key, id=self.a, mode=mode, base=0)
                self.boot()
                self.assertEqual(
                    self.post("undo", key=self.key, id=self.a, base=delta)["offset"], 0
                )
                self.post("undo", 409, key=self.key, id=self.a, base=0)
        self.post("fix", key=self.key, id=self.a, mode="early", base=0)
        self.post("offset", key=self.key, value=1.4)
        self.post("undo", 409, key=self.key, id=self.a, base=1.4)
        self.assertEqual(self.post("skip", key=self.key)["offset"], 0)

    def test_true_line_anchor_and_stale_sample(self):
        self.post("seek", key=self.key, value=11.25)
        self.post("fix", 409, key=self.key, id=self.a, mode="anchor", line=0, base=0)
        self.post("pause", key=self.key, value=True)
        self.post("fix", 400, key=self.key, id=self.a, mode="anchor", line=5, base=0)
        s = self.post("fix", key=self.key, id=self.a, mode="anchor", line=0, base=0)
        self.assertEqual((s["offset"], s["pos"], s["paused"]), (1.25, 11.25, True))
        self.post("seek", key=self.key, value=17.65)
        s = self.post("fix", key=self.key, id=self.a, mode="anchor", line=1, base=1.25)
        self.assertEqual(s["offset"], -2.35)
        self.assertEqual(self.post("undo", key=self.key, id=self.a, base=-2.35)["offset"], 1.25)

    def test_live_anchor_uses_television_time_only(self):
        with patch("room.time.monotonic", return_value=1400.0):
            data = self.phone.post("/api/screen", json={"screen": "tv", "claim": True}).get_json()
            self.phone.post(
                "/api/screen",
                json={
                    "screen": "tv",
                    "seq": data["seq"],
                    "key": self.key,
                    "health": "playing",
                    "pos": 10.5,
                },
            )
        with patch("room.time.monotonic", return_value=1400.25):
            s = self.post("fix", key=self.key, id=self.a, mode="anchor", line=0, base=0)
        self.assertAlmostEqual(s["offset"], 0.75, places=2)
        self.post("seek", key=self.key, value=44)
        self.post("fix", 409, key=self.key, id=self.a, mode="anchor", line=2, base=0.75)

    def test_reported_version_demoted_and_nonrecommended_until_review(self):
        opts = [
            dict(id=v, channel="Singer", title="One", kind="MV", duration="2:00", confidence="high")
            for v in [self.a, self.b]
        ]

        def choices():
            with (
                patch("home.suggest", return_value=opts),
                patch.object(
                    self.app.config["JOBS"],
                    "availability",
                    return_value=dict(enabled=True, blocked=False, reason=""),
                ),
            ):
                return self.phone.post(
                    "/api/versions", json={"title": "One", "artist": "Singer"}
                ).get_json()["items"]

        self.post("report", id=self.a, category="singer")
        c = choices()
        self.assertEqual([x["id"] for x in c], [self.b, self.a])
        self.assertEqual([x["confidence"] for x in c], ["high", "review"])
        self.assertTrue(c[1]["flagged"])
        self.post("resolve", token=self.journal()[0]["token"], value=True)
        self.assertEqual([x["id"] for x in choices()], [self.a, self.b])

    def test_burned_words_and_unreliable_recommendation(self):
        self.post("fix", 409, key=self.key, id=self.a, mode="auto", base=0)
        self.post("add", id=self.c)
        key = self.post("skip", key=self.key)["current"]["key"]
        key = self.post("skip", key=key)["current"]["key"]
        self.post("fix", 400, key=key, id=self.c, mode="late", base=0)
        self.post("report", key=key, id=self.c, category="late")
        self.assertEqual(self.journal()[0]["id"], self.c)

    def test_automatic_requires_consensus_and_no_personal_offset(self):
        for conf, drift, expected in [("low", 0, 409), ("high", 2.4, 409), ("high", 0.05, 200)]:
            with patch(
                "lyrics.timeline",
                return_value={
                    "lines": [{"start": 3}],
                    "quality": {
                        "confidence": conf,
                        "adjustment": -1.65,
                        "drift": drift,
                        "anchors": 8,
                    },
                },
            ):
                s = self.post("fix", expected, key=self.key, id=self.a, mode="auto", base=0)
        self.assertEqual(s["offset"], -1.65)
        self.post("fix", 409, key=self.key, id=self.a, mode="auto", base=-1.65)

    def test_failure_to_save_does_not_lose_old_offset_or_issue(self):
        self.post("report", id=self.a, category="drift")
        with patch("room.saved", side_effect=OSError("no disk")):
            self.app.testing = True
            with self.assertRaises(OSError):
                self.phone.post(
                    "/api/command",
                    json={
                        "action": "fix",
                        "id": self.a,
                        "key": self.key,
                        "mode": "late",
                        "base": 0,
                    },
                )
        self.assertEqual(self.phone.get("/api/state").get_json()["offset"], 0)
        self.assertEqual([r["category"] for r in self.journal()], ["drift"])

    def test_one_line_only_never_retimes_the_next_entry(self):
        def cues(vid):
            return self.phone.get("/api/lyrics/" + vid).get_json()

        v = cues(self.a)
        self.assertTrue(v.get("stamp"))
        self.post("pause", key=self.key, value=True)
        self.post("seek", key=self.key, value=20.77)
        args = dict(key=self.key, id=self.a, mode="line", line=1, stamp=v["stamp"], base=0)
        s = self.post("fix", **args)
        self.assertEqual(s["offset"], 0)
        self.assertTrue(s["undoFix"])
        self.assertTrue(s["timing"])
        self.boot()
        n = cues(self.a)
        self.assertEqual([x["start"] for x in n["lines"]], [10, 20.77, 30])
        self.assertEqual(n["lines"][1]["words"][0]["start"], 20.77)
        self.assertEqual([x["start"] for x in cues(self.b)["lines"]], [10, 20, 30])
        self.post("fix", 409, **args)
        self.post("undo", key=self.key, id=self.a, base=0)
        self.assertEqual(cues(self.a)["lines"], v["lines"])
        self.post("seek", key=self.key, value=26.2)
        self.post("fix", 400, **args)
        self.assertEqual(cues(self.a)["lines"], v["lines"])

    def test_replaced_lyrics_do_not_inherit_old_line_edits(self):
        def cues():
            return self.phone.get("/api/lyrics/" + self.a).get_json()

        self.post("pause", key=self.key, value=True)
        self.post("seek", key=self.key, value=9.5)
        self.post(
            "fix", key=self.key, id=self.a, mode="line", line=0, base=0, stamp=cues().get("stamp")
        )
        self.assertEqual(cues()["lines"][0]["start"], 9.5)
        (self.root / "media" / self.a / "lyrics.lrc").write_text(
            "[00:10.00]fresh take\n[00:16.00]beta\n"
        )
        self.assertEqual(cues()["lines"][0]["start"], 10)
        self.assertEqual(cues()["lines"][0]["text"], "fresh take")

    def test_distributed_agreement_needed_for_optional_estimate(self):
        for count, expected in [(7, 409), (10, 200)]:
            with patch(
                "lyrics.timeline",
                return_value={
                    "lines": [{"start": 3}],
                    "quality": {
                        "confidence": "medium",
                        "adjustment": 0.55,
                        "drift": 0.3,
                        "anchors": count,
                    },
                },
            ):
                s = self.post("fix", expected, key=self.key, id=self.a, mode="auto", base=0)
        self.assertEqual(s["offset"], 0.55)

    def test_typing_a_note_uses_original_moment(self):
        self.post("seek", key=self.key, value=77.7)
        self.post(
            "report", id=self.a, key=self.key, category="wrong", position=35.5, note="during chorus"
        )
        self.assertEqual(self.journal()[0]["pos"], 35.5)
        self.post("report", 400, id=self.a, key=self.key, category="late", position=200)
        self.assertEqual(len(self.journal()), 1)

    def test_old_panel_cannot_undo_another_phones_line_at_same_offset(self):
        def cues():
            return self.phone.get("/api/lyrics/" + self.a).get_json()

        self.post("pause", key=self.key, value=True)
        data = dict(id=self.a, key=self.key, base=0)
        tokens = []
        for line, pos in [(0, 10.3), (1, 20.7)]:
            self.post("seek", key=self.key, value=pos)
            changed = self.post("fix", mode="line", line=line, stamp=cues()["stamp"], **data)
            tokens.append(changed.get("repairToken", ""))
        self.post("undo", 409, expected=tokens[0], **data)
        self.assertEqual([x["start"] for x in cues()["lines"]], [10.3, 20.7, 30])
        self.post("undo", expected=tokens[1], **data)
        self.assertEqual([x["start"] for x in cues()["lines"]], [10.3, 20, 30])
        self.assertEqual(
            self.phone.get("/api/lyrics/" + self.b).get_json()["lines"][0]["start"], 10
        )

    def test_flagged_add_requires_deliberate_confirmation(self):
        self.post("report", id=self.c, category="language")
        self.post("add", 409, id=self.c)
        self.post("add", 409, id=self.c, confirmed="false")
        result = self.post("add", id=self.c, confirmed=True)
        self.assertEqual([v["id"] for v in result["queue"]], [self.b, self.c])
        self.assertEqual(result["flagged"], [self.c])
