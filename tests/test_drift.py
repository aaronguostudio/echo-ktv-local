"""The first line can be right while the second chorus is a beat too late."""

import json, unittest, tempfile
from pathlib import Path
from home import build


class TwoAnchors(unittest.TestCase):
    ids = ("Fdrift00001", "Fdrift00002")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.d = Path(tmp.name)
        for vid in self.ids:
            p = self.d / "media" / vid
            p.mkdir(parents=True)
            for item in ("instrumental", "original"):
                (p / (item + ".mp4")).write_bytes(b"fixture")
            (p / "metadata.json").write_text(
                json.dumps(dict(id=vid, artist="Sample", title="Song", duration=140))
            )
            (p / "lyrics.lrc").write_text(
                "[00:10.00]Test\n[00:20.00]One\n[00:50.00]Two\n[01:20.00]Three\n[01:50.00]Four\n"
            )
        self.boot()
        self.key = self.send("add", id=self.ids[0])["current"]["key"]
        self.send("add", id=self.ids[1])
        self.fields = dict(key=self.key, id=self.ids[0], base=0)

    def boot(self):
        self.c = build(self.d, self.d / "media", "127.0.0.1", 18911, False).test_client()

    def send(self, action, status=200, **params):
        result = self.c.post("/api/command", json=dict(action=action, **params))
        self.assertEqual(result.status_code, status, result.data[:120])
        return result.get_json()

    def read(self, n=0):
        return self.c.get("/api/lyrics/" + self.ids[n]).get_json()

    def times(self, n=0):
        return [x["start"] for x in self.read(n)["lines"]]

    def adjust(self, pairs, status=200, stamp=None):
        return self.send(
            "fix",
            status,
            mode="drift",
            points=[dict(line=i, pos=p) for i, p in pairs],
            stamp=stamp or self.read()["stamp"],
            **self.fields,
        )

    def test_linear_inside_constant_edges_reverse_undo_and_restart(self):
        for sign in (1, -1):
            with self.subTest(sign=sign):
                anchors = [(1, 20), (3, 80 + 1.2 * sign)]
                if sign < 0:
                    anchors.reverse()
                original = self.read()
                result = self.adjust(anchors)
                self.assertTrue(result["undoFix"])
                self.boot()
                self.assertEqual(
                    self.times(), [10, 20, 50 + 0.6 * sign, 80 + 1.2 * sign, 110 + 1.2 * sign]
                )
                self.assertEqual(self.times(1), [10, 20, 50, 80, 110])
                self.assertEqual(self.read()["lines"][2]["words"][0]["start"], 50 + 0.6 * sign)
                self.assertEqual(len(self.read()["drift"]), 2)
                self.adjust(anchors, 409, stamp=original["stamp"])
                self.send("undo", **self.fields)
                self.assertEqual(self.read()["lines"], original["lines"])

    def test_cue_cannot_be_sampled_on_wrong_song_or_stale_television(self):
        post = lambda key: self.c.post("/api/cue", json=dict(key=key, id=self.ids[0]))
        self.assertEqual(post(self.key).status_code, 409)
        self.send("pause", key=self.key, value=True)
        self.send("seek", key=self.key, value=23.45)
        self.assertEqual(post(self.key).get_json()["pos"], 23.45)
        self.send("skip", key=self.key)
        self.assertEqual(post(self.key).status_code, 409)

    def test_short_duplicate_conflicting_anchors_and_jump_are_rejected(self):
        for values in [
            [(0, 10), (1, 20)],
            [(1, 20), (1, 60)],
            [(1, 20), (3, 77)],
            [(1, 28), (3, 88)],
            [(0, 10), (12, 66)],
            [(1, 20)],
            [(1, 20), (3, False)],
        ]:
            with self.subTest(values=values):
                self.adjust(values, 400)
        self.assertEqual(self.times(), [10, 20, 50, 80, 110])
        self.assertFalse(self.c.get("/api/state").get_json()["undoFix"])
        self.adjust([(0, 10), (3, 81)], 409, stamp="old-lyrics")

    def test_existing_offset_and_manual_edits_survive_drift_and_clear(self):
        self.send("pause", key=self.key, value=True)
        self.send("seek", key=self.key, value=51.4)
        self.send("offset", value=1, key=self.key)
        self.fields["base"] = 1
        self.send("fix", mode="line", line=2, stamp=self.read()["stamp"], **self.fields)
        self.adjust([(1, 21), (2, 51.4)], 400)
        self.adjust([(1, 21), (3, 82.2)])
        self.assertEqual(self.times(), [10, 20, 50.4, 81.2, 111.2])
        self.send("fix", mode="clearDrift", stamp=self.read()["stamp"], **self.fields)
        self.assertEqual(self.times(), [10, 20, 50.4, 80, 110])
        self.send("undo", **self.fields)
        self.send("fix", mode="clearLines", **self.fields)
        self.assertEqual(self.times(), [10, 20, 50.6, 81.2, 111.2])
        self.send("undo", **self.fields)
        self.assertEqual(self.times()[2], 50.4)

    def test_negative_base_is_applied_before_testing_the_recording_end(self):
        """Shifting the ending later is safe if an existing lead still keeps every word on screen."""
        import repairs
        from types import SimpleNamespace

        init = dict(
            items=[dict(id=self.ids[0], key=self.key)],
            seq=2,
            paused=True,
            pos=30.0,
            offsets={self.ids[0]: -4},
            edits={},
            fixes={},
            timing={},
            lastRepairs={},
            reports=[],
            jobs=[],
        )
        fake = SimpleNamespace(
            s=init,
            library={self.ids[0]: dict(title="Test", artist="Voice", duration=254, lyrics=True)},
        )
        data = dict(
            lines=[
                dict(
                    start=t, end=t + 3.0, text=str(t), words=[dict(start=t, end=t + 3.0, text="a")]
                )
                for t in (30, 210, 250)
            ]
        )
        payload = dict(
            id=self.ids[0],
            key=self.key,
            mode="drift",
            base=-4,
            stamp=repairs.edited(data, None)["stamp"],
            points=[dict(line=0, pos=27.1), dict(line=1, pos=208)],
        )
        try:
            repairs.review(fake, "fix", payload, None, data, 2)
        except repairs.Problem as problem:
            self.fail(
                "the actual last word ends three seconds before the media ends: " + str(problem)
            )
        self.assertEqual(
            repairs.edited(data, init["edits"][self.ids[0]])["lines"][-1]["words"][-1]["end"] - 4,
            251.0,
        )
