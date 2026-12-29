"""One-shot offline import for a local Echo library.

Use "歌手 - 歌名.mp3" for a full mix or "歌手 - 歌名 [伴奏].mp4" for a
music-only edition. A sibling .lrc or .ass can supply timed words. Originals
are never moved or renamed. No network search or provider lookup is involved.
"""

from __future__ import annotations

import argparse
import base64
import fcntl
import hashlib
import json
import os
import re
import unicodedata
from pathlib import Path
from tempfile import TemporaryDirectory

from opencc import OpenCC

import lyrics
import media

AUDIO_EXTENSIONS = media.AUDIO_EXTENSIONS
SUPPORTED_EXTENSIONS = AUDIO_EXTENSIONS | {".mp4", ".m4v", ".mov"}
_TAG = re.compile(r"\s*(?:\[(?:原唱|伴奏|backing)\]|【(?:原唱|伴奏|backing)】)\s*$", re.I)
_HINT = "文件名请用 歌手 - 歌名.mp3 或 歌手 - 歌名 [伴奏].mp4"


def _labels(source: Path) -> tuple[str, str, bool]:
    stem = unicodedata.normalize("NFC", source.stem)
    role = _TAG.search(stem)
    instrumental = role is not None and "原唱" not in role.group()
    names = re.split(r"\s+[-－–—]\s+", _TAG.sub("", stem), maxsplit=1)
    if len(names) != 2 or not all(n.strip() and n.isprintable() for n in names):
        raise ValueError(_HINT)
    cc = OpenCC("t2s")
    artist, title = (cc.convert(n.strip()) for n in names)
    return artist, title, instrumental


def identity(source: Path, instrumental: bool) -> tuple[str, str]:
    """Content and playback role survive a rename, copy or host migration."""
    with source.open("rb") as data:
        digest = hashlib.file_digest(data, "sha256")
    domain = b"accompaniment" if instrumental else b"vocal"
    key = hashlib.sha256(domain + digest.digest()).digest()
    return "L" + base64.urlsafe_b64encode(key).decode("ascii")[:10], digest.hexdigest()


def _signature(source: Path):
    st = source.stat()
    return st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns


def _caption_text(data: bytes) -> str:
    """Prefer Unicode. Some Big5 byte pairs decode as private-use glyphs in GB18030."""
    if data.startswith((b"\xff\xfe", b"\xfe\xff")):
        encodings = ("utf-16",)
    elif data.startswith(b"\xef\xbb\xbf"):
        encodings = ("utf-8-sig",)
    elif b"\0" in data[:32]:
        encodings = ("utf-16-be" if data.startswith(b"\0") else "utf-16-le",)
    else:
        encodings = ("utf-8", "gb18030", "big5", "cp1252")
    for encoding in encodings:
        try:
            text = data.decode(encoding)
        except UnicodeError:
            continue
        if encoding == "gb18030" and re.search(r"[\ue000-\uf8ff]", text):
            continue
        if encoding == "cp1252" and not re.search(r"[a-zA-Z][\x80-\xff\u2018\u2019]", text):
            continue
        if not re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]", text):
            return text
    raise ValueError("请将歌词文件保存为 UTF-8 后重试")


def _sidecars(source: Path):
    for suffix in (".ass", ".lrc"):
        for ext in (suffix, suffix.upper()):
            path = source.with_suffix(ext)
            if path.is_file() and not path.is_symlink():
                yield path
                break


def _captions(sources: list[Path], work: Path, duration: float) -> list[Path]:
    """Validate each sidecar by itself so a broken sibling cannot mask a good one."""
    valid = []
    error = None
    for current in sources:
        suffix = current.suffix.lower()
        staged = work / ("lyrics" + suffix)
        stamp = _signature(current)
        try:
            if stamp[2] > 2_000_000:
                raise ValueError("歌词文件超过 2 MB，请另存为较小的 UTF-8 字幕")
            text = _caption_text(current.read_bytes())
            if current.is_symlink() or _signature(current) != stamp:
                raise media.MediaError("unavailable", "歌词仍在拷贝中，请稍后重试")
            if suffix == ".lrc":
                text = re.sub(r"\[(\d{1,3}:[0-5]?\d):(\d{2,3})\]", r"[\1.\2]", text)
                text = re.sub(r"<\d{1,3}:[0-5]?\d(?:\.\d+)?>", "", text)
            staged.write_text(text, encoding="utf-8")
            if suffix == ".lrc":
                parsed = lyrics.timeline(None, None, duration, raw_lrc=staged)
            else:
                parsed = lyrics.timeline(staged, None, duration)
            if not parsed["lines"]:
                raise ValueError("同名歌词没有可用时间轴，请检查歌词后重试")
            valid.append(staged)
        except ValueError as exc:
            staged.unlink(missing_ok=True)
            error = exc
    if error and not valid:
        raise error
    return valid


def _protected(folder: Path) -> bool:
    # Keep manual alternatives, reviewed lyrics, anchors and even broken links intact.
    return any(p.name.casefold().startswith("lyrics.") for p in folder.iterdir())


def _add_missing(source: Path, folder: Path, meta: dict, initial: tuple) -> bool:
    """Caller holds the recording lock. Only add new files and publish metadata last."""
    if meta.get("lyrics") or _protected(folder):
        return False
    sources = list(_sidecars(source))
    if not sources:
        return False
    with TemporaryDirectory(prefix=".local-", dir=folder.parent) as tmp:
        work = Path(tmp)
        valid = _captions(sources, work, float(meta["duration"]))
        updated = work / "metadata.json"
        updated.write_text(
            json.dumps(dict(meta, lyrics=True), ensure_ascii=False), encoding="utf-8"
        )
        if source.is_symlink() or _signature(source) != initial:
            raise media.MediaError("unavailable", "导入时源文件发生变化，请等拷贝完成后重试")
        return publish_missing(folder, meta, valid, updated)


def publish_missing(folder: Path, meta: dict, valid: list[Path], updated: Path) -> bool:
    """Install validated sidecars only if the caller's recording is still unchanged."""
    marker = folder / "metadata.json"
    if _protected(folder):
        return False
    created = {}
    try:
        for staged in valid:
            dest = folder / staged.name
            # Exclusive creation works on external drives without hard link support.
            with dest.open("xb") as out:
                created[dest] = os.fstat(out.fileno())
                out.write(staged.read_bytes())
        if marker.is_symlink() or json.loads(marker.read_bytes()) != meta:
            raise media.MediaError("storage", "已有记录发生变化，请重新导入")
        updated.replace(marker)
    except BaseException:
        for dest, original in created.items():
            if dest.exists() and os.path.samestat(dest.lstat(), original):
                dest.unlink()
        raise
    return True


def _existing(target: Path, digest: str, kind: str) -> dict:
    collision = "本地编号冲突，未替换已有歌曲"
    marker = target / "metadata.json"
    if target.is_symlink() or marker.is_symlink() or not marker.is_file():
        raise media.MediaError("storage", collision)
    try:
        meta = json.loads(marker.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise media.MediaError("storage", collision) from exc
    if (
        not isinstance(meta, dict)
        or not meta.get("local")
        or not isinstance(meta.get("artist"), str)
        or not isinstance(meta.get("title"), str)
        or meta.get("source_sha256") != digest
        or meta.get("kind") != kind
    ):
        raise media.MediaError("storage", collision)
    if not media._ready(target):
        raise media.MediaError("storage", "已有文件不完整，请检查媒体硬盘")
    return meta


def import_file(source: Path, root: Path, *, practice: bool = False) -> dict:
    """Import a local file or fill missing captions without reprocessing the media."""
    try:
        return _import_file(source, root, practice=practice)
    except OSError:
        raise media.MediaError("storage", "无法读写本机文件，请检查权限和剩余空间") from None


def _import_file(source: Path, root: Path, *, practice: bool = False) -> dict:
    if (
        source.suffix.lower() not in SUPPORTED_EXTENSIONS
        or source.is_symlink()
        or not source.is_file()
    ):
        raise ValueError("请使用本机 MP4、M4V、MOV、MP3、M4A、FLAC 或 WAV 文件")
    artist, title, instrumental = _labels(source)
    source = source.resolve()
    initial = _signature(source)
    vid, digest = identity(source, instrumental)
    root = root.expanduser().resolve()
    if not source.is_relative_to(root):
        root.mkdir(parents=True, exist_ok=True, mode=0o700)
    folder = root / vid
    kind = "伴奏" if instrumental else "本地"
    locks = root / ".locks"
    locks.mkdir(exist_ok=True, mode=0o700)
    result = {"file": source.name, "id": vid, "kind": kind}
    with (locks / vid).open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if folder.exists() or folder.is_symlink():
            prev = _existing(folder, digest, kind)
            same_song = (artist, title) == (prev["artist"], prev["title"])
            if same_song and _add_missing(source, folder, prev, initial):
                result.update(captions_added=True, lyrics=True)
            return dict(result, status="existing", artist=prev["artist"], title=prev["title"])
        media._space(root)
        with TemporaryDirectory(prefix=".local-", dir=root) as tmp:
            base = Path(tmp)
            work = base / "work"
            work.mkdir(mode=0o700)
            duration = media.local_audio(source, work, instrumental)
            _captions(list(_sidecars(source)), work, duration)
            if source.is_symlink() or _signature(source) != initial:
                raise media.MediaError("unavailable", "导入时源文件发生变化，请等拷贝完成后重试")
            meta = {
                "id": vid,
                "artist": artist,
                "title": title,
                "kind": kind,
                "duration": duration,
                "local": True,
                "source_sha256": digest,
            }
            if practice:
                meta["practice"] = True
            staging = base / vid
            media._publish(work, staging, meta)
            if not media._ready(staging):
                raise media.MediaError("storage", "媒体未完整写入，请检查存储空间")
            if folder.exists() or folder.is_symlink():
                raise media.MediaError("storage", "媒体编号冲突，未覆盖其他版本")
            staging.rename(folder)
    return dict(result, status="imported", artist=artist, title=title, lyrics=meta["lyrics"])


def _emit(row: dict) -> None:
    print(json.dumps(row, ensure_ascii=False), flush=True)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=_HINT)
    standalone = not Path(__file__).with_name("media_worker.py").is_file()
    default = Path.home() / ("Music/EchoKTV" if standalone else "Music/HomeKTV")
    configured = Path(os.environ.get("ECHO_MEDIA") or str(default)).expanduser()
    parser.add_argument("--media", type=Path, default=configured)
    parser.add_argument("--inbox", type=Path, help="只处理此文件夹第一层，保留源文件")
    args = parser.parse_args(argv)
    root = args.media.expanduser()
    inbox = (args.inbox or root / "待导入").expanduser()
    counts = {"imported": 0, "existing": 0, "errors": 0}
    storage = None
    try:
        if standalone or os.getenv("ECHO_CORE") == "1":
            from library_storage import LibraryStorage, check_volume

            check_volume(root)
            if root.resolve() == configured.resolve():
                data = Path(os.getenv("ECHO_DATA") or Path.home() / ".local/share/echo-ktv")
                storage = LibraryStorage(data, root)
                storage.check()
        if args.inbox is None:
            inbox.mkdir(parents=storage is None, mode=0o700, exist_ok=True)
        items = sorted(
            p
            for p in inbox.iterdir()
            if not p.name.startswith(".") and p.suffix.lower() in SUPPORTED_EXTENSIONS
        )
    except OSError:
        _emit(
            {
                "status": "error",
                "file": str(inbox),
                "message": "无法读取待导入目录，请检查路径和访问权限",
            }
        )
        counts["errors"] += 1
        items = []
    for item in items:
        try:
            if storage:
                storage.check()
            if standalone and not _labels(item)[2]:
                raise ValueError("独立版请使用已制作好的 [伴奏] 或 [backing] 文件")
            row = import_file(item, root)
            counts[row["status"]] += 1
        except (ValueError, RuntimeError, OSError) as exc:
            counts["errors"] += 1
            row = {"status": "error", "file": item.name, "message": str(exc)}
            if isinstance(exc, media.MediaError):
                row.update(code=exc.code, retryable=exc.retryable)
        _emit(row)
    _emit({"status": "summary", **counts})
    return int(bool(counts["errors"]))


if __name__ == "__main__":
    raise SystemExit(main())
