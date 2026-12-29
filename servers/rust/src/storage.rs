//! Pair the removable library with one room. Never create a missing half of a pair.
use crate::room::State;
use crate::{Fault, OFFLINE, Result, number, text, token};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// The sorted view belongs to exactly one snapshot. Expensive sorting happens
/// outside the playback lock. Every insertion invalidates only this snapshot.
#[derive(Default)]
pub struct Tracks {
    by_id: HashMap<String, Value>,
    order: std::sync::OnceLock<Vec<Value>>,
}
impl Tracks {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn insert(&mut self, id: String, song: Value) {
        self.order.take();
        self.by_id.insert(id, song);
    }
    pub(crate) fn ordered(&self, build: impl FnOnce() -> Vec<Value>) -> &[Value] {
        self.order.get_or_init(build)
    }
}
impl Clone for Tracks {
    fn clone(&self) -> Self {
        Self {
            by_id: self.by_id.clone(),
            ..Self::default()
        }
    }
}
impl PartialEq for Tracks {
    fn eq(&self, other: &Self) -> bool {
        self.by_id == other.by_id
    }
}
impl std::ops::Deref for Tracks {
    type Target = HashMap<String, Value>;
    fn deref(&self) -> &Self::Target {
        &self.by_id
    }
}

pub struct Store {
    pub data: PathBuf,
    pub media: PathBuf,
    identity: String,
    _writer: File,
}

fn marker(path: &Path) -> Result<Option<String>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && m.len() == 32 => {}
        _ => return Err(OFFLINE),
    }
    let mut id = String::new();
    File::open(path)
        .map_err(|_| OFFLINE)?
        .take(33)
        .read_to_string(&mut id)
        .map_err(|_| OFFLINE)?;
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(OFFLINE);
    }
    Ok(Some(id))
}

fn new_marker(path: &Path, id: &str) -> Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(id.as_bytes())?;
    file.sync_all()?;
    Ok(())
}
fn valid_id(key: &str) -> bool {
    (key.len() == 11
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
        || (key.starts_with("BV1")
            && key.len() == 12
            && key.bytes().all(|b| b.is_ascii_alphanumeric()))
}
pub fn regular(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
}

#[cfg(target_os = "macos")]
fn check_mount(path: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    // Resolve only the existing prefix. A missing /Volumes/Name must not become a directory.
    let abs = std::path::absolute(path)?;
    if let Ok(suffix) = abs.strip_prefix("/Volumes")
        && let Some(name) = suffix.iter().next()
    {
        let root = Path::new("/Volumes");
        let volume = root.join(name);
        if volume.metadata().map_err(|_| OFFLINE)?.dev() == root.metadata()?.dev() {
            return Err(OFFLINE);
        }
    }
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn check_mount(_: &Path) -> Result<()> {
    Ok(())
}

impl Store {
    pub fn open(data: PathBuf, media: PathBuf) -> Result<(Self, State)> {
        check_mount(&data)?;
        check_mount(&media)?;
        let left = data.join(".echo-room-id");
        let right = media.join(".echo-library-id");
        let file = data.join("room.json");
        let read_state = || -> Result<State> {
            Ok(match fs::read(&file) {
                Ok(raw) => serde_json::from_slice(&raw)
                    .map_err(|_| Fault(500, "无法读取房间记录，已保留原文件"))?,
                Err(e) if e.kind() == ErrorKind::NotFound => State::default(),
                Err(e) => return Err(e.into()),
            })
        };
        let identity = match (marker(&left)?, marker(&right)?) {
            (Some(a), Some(b)) if a == b => a,
            (None, None) => {
                if file.exists() {
                    let state = read_state()?;
                    let mut known: Vec<_> = state
                        .items
                        .iter()
                        .map(|v| text(&v["id"]))
                        .filter(|v| valid_id(v))
                        .collect();
                    if known.is_empty() {
                        known.extend(
                            state
                                .favorites
                                .iter()
                                .chain(&state.history)
                                .map(String::as_str)
                                .filter(|v| valid_id(v)),
                        )
                    }
                    if !media.is_dir()
                        || (!known.is_empty()
                            && !known
                                .iter()
                                .any(|id| regular(&media.join(id).join("metadata.json"))))
                    {
                        return Err(OFFLINE);
                    }
                }
                fs::create_dir_all(&data)?;
                fs::create_dir_all(&media)?;
                let id = token::<16>();
                new_marker(&left, &id)?;
                if let Err(e) = new_marker(&right, &id) {
                    if marker(&left)?.as_deref() == Some(&id) {
                        let _ = fs::remove_file(&left);
                    }
                    return Err(e);
                }
                id
            }
            _ => return Err(OFFLINE),
        };
        let writer = OpenOptions::new()
            .create(true)
            .append(true)
            .open(data.join(".echo-writer"))?;
        writer
            .try_lock()
            .map_err(|_| Fault(409, "Room already in use. Stop its current host first."))?;
        // Read the authoritative snapshot only after acquiring the cross-engine lock.
        let state = read_state()?;
        let store = Self {
            data,
            media,
            identity,
            _writer: writer,
        };
        store.check()?;
        for dir in [store.data.join("art"), store.media.join("待导入")] {
            if !dir.try_exists()? {
                fs::create_dir(dir)?;
            }
        }
        Ok((store, state))
    }
    pub fn check(&self) -> Result<()> {
        for file in [
            self.data.join(".echo-room-id"),
            self.media.join(".echo-library-id"),
        ] {
            if marker(&file)?.as_ref() != Some(&self.identity) {
                return Err(OFFLINE);
            }
        }
        Ok(())
    }
    pub fn save(&self, state: &State) -> Result<()> {
        self.check()?;
        let mut f = tempfile::NamedTempFile::new_in(&self.data)?;
        f.write_all(&serde_json::to_vec(state).map_err(|_| Fault(500, "无法保存房间记录"))?)?;
        // Match room.saved in the public edition. Flush file data with fsync,
        // then replace room.json atomically. Do not acknowledge a failed write.
        rustix::fs::fsync(f.as_file()).map_err(std::io::Error::from)?;
        self.check()?;
        f.persist(self.data.join("room.json"))
            .map_err(|e| e.error)?;
        Ok(())
    }
    pub fn scan(&self) -> Result<Tracks> {
        self.check()?;
        let verified: Value = fs::read(self.data.join("verified-languages.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut out = Tracks::new();
        for entry in fs::read_dir(&self.media)? {
            let id = entry?.file_name().to_string_lossy().into_owned();
            if let Some(mut info) = self.track(&id) {
                let note = &verified[&id];
                if text(&info["lang"]).is_empty()
                    && !text(&note["lang"]).is_empty()
                    && note["artist"] == info["artist"]
                    && note["title"] == info["title"]
                    && let Ok(m) = self.media.join(&id).join("instrumental.mp4").metadata()
                    && note["size"] == m.len()
                    && m.modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .is_some_and(|t| note["mtime_ns"] == t.as_nanos() as u64)
                {
                    info["lang"] = note["lang"].clone();
                }
                out.insert(id, info);
            }
        }
        self.check()?;
        Ok(out)
    }
    pub fn track(&self, id: &str) -> Option<Value> {
        if !valid_id(id) {
            return None;
        }
        let dir = self.media.join(id);
        let path = dir.join("metadata.json");
        if dir.is_symlink() || !regular(&path) {
            return None;
        }
        let item: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        if item["id"] != id {
            return None;
        }
        for name in ["original.mp4", "instrumental.mp4"] {
            let f = dir.join(name).symlink_metadata().ok()?;
            if !f.is_file() || (!item["sizes"][name].is_null() && item["sizes"][name] != f.len()) {
                return None;
            }
        }
        let lyrics = ["lyrics.ass", "lyrics.lrc"]
            .iter()
            .any(|s| regular(&dir.join(s)));
        let mut record = json!({"id":id,"title":item["title"].as_str()?.chars().take(128).collect::<String>(),
            "artist":item["artist"].as_str()?.chars().take(100).collect::<String>(),
            "duration":number(&item["duration"],0.1,86400.).ok()?,"lyrics":lyrics,
            "kind":item["kind"].as_str().unwrap_or("MV"),"embedded":item["embedded"]==true});
        if item["practice"] == true {
            record["practice"] = json!(true)
        }
        if item["lang"].is_string() {
            record["lang"] = item["lang"].clone()
        }
        if item["added"].is_i64() {
            record["added"] = item["added"].clone()
        }
        Some(record)
    }
}
