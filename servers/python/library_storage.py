"""Keep a standalone room paired with its media across removable drive changes."""

import json
import os
import re
import secrets
import stat
from pathlib import Path

from recordings import VIDEO_ID


class StorageOffline(OSError):
    def __init__(self):
        super().__init__(
            "请接回原来的曲库硬盘，核对 ECHO_MEDIA 和 ECHO_DATA。"
            " Reconnect the original library and check ECHO_MEDIA and ECHO_DATA."
        )


def check_volume(root):
    # An unmounted /Volumes/name can otherwise become an ordinary local directory.
    path = root.resolve()
    if len(path.parts) >= 3 and path.parts[1] == "Volumes" and not Path(*path.parts[:3]).is_mount():
        raise StorageOffline()


def _read(path):
    try:
        if not stat.S_ISREG(path.lstat().st_mode):
            raise StorageOffline()
        with path.open("rb") as stream:
            value = stream.read(33)
        if not re.fullmatch(rb"[0-9a-f]{32}", value):
            raise StorageOffline()
        return value
    except FileNotFoundError:
        return None
    except OSError as exc:
        raise StorageOffline() from exc


def _create(path, value):
    with path.open("xb") as stream:
        stream.write(value)
        stream.flush()
        os.fsync(stream.fileno())


def _check_upgrade(room_file, media):
    if not room_file.exists():
        return
    if not media.is_dir():
        raise StorageOffline()
    # Old releases had no marker. Avoid binding an existing queue to an empty
    # mount, even if the OS or the previous launcher already created it.
    room = json.loads(room_file.read_text())
    queued = {item["id"] for item in room.get("items", []) if not item.get("stream")}
    known = queued or set(room.get("favorites", [])) | set(room.get("history", []))
    local = [vid for vid in known if isinstance(vid, str) and VIDEO_ID.fullmatch(vid)]
    if local and not any((media / vid / "metadata.json").is_file() for vid in local):
        raise StorageOffline()


class LibraryStorage:
    """Pair by opaque ID, never by mount name, file count or song names."""

    def __init__(self, data, media):
        self.state = data / ".echo-room-id"
        self.library = media / ".echo-library-id"
        check_volume(data)
        check_volume(media)
        left, right = _read(self.state), _read(self.library)
        if left is None and right is None:
            _check_upgrade(data / "room.json", media)
            data.mkdir(parents=True, exist_ok=True, mode=0o700)
            media.mkdir(parents=True, exist_ok=True, mode=0o700)
            left = right = secrets.token_hex(16).encode("ascii")
            _create(self.state, left)
            try:
                _create(self.library, right)
            except OSError:
                # Only roll back our own new marker. Never replace an existing ID.
                if _read(self.state) == left:
                    self.state.unlink()
                raise
        if left != right:
            raise StorageOffline()
        self.identity = left

    def claim_writer(self):
        """Take the same nonblocking flock as the Rust host before Room loads any state."""
        import fcntl

        handle = self.state.with_name(".echo-writer").open("ab")
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            handle.close()
            raise BlockingIOError("Room already in use. Stop its current host first.") from None
        self._writer = handle
        self.check()

    def check(self):
        if _read(self.state) != self.identity or _read(self.library) != self.identity:
            raise StorageOffline()
