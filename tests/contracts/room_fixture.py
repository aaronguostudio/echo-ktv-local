"""Run a local executable with isolated, synthetic fixtures. No family library access."""
from contextlib import contextmanager
import http.client
import json
import os
from pathlib import Path
import socket
import subprocess
import time

A, B, C = ("echo%07d" % n for n in range(3))
ROOT = Path(__file__).resolve().parents[2]
NATIVE = ROOT / "servers/rust/target/release/echo-ktv-rs"

def seed(media, count=3):
    for i in range(count):
        k = "echo%07d" % i
        d = media / k
        d.mkdir(parents=True)
        artist, title, lang = [
            ("张学友 · 高慧君", "你最珍贵（和声版）", "国语"),
            ("歌手乙", "你最珍贵", "粤语"),
            ("Sample", "Starry Night", "英语")
        ][i] if i < 3 else ("Echo %d" % i, "Song %d" % i, "英语")
        (d / "metadata.json").write_text(json.dumps(dict(id=k, artist=artist,title=title,lang=lang,
                                                         kind="伴奏", duration=140)))
        for variant in ("original", "instrumental"):
            (d / (variant + ".mp4")).write_bytes(b"local-" + k.encode())
        (d / "lyrics.lrc").write_text("[00:10.00]Start\n[00:20.00]One\n[00:50.00]Two\n[01:20.00]Three\n[01:50.00]Four\n")

def request(port, path, data=None, status=200, headers=None, raw=False):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=4)
    try:
        c.request("GET" if data is None else "POST", path,
                  json.dumps(data) if data is not None else None,
                  {"Content-Type":"application/json", **(headers or {})})
        r = c.getresponse()
        body = r.read()
        assert r.status == status, (path, status, r.status, body[:160])
        return body if raw else json.loads(body)
    finally:
        c.close()

class Host:
    def __init__(self, root, program=None, worker=False):
        self.root = Path(root)
        self.data = self.root / "state"
        self.media = self.root / "songs"
        self.program = Path(program or os.environ.get("ECHO_EXE", NATIVE)).resolve()
        self.worker = worker
        self.p = None

    def start(self):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        cmd = [str(self.program)]
        if self.program.suffix == ".py":
            cmd = [str(Path(os.environ.get("ECHO_PYTHON", ROOT / ".core-venv/bin/python"))),
                   "-Bu", str(self.program)]
        cmd.extend(["--local","--port",str(self.port),"--data",str(self.data),"--media",str(self.media)])
        if not self.worker:
            cmd.append("--no-worker")
        env = dict(os.environ, ECHO_MEDIA=str(self.media),ECHO_DATA=str(self.data),ECHO_CORE="1",
                   ECHO_YOUTUBE="0",ECHO_BILIBILI="0",ECHO_LIBRARY="0",HOME=str(self.root))
        t = time.perf_counter()
        self.p = subprocess.Popen(cmd,cwd=self.program.parent,env=env,stdout=subprocess.DEVNULL)
        try:
            while self.p.poll() is None and time.perf_counter()-t < 15:
                try:
                    if isinstance(self.get("state")["queue"], list):
                        return (time.perf_counter()-t)*1000
                except (ConnectionRefusedError, ConnectionResetError):
                    time.sleep(.002)
            raise RuntimeError("room did not open")
        except BaseException:
            self.stop()
            raise

    def stop(self):
        if self.p and self.p.poll() is None:
            self.p.terminate()
            try: self.p.wait(4)
            except subprocess.TimeoutExpired: self.p.kill(); self.p.wait()

    def get(self, path, *args, **kwargs):
        return request(self.port, "/api/"+path, *args, **kwargs)

    def command(self, action, status=200, **kw):
        return self.get("command", {"action":action, **kw}, status)

@contextmanager
def started(host):
    ms=host.start()
    try:yield ms
    finally:host.stop()
