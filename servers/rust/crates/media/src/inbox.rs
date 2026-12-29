use crate::local_import::{FileSignature, import_file, labels, signature};
use crate::media_io::{
    MediaErr, check_storage, err, is_regular_file, is_supported_ext, is_symlink, report_stage,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

fn py_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if c.is_ascii() => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
        }
    }
    out.push('"');
    out
}

fn format_stamp(name: &str, sig: FileSignature) -> String {
    format!(
        "[{}, [{}, {}, {}, {}]]",
        py_json_string(name),
        sig.0,
        sig.1,
        sig.2,
        sig.3
    )
}

fn scan(root: &Path) -> Vec<(Value, PathBuf)> {
    let inbox = root.join("待导入");
    if is_symlink(&inbox) || !inbox.is_dir() {
        return Vec::new();
    }
    let Ok(read_dir) = fs::read_dir(&inbox) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') || !is_supported_ext(&path) || !is_regular_file(&path) {
            continue;
        }
        let Ok((artist, title, instrumental)) = labels(&path) else {
            continue;
        };
        if !instrumental {
            continue;
        }
        let mut sources = vec![path.clone()];
        for ext in ["lrc", "LRC", "ass", "ASS"] {
            let f = path.with_extension(ext);
            if is_regular_file(&f) {
                sources.push(f);
            }
        }
        let mut stamps = Vec::with_capacity(sources.len());
        let mut ok = true;
        for src in &sources {
            let Some(src_name) = src.file_name().and_then(|s| s.to_str()) else {
                ok = false;
                break;
            };
            let Ok(sig) = signature(src) else {
                ok = false;
                break;
            };
            stamps.push(format_stamp(src_name, sig));
        }
        if !ok || stamps.is_empty() {
            continue;
        }
        let stamp0 = &stamps[0];
        let version_json = format!("[{}]", stamps.join(", "));
        let recording = hex::encode(Sha256::digest(stamp0.as_bytes()))[..32].to_string();
        let vid = format!(
            "I{}",
            &URL_SAFE.encode(Sha256::digest(version_json.as_bytes()))[..10]
        );
        let format_str = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_uppercase();
        let title_trunc: String = title.chars().take(128).collect();
        let artist_trunc: String = artist.chars().take(100).collect();
        out.push((
            json!({
                "id": vid,
                "title": title_trunc,
                "artist": artist_trunc,
                "source": "inbox",
                "recording": recording,
                "kind": "伴奏",
                "format": format_str,
            }),
            path,
        ));
    }
    out
}

pub fn entries(root: &Path) -> Vec<Value> {
    scan(root).into_iter().map(|(v, _)| v).collect()
}

pub fn install(
    root: &Path,
    vid: &str,
    stage: &dyn Fn(&str),
    storage_ok: &dyn Fn() -> bool,
) -> Result<String, MediaErr> {
    check_storage(root, storage_ok)?;
    let Some((_, path)) = scan(root)
        .into_iter()
        .find(|(meta, _)| meta.get("id").and_then(|v| v.as_str()) == Some(vid))
    else {
        return Err(err("unavailable", "文件已移动或更新，请在待导入里重新选歌"));
    };
    report_stage(root, "准备已有伴奏", stage, storage_ok)?;
    import_file(&path, root, false, storage_ok)
}
