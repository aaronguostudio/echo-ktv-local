"""Prepare a single confirmed recording for both the TV and the phone.

Published folders are portable. A metadata.json file appears last, after both
playable mixes are ready.
"""

from __future__ import annotations

import fcntl
import json
import logging
import math
import os
import re
import shutil
import subprocess
import sys
from collections.abc import Callable
from contextvars import ContextVar
from pathlib import Path
from tempfile import TemporaryDirectory

from opencc import OpenCC

from recordings import VIDEO_ID, watch_url

Progress = Callable[[str], None]
AUDIO_EXTENSIONS = frozenset({".mp3", ".m4a", ".flac", ".wav"})
_REQUIRED = ("original.mp4", "instrumental.mp4", "vocals.m4a")
_GIB = 1 << 30
_LOG = logging.getLogger(__name__)
_LOCAL_ONLY = ContextVar("local_only", default=False)


class MediaError(RuntimeError):
    """A stable, UI-safe failure reason. No provider text or local paths."""

    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.retryable = code in {"network", "service", "model_busy"}


def _failure(stderr: bytes, message: str, source: bool) -> MediaError:
    """Interpret tool diagnostics locally. Never copy them into a user message."""
    text = stderr.decode("utf-8", errors="replace").lower()

    def has(*words: str) -> bool:
        return any(word in text for word in words)

    if has("no space left", "disk quota exceeded", "read-only file system", "permission denied"):
        return MediaError("storage", "请检查主机的存储空间和写入权限")
    if not source and has(
        "cannot find the requested files in the local cache", "localentrynotfounderror"
    ):
        return MediaError("dependency", "主机缺少离线人声分离模型，请先准备模型或导入伴奏版")
    if has(
        "no module named",
        "ffmpeg not found",
        "ffprobe not found",
        "ffmpeg is not installed",
        "no such option:",
    ):
        return MediaError("dependency", "主机缺少所需工具或版本不兼容，请检查安装")
    if not source:
        return MediaError("processing", message)

    # Incidental digits in a video ID, timestamp or URL aren't HTTP statuses.
    status = re.search(r"\b(?:http(?: error)?|status(?: code)?)[ :=]+([45]\d{2})\b", text)
    http = int(status.group(1)) if status else None
    if has(
        "confirm your age",
        "age-restricted",
        "video is private",
        "private video",
        "your country",
        "your region",
        "members-only",
        "copyright",
    ):
        return MediaError("restricted", "此版本有访问限制，请换一个版本或导入本地文件")
    if has("sign in", "login required", "authentication required") or http == 401:
        error = MediaError("login_required", "歌源要求登录验证，请改选本地歌曲或导入已有文件")
        if has("not a bot", "not a robot"):
            error.diagnostic = "bot_check"
        return error
    if http == 412:
        return MediaError("verification", "此版本暂时无法取得，请换一个版本")
    if http == 403:
        return MediaError("restricted", "歌源拒绝访问，请换一个版本或导入本地文件")
    if http == 429 or has("too many requests"):
        return MediaError("rate_limited", "歌源请求过多，请稍后重试或先点本地歌曲")
    if (http and http >= 500) or has("service unavailable", "bad gateway"):
        return MediaError("service", "歌源服务暂时不可用，请稍后重试")
    if has(
        "timeout",
        "timed out",
        "network is unreachable",
        "name resolution",
        "nodename nor servname",
        "name or service not known",
        "resolve host",
        "connection refused",
        "connection reset",
        "certificate verify failed",
        "urlopen error",
    ):
        return MediaError("network", "主机无法连接歌源，请检查网络后重试")
    if has("no supported javascript runtime", "no javascript runtime", "javascript runtime not found"):
        return MediaError("dependency", "主机未找到可用的 JavaScript 运行环境，请检查 Node.js 安装")
    if has("postprocessing:", "post-processing:"):
        return MediaError("processing", "音视频合并处理失败，请检查主机工具或换一个版本")
    if http in {404, 410} or has(
        "unavailable", "not available", "no video formats found", "video has been removed"
    ):
        return MediaError("unavailable", "这个版本暂时无法取得，请换一个版本")
    return MediaError("download", message)


def _validate_id(video_id: str) -> None:
    if not isinstance(video_id, str) or not VIDEO_ID.fullmatch(video_id):
        raise ValueError("视频编号无效，请重新选择版本")


def _space(path: Path) -> None:
    if shutil.disk_usage(path).free < 6 * _GIB:
        raise MediaError("storage", "本机存储空间不足，请释放空间后重试")


def _run(cmd, message, *, timeout=300, env=None, cwd=None, source=False):
    """Bound command runtime and never forward signed URLs/paths to the UI."""
    try:
        proc = subprocess.run(
            cmd,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            env=env,
            cwd=cwd,
            timeout=timeout,
            check=False,
        )
    except subprocess.TimeoutExpired:
        if source:
            raise MediaError("network", "获取歌曲超时，请检查主机网络后重试") from None
        raise MediaError("processing", message + "，任务超时") from None
    except (FileNotFoundError, PermissionError):
        raise MediaError("dependency", "主机无法启动所需工具，请检查安装和运行权限") from None
    if proc.returncode:
        if proc.returncode == 75 and not source:
            raise MediaError("model_busy", "主机暂时没有足够资源分离人声，请稍后重试")
        failure = _failure(proc.stderr, message, source)
        _LOG.warning("Media task failed (%s, %s)", failure.code, proc.returncode)
        raise failure
    return proc.stdout


def _probe(file: Path, kind: str) -> dict:
    raw = _run(
        [
            "ffprobe",
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-select_streams",
            kind + ":0",
            "-show_entries",
            "stream=duration,codec_name,channels,pix_fmt,start_time,width,height",
            "-of",
            "json",
            file,
        ],
        "无法读取音视频，请重试或换一个版本",
        timeout=20,
    )
    try:
        info = json.loads(raw)["streams"][0]
        info["duration"] = float(info["duration"])
        if not math.isfinite(info["duration"]) or info["duration"] <= 0:
            raise ValueError
        return info
    except (ValueError, KeyError, TypeError, IndexError) as e:
        raise MediaError("processing", "这个版本缺少可用的画面或音频") from e


def _ready(folder: Path) -> bool:
    try:
        meta = json.loads((folder / "metadata.json").read_text(encoding="utf-8"))
        if meta["id"] != folder.name or not 0 < float(meta["duration"]) <= 902:
            return False
        for name in _REQUIRED[:2] if meta.get("kind") == "伴奏" else _REQUIRED:
            path = folder / name
            size = path.stat().st_size
            if path.is_symlink() or not path.is_file() or not size or size != meta["sizes"][name]:
                return False
        return not meta.get("lyrics") or _has_captions(folder)
    except (OSError, ValueError, KeyError, TypeError):
        return False


def _ffmpeg(*args) -> None:
    _run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-n",
            *args[:-1],
            "-movflags",
            "+faststart",
            args[-1],
        ],
        "视频处理失败，请换一个版本",
        timeout=900,
    )


def _original(src: Path, dst: Path) -> float:
    video = _probe(src, "v")
    audio = _probe(src, "a")
    if max(video["duration"], audio["duration"]) > 900:
        raise MediaError("unavailable", "该视频超过 15 分钟，请选择单曲版本")
    if abs(video["duration"] - audio["duration"]) > 2:
        raise MediaError("processing", "音视频时长不匹配，请换一个版本")
    can_copy = (
        video["codec_name"] == "h264"
        and video["pix_fmt"] == "yuv420p"
        and video["height"] <= 1080
        and video["width"] <= 1920
    )
    picture = (
        ["-c:v", "copy"]
        if can_copy
        else [
            "-vf",
            "scale=w='min(1920,iw)':h='min(1080,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "19",
            "-threads",
            "4",
        ]
    )
    sound = (
        ["-c:a", "copy"]
        if audio["codec_name"] == "aac" and audio["channels"] == 2
        else ["-ac", "2", "-c:a", "aac", "-b:a", "192k"]
    )
    _ffmpeg(
        "-protocol_whitelist",
        "file,pipe",
        "-i",
        src,
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        *picture,
        *sound,
        dst,
    )
    return _probe(dst, "a")["duration"]


def _mix(work: Path, stems: Path, duration: float) -> None:
    quad = stems / "karaoke.m4a"
    vocals = stems / "vocals.m4a"
    for src, channels in [(quad, 4), (vocals, 2)]:
        audio = _probe(src, "a")
        if audio.get("channels") != channels:
            raise MediaError("processing", "伴奏声道异常，请重新分离人声")
        if abs(audio["duration"] - duration) > 0.25:
            raise MediaError("processing", "伴奏与当前视频时长不匹配")
    # A normal downmix of the source quad would put the voice back into the mix.
    _ffmpeg(
        "-i",
        work / "original.mp4",
        "-i",
        quad,
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-c:v",
        "copy",
        "-af",
        "pan=stereo|c0=c0|c1=c1",
        "-c:a",
        "aac",
        "-b:a",
        "192k",
        work / "instrumental.mp4",
    )
    shutil.copyfile(vocals, work / "vocals.m4a")
    instrumental = _probe(work / "instrumental.mp4", "a")
    if instrumental["channels"] != 2 or abs(instrumental["duration"] - duration) > 0.20:
        raise MediaError("processing", "伴奏校验失败，请重试")


def _has_captions(folder: Path) -> bool:
    return any((folder / name).is_file() for name in ("lyrics.ass", "lyrics.lrc"))


def _reuse_stereo(work: Path) -> None:
    src, dst = work / "original.mp4", work / "instrumental.mp4"
    try:
        os.link(src, dst)
    except OSError:  # e.g. a portable exFAT volume
        shutil.copyfile(src, dst)


def _audio_video(source: Path, dst: Path) -> float:
    """Give an audio track a dark 16:9 backing, leaving lyrics to the TV."""
    duration = _probe(source, "a")["duration"]
    if duration > 900:
        raise MediaError("unavailable", "该音频超过 15 分钟，请选择单曲版本")
    # Loop a single quiet frame, matching the warm corner of the TV lobby.
    # Explicit mapping discards cover art and any unrelated embedded tracks.
    background = (
        "gradients=s=1280x720:r=24:c0=0x482523:c1=0x101012:"
        "x0=1100:y0=640:x1=340:y1=370:t=radial:d=0.02,"
        "format=yuv420p,loop=loop=-1:size=1:start=0"
    )
    _ffmpeg(
        "-protocol_whitelist",
        "file,pipe",
        "-i",
        source,
        "-f",
        "lavfi",
        "-i",
        background,
        "-map",
        "1:v:0",
        "-map",
        "0:a:0",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-c:v",
        "libx264",
        "-threads",
        "4",
        "-preset",
        "veryfast",
        "-tune",
        "stillimage",
        "-g",
        "48",
        "-pix_fmt",
        "yuv420p",
        "-ac",
        "2",
        "-ar",
        "44100",
        "-c:a",
        "aac",
        "-b:a",
        "192k",
        "-t",
        str(duration),
        dst,
    )
    duration = _probe(dst, "a")["duration"]
    if duration > 900 or abs(_probe(dst, "v")["duration"] - duration) > 0.25:
        raise MediaError("processing", "音频时长异常，请换一个版本")
    return duration


def local_audio(source: Path, work: Path, instrumental: bool) -> float:
    """Prepare a local file without reaching the search, download or lyric routes."""
    if not instrumental and not Path(__file__).with_name("media_worker.py").is_file():
        raise MediaError("dependency", "请导入标有 [backing] 或 [伴奏] 的文件")
    convert = _audio_video if source.suffix.lower() in AUDIO_EXTENSIONS else _original
    duration = convert(source, work / "original.mp4")
    if instrumental:
        _reuse_stereo(work)
    else:
        _space(work)
        stems = _separate(work, offline=True)
        _mix(work, stems, duration)
    return duration


def _publish(work: Path, dest: Path, meta: dict) -> None:
    files = [*_REQUIRED, "lyrics.ass", "lyrics.lrc"]
    needed = _REQUIRED[:2] if meta.get("kind") == "伴奏" else _REQUIRED
    meta["sizes"] = {name: (work / name).stat().st_size for name in needed}
    meta["lyrics"] = _has_captions(work)
    (work / "metadata.json").write_text(json.dumps(meta, ensure_ascii=False), encoding="utf-8")
    dest.mkdir(mode=0o700, exist_ok=True)
    marker = dest / "metadata.json"
    marker.unlink(missing_ok=True)
    for name in files:
        staged = work / name
        if staged.is_file():
            staged.replace(dest / name)
    (work / "metadata.json").replace(marker)


