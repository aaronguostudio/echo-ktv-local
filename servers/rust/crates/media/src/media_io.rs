use serde_json::{Map, Value, json};
use std::ffi::{CString, OsString};
use std::fs::{self, DirBuilder};
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub type MediaErr = (String, String);

pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "flac", "wav"];
pub const SUPPORTED_EXTENSIONS: &[&str] = &["mp3", "m4a", "flac", "wav", "mp4", "m4v", "mov"];
const REQUIRED_ALL: &[&str] = &["original.mp4", "instrumental.mp4", "vocals.m4a"];
const REQUIRED_BACKING: &[&str] = &["original.mp4", "instrumental.mp4"];
const SIX_GIB: u128 = 6u128 << 30;

pub fn err(code: &str, msg: &str) -> MediaErr {
    (code.to_string(), msg.to_string())
}

pub fn storage_io_err<E>(_: E) -> MediaErr {
    err("storage", "无法读写本机文件，请检查权限和剩余空间")
}

pub fn ext_lower(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
}

pub fn is_audio_ext(path: &Path) -> bool {
    ext_lower(path).is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.as_str()))
}

pub fn is_supported_ext(path: &Path) -> bool {
    ext_lower(path).is_some_and(|e| SUPPORTED_EXTENSIONS.contains(&e.as_str()))
}

pub fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

pub fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
}

pub fn resolve_prefix(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    let mut tail = Vec::new();
    let mut cur = normalized.as_path();
    loop {
        if let Ok(mut out) = fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                cur = parent;
            }
            _ => return normalized,
        }
    }
}

fn is_mount_point(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return false;
    }
    let Some(parent) = path.parent() else {
        return true;
    };
    fs::metadata(parent).is_ok_and(|pm| meta.dev() != pm.dev() || meta.ino() == pm.ino())
}

pub fn check_volume(root: &Path) -> Result<(), MediaErr> {
    let resolved = resolve_prefix(root);
    let mut comps = resolved.components();
    if let (Some(Component::RootDir), Some(Component::Normal(first)), Some(Component::Normal(vol))) =
        (comps.next(), comps.next(), comps.next())
        && first == "Volumes"
        && !is_mount_point(&Path::new("/Volumes").join(vol))
    {
        return Err(err("storage_offline", "请接回原来的曲库硬盘"));
    }
    Ok(())
}

pub fn check_storage(root: &Path, storage_ok: &dyn Fn() -> bool) -> Result<(), MediaErr> {
    if !storage_ok() {
        return Err(err("storage_offline", "请接回原来的曲库硬盘"));
    }
    check_volume(root)?;
    if is_symlink(root) {
        return Err(storage_io_err(()));
    }
    Ok(())
}

pub fn report_stage(
    root: &Path,
    msg: &str,
    stage: &dyn Fn(&str),
    storage_ok: &dyn Fn() -> bool,
) -> Result<(), MediaErr> {
    check_storage(root, storage_ok)?;
    stage(msg);
    Ok(())
}

pub fn ensure_dir_700(path: &Path) -> Result<(), MediaErr> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        return if meta.file_type().is_symlink() || !meta.is_dir() {
            Err(storage_io_err(()))
        } else {
            Ok(())
        };
    }
    DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(path)
        .map_err(storage_io_err)
}

pub fn check_space(path: &Path) -> Result<(), MediaErr> {
    let c_path = CString::new(path.as_os_str().as_bytes()).map_err(storage_io_err)?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return Err(storage_io_err(()));
    }
    let block = if stat.f_frsize != 0 {
        stat.f_frsize as u128
    } else {
        stat.f_bsize as u128
    };
    if (stat.f_bavail as u128).saturating_mul(block) < SIX_GIB {
        return Err(err("storage", "本机存储空间不足，请释放空间后重试"));
    }
    Ok(())
}

pub struct CmdOutput {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub fn run_command_raw(
    program: &str,
    args: &[OsString],
    timeout_secs: u64,
) -> Result<CmdOutput, Result<ErrorKind, ()>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Ok(e.kind()))?;
    let (mut out_pipe, mut err_pipe) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let out_h = thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out_pipe.read_to_end(&mut b);
        b
    });
    let err_h = thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err_pipe.read_to_end(&mut b);
        b
    });
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let (stdout, stderr) = (
        out_h.join().unwrap_or_default(),
        err_h.join().unwrap_or_default(),
    );
    status
        .map(|st| CmdOutput {
            code: st.code(),
            stdout,
            stderr,
        })
        .ok_or(Err(()))
}

fn classify_tool_failure(stderr: &[u8], message: &str) -> MediaErr {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if has(&[
        "no space left",
        "disk quota exceeded",
        "read-only file system",
        "permission denied",
    ]) {
        return err("storage", "请检查主机的存储空间和写入权限");
    }
    if has(&[
        "no module named",
        "ffmpeg not found",
        "ffprobe not found",
        "ffmpeg is not installed",
        "no such option:",
    ]) {
        return err("dependency", "主机缺少所需工具或版本不兼容，请检查安装");
    }
    err("processing", message)
}

fn run_tool(
    prog: &str,
    args: &[OsString],
    message: &str,
    timeout: u64,
) -> Result<Vec<u8>, MediaErr> {
    match run_command_raw(prog, args, timeout) {
        Ok(out) if out.code == Some(0) => Ok(out.stdout),
        Ok(out) => Err(classify_tool_failure(&out.stderr, message)),
        Err(Ok(ErrorKind::NotFound | ErrorKind::PermissionDenied)) => Err(err(
            "dependency",
            "主机无法启动所需工具，请检查安装和运行权限",
        )),
        Err(Ok(_)) => Err(err("processing", message)),
        Err(Err(())) => Err(err("processing", &format!("{message}，任务超时"))),
    }
}

fn os_args(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

pub struct StreamInfo {
    pub duration: f64,
    pub codec_name: Option<String>,
    pub channels: Option<i64>,
    pub pix_fmt: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

pub fn probe(file: &Path, kind: &str) -> Result<StreamInfo, MediaErr> {
    let select = format!("{kind}:0");
    let mut args = os_args(&[
        "-v",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-select_streams",
        &select,
        "-show_entries",
        "stream=duration,codec_name,channels,pix_fmt,start_time,width,height",
        "-of",
        "json",
    ]);
    args.push(file.as_os_str().to_os_string());
    let raw = run_tool("ffprobe", &args, "无法读取音视频，请重试或换一个版本", 20)?;
    let bad = || err("processing", "这个版本缺少可用的画面或音频");
    let parsed: Value = serde_json::from_slice(&raw).map_err(|_| bad())?;
    let stream = parsed
        .get("streams")
        .and_then(|s| s.as_array())
        .and_then(|a| a.first())
        .ok_or_else(bad)?;
    let duration = stream
        .get("duration")
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or_else(bad)?;
    Ok(StreamInfo {
        duration,
        codec_name: stream
            .get("codec_name")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        channels: stream.get("channels").and_then(|v| v.as_i64()),
        pix_fmt: stream
            .get("pix_fmt")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        width: stream.get("width").and_then(|v| v.as_i64()),
        height: stream.get("height").and_then(|v| v.as_i64()),
    })
}

fn run_ffmpeg(middle: &[OsString], dst: &Path) -> Result<(), MediaErr> {
    let mut args = os_args(&["-nostdin", "-v", "error", "-xerror", "-n"]);
    args.extend_from_slice(middle);
    args.extend(os_args(&["-movflags", "+faststart"]));
    args.push(dst.as_os_str().to_os_string());
    run_tool("ffmpeg", &args, "视频处理失败，请换一个版本", 900)?;
    Ok(())
}

fn original(src: &Path, dst: &Path) -> Result<f64, MediaErr> {
    let (video, audio) = (probe(src, "v")?, probe(src, "a")?);
    if video.duration.max(audio.duration) > 900.0 {
        return Err(err("unavailable", "该视频超过 15 分钟，请选择单曲版本"));
    }
    if (video.duration - audio.duration).abs() > 2.0 {
        return Err(err("processing", "音视频时长不匹配，请换一个版本"));
    }
    let can_copy = video.codec_name.as_deref() == Some("h264")
        && video.pix_fmt.as_deref() == Some("yuv420p")
        && video.height.unwrap_or(i64::MAX) <= 1080
        && video.width.unwrap_or(i64::MAX) <= 1920;
    let mut args = os_args(&["-protocol_whitelist", "file,pipe", "-i"]);
    args.push(src.as_os_str().to_os_string());
    args.extend(os_args(&[
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
    ]));
    if can_copy {
        args.extend(os_args(&["-c:v", "copy"]));
    } else {
        args.extend(os_args(&[
            "-vf", "scale=w='min(1920,iw)':h='min(1080,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2",
            "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "veryfast", "-crf", "19", "-threads", "4",
        ]));
    }
    if audio.codec_name.as_deref() == Some("aac") && audio.channels == Some(2) {
        args.extend(os_args(&["-c:a", "copy"]));
    } else {
        args.extend(os_args(&["-ac", "2", "-c:a", "aac", "-b:a", "192k"]));
    }
    run_ffmpeg(&args, dst)?;
    Ok(probe(dst, "a")?.duration)
}

fn audio_video(source: &Path, dst: &Path) -> Result<f64, MediaErr> {
    let duration = probe(source, "a")?.duration;
    if duration > 900.0 {
        return Err(err("unavailable", "该音频超过 15 分钟，请选择单曲版本"));
    }
    let bg = "gradients=s=1280x720:r=24:c0=0x482523:c1=0x101012:x0=1100:y0=640:x1=340:y1=370:t=radial:d=0.02,format=yuv420p,loop=loop=-1:size=1:start=0";
    let dur_str = format!("{duration}");
    let mut args = os_args(&["-protocol_whitelist", "file,pipe", "-i"]);
    args.push(source.as_os_str().to_os_string());
    args.extend(os_args(&[
        "-f",
        "lavfi",
        "-i",
        bg,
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
        &dur_str,
    ]));
    run_ffmpeg(&args, dst)?;
    let (out_a, out_v) = (probe(dst, "a")?.duration, probe(dst, "v")?.duration);
    if out_a > 900.0 || (out_v - out_a).abs() > 0.25 {
        return Err(err("processing", "音频时长异常，请换一个版本"));
    }
    Ok(out_a)
}

pub fn local_audio(source: &Path, work: &Path, instrumental: bool) -> Result<f64, MediaErr> {
    if !instrumental {
        return Err(err("dependency", "请导入标有 [backing] 或 [伴奏] 的文件"));
    }
    let dst = work.join("original.mp4");
    let duration = if is_audio_ext(source) {
        audio_video(source, &dst)?
    } else {
        original(source, &dst)?
    };
    let inst = work.join("instrumental.mp4");
    if fs::hard_link(&dst, &inst).is_err() {
        fs::copy(&dst, &inst).map_err(storage_io_err)?;
    }
    Ok(duration)
}

pub fn has_captions(folder: &Path) -> bool {
    ["lyrics.ass", "lyrics.lrc"]
        .iter()
        .any(|n| is_regular_file(&folder.join(n)))
}

pub fn ready(folder: &Path) -> bool {
    let marker = folder.join("metadata.json");
    if is_symlink(folder) || !is_regular_file(&marker) {
        return false;
    }
    let Ok(meta) = fs::read(&marker)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .ok_or(())
    else {
        return false;
    };
    if meta.get("id").and_then(|v| v.as_str()) != folder.file_name().and_then(|s| s.to_str()) {
        return false;
    }
    let Some(dur) = meta.get("duration").and_then(|v| v.as_f64()) else {
        return false;
    };
    if !dur.is_finite() || dur <= 0.0 || dur > 902.0 {
        return false;
    }
    let needed = if meta.get("kind").and_then(|v| v.as_str()) == Some("伴奏") {
        REQUIRED_BACKING
    } else {
        REQUIRED_ALL
    };
    let Some(sizes) = meta.get("sizes").and_then(|v| v.as_object()) else {
        return false;
    };
    for &name in needed {
        let Ok(st) = fs::symlink_metadata(folder.join(name)) else {
            return false;
        };
        if st.file_type().is_symlink()
            || !st.file_type().is_file()
            || st.len() == 0
            || sizes.get(name).and_then(|v| v.as_u64()) != Some(st.len())
        {
            return false;
        }
    }
    !meta
        .get("lyrics")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || has_captions(folder)
}

pub fn publish(work: &Path, dest: &Path, meta: &mut Map<String, Value>) -> Result<(), MediaErr> {
    let needed = if meta.get("kind").and_then(|v| v.as_str()) == Some("伴奏") {
        REQUIRED_BACKING
    } else {
        REQUIRED_ALL
    };
    let mut sizes = Map::new();
    for &name in needed {
        sizes.insert(
            name.to_string(),
            json!(fs::metadata(work.join(name)).map_err(storage_io_err)?.len()),
        );
    }
    meta.insert("sizes".to_string(), Value::Object(sizes));
    meta.insert("lyrics".to_string(), json!(has_captions(work)));
    let meta_bytes = serde_json::to_vec(&Value::Object(meta.clone())).map_err(storage_io_err)?;
    fs::write(work.join("metadata.json"), meta_bytes).map_err(storage_io_err)?;

    ensure_dir_700(dest)?;
    let marker = dest.join("metadata.json");
    let _ = fs::remove_file(&marker);
    for name in [
        "original.mp4",
        "instrumental.mp4",
        "vocals.m4a",
        "lyrics.ass",
        "lyrics.lrc",
    ] {
        let staged = work.join(name);
        if is_regular_file(&staged) {
            fs::rename(&staged, dest.join(name)).map_err(storage_io_err)?;
        }
    }
    fs::rename(work.join("metadata.json"), marker).map_err(storage_io_err)
}
