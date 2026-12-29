//! Manual calibration is per recording. Never rewrite the imported sidecars.
use crate::room::State;
use crate::storage::Tracks;
use crate::{Fault, MISSING, Result, flag, millis, number, round, text, token};
use echo_timeline::{compose, edited, signature};
use serde_json::{Value, json};

fn drift_points(
    d: &Value,
    lines: &[Value],
    manual: &Value,
    base: f64,
    length: f64,
) -> Result<Value> {
    let points = d["points"]
        .as_array()
        .filter(|p| p.len() == 2)
        .ok_or(Fault(400, "请在前后两个唱段各选一句"))?;
    let mut cues = vec![];
    for p in points {
        let i = p["line"]
            .as_u64()
            .map(|i| i as usize)
            .filter(|&i| i < lines.len())
            .ok_or(Fault(400, "请重新选择这句歌词"))?;
        if manual.get(i.to_string()).is_some() {
            return Err(Fault(400, "这句已经单独调过，请改选另一句"));
        }
        let start = lines[i]["start"]
            .as_f64()
            .ok_or(Fault(400, "请重新选择这句歌词"))?;
        let delta = round(number(&p["pos"], 0., length)? - base - start);
        if delta.abs() > 6. {
            return Err(Fault(400, "偏差超过 6 秒，请先整首对齐"));
        }
        cues.push([start, delta]);
    }
    cues.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let gap = round(cues[1][0] - cues[0][0]);
    if gap < 30. {
        return Err(Fault(400, "请选择相距至少 30 秒的两句"));
    }
    if round((cues[1][1] - cues[0][1]).abs()) > gap * 0.03 + 1e-8 {
        return Err(Fault(400, "两句速度相差过大，请核对是否有剪辑或选错行"));
    }
    Ok(json!(cues))
}
impl State {
    fn resolve(&mut self, d: &Value) -> Result<()> {
        let entry = self
            .reports
            .iter_mut()
            .find(|r| r["token"] == d["token"] && !d["token"].is_null())
            .ok_or(Fault(404, "没有找到这条记录"))?;
        if entry["repair"] == true {
            return Err(Fault(400, "请使用歌词调整里的撤销"));
        }
        let resolved = flag(d)?;
        entry["resolved"] = json!(resolved);
        entry["updated"] = json!(millis() / 1000);
        let id = text(&entry["id"]).to_owned();
        if resolved && !self.flagged().contains(&id) {
            self.jobs
                .retain(|j| j["code"] != "reported" || j["readyId"] != id)
        }
        Ok(())
    }
    fn report(&mut self, d: &Value, song: &Value, base: f64) -> Result<()> {
        let bad = Fault(400, "请选择问题类型，说明最多 240 个字");
        let cat = text(&d["category"]);
        let note = match d.get("note") {
            None => "",
            Some(Value::String(s)) => s.as_str(),
            _ => return Err(bad),
        };
        if !matches!(
            cat,
            "language"
                | "singer"
                | "wrong"
                | "early"
                | "late"
                | "drift"
                | "words"
                | "vocals"
                | "playback"
                | "other"
        ) || note.chars().count() > 240
            || note
                .chars()
                .any(|c| c < ' ' && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(bad);
        }
        let note = note.trim();
        let at = if !d["position"].is_null() && !d["key"].is_null() {
            Some(number(
                &d["position"],
                0.,
                song["duration"].as_f64().unwrap_or_default(),
            )?)
        } else {
            (self.current_id() == text(&song["id"])).then_some(self.pos)
        };
        let now = millis() / 1000;
        if let Some(r) = self.reports.iter_mut().rev().find(|r| {
            r["id"] == song["id"]
                && r["category"] == cat
                && r["resolved"] != true
                && r["note"] == note
        }) {
            r["updated"] = json!(now);
            r["pos"] = json!(at);
            r["offset"] = json!(base);
        } else {
            self.reports.push(json!({"token":token::<10>(),"id":song["id"],"artist":song["artist"],"title":song["title"],
                "category":cat,"note":note,"pos":at,"offset":base,"created":now,"updated":now,"resolved":false}));
        }
        Ok(())
    }
    pub fn review(
        &mut self,
        tracks: &Tracks,
        d: &Value,
        captured: Option<f64>,
        data: &Value,
        revision: Option<u64>,
    ) -> Result<()> {
        let action = text(&d["action"]);
        if action == "resolve" {
            return self.resolve(d);
        }
        let id = text(&d["id"]);
        let song = tracks.get(id).ok_or(MISSING)?;
        if action != "report" || !d["key"].is_null() {
            self.current(d)?
        }
        let base = self.offsets.get(id).copied().unwrap_or_default();
        if action == "report" {
            return self.report(d, song, base);
        }
        if song["lyrics"] != true {
            return Err(Fault(400, "画面里的字不能单独移动，请换版或记录问题"));
        }
        if number(&d["base"], -90., 90.)? != base || revision.is_some_and(|r| r != self.seq) {
            return Err(Fault(409, "播放状态已经变化，请重新校准"));
        }
        let expected = self
            .fixes
            .get(id)
            .map(|f| text(&f["token"]))
            .unwrap_or_default();
        if d.get("expected").is_some_and(|v| v != expected) {
            return Err(Fault(409, "另一台手机已经校准，请重新打开"));
        }
        let mode = if action == "undo" {
            "undo"
        } else {
            text(&d["mode"])
        };
        let prior = self.edits.get(id).cloned().unwrap_or_default();
        let target = match mode {
            "undo" if action == "undo" => {
                let old = self
                    .fixes
                    .remove(id)
                    .filter(|r| r["after"].as_f64() == Some(base))
                    .ok_or(Fault(409, "没有可以撤销的校准"))?;
                if let Some(record) = old.get("lines") {
                    if record.is_null() {
                        self.edits.remove(id);
                    } else {
                        self.edits.insert(id.to_owned(), record.clone());
                    }
                    *self.timing.entry(id.to_owned()).or_default() += 1;
                }
                number(&old["before"], -90., 90.)?
            }
            "early" => base + 0.2,
            "late" => base - 0.2,
            "auto" => edited(data, &prior)["suggestedOffset"]
                .as_f64()
                .filter(|_| base == 0. && prior.is_null())
                .ok_or(Fault(409, "无法可靠地整体校准，请按第一声对齐"))?,
            "anchor" | "line" | "drift" | "clearDrift" | "clearLines" => {
                let entry = edited(data, &prior);
                if (matches!(mode, "line" | "drift" | "clearDrift") || d.get("stamp").is_some())
                    && d["stamp"] != entry["stamp"]
                {
                    return Err(Fault(409, "歌词已更新，请重新选择"));
                }
                let i = d["line"].as_u64().map(|i| i as usize).unwrap_or(usize::MAX);
                let invalid = Fault(400, "请重新选择一句歌词");
                if mode == "anchor" {
                    captured.ok_or(invalid)?
                        - entry["lines"][i]["start"]
                            .as_f64()
                            .ok_or(Fault(400, "请重新选择一句歌词"))?
                } else {
                    let mut points = if entry["edits"].as_array().is_some_and(|x| !x.is_empty()) {
                        prior["points"].clone()
                    } else {
                        json!({})
                    };
                    let mut drift = entry["drift"].clone();
                    let has_drift = drift.as_array().is_some_and(|x| !x.is_empty());
                    let original = &data["lines"];
                    let len = song["duration"].as_f64().unwrap_or_default();
                    let conflict = || {
                        Fault(
                            400,
                            "这次校准会让歌词越界或与已有单句校准冲突，请换一句或先清除单句校准",
                        )
                    };
                    match mode {
                        "line" => {
                            let source = if has_drift {
                                compose(original, &json!({"drift":drift,"points":{}}))
                                    .map_err(|_| conflict())?
                            } else {
                                original.clone()
                            };
                            let start = source[i]["start"].as_f64().ok_or(invalid)?;
                            let point = round(captured.ok_or_else(conflict)? - base);
                            if (point - start).abs() > 1.250001 {
                                return Err(Fault(400, "单句最多调整 1.25 秒，请先整首对齐"));
                            }
                            points[i.to_string()] = json!(point);
                        }
                        "drift" => {
                            drift = drift_points(
                                d,
                                original.as_array().ok_or(invalid)?,
                                &points,
                                base,
                                len,
                            )?
                        }
                        "clearDrift" => {
                            if !has_drift {
                                return Err(Fault(409, "这版还没有分段校准"));
                            }
                            drift = json!([]);
                        }
                        _ => {
                            if points.as_object().is_none_or(|p| p.is_empty()) {
                                return Err(Fault(409, "这版没有单句校准"));
                            }
                            points = json!({});
                        }
                    }
                    let rec = json!({"hash":signature(original),"points":points,"drift":drift});
                    let shifted = compose(original, &rec).map_err(|_| conflict())?;
                    if mode == "drift" {
                        let rows = shifted
                            .as_array()
                            .filter(|r| !r.is_empty())
                            .ok_or_else(conflict)?;
                        if rows[0]["start"].as_f64().unwrap_or_default() + base < 0.
                            || rows[rows.len() - 1]["end"].as_f64().unwrap_or_default() + base
                                > len + 0.001
                        {
                            return Err(conflict());
                        }
                    }
                    if points == json!({}) && drift == json!([]) {
                        self.edits.remove(id);
                    } else {
                        self.edits.insert(id.to_owned(), rec);
                    }
                    base
                }
            }
            _ => return Err(Fault(400, "请选择校准方式")),
        };
        let target = number(&json!(target), -90., 90.)?;
        if action != "undo" {
            let mut fix = json!({"before":base,"after":target,"token":token::<8>()});
            if matches!(mode, "line" | "clearLines" | "drift" | "clearDrift") {
                fix["lines"] = prior;
                *self.timing.entry(id.to_owned()).or_default() += 1;
            } else if target == base {
                return Ok(());
            }
            self.fixes.insert(id.to_owned(), fix);
        }
        self.offsets.insert(id.to_owned(), target);
        let now = millis() / 1000;
        self.last_repairs.insert(id.to_owned(),json!({"id":id,"title":song["title"],"artist":song["artist"],
            "category":mode,"note":"","offset":target,"previous":base,"pos":captured.unwrap_or(self.pos),
            "created":now,"updated":now,"resolved":true,"repair":true}));
        Ok(())
    }
}
