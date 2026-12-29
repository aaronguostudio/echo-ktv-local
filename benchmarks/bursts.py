"""Measure a whole wave of concurrent readers in disposable local rooms only."""
import asyncio
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from time import perf_counter

from measure import summary
from room_fixture import A, B, C, Host, NATIVE, seed, started

CLIENTS = 64


async def read_state(reader):
    status = await reader.readline()
    headers = {}
    while True:
        line = await reader.readline()
        if not line.strip():
            break
        name, value = line.split(b":", 1)
        headers[name.lower()] = value.strip()
    if not status.startswith(b"HTTP/1.1 200 ") or b"content-length" not in headers:
        raise RuntimeError(status)
    return await reader.readexactly(int(headers[b"content-length"]))


async def exercise(room):
    peers = []
    body = f"GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{room.port}\r\nConnection: keep-alive\r\n\r\n".encode()
    times = []
    try:
        for _ in range(CLIENTS):
            peers.append(await asyncio.open_connection("127.0.0.1", room.port))
        # Warm all sockets first. Exclude parsing and assertions from the timed section.
        for wave in range(11):
            start = perf_counter()
            for _, writer in peers:
                writer.write(body)
            replies = await asyncio.wait_for(
                asyncio.gather(*(read_state(r) for r, _ in peers)), timeout=5)
            duration = (perf_counter() - start) * 1000
            for reply in replies:
                # Fault: reporting a quick but incomplete state to one or more readers.
                state = json.loads(reply)
                actual = [state["current"]["id"]] + [song["id"] for song in state["queue"]]
                if actual != [A, B, C] or (state["next"] or {}).get("id") != B:
                    raise AssertionError("missing or reordered neighboring song")
            if wave:
                times.append(duration)
            await asyncio.sleep(.05)
        return summary(times)
    finally:
        for _, writer in peers:
            writer.close()
        await asyncio.gather(*(w.wait_closed() for _, w in peers), return_exceptions=True)


def run(program):
    with TemporaryDirectory(prefix="echo-wave-") as tmp:
        room = Host(tmp, program)
        seed(room.media)
        with started(room):
            for song in (A, B, C):
                room.command("add", id=song)
            return asyncio.run(exercise(room))


if __name__ == "__main__":
    variants = [("Python", Path(sys.argv[1]) / "home.py"),
                ("Rust", NATIVE)]
    for i in range(3):
        for name, program in variants[::1 if i % 2 == 0 else -1]:
            print(json.dumps(dict(round=i+1, engine=name, clients=CLIENTS,
                                  batch_ms=run(program))), flush=True)
