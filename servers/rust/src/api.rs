//! HTTP-to-room boundary. Work with immutable song lists for expensive searches.
use super::Host;
use echo_ktv_rs::{
    Fault, MISSING, Result, field,
    jobs::{self, incoming, lock},
    text,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    process::{Child, Command, Stdio},
    time::Instant,
};

#[derive(Default)]
pub struct DisplayPower(Option<(Child, Instant)>);
impl DisplayPower {
    fn stop(&mut self) {
        if let Some((mut p, _)) = self.0.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
    }
    fn reconcile(&mut self, v: &Value) {
        if v["master"] != true {
            return;
        }
        if v["paused"] == true || v["current"].is_null() {
            self.stop();
            return;
        }
        if self
            .0
            .as_ref()
            .is_none_or(|(_, at)| at.elapsed().as_secs() >= 75)
        {
            self.stop();
            if let Ok(p) = Command::new("/usr/bin/caffeinate")
                .args(["-i", "-t", "90"])
                .stdin(Stdio::null())
                .spawn()
            {
                self.0 = Some((p, Instant::now()));
            }
        }
    }
}
impl Drop for DisplayPower {
    fn drop(&mut self) {
        self.stop()
    }
}
fn source() -> Value {
    json!({"enabled":false,"blocked":false,"reason":"","core":true})
}
impl Host {
    fn capabilities(&self) -> Value {
        let mut info: Value =
            serde_json::from_str(include_str!("../../../protocol/capabilities.json"))
                .expect("shared capability defaults");
        let package: Value =
            serde_json::from_str(include_str!("../../../package.json")).expect("product version");
        info["version"] = package["version"].clone();
        info["engine"] = json!("rust");
        info["capabilities"]["websocket"] = json!(self.events.is_some());
        info
    }
    fn library(&self, rescan: bool) -> Result<Value> {
        if rescan {
            let mut published = false;
            for _ in 0..3 {
                let current = lock(&self.room).version;
                let all = self.store.scan()?;
                let mut r = lock(&self.room);
                r.check()?;
                if current == r.version {
                    if all != *r.tracks {
                        r.tracks = all.into();
                        r.version += 1
                    }
                    published = true;
                    break;
                }
            }
            if !published {
                return Err(Fault(409, "歌曲还在导入，请稍后刷新"));
            }
        }
        let (tracks, version) = {
            let r = lock(&self.room);
            (r.tracks.clone(), r.version)
        };
        let mut songs = jobs::sorted(&tracks).to_vec();
        let open = echo_media::open_songs();
        for song in &mut songs {
            if open.iter().any(|o| o["id"] == song["id"]) {
                song["source"] = json!("open");
                song["lang"] = json!("英语");
                song["license"] = json!("CC BY 4.0")
            }
        }
        let rest: Vec<_> = open
            .into_iter()
            .filter(|t| !tracks.contains_key(text(&t["id"])))
            .collect();
        let mut library = json!({"version":version,"base":self.base,"source":source(),
            "instantPicks":[],"stats":echo_lookup::stats(&self.index),"practice":if songs.is_empty(){jobs::practice()}else{Value::Null},
            "openSongs":rest});
        let default = std::env::var_os("HOME").is_some_and(|home| {
            self.store.media == std::path::PathBuf::from(home).join("Music/EchoKTV-RS")
        });
        library["importSetting"] = json!("ECHO_RUST_MEDIA");
        library["importFolder"] = json!(if default { "EchoKTV-RS" } else { "custom" });
        library["items"] = Value::Array(songs);
        Ok(library)
    }
    fn search(&self, query: &str) -> Result<Value> {
        let args: HashMap<String, String> =
            serde_urlencoded::from_str(query).map_err(|_| Fault(400, "请检查输入内容"))?;
        let args = json!(args);
        let q = field(&args, "q", 80)?;
        if q.is_empty() {
            return Ok(json!({"items":[],"local":[]}));
        }
        let (tracks, attempts) = {
            let r = lock(&self.room);
            (r.tracks.clone(), r.state.jobs.clone())
        };
        let (local, items) = echo_lookup::lookup(&self.index, q, jobs::sorted(&tracks));
        let pending = incoming(&self.store.media, &attempts);
        let matches = if pending.is_empty() {
            vec![]
        } else {
            echo_lookup::match_rows(&self.index, q, &pending, &[]).0
        };
        let found: Vec<_> = matches
            .iter()
            .take(30)
            .filter_map(|id| pending.iter().find(|i| i["id"] == *id))
            .collect();
        Ok(json!({"local":local,"items":items,"incoming":found}))
    }
    fn enqueue(&self, d: &Value) -> Result<Value> {
        let files = if d["source"] == "inbox" && d["discard"] != true {
            echo_media::entries(&self.store.media)
        } else {
            vec![]
        };
        let result = lock(&self.room).prepare(d, &files)?;
        if let Some(tx) = &self.sender {
            let _ = tx.try_send(());
        }
        Ok(result)
    }
    fn choose(&self, d: &Value, sing: bool) -> Result<Value> {
        if !sing && d["smart"] != true {
            return Err(Fault(409, "当前仅使用本地和授权曲库"));
        }
        let artist = field(d, "artist", 100)?;
        let title = field(d, "title", 128)?;
        let mut lang = field(d, "lang", 24)?;
        if sing && (artist.is_empty() || title.is_empty()) {
            return Err(Fault(409, "请从曲库中点歌"));
        }
        if title.is_empty() {
            return Err(Fault(400, "请输入歌名"));
        }
        if sing && (artist, title, lang) == ("KATSEYE", "Touch", "韩语") {
            lang = "英语"
        }
        let song = json!({"artist":artist,"title":title,"lang":lang});
        let (lib, attempts, mut excluded) = {
            let r = lock(&self.room);
            (r.tracks.clone(), r.state.jobs.clone(), r.state.flagged())
        };
        if !sing {
            excluded.extend(
                attempts
                    .iter()
                    .filter(|j| j["failed"] == true && !lib.contains_key(text(&j["id"])))
                    .map(|j| text(&j["id"]).to_owned()),
            );
        }
        let mut result = jobs::choices(
            &self.index,
            &song,
            jobs::sorted(&lib),
            &incoming(&self.store.media, &attempts),
            &excluded,
        );
        if !sing {
            let found = ["ready", "incoming", "openSongs"]
                .iter()
                .any(|k| result[*k].as_array().is_some_and(|v| !v.is_empty()));
            if !found || d["expand"] == true {
                result["unavailable"] = json!(false)
            }
            result["items"] = json!([]);
            result["source"] = source();
            return Ok(result);
        }
        if let Some(v) = result["ready"].as_array().filter(|v| !v.is_empty()) {
            let mut r = lock(&self.room);
            let id = r
                .state
                .items
                .iter()
                .find(|i| v.contains(&i["id"]))
                .map(|i| text(&i["id"]))
                .unwrap_or_else(|| text(&v[0]))
                .to_owned();
            r.change(|s, tracks| {
                if !tracks.contains_key(&id) {
                    return Err(MISSING);
                }
                s.add(&id, false)
            })?;
            return Ok(r.snapshot(false));
        }
        for kind in ["incoming", "openSongs"] {
            if let Some(record) = result[kind].get(0) {
                return self.enqueue(&json!({"source":record["source"],"id":record["id"],"replaces":text(&record["replaces"])}));
            }
        }
        if echo_lookup::contains(&self.index, artist, title, lang) {
            return Err(Fault(409, "这首歌暂不可用"));
        }
        Err(Fault(409, "请从曲库中点歌"))
    }
    fn control(&self, d: &Value) -> Result<Value> {
        let action = field(d, "action", 20)?;
        if !matches!(action, "fix" | "undo" | "report" | "resolve") {
            return lock(&self.room).command(d);
        }
        let (at, data, revision) = if action == "fix"
            && matches!(
                text(&d["mode"]),
                "anchor" | "auto" | "line" | "drift" | "clearDrift" | "clearLines"
            ) {
            let id = text(&d["id"]);
            let (at, duration, rev) = {
                let r = lock(&self.room);
                r.state.current(d)?;
                let at = if matches!(text(&d["mode"]), "line" | "anchor") {
                    Some(r.capture(d)?)
                } else {
                    None
                };
                let duration = r.tracks.get(id).ok_or(MISSING)?["duration"]
                    .as_f64()
                    .unwrap_or_default();
                (at, duration, r.state.seq)
            };
            (
                at,
                echo_timeline::timeline(&self.store.media.join(id), duration),
                Some(rev),
            )
        } else {
            (None, Value::Null, None)
        };
        let mut r = lock(&self.room);
        r.change(|state, tracks| state.review(tracks, d, at, &data, revision))?;
        Ok(r.snapshot(false))
    }
    pub(super) fn api(&self, method: &str, path: &str, query: &str, d: &Value) -> Result<Value> {
        if (method, path) == ("GET", "capabilities") {
            return Ok(self.capabilities());
        }
        let mut room = lock(&self.room);
        room.check()?;
        if (method, path) == ("GET", "state") {
            return Ok(room.snapshot(false));
        }
        if (method, path) == ("POST", "screen") {
            let previous = room.state.seq;
            let reply = room.heartbeat(d)?;
            if room.state.seq != previous {
                self.notify()
            }
            drop(room);
            if let Some(power) = &self.power {
                power.lock().unwrap().reconcile(&reply)
            }
            return Ok(reply);
        }
        drop(room);
        let result = match (method, path) {
            ("GET", "library") => self.library(false),
            ("POST", "rescan") => self.library(true),
            ("GET", "search") => self.search(query),
            ("POST", "versions") => self.choose(d, false),
            ("POST", "sing") => self.choose(d, true),
            ("GET", "reports") => Ok(lock(&self.room).state.journal()),
            ("GET", "inbox") => {
                let jobs = lock(&self.room).state.jobs.clone();
                Ok(json!({"items":incoming(&self.store.media,&jobs)}))
            }
            ("GET", "wishes") => {
                let (wishes, lib, failed, flagged) = {
                    let r = lock(&self.room);
                    (
                        r.state.wishes.clone(),
                        r.tracks.clone(),
                        r.state.jobs.clone(),
                        r.state.flagged(),
                    )
                };
                if wishes.is_empty() {
                    return Ok(json!({"items":[]}));
                }
                Ok(jobs::wish_options(
                    wishes,
                    jobs::sorted(&lib),
                    &incoming(&self.store.media, &failed),
                    &flagged,
                ))
            }
            ("POST", "cue") => Ok(json!({"pos":lock(&self.room).capture(d)?})),
            ("POST", "command") => self.control(d),
            ("POST", "prepare") => self.enqueue(d),
            ("POST", "audit") => Err(Fault(409, "当前版本未启用本机人声分析")),
            ("GET", p) if p.starts_with("audit/") => {
                if !lock(&self.room).tracks.contains_key(&p[6..]) {
                    return Err(MISSING);
                }
                Ok(Value::Null)
            }
            ("GET", p) if p.starts_with("lyrics/") => {
                let id = &p[7..];
                let duration = lock(&self.room).tracks.get(id).ok_or(MISSING)?["duration"]
                    .as_f64()
                    .unwrap_or_default();
                let data = echo_timeline::timeline(&self.store.media.join(id), duration);
                let mut r = lock(&self.room);
                r.check()?;
                let edits = r.state.edits.get(id).cloned().unwrap_or_default();
                drop(r);
                Ok(echo_timeline::edited(&data, &edits))
            }
            _ => Err(MISSING),
        };
        if result.is_ok()
            && method == "POST"
            && matches!(path, "command" | "sing" | "prepare" | "rescan")
        {
            self.notify()
        }
        result
    }
}
