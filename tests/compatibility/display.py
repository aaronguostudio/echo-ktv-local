"""Use three synthetic recordings in a disposable Rust room with notifications enabled."""
from pathlib import Path
from shutil import copyfile
from subprocess import run
import sys
from tempfile import TemporaryDirectory

from launch import launch, call, ROOT

sys.path.insert(0, str(ROOT / "tests/contracts"))
from room_fixture import A, B, C, seed


if __name__ == "__main__":
    with TemporaryDirectory() as directory:
        home = Path(directory)
        media = home / "test media"
        seed(media)
        sample = home / "sample.mp4"
        run(["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
             "color=c=black:s=320x180:r=24:d=60", "-c:v", "libx264", "-threads", "2", sample],
            check=True)
        for song in (A, B, C):
            copyfile(sample, media / song / "instrumental.mp4")
        with launch(home, "--engine=rust", "--media=" + str(media),
                    "--data=" + str(home / "data"), "--push") as port:
            for song in (A, B, C):
                call(port, "/api/command", {"action": "add", "id": song})
            run(["node", ROOT / "tests/compatibility/display.mjs", str(port)], check=True)
