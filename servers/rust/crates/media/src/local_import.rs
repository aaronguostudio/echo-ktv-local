use crate::caption::{decode_caption_text, normalize_lrc};
use crate::media_io::{
    MediaErr, check_space, check_storage, ensure_dir_700, err, ext_lower, is_regular_file,
    is_supported_ext, is_symlink, local_audio, publish, ready, resolve_prefix, storage_io_err,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE;
use echo_timeline::has_usable_timeline;
use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};

use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tempfile::Builder;
use unicode_normalization::UnicodeNormalization;

static TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*(?:\[(?:原唱|伴奏|backing)\]|【(?:原唱|伴奏|backing)】)\s*$").unwrap()
});
static SEP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-－–—]\s+").unwrap());

pub type FileSignature = (u64, u64, u64, i128);

fn is_printable(s: &str) -> bool {
    s.chars()
        .all(|c| !c.is_control() && (!c.is_whitespace() || c == ' '))
}

pub fn labels(source: &Path) -> Result<(String, String, bool), MediaErr> {
    let hint = "文件名请用 歌手 - 歌名.mp3 或 歌手 - 歌名 [伴奏].mp4";
    let raw_stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| err("processing", hint))?;
    let stem: String = raw_stem.nfc().collect();
    let role = TAG_RE.find(&stem);
    let instrumental = role.is_some_and(|m| !m.as_str().contains("原唱"));
    let stripped = TAG_RE.replace(&stem, "");
    let parts: Vec<&str> = SEP_RE.splitn(&stripped, 2).collect();
    if parts.len() != 2
        || parts
            .iter()
            .any(|p| p.trim().is_empty() || !is_printable(p))
    {
        return Err(err("processing", hint));
    }
    let artist = echo_lookup::simplified(parts[0].trim());
    let title = echo_lookup::simplified(parts[1].trim());
    Ok((artist, title, instrumental))
}

pub fn signature(path: &Path) -> std::io::Result<FileSignature> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mtime_ns = (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128);
    Ok((meta.dev(), meta.ino(), meta.size(), mtime_ns))
}

pub fn identity(source: &Path, instrumental: bool) -> Result<(String, String), MediaErr> {
    let mut file = File::open(source).map_err(storage_io_err)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf).map_err(storage_io_err)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let domain: &[u8] = if instrumental {
        b"accompaniment"
    } else {
        b"vocal"
    };
    let mut key_hasher = Sha256::new();
    key_hasher.update(domain);
    key_hasher.update(digest);
    let vid = format!("L{}", &URL_SAFE.encode(key_hasher.finalize())[..10]);
    Ok((vid, hex::encode(digest)))
}

fn sidecars(source: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for suffix in ["ass", "lrc"] {
        for ext in [suffix.to_string(), suffix.to_ascii_uppercase()] {
            let candidate = source.with_extension(&ext);
            if is_regular_file(&candidate) {
                found.push(candidate);
                break;
            }
        }
    }
    found
}

fn stage_captions(
    sources: &[PathBuf],
    work: &Path,
    duration: f64,
) -> Result<Vec<PathBuf>, MediaErr> {
    let mut valid = Vec::new();
    let mut last_err: Option<MediaErr> = None;
    for current in sources {
        let Some(ext) = ext_lower(current) else {
            continue;
        };
        let staged = work.join(format!("lyrics.{ext}"));
        let Ok(stamp) = signature(current) else {
            continue;
        };
        if stamp.2 > 2_000_000 {
            last_err = Some(err(
                "processing",
                "歌词文件超过 2 MB，请另存为较小的 UTF-8 字幕",
            ));
            continue;
        }
        let bytes = fs::read(current).map_err(storage_io_err)?;
        let decoded = match decode_caption_text(&bytes) {
            Ok(t) => t,
            Err(e) => {
                let _ = fs::remove_file(&staged);
                last_err = Some(e);
                continue;
            }
        };
        if is_symlink(current) || signature(current).ok() != Some(stamp) {
            return Err(err("unavailable", "歌词仍在拷贝中，请稍后重试"));
        }
        let text = if ext == "lrc" {
            normalize_lrc(&decoded)
        } else {
            decoded
        };
        if !has_usable_timeline(&ext, &text, duration) {
            let _ = fs::remove_file(&staged);
            last_err = Some(err(
                "processing",
                "同名歌词没有可用时间轴，请检查歌词后重试",
            ));
            continue;
        }
        fs::write(&staged, text.as_bytes()).map_err(storage_io_err)?;
        valid.push(staged);
    }
    if valid.is_empty()
        && let Some(e) = last_err
    {
        return Err(e);
    }
    Ok(valid)
}

fn protected(folder: &Path) -> bool {
    fs::read_dir(folder).ok().is_some_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("lyrics.")
        })
    })
}

pub(crate) fn publish_missing_with_hook<F>(
    folder: &Path,
    meta: &Value,
    valid: &[PathBuf],
    updated: &Path,
    root: &Path,
    storage_ok: &dyn Fn() -> bool,
    replace_marker: F,
) -> Result<bool, MediaErr>
where
    F: FnOnce(&Path, &Path) -> std::io::Result<()>,
{
    let marker = folder.join("metadata.json");
    if protected(folder) {
        return Ok(false);
    }
    let mut created: Vec<(PathBuf, u64, u64)> = Vec::new();
    let res = (|| -> Result<bool, MediaErr> {
        for staged in valid {
            let dest = folder.join(staged.file_name().ok_or_else(|| storage_io_err(()))?);
            let mut out = OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&dest)
                .map_err(storage_io_err)?;
            let st = out.metadata().map_err(storage_io_err)?;
            created.push((dest.clone(), st.dev(), st.ino()));
            out.write_all(&fs::read(staged).map_err(storage_io_err)?)
                .map_err(storage_io_err)?;
        }
        if is_symlink(&marker) {
            return Err(err("storage", "已有记录发生变化，请重新导入"));
        }
        let current_meta: Value = fs::read(&marker)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| err("storage", "已有记录发生变化，请重新导入"))?;
        if &current_meta != meta {
            return Err(err("storage", "已有记录发生变化，请重新导入"));
        }
        check_storage(root, storage_ok)?;
        replace_marker(updated, &marker).map_err(storage_io_err)?;
        Ok(true)
    })();
    if res.is_err() {
        for (dest, dev, ino) in &created {
            if let Ok(st) = fs::symlink_metadata(dest)
                && st.dev() == *dev
                && st.ino() == *ino
            {
                let _ = fs::remove_file(dest);
            }
        }
    }
    res
}

fn add_missing(
    source: &Path,
    folder: &Path,
    meta: &Value,
    initial: FileSignature,
    root: &Path,
    storage_ok: &dyn Fn() -> bool,
) -> Result<bool, MediaErr> {
    if meta
        .get("lyrics")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || protected(folder)
    {
        return Ok(false);
    }
    let sources = sidecars(source);
    if sources.is_empty() {
        return Ok(false);
    }
    check_storage(root, storage_ok)?;
    let parent = folder.parent().ok_or_else(|| storage_io_err(()))?;
    let tmp = Builder::new()
        .prefix(".local-")
        .tempdir_in(parent)
        .map_err(storage_io_err)?;
    let duration = meta
        .get("duration")
        .and_then(|v| v.as_f64())
        .ok_or_else(|| err("storage", "已有记录发生变化，请重新导入"))?;
    let valid = stage_captions(&sources, tmp.path(), duration)?;
    let mut updated_obj = meta
        .as_object()
        .cloned()
        .ok_or_else(|| err("storage", "已有记录发生变化，请重新导入"))?;
    updated_obj.insert("lyrics".to_string(), json!(true));
    let updated_path = tmp.path().join("metadata.json");
    let bytes = serde_json::to_vec(&Value::Object(updated_obj)).map_err(storage_io_err)?;
    fs::write(&updated_path, bytes).map_err(storage_io_err)?;
    if is_symlink(source) || signature(source).ok() != Some(initial) {
        return Err(err(
            "unavailable",
            "导入时源文件发生变化，请等拷贝完成后重试",
        ));
    }
    publish_missing_with_hook(
        folder,
        meta,
        &valid,
        &updated_path,
        root,
        storage_ok,
        |a, b| fs::rename(a, b),
    )
}

fn existing(target: &Path, digest: &str, kind: &str) -> Result<Value, MediaErr> {
    let collision = "本地编号冲突，未替换已有歌曲";
    let marker = target.join("metadata.json");
    if is_symlink(target) || is_symlink(&marker) || !is_regular_file(&marker) {
        return Err(err("storage", collision));
    }
    let meta: Value = fs::read(&marker)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .ok_or_else(|| err("storage", collision))?;
    let valid = meta.is_object()
        && meta.get("local").and_then(|v| v.as_bool()) == Some(true)
        && meta.get("artist").and_then(|v| v.as_str()).is_some()
        && meta.get("title").and_then(|v| v.as_str()).is_some()
        && meta.get("source_sha256").and_then(|v| v.as_str()) == Some(digest)
        && meta.get("kind").and_then(|v| v.as_str()) == Some(kind);
    if !valid {
        return Err(err("storage", collision));
    }
    if !ready(target) {
        return Err(err("storage", "已有文件不完整，请检查媒体硬盘"));
    }
    Ok(meta)
}

fn acquire_lock(path: &Path) -> Result<File, MediaErr> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(storage_io_err)?;
    file.lock().map_err(storage_io_err)?;
    Ok(file)
}

pub fn import_file(
    source: &Path,
    root: &Path,
    practice: bool,
    storage_ok: &dyn Fn() -> bool,
) -> Result<String, MediaErr> {
    check_storage(root, storage_ok)?;
    if !is_supported_ext(source) || !is_regular_file(source) {
        return Err(err(
            "processing",
            "请使用本机 MP4、M4V、MOV、MP3、M4A、FLAC 或 WAV 文件",
        ));
    }
    let (artist, title, instrumental) = labels(source)?;
    if !instrumental {
        return Err(err("dependency", "请导入标有 [backing] 或 [伴奏] 的文件"));
    }
    let resolved_source = fs::canonicalize(source).map_err(storage_io_err)?;
    let initial = signature(&resolved_source).map_err(storage_io_err)?;
    let (vid, digest) = identity(&resolved_source, instrumental)?;
    let resolved_root = resolve_prefix(root);
    if !resolved_source.starts_with(&resolved_root) {
        ensure_dir_700(&resolved_root)?;
    }
    let folder = resolved_root.join(&vid);
    let kind = "伴奏";
    let locks = resolved_root.join(".locks");
    ensure_dir_700(&locks)?;
    let _guard = acquire_lock(&locks.join(&vid))?;

    if folder.exists() || is_symlink(&folder) {
        let prev = existing(&folder, &digest, kind)?;
        let same_song = prev.get("artist").and_then(|v| v.as_str()) == Some(artist.as_str())
            && prev.get("title").and_then(|v| v.as_str()) == Some(title.as_str());
        if same_song {
            let _ = add_missing(&resolved_source, &folder, &prev, initial, root, storage_ok)?;
        }
        return Ok(vid);
    }

    check_storage(root, storage_ok)?;
    check_space(&resolved_root)?;
    let tmp = Builder::new()
        .prefix(".local-")
        .tempdir_in(&resolved_root)
        .map_err(storage_io_err)?;
    let work = tmp.path().join("work");
    ensure_dir_700(&work)?;
    let duration = local_audio(&resolved_source, &work, instrumental)?;
    let _ = stage_captions(&sidecars(&resolved_source), &work, duration)?;
    if is_symlink(&resolved_source) || signature(&resolved_source).ok() != Some(initial) {
        return Err(err(
            "unavailable",
            "导入时源文件发生变化，请等拷贝完成后重试",
        ));
    }

    let mut meta = Map::from_iter([
        ("id".into(), json!(vid)),
        ("artist".into(), json!(artist)),
        ("title".into(), json!(title)),
        ("kind".into(), json!(kind)),
        ("duration".into(), json!(duration)),
        ("local".into(), json!(true)),
        ("source_sha256".into(), json!(digest)),
    ]);
    if practice {
        meta.insert("practice".into(), json!(true));
    }
    let staging = tmp.path().join(&vid);
    publish(&work, &staging, &mut meta)?;
    if !ready(&staging) {
        return Err(err("storage", "媒体未完整写入，请检查存储空间"));
    }
    check_storage(root, storage_ok)?;
    if folder.exists() || is_symlink(&folder) {
        return Err(err("storage", "媒体编号冲突，未覆盖其他版本"));
    }
    fs::rename(&staging, &folder).map_err(storage_io_err)?;
    Ok(vid)
}
