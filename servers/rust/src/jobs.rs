//! One bounded media worker. room.json is the job queue, including across reboots.
use crate::{
    Fault, Result, field,
    room::{Room, State},
    storage::Tracks,
    text, token,
};
use echo_lookup::{folded, match_rows};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    time::Duration,
};

pub type Shared = Arc<Mutex<Room>>;
pub fn lock(room: &Shared) -> std::sync::MutexGuard<'_, Room> {
    room.lock().expect("room lock")
}

pub fn practice() -> Value {
    json!({"id":"EchoTrial01","source":"practice","title":"灯火亮起来","artist":"Echo KTV","kind":"伴奏"})
}
pub fn same(first: &Value, second: &Value) -> bool {
    ["artist", "title"].iter().all(|k| {
        let a = folded(text(&first[*k]));
        !a.is_empty() && a == folded(text(&second[*k]))
    })
}
pub fn sorted(tracks: &Tracks) -> &[Value] {
    tracks.ordered(|| {
        let mut out: Vec<_> = tracks.values().cloned().collect();
        out.sort_by(|a, b| {
            text(&a["artist"])
                .cmp(text(&b["artist"]))
                .then_with(|| text(&a["title"]).cmp(text(&b["title"])))
                .then_with(|| text(&a["id"]).cmp(text(&b["id"])))
        });
        out
    })
}
pub fn incoming(root: &Path, jobs: &[Value]) -> Vec<Value> {
    let mut rows = echo_media::entries(root);
    for x in &mut rows {
        if let Some(id) = replacement(x, jobs) {
            x["replaces"] = json!(id);
        }
    }
    rows
}
fn replacement<'a>(item: &Value, jobs: &'a [Value]) -> Option<&'a str> {
    let matching =
        |task: &&Value| task["failed"] == true && task["code"] != "reported" && same(item, task);
    let mut candidates = jobs
        .iter()
        .filter(matching)
        .filter(|j| text(&j["source"]).is_empty());
    if let Some(one) = candidates.next()
        && candidates.next().is_none()
    {
        return Some(text(&one["id"]));
    }
    let mut autos = jobs.iter().filter(matching).filter(|t| {
        t["source"] == "auto" && (text(&t["lang"]).is_empty() || t["lang"] == item["lang"])
    });
    let one = autos.next()?;
    autos.next().is_none().then(|| text(&one["id"]))
}
pub fn wish_options(
    mut wishes: Vec<Value>,
    tracks: &[Value],
    inbox: &[Value],
    flagged: &BTreeSet<String>,
) -> Value {
    for item in &mut wishes {
        let mut ready = vec![];
        let mut unknown = vec![];
        for track in tracks
            .iter()
            .filter(|s| !flagged.contains(text(&s["id"])) && same(s, item))
        {
            if !text(&item["lang"]).is_empty() && text(&track["lang"]).is_empty() {
                unknown.push(track);
            } else if text(&item["lang"]).is_empty() || track["lang"] == item["lang"] {
                ready.push(track);
            }
        }
        item["ready"] = json!(ready);
        item["unconfirmed"] = json!(unknown);
        item["incoming"] = json!(inbox.iter().filter(|s| same(s, item)).collect::<Vec<_>>());
    }
    json!({"items":wishes})
}

pub fn choices(
    index: &Path,
    song: &Value,
    tracks: &[Value],
    pending: &[Value],
    excluded: &BTreeSet<String>,
) -> Value {
    let mut out = json!({"ready":[],"incoming":[],"openSongs":[]});
    if text(&song["artist"]).is_empty() {
        return out;
    }
    let ready = |lib: &[Value]| {
        let (_, rows) = match_rows(index, "", lib, std::slice::from_ref(song));
        rows.first()
            .and_then(|r| r["ready"].as_array())
            .into_iter()
            .flatten()
            .filter(|v| !excluded.contains(text(v)))
            .cloned()
            .collect::<Vec<_>>()
    };
    let ids = ready(tracks);
    if !ids.is_empty() {
        out["ready"] = Value::Array(ids);
        return out;
    }
    let files: Vec<_> = pending.iter().filter(|v| same(v, song)).cloned().collect();
    let ids = ready(&files);
    if !ids.is_empty() {
        out["incoming"] = Value::Array(
            files
                .into_iter()
                .filter(|v| ids.contains(&v["id"]))
                .collect(),
        );
    } else if matches!(text(&song["lang"]), "" | "英语") {
        out["openSongs"] = Value::Array(
            echo_media::open_songs()
                .into_iter()
                .filter(|t| !excluded.contains(text(&t["id"])) && same(t, song))
                .collect(),
        )
    }
    out
}
impl Room {
    pub fn prepare(&mut self, d: &Value, files: &[Value]) -> Result<Value> {
        let id = field(d, "id", 12)?;
        let source = field(d, "source", 20)?;
        let replaces = field(d, "replaces", 12)?;
        let discard = d["discard"] == true;
        let stale = || Fault(409, "版本列表已过期，请重新选择");
        if !field(d, "choice", 40)?.is_empty() {
            return Err(stale());
        }
        if source == "practice" && id != "EchoTrial01" {
            return Err(Fault(409, "请从列表选择歌曲"));
        }
        self.change(|s, lib| {
            let old = s.jobs.iter().position(|j| j["id"] == id);
            let pending = files.iter().find(|v| v["id"] == id);
            if !replaces.is_empty()
                && (discard
                    || lib.contains_key(id)
                    || source != "inbox"
                    || pending.and_then(|p| replacement(p, &s.jobs)) != Some(replaces))
            {
                return Err(Fault(409, "这条任务已变化，请重新核对歌曲"));
            }
            if discard {
                let i = old
                    .filter(|i| s.jobs[*i]["failed"] == true)
                    .ok_or(Fault(400, "只可移除未成功的任务"))?;
                s.jobs.remove(i);
                return Ok(());
            }
            if lib.contains_key(id) {
                s.add(id, false)?;
                if let Some(i) = old
                    && s.jobs[i]["failed"] == true
                {
                    s.jobs.remove(i);
                }
                return Ok(());
            }
            if old.is_some_and(|i| s.jobs[i]["failed"] != true) {
                return Ok(());
            }
            if s.jobs.iter().filter(|j| j["failed"] != true).count() >= 12 {
                return Err(Fault(409, "准备中的歌较多，请稍后再点"));
            }
            let mut job = if let Some(i) = old {
                let x = &s.jobs[i];
                if x["retryable"] == false
                    && !(x["source"] == "inbox"
                        && x["code"] == "unavailable"
                        && pending.is_some_and(|p| p["recording"] == x["recording"]))
                {
                    return Err(Fault(409, "请移除这条记录并换版，或导入已有文件"));
                }
                x.clone()
            } else {
                match source {
                    "inbox" => pending.cloned().ok_or_else(stale)?,
                    "practice" => practice(),
                    "open" => echo_media::open_songs()
                        .into_iter()
                        .find(|v| v["id"] == id)
                        .ok_or_else(stale)?,
                    _ => return Err(Fault(409, "请从列表选择歌曲")),
                }
            };
            if !matches!(text(&job["source"]), "inbox" | "practice" | "open") {
                return Err(Fault(409, "请从列表选择歌曲"));
            }
            if let Some(obj) = job.as_object_mut() {
                for key in [
                    "code",
                    "retryable",
                    "failure",
                    "recovery",
                    "receipt",
                    "replaces",
                ] {
                    obj.remove(key);
                }
            }
            if job["source"] == "inbox" {
                job["earlier"] = Value::Array(
                    s.jobs
                        .iter()
                        .filter(|x| {
                            x["source"] == "inbox"
                                && x["failed"] == true
                                && !x["failure"].is_null()
                                && matches!(text(&x["code"]), "unavailable" | "processing")
                                && x["recording"] == job["recording"]
                                && !x["recording"].is_null()
                        })
                        .map(|x| x["failure"].clone())
                        .collect(),
                );
            }
            if !replaces.is_empty() {
                let receipt = token::<8>();
                let target = s
                    .jobs
                    .iter_mut()
                    .find(|j| j["id"] == replaces)
                    .ok_or_else(stale)?;
                target["recovery"] = json!(receipt);
                job["receipt"] = json!(receipt);
                job["replaces"] = json!(replaces);
            }
            job["stage"] = json!("等待准备");
            job["failed"] = json!(false);
            if let Some(i) = old {
                s.jobs[i] = job
            } else {
                s.jobs.push(job)
            }
            Ok(())
        })?;
        Ok(self.snapshot(false))
    }
}

fn complete(s: &mut State, job: &Value, song: &Value, added_lyrics: bool) -> Result<()> {
    let ready = text(&song["id"]);
    if s.flagged().contains(ready) {
        if let Some(j) = s.jobs.iter_mut().find(|j| j["id"] == job["id"]) {
            j["code"] = json!("reported");
            j["failed"] = json!(true);
            j["readyId"] = json!(ready);
            j["stage"] = json!("这版有报错，已暂停入队");
            j["retryable"] = json!(false);
        }
        return Ok(());
    }
    s.add(ready, false)?;
    if added_lyrics {
        *s.timing.entry(ready.into()).or_default() += 1
    }
    s.jobs.retain(|j| {
        if j["id"] == job["id"] {
            return false;
        }
        if j["failed"] != true {
            return true;
        }
        if job["receipt"].is_string()
            && j["id"] == job["replaces"]
            && j["recovery"] == job["receipt"]
            && same(j, song)
        {
            return false;
        }
        !(j["source"] == "inbox"
            && j["recording"] == job["recording"]
            && matches!(text(&j["code"]), "unavailable" | "processing")
            && job["earlier"]
                .as_array()
                .is_some_and(|v| v.contains(&j["failure"])))
    });
    Ok(())
}
fn process(shared: &Shared, job: &Value) -> Result<()> {
    let store = lock(shared).store.clone();
    let stage = |message: &str| {
        let mut r = lock(shared);
        if let Some(j) = r
            .state
            .jobs
            .iter_mut()
            .find(|j| j["id"] == job["id"] && j["failed"] != true)
        {
            j["stage"] = json!(message.chars().take(70).collect::<String>());
        }
    };
    let result = echo_media::install(
        &store.media,
        text(&job["source"]),
        text(&job["id"]),
        &stage,
        &|| store.check().is_ok(),
    )
    .and_then(|id| {
        store
            .track(&id)
            .ok_or_else(|| ("processing".into(), "视频尚未完成处理".into()))
    })
    .and_then(|s| {
        if job["source"] == "inbox" && !same(&s, job) {
            Err((
                "processing".to_owned(),
                "同一录音已用另一歌名或歌手保存，请核对原文件".to_owned(),
            ))
        } else {
            Ok(s)
        }
    });
    let mut r = lock(shared);
    r.check()?;
    let (code, hint) = match result {
        Ok(song) => {
            let id = text(&song["id"]).to_owned();
            let new_words = r
                .tracks
                .get(&id)
                .is_some_and(|prev| prev["lyrics"] != true && song["lyrics"] == true);
            match r.change(|s, _| complete(s, job, &song, new_words)) {
                Ok(()) => {
                    Arc::make_mut(&mut r.tracks).insert(id, song);
                    r.version += 1;
                    return Ok(());
                }
                Err(Fault(400, msg)) => ("processing".to_string(), msg.to_string()),
                Err(e) => return Err(e),
            }
        }
        Err(reason) => reason,
    };
    r.change(|s, _| {
        if let Some(j) = s.jobs.iter_mut().find(|j| j["id"] == job["id"]) {
            if j["source"] == "inbox" {
                j["failure"] = json!(token::<10>());
            }
            j["failed"] = json!(true);
            j["stage"] = json!(hint);
            j["code"] = json!(code);
            j["retryable"] = json!(matches!(
                code.as_str(),
                "network" | "service" | "model_busy"
            ));
        }
        Ok(())
    })
}
pub fn worker(shared: Shared) -> SyncSender<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            loop {
                let next = {
                    let mut r = lock(&shared);
                    if r.check().is_err() {
                        drop(r);
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                    r.state.jobs.iter().find(|j| j["failed"] != true).cloned()
                };
                let Some(job) = next else { break };
                if process(&shared, &job).is_err() {
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
        }
    });
    let _ = tx.try_send(());
    tx
}
