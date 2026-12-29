"""Measure the actual offline trial through the job worker and first media bytes."""
import array
import hashlib
import json
from pathlib import Path
import statistics
from subprocess import check_output
import sys
from tempfile import TemporaryDirectory
from time import perf_counter, sleep

from room_fixture import Host, NATIVE, request, started


def prepare(program):
    with TemporaryDirectory(prefix="echo-trial-") as tmp:
        room = Host(tmp, program, worker=True)
        with started(room):
            song = room.get("library")["practice"]
            start = perf_counter()
            room.get("prepare", {"source": song["source"], "id": song["id"]})
            while True:
                state = room.get("state")
                if state["current"]:
                    break
                if any(j.get("failed") for j in state["jobs"]) or perf_counter() - start > 120:
                    raise RuntimeError(state["jobs"])
                sleep(.05)
            identifier = state["current"]["id"]
            block = request(room.port, "/media/" + identifier + "/instrumental",
                            headers={"Range": "bytes=0-31"}, status=206, raw=True)
            elapsed = perf_counter() - start
            # Fault: early success with a placeholder, silent file or missing lyric cues.
            assert len(block) == 32 and block[4:8] == b"ftyp"
            cues = room.get("lyrics/" + identifier)["lines"]
            assert [c["start"] for c in cues] == list(range(4, 36, 4))
            assert "灯火" in cues[0]["text"] and "lights" in cues[-1]["text"].lower()
            media = room.media / identifier / "instrumental.mp4"
            pcm = check_output(["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-i", str(media),
                                "-map", "0:a:0", "-ar", "8000", "-ac", "1", "-f", "s16le", "-"])
            samples = array.array("h", pcm)
            assert abs(len(samples) / 8000 - 36) < .2
            for second in (2, 16, 32):
                clip = samples[second*8000:(second+1)*8000]
                assert statistics.pstdev(clip) > 327.68, second
            return dict(ready_s=round(elapsed, 4), id=identifier,
                        decoded_mono_8khz=hashlib.sha256(pcm).hexdigest())


if __name__ == "__main__":
    variants = [("Python", Path(sys.argv[1]) / "home.py"),
                ("Rust", NATIVE)]
    for i in range(3):
        for name, program in variants[::1 if i % 2 == 0 else -1]:
            print(json.dumps(dict(round=i+1, engine=name, **prepare(program))), flush=True)
