"""Resolve only unchanged files deliberately placed in the Mac's import folder."""

from pathlib import Path
import base64
import hashlib
import json

from local_import import SUPPORTED_EXTENSIONS, _labels, _signature, import_file
from media import MediaError


def entries(media: Path):
    inbox = media / "待导入"
    if inbox.is_symlink() or not inbox.is_dir():
        return
    for path in sorted(inbox.iterdir()):
        if (
            path.name.startswith(".")
            or path.suffix.lower() not in SUPPORTED_EXTENSIONS
            or path.is_symlink()
            or not path.is_file()
        ):
            continue
        try:
            artist, title, instrumental = _labels(path)
            sources = [path] + [
                f
                for ext in (".lrc", ".LRC", ".ass", ".ASS")
                if (f := path.with_suffix(ext)).is_file() and not f.is_symlink()
            ]
            stamps = [(x.name, _signature(x)) for x in sources]
            version = json.dumps(stamps).encode()
            # Subtitle changes create a new request for the same unchanged input file.
            recording = hashlib.sha256(json.dumps(stamps[0]).encode()).hexdigest()[:32]
            vid = (
                "I"
                + base64.urlsafe_b64encode(hashlib.sha256(version).digest()).decode()[
                    :10
                ]
            )
            yield (
                dict(
                    id=vid,
                    title=title[:128],
                    artist=artist[:100],
                    source="inbox",
                    recording=recording,
                    kind="伴奏" if instrumental else "本地",
                    format=path.suffix[1:].upper(),
                ),
                path,
            )
        except (OSError, ValueError):
            continue


def lookup(media, vid):
    return next((pair for pair in entries(media) if pair[0]["id"] == vid), (None, None))


def install(vid, root, stage):
    meta, path = lookup(root, vid)
    if not meta:
        raise MediaError("unavailable", "文件已移动或更新，请在待导入里重新选歌")
    stage("准备已有伴奏" if meta["kind"] == "伴奏" else "本机处理原唱与伴奏")
    try:
        return import_file(path, root)["id"]
    except ValueError as e:
        raise MediaError(
            "processing", "无法读取歌曲或歌词，请检查文件和字幕格式"
        ) from e


def same_song(song, other):
    """Strict match before clearing a failed preparation. Keep remixes and duets distinct."""
    from ready_search import folded

    return all(
        folded(song.get(k, "")) and folded(song[k]) == folded(other.get(k, ""))
        for k in ("artist", "title")
    )


def replacement(song, jobs):
    matches = [
        j
        for j in jobs
        if j.get("failed")
        and not j.get("source")
        and j.get("code") != "reported"
        and same_song(song, j)
    ]
    return matches[0] if len(matches) == 1 else None


def wish_key(item):
    from ready_search import folded

    return tuple(folded(item[k]) for k in ("artist", "title"))


def update_wishes(wishes, action, payload):
    """Record an intent only. The worker must never interpret it as a download or queue entry."""
    from room import Problem
    import secrets

    if action == "unwish":
        selected = next((w for w in wishes if w["token"] == payload.get("token")), None)
        if selected is None:
            raise Problem("补歌单已更新，请重新查看", 409)
        wishes.remove(selected)
        return
    song = {}
    for field, limit in (("artist", 100), ("title", 128), ("lang", 24)):
        text = payload.get(field, "")
        if (
            not isinstance(text, str)
            or len(text) > limit
            or any(ord(x) < 32 for x in text)
        ):
            raise Problem("请检查歌名、歌手和语种")
        song[field] = text.strip()
    key = wish_key(song)
    if not all(key):
        raise Problem("请在曲库中选择有歌手和歌名的歌曲")
    if any(wish_key(w) == key and w["lang"] == song["lang"] for w in wishes):
        return
    if len(wishes) >= 250:
        raise Problem("请先移除补歌单中已找到的歌曲")
    wishes.insert(0, dict(song, token=secrets.token_hex(10)))


def options(wishes, songs, incoming, flagged):
    """Use full singer and title. Never treat unknown dialects as confirmed."""
    from collections import defaultdict

    if not wishes:
        return []
    local = defaultdict(list)
    waiting = defaultdict(list)
    for t in songs:
        if t["id"] not in flagged:
            local[wish_key(t)].append(t)
    for t in incoming:
        waiting[wish_key(t)].append(t)
    results = []
    for w in wishes:
        key = wish_key(w)
        ready, unconfirmed = [], []
        for t in local[key]:
            if w["lang"] and not t.get("lang"):
                unconfirmed.append(t)
            elif not w["lang"] or w["lang"] == t.get("lang"):
                ready.append(t)
        results.append(
            dict(w, ready=ready, unconfirmed=unconfirmed, incoming=waiting[key])
        )
    return results
