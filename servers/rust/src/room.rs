//! Only the active screen and the current playback revision may advance the queue.
use crate::storage::{Store, Tracks};
use crate::{
    Fault, MISSING, OFFLINE, Result, STALE, field, flag, millis, number, round, text, token,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};
type Map<T> = BTreeMap<String, T>;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    pub items: Vec<Value>,
    pub pos: f64,
    pub paused: bool,
    pub original: bool,
    pub volume: f64,
    pub lyrics: bool,
    pub offsets: Map<f64>,
    pub reports: Vec<Value>,
    pub wishes: Vec<Value>,
    pub fixes: Map<Value>,
    pub last_repairs: Map<Value>,
    pub edits: Map<Value>,
    pub timing: Map<u64>,
    pub favorites: Vec<String>,
    pub history: Vec<String>,
    pub seq: u64,
    pub jobs: Vec<Value>,
    #[serde(flatten)]
    other: Map<Value>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            items: vec![],
            pos: 0.,
            paused: false,
            original: false,
            volume: 0.8,
            lyrics: true,
            offsets: Map::new(),
            reports: vec![],
            wishes: vec![],
            fixes: Map::new(),
            last_repairs: Map::new(),
            edits: Map::new(),
            timing: Map::new(),
            favorites: vec![],
            history: vec![],
            seq: 0,
            jobs: vec![],
            other: Map::new(),
        }
    }
}
impl State {
    pub fn flagged(&self) -> BTreeSet<String> {
        self.reports
            .iter()
            .filter(|r| {
                r["resolved"] != true
                    && matches!(text(&r["category"]), "language" | "singer" | "wrong")
            })
            .map(|r| text(&r["id"]).to_owned())
            .collect()
    }
    pub fn current_id(&self) -> &str {
        self.items
            .first()
            .map(|i| text(&i["id"]))
            .unwrap_or_default()
    }
    pub fn add(&mut self, id: &str, confirmed: bool) -> Result<()> {
        if !confirmed && self.flagged().contains(id) {
            return Err(Fault(409, "这版待核对，请先确认是否仍然点唱"));
        }
        if self.items.iter().any(|x| x["id"] == id) {
            return Ok(());
        }
        if self.items.len() >= 200 {
            return Err(Fault(400, "已点列表满了，请先移除几首"));
        }
        self.items.push(json!({"id":id,"key":token::<8>()}));
        if self.items.len() == 1 {
            self.reset()
        }
        Ok(())
    }
    fn reset(&mut self) {
        self.pos = 0.;
        self.paused = false;
        self.original = false;
        self.seq += 1
    }
    fn advance(&mut self) {
        let id = text(&self.items.remove(0)["id"]).to_owned();
        self.history.retain(|v| v != &id);
        self.history.insert(0, id);
        self.history.truncate(80);
        self.reset();
    }
    pub fn current(&self, d: &Value) -> Result<()> {
        if self
            .items
            .first()
            .is_none_or(|q| q["key"] != d["key"] || q["id"] != d["id"])
        {
            return Err(Fault(409, "已经换歌，请重新选择"));
        }
        Ok(())
    }
    fn wish(&mut self, d: &Value, remove: bool) -> Result<()> {
        if remove {
            let i = self
                .wishes
                .iter()
                .position(|w| w["token"] == d["token"])
                .ok_or(Fault(409, "补歌单已更新，请重新查看"))?;
            self.wishes.remove(i);
        } else {
            let song = json!({"artist":field(d,"artist",100)?,"title":field(d,"title",128)?,"lang":field(d,"lang",24)?,"token":token::<10>()});
            if ["artist", "title"]
                .iter()
                .any(|k| echo_lookup::folded(text(&song[*k])).is_empty())
            {
                return Err(Fault(400, "请在曲库中选择有歌手和歌名的歌曲"));
            }
            if self
                .wishes
                .iter()
                .any(|w| w["lang"] == song["lang"] && crate::jobs::same(w, &song))
            {
                return Ok(());
            }
            if self.wishes.len() >= 250 {
                return Err(Fault(400, "请先移除补歌单中已找到的歌曲"));
            }
            self.wishes.insert(0, song);
        }
        Ok(())
    }
    fn apply(&mut self, tracks: &Tracks, action: &str, d: &Value) -> Result<()> {
        let id = text(&d["id"]);
        let key = &d["key"];
        match action {
            "wish" | "unwish" => self.wish(d, action == "unwish")?,
            "add" | "favorite" | "replaceFailure" => {
                if !tracks.contains_key(id) {
                    return Err(MISSING);
                }
                if action == "favorite" {
                    let on = flag(d)?;
                    self.favorites.retain(|f| f != id);
                    if on {
                        self.favorites.insert(0, id.to_owned());
                    }
                } else if action == "replaceFailure" {
                    let i = self
                        .jobs
                        .iter()
                        .position(|j| j["failed"] == true && j["id"] == d["failed"])
                        .ok_or(Fault(409, "这条任务已更新，请刷新后重试"))?;
                    self.add(id, false)?;
                    self.jobs.remove(i);
                } else {
                    self.add(id, d["confirmed"] == true)?
                }
            }
            "remove" | "top" => {
                let idx = self
                    .items
                    .iter()
                    .enumerate()
                    .skip(1)
                    .find(|(_, v)| &v["key"] == key)
                    .map(|(i, _)| i)
                    .ok_or(Fault(409, "已点列表有变化，请重试"))?;
                let entry = self.items.remove(idx);
                if action == "top" {
                    self.items.insert(1, entry)
                }
            }
            "volume" => self.volume = number(&d["value"], 0., 1.)?,
            "lyrics" => self.lyrics = flag(d)?,
            _ if self.items.first().is_none_or(|q| &q["key"] != key) => return Err(STALE),
            "skip" => self.advance(),
            "seek" | "restart" => {
                if action == "restart" {
                    self.pos = 0.;
                    self.paused = false
                } else {
                    let len = tracks
                        .get(self.current_id())
                        .and_then(|t| t["duration"].as_f64())
                        .unwrap_or_default();
                    self.pos = number(&d["value"], 0., len)?;
                }
                self.seq += 1;
            }
            "original" | "pause" => {
                if action == "original" {
                    if tracks
                        .get(self.current_id())
                        .is_some_and(|s| s["kind"] == "伴奏")
                    {
                        return Err(Fault(400, "这是纯伴奏版本，没有原唱"));
                    }
                    self.original = flag(d)?;
                } else {
                    self.paused = flag(d)?
                }
                self.seq += 1;
            }
            "offset" => {
                let current = self.current_id().to_owned();
                self.fixes.remove(&current);
                self.offsets
                    .insert(current, number(&d["value"], -90., 90.)?);
            }
            _ => return Err(Fault(400, "没有这个操作")),
        }
        Ok(())
    }
    pub fn journal(&self) -> Value {
        let mut reports: Vec<_> = self.reports.iter().rev().collect();
        let mut repairs: Vec<_> = self.last_repairs.values().collect();
        for list in [&mut reports, &mut repairs] {
            list.sort_by_key(|r| std::cmp::Reverse(r["updated"].as_u64()));
        }
        json!({"items":reports,"repairs":repairs})
    }
}

pub struct Room {
    pub store: Arc<Store>,
    pub state: State,
    pub tracks: Arc<Tracks>,
    pub version: u64,
    screen: String,
    last: Option<Instant>,
    health: String,
    sample: Option<(u64, Instant)>,
    checkpoint: Option<Instant>,
    disconnected: bool,
}
impl Room {
    pub fn new(store: Arc<Store>, mut state: State) -> Result<Self> {
        let tracks = store.scan()?;
        state.seq = (state.seq + 1).max(millis());
        Ok(Self {
            store,
            state,
            version: u64::from(!tracks.is_empty()),
            tracks: Arc::new(tracks),
            screen: String::new(),
            last: None,
            health: "waiting".into(),
            sample: None,
            checkpoint: None,
            disconnected: false,
        })
    }
    pub fn check(&mut self) -> Result<()> {
        if self.store.check().is_err() {
            if !self.disconnected {
                self.state.seq += 1;
                self.disconnected = true;
                self.health = "waiting".into();
            }
            return Err(OFFLINE);
        }
        self.disconnected = false;
        Ok(())
    }
    /// Apply to a private copy. Only advertise a command after the durable write.
    pub fn change(&mut self, update: impl FnOnce(&mut State, &Tracks) -> Result<()>) -> Result<()> {
        self.check()?;
        let mut next = self.state.clone();
        update(&mut next, &self.tracks)?;
        if next != self.state {
            if let Err(e) = self.store.save(&next) {
                self.check()?;
                return Err(e);
            }
            self.state = next;
        }
        Ok(())
    }
    fn song(&self, entry: &Value) -> Value {
        let mut song=self.tracks.get(text(&entry["id"])).cloned().unwrap_or_else(||json!({
            "id":entry["id"],"title":"媒体不可用","artist":"请检查硬盘","duration":0,"missing":true}));
        song["key"] = entry["key"].clone();
        song
    }
    fn online(&self) -> bool {
        self.last.is_some_and(|t| t.elapsed().as_secs_f64() < 5.)
    }
    pub fn snapshot(&self, screen: bool) -> Value {
        let s = &self.state;
        let id = s.current_id();
        let online = self.online();
        let mut v = json!({"current":s.items.first().map(|e|self.song(e)),"next":s.items.get(1).map(|e|self.song(e)),
            "pos":s.pos,"paused":s.paused,"original":s.original,"volume":s.volume,"lyrics":s.lyrics,"seq":s.seq,
            "offset":s.offsets.get(id).copied().unwrap_or_default(),"timing":s.timing.get(id).copied().unwrap_or_default(),
            "online":online,"health":if online {&self.health} else {"offline"},"version":self.version});
        if screen {
            v["master"] = json!(true);
        } else {
            v["queue"] = Value::Array(s.items.iter().skip(1).map(|e| self.song(e)).collect());
            v["wishCount"] = json!(s.wishes.len());
            v["flagged"] = json!(s.flagged());
            v["openReports"] = json!(s.reports.iter().filter(|r| r["resolved"] != true).count());
            v["undoFix"] = json!(s.fixes.contains_key(id));
            v["repairToken"] = json!(
                s.fixes
                    .get(id)
                    .map(|f| text(&f["token"]))
                    .unwrap_or_default()
            );
            v["favorites"] = json!(s.favorites);
            v["history"] = json!(s.history);
            v["jobs"] = Value::Array(s.jobs.clone());
        }
        v
    }
    pub fn command(&mut self, d: &Value) -> Result<Value> {
        let action = field(d, "action", 20)?;
        self.change(|s, lib| s.apply(lib, action, d))?;
        if action == "skip" {
            self.health = "waiting".into()
        }
        Ok(self.snapshot(false))
    }
    pub fn capture(&self, d: &Value) -> Result<f64> {
        self.state.current(d)?;
        if self.state.paused {
            return Ok(self.state.pos);
        }
        if let Some((seq, at)) = self.sample
            && seq == self.state.seq
            && self.health == "playing"
            && at.elapsed().as_secs_f64() <= 1.25
        {
            let end = self.tracks.get(self.state.current_id()).ok_or(MISSING)?["duration"]
                .as_f64()
                .unwrap_or_default();
            return Ok(round(
                (self.state.pos + at.elapsed().as_secs_f64()).min(end),
            ));
        }
        Err(Fault(409, "等电视开始播放后再点，或暂停在这句开头"))
    }
    pub fn heartbeat(&mut self, d: &Value) -> Result<Value> {
        let screen = text(&d["screen"]);
        if screen.is_empty()
            || screen.len() > 80
            || !screen
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Fault(400, "请重新打开电视播放页"));
        }
        if (d["claim"] == true || (!self.online() && d["join"] == true)) && self.screen != screen {
            self.screen = screen.to_owned();
            self.health = "waiting".into();
            self.state.seq += 1
        }
        if self.screen != screen {
            return Ok(json!({"master":false,"online":self.online()}));
        }
        let now = Instant::now();
        self.last = Some(now);
        let s = &self.state;
        if s.items.is_empty() {
            self.health = "waiting".into()
        } else if d["seq"] == s.seq && d["key"] == s.items[0]["key"] {
            let end = self
                .tracks
                .get(s.current_id())
                .and_then(|t| t["duration"].as_f64())
                .unwrap_or_default();
            let pos = if !s.paused && end > 0. && (!d["pos"].is_null() || d["ended"] == true) {
                Some(number(&d["pos"], 0., end + 2.)?.min(end))
            } else {
                None
            };
            if d["ended"] == true && pos.is_some_and(|t| t >= end - 1.5) {
                self.change(|s, _| {
                    s.advance();
                    Ok(())
                })?;
                self.health = "waiting".into();
            } else {
                if matches!(
                    text(&d["health"]),
                    "playing" | "paused" | "blocked" | "waiting" | "error" | "stall"
                ) {
                    self.health = text(&d["health"]).to_owned();
                }
                if let Some(pos) = pos {
                    if self.checkpoint.is_none_or(|t| t.elapsed().as_secs() >= 6) {
                        self.change(|s, _| {
                            s.pos = pos;
                            Ok(())
                        })?;
                        self.checkpoint = Some(now);
                    } else {
                        self.state.pos = pos
                    }
                    self.sample = Some((self.state.seq, now));
                }
            }
        }
        Ok(self.snapshot(true))
    }
}
