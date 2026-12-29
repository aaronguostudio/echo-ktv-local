"""Black-box checks using the public launcher from outside its checkout."""
from contextlib import contextmanager
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[2]
ONLY = os.environ.get("CHECK_ENGINE", "all")
ENGINES = ("python", "rust") if ONLY == "all" else (ONLY,)


def call(port, path, payload=None):
    c = HTTPConnection("127.0.0.1", port, timeout=3)
    try:
        c.request("GET" if payload is None else "POST", path,
                  json.dumps(payload) if payload is not None else None,
                  {"Content-Type": "application/json"})
        response = c.getresponse()
        body = response.read()
        if response.status != 200:
            raise AssertionError((path, response.status, body[:90]))
        return json.loads(body) if path.startswith("/api/") else body
    finally:
        c.close()


@contextmanager
def launch(home, *args, reject=None, **overrides):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    env = {k: v for k, v in os.environ.items() if not k.startswith("ECHO_")}
    env.update(HOME=str(home), PYTHONDONTWRITEBYTECODE="1", **overrides)
    proc = subprocess.Popen(
        ["sh", ROOT / "start.sh", "--local", "--no-worker", "--port", str(port), *args],
        cwd=home, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        start = time.monotonic()
        while proc.poll() is None:
            if time.monotonic() - start > 25:
                raise AssertionError("Launcher timed out")
            try:
                call(port, "/api/state")
                break
            except (ConnectionRefusedError, ConnectionResetError):
                time.sleep(.04)
        if reject is None and proc.poll() is not None:
            raise AssertionError("Host did not start. " + proc.stdout.read()[-480:])
        if reject is not None:
            if proc.poll() is None:
                raise AssertionError("Unexpectedly started a second or invalid host")
            message = proc.stdout.read()
            if not proc.returncode or reject not in message:
                raise AssertionError(("Expected rejection", reject, message[-350:]))
        yield port
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        proc.stdout.close()


class Launcher(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="echo shared ")
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)

    def identify(self, port, engine, push=False):
        # Detect false capability advertising and accidentally dispatching the other engine.
        info = call(port, "/api/capabilities")
        self.assertEqual((info["product"], info["protocol"], info["engine"]),
                         ("Echo KTV", "1.0", engine))
        self.assertEqual(info["version"], json.loads((ROOT / "package.json").read_text())["version"])
        for k, flag in {"websocket": push, "localLibrary": True, "lyricsSync": True,
                        "vocalSeparation": False}.items():
            self.assertIs(info["capabilities"][k], flag, k)
        self.assertNotIn(str(self.home), json.dumps(info))

    def test_default(self):
        """An unmodified invocation must continue to use the Python installation."""
        with launch(self.home) as p:
            self.assertTrue((self.home / "Music/EchoKTV/.echo-library-id").is_file())
            self.assertTrue((self.home / ".local/share/echo-ktv/.echo-room-id").is_file())
            self.identify(p, "python")

    def test_unknown_engine(self):
        """A typo or conflicting pair of selectors must fail before storage initialization."""
        for args in [("--engine", "other"), ("--engine",), ("--engine", "rust", "--engine", "python")]:
            with self.subTest(args=args), launch(self.home, *args, reject="--engine"):
                self.assertFalse((self.home / "Music").exists())
                self.assertFalse((self.home / ".local/share/echo-ktv").exists())

    def test_selection(self):
        """Environment selection, CLI precedence, shared assets and distinct room defaults."""
        for engine in ENGINES:
            other = "rust" if engine == "python" else "python"
            public_data = self.home / "classic settings"
            public_media = self.home / "classic music"
            options = dict(ECHO_ENGINE=other, ECHO_DATA=str(public_data), ECHO_MEDIA=str(public_media))
            args = ["--engine", engine]
            with self.subTest(engine=engine), launch(self.home, *args, **options) as p:
                self.identify(p, engine)
                if engine == "python":
                    self.assertTrue((public_media / "待导入").is_dir())
                    self.assertTrue((public_data / ".echo-room-id").exists())
                else:
                    self.assertTrue((self.home / "Music/EchoKTV-RS/待导入").is_dir())
                    self.assertTrue((self.home / ".local/share/echo-ktv-rs/.echo-room-id").exists())
                for name in ("index.html", "tv.html", "app.js", "care.js", "tv.js", "events.js"):
                    url = {"index.html": "/", "tv.html": "/tv"}.get(name, "/static/" + name)
                    self.assertEqual(call(p, url), (ROOT / "clients/web" / name).read_bytes(), name)
            with self.subTest(env=engine), launch(self.home, ECHO_ENGINE=engine) as p:
                self.identify(p, engine)

    def test_isolated(self):
        """Selecting Rust must not adopt an inherited Python path or vice versa."""
        for engine in ENGINES:
            with self.subTest(engine=engine), tempfile.TemporaryDirectory() as tmp:
                private = Path(tmp) / "other engine"
                data = Path(tmp) / "custom data"
                media = Path(tmp) / "custom songs"
                classic, native = ((data, media), (private, private)) if engine == "python" else (
                    (private, private), (data, media))
                with launch(self.home, "--engine", engine, ECHO_DATA=str(classic[0]),
                            ECHO_MEDIA=str(classic[1]), ECHO_RUST_DATA=str(native[0]),
                            ECHO_RUST_MEDIA=str(native[1])) as p:
                    self.assertTrue((media / "待导入").is_dir())
                    self.assertTrue((data / ".echo-room-id").exists())
                    self.assertFalse(private.exists())
                    self.assertEqual(call(p, "/api/library")["importFolder"], "custom")

    def test_conflicting_writers(self):
        """A second host must not overwrite the first one, in either launch order."""
        for first in ENGINES:
            for second in ENGINES:
                with self.subTest(owner=first, contender=second), tempfile.TemporaryDirectory() as temp:
                    data = Path(temp) / "data"
                    media = Path(temp) / "media"
                    args = ["--data", str(data), "--media", str(media)]
                    with launch(self.home, "--engine", first, *args) as owner:
                        call(owner, "/api/command", dict(action="volume", value=0.32))
                        saved = (data / "room.json").read_bytes()
                        with launch(self.home, "--engine", second, *args, reject="in use"):
                            self.assertEqual((data / "room.json").read_bytes(), saved)
                            self.assertEqual(call(owner, "/api/state")["volume"], 0.32)
                    with launch(self.home, "--engine", first, *args) as restarted:
                        self.assertEqual(call(restarted, "/api/state")["volume"], 0.32)

    def test_push(self):
        """The push feature must be opt-in, and unavailable options must not silently downgrade."""
        if "rust" in ENGINES:
            with launch(self.home, "--push", "--engine", "rust") as p:
                self.identify(p, "rust", True)
                self.assertEqual(call(p, "/static/tv.js"), (ROOT / "clients/web/tv.js").read_bytes())
        if "python" in ENGINES:
            with launch(self.home, "--engine", "python", "--push", reject="--push"):
                self.assertFalse((self.home / "Music/EchoKTV").exists())


if __name__ == "__main__":
    if ONLY == "rust":
        del Launcher.test_default
    unittest.main(verbosity=2)
