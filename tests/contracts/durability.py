"""Fault: the room confirms a failed write, loses a neighboring song or cannot recover."""
from tempfile import TemporaryDirectory
from room_fixture import A, B, Host, seed, started

with TemporaryDirectory(prefix="echo-rollback-") as tmp:
    room = Host(tmp)
    seed(room.media)
    with started(room):
        key = room.command("add", id=A)["current"]["key"]
        room.command("add", id=B)
        target = room.data / "room.json"
        previous = room.data / "previous.json"
        target.rename(previous)
        target.mkdir()  # Fail the final rename without permission tricks.
        try:
            room.command("skip", status=500, key=key)
            actual = room.get("state")
            assert (actual["current"]["id"], actual["next"]["id"]) == (A, B)
        finally:
            target.rmdir()
            previous.rename(target)
        room.command("pause", key=key, value=True)
    with started(room):
        actual = room.get("state")
        assert (actual["current"]["id"], actual["next"]["id"], actual["paused"]) == (A, B, True)
    print("PASS failed room save rolls back and the next successful command survives restart")
