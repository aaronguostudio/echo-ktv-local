"""Fixed recording namespaces shared by the catalog, player, and storage."""

import re

SHORT_ID = re.compile(r"[A-Za-z0-9_-]{11}")
BVID = re.compile(r"BV1[A-Za-z0-9]{9}")
VIDEO_ID = re.compile(f"(?:{SHORT_ID.pattern}|{BVID.pattern})")


def watch_url(vid):
    # Online choices are registered by the server. Never accept a supplied URL.
    if BVID.fullmatch(vid):
        return f"https://www.bilibili.com/video/{vid}/"
    if SHORT_ID.fullmatch(vid):
        return f"https://www.youtube.com/watch?v={vid}"
    raise ValueError("请重新选择版本")
