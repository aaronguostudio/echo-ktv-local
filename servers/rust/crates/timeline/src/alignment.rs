use crate::util::{
    is_truthy, json_f64, json_strict_int, median, py_json_dumps, remap_lines, round_dp,
    sha256_file, sha256_hex,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;

fn digest(data: &Value) -> String {
    sha256_hex(py_json_dumps(data, true).as_bytes())
}

fn identity(lines: &[Value], vocals: &Path) -> Result<(String, String, String), String> {
    let audio = sha256_file(vocals).map_err(|e| e.to_string())?;
    let texts = Value::Array(
        lines
            .iter()
            .map(|r| r.get("text").cloned().unwrap_or(Value::Null))
            .collect(),
    );
    let clocks = Value::Array(
        lines
            .iter()
            .map(|r| {
                json!([
                    r.get("start").unwrap_or(&Value::Null),
                    r.get("end").unwrap_or(&Value::Null)
                ])
            })
            .collect(),
    );
    Ok((audio, digest(&texts), digest(&clocks)))
}

fn parse_pairs(
    items: &Value,
    line_count: usize,
    duration: f64,
) -> Result<Vec<(usize, f64)>, String> {
    let arr = items.as_array().ok_or("Invalid cue count")?;
    if arr.len() > 512.min(line_count) {
        return Err("Invalid cue count".into());
    }
    let (mut prev_i, mut prev_t) = (-1i64, -1.0f64);
    let mut out = Vec::with_capacity(arr.len());
    for pair in arr {
        let pair_arr = pair
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or("Invalid cue pair")?;
        let idx = json_strict_int(&pair_arr[0]).ok_or("Out of range or unordered cue")?;
        let sec = json_f64(&pair_arr[1]).ok_or("Out of range or unordered cue")?;
        if !(prev_i < idx && (idx as usize) < line_count)
            || !(prev_t < sec && sec < duration)
            || sec < 0.0
        {
            return Err("Out of range or unordered cue".into());
        }
        out.push((idx as usize, sec));
        (prev_i, prev_t) = (idx, sec);
    }
    Ok(out)
}

fn distributed(indices: Option<&Value>, size: usize) -> bool {
    let Some(arr) = indices.and_then(Value::as_array) else {
        return false;
    };
    let mut unique = HashSet::new();
    let (mut min_i, mut max_i, mut has_mid) = (usize::MAX, 0usize, false);
    let size_f = size as f64;
    for item in arr {
        let Some(idx) = json_strict_int(item) else {
            return false;
        };
        if idx < 0 || (idx as usize) >= size {
            return false;
        }
        let u = idx as usize;
        unique.insert(u);
        min_i = min_i.min(u);
        max_i = max_i.max(u);
        has_mid |= 0.33 * size_f <= (u as f64) && (u as f64) <= 0.67 * size_f;
    }
    unique.len() >= 5
        && (min_i as f64) < size_f * 0.25
        && (max_i as f64) >= size_f * 0.75
        && has_mid
}

pub fn retime(
    lines: &[Value],
    changes: &[(usize, f64)],
    max_shift: f64,
) -> Result<Vec<Value>, String> {
    if lines.is_empty() {
        return Err("Empty lines".into());
    }
    let mut old: Vec<f64> = lines
        .iter()
        .map(|r| {
            r.get("start")
                .and_then(json_f64)
                .ok_or_else(|| "Missing line start".to_string())
        })
        .collect::<Result<_, _>>()?;
    let last_end = lines
        .last()
        .and_then(|r| r.get("end"))
        .and_then(json_f64)
        .ok_or("Missing line end")?;
    let mut new = old.clone();
    for &(i, t) in changes {
        if i >= new.len() || !t.is_finite() {
            return Err("Invalid line index".into());
        }
        new[i] = t;
    }
    if new[0] < 0.0
        || *new.last().unwrap() >= last_end
        || old.iter().zip(&new).any(|(a, b)| (a - b).abs() > max_shift)
        || new.windows(2).any(|w| w[1] - w[0] < 0.10)
    {
        return Err("Unsafe timing adjustment".into());
    }
    old.push(last_end);
    new.push(last_end);

    remap_lines(lines, false, |t| {
        let pos = old.partition_point(|&x| x <= t);
        if pos == 0 {
            return Err("Timestamp before start".into());
        }
        let j = (pos - 1).min(old.len() - 2);
        let denom = old[j + 1] - old[j];
        if denom == 0.0 {
            return Err("Zero interval".into());
        }
        Ok(round_dp(
            new[j] + (new[j + 1] - new[j]) / denom * (t - old[j]),
            3,
        ))
    })
}

struct Estimate {
    confidence: &'static str,
    reason: String,
    drift: f64,
    adjustment: Option<f64>,
}

fn estimate(lines: &[Value], points: &[(usize, f64)]) -> Option<Estimate> {
    if points.len() < 6 || lines.is_empty() {
        return None;
    }
    let start = lines.first()?.get("start").and_then(json_f64)?;
    let span = lines.last()?.get("start").and_then(json_f64)? - start;
    if span < 10.0 {
        return None;
    }
    let mut xy = Vec::with_capacity(points.len());
    for &(i, time) in points {
        let ls = lines.get(i)?.get("start").and_then(json_f64)?;
        xy.push(((ls - start) / span, time - ls));
    }
    if xy[0].0 > 0.33 || xy.last()?.0 < 0.67 || xy.last()?.0 - xy[0].0 < 0.5 {
        return None;
    }
    if !xy.iter().any(|&(x, _)| (1.0 / 3.0) <= x && x < (2.0 / 3.0)) {
        return None;
    }
    let mut slopes = Vec::new();
    for (j, &(x, a)) in xy.iter().enumerate() {
        for &(y, b) in &xy[j + 1..] {
            if y - x >= 0.35 {
                slopes.push((b - a) / (y - x));
            }
        }
    }
    let drift = median(&slopes)?;
    let center = median(
        &xy.iter()
            .map(|&(t, err)| err - drift * (t - 0.5))
            .collect::<Vec<_>>(),
    )?;
    let residuals: Vec<f64> = xy
        .iter()
        .map(|&(t, err)| (err - center - drift * (t - 0.5)).abs())
        .collect();
    if median(&residuals)? > 0.35
        || (residuals.iter().filter(|&&r| r > 0.65).count() as f64) > 0.25 * (points.len() as f64)
    {
        return None;
    }
    if drift.abs() >= 0.8 {
        return Some(Estimate {
            confidence: "low",
            reason: "前后段偏移不同，请核对版本".into(),
            drift: round_dp(drift, 2),
            adjustment: None,
        });
    }
    let offset = median(&xy.iter().map(|&(_, err)| err).collect::<Vec<_>>())?;
    if offset.abs() >= 0.40 {
        let action = if offset > 0.0 { "延后" } else { "提前" };
        let shown = round_dp(offset.abs(), 2);
        return Some(Estimate {
            confidence: "medium",
            reason: format!("建议将歌词{action} {shown:.2} 秒"),
            drift: round_dp(drift, 2),
            adjustment: Some(round_dp(offset, 2)),
        });
    }
    Some(Estimate {
        confidence: "medium",
        reason: "已对照多处人声起点".into(),
        drift: round_dp(drift, 2),
        adjustment: None,
    })
}

pub fn assess(
    mut lines: Vec<Value>,
    status: &str,
    note: &str,
    source: &str,
    document: &str,
    vocals: Option<&Path>,
    duration: f64,
) -> Value {
    let base_conf = match status {
        "missing" => "unknown",
        "review" => "low",
        _ => "medium",
    };
    let mut q = json!({
        "source": source,
        "confidence": if source == "reviewed" { "high" } else { base_conf },
        "reason": note,
        "adjustment": Value::Null,
        "drift": Value::Null,
        "anchors": 0,
    });
    let fallback = |lines, q| json!({"lines": lines, "status": status, "note": note, "quality": q});
    if source == "reviewed"
        || lines.is_empty()
        || document.is_empty()
        || vocals.is_none()
        || document.chars().count() > 65536
    {
        return fallback(lines, q);
    }
    let Ok(data) = serde_json::from_str::<Value>(document) else {
        return fallback(lines, q);
    };
    let Some(obj) = data.as_object() else {
        return fallback(lines, q);
    };
    if obj.get("version").and_then(json_strict_int) != Some(1) {
        return fallback(lines, q);
    }
    let Ok((voice_hash, text_hash, clock_hash)) = identity(&lines, vocals.unwrap()) else {
        return fallback(lines, q);
    };
    if obj.get("voice").and_then(Value::as_str) != Some(voice_hash.as_str())
        || obj.get("text").and_then(Value::as_str) != Some(text_hash.as_str())
    {
        return fallback(lines, q);
    }
    let anchors_val = obj.get("anchors").cloned().unwrap_or_else(|| json!([]));
    let Ok(mut points) = parse_pairs(&anchors_val, lines.len(), duration) else {
        return fallback(lines, q);
    };
    let verified = obj.get("clock").and_then(Value::as_str) == Some(clock_hash.as_str())
        && distributed(obj.get("listened"), lines.len());
    let has_edits = is_truthy(obj.get("edits"));
    if verified && has_edits {
        let Ok(edits) = parse_pairs(obj.get("edits").unwrap(), lines.len(), duration) else {
            return fallback(lines, q);
        };
        let Ok(retimed) = retime(&lines, &edits, 1.25) else {
            return fallback(lines, q);
        };
        let changed: HashSet<usize> = edits.iter().map(|&(i, _)| i).collect();
        lines = retimed;
        points.retain(|&(i, _)| !changed.contains(&i));
    }

    let (mut out_status, mut out_note) = (status.to_string(), note.to_string());
    q["anchors"] = json!(points.len());
    let inference = estimate(&lines, &points);
    if let Some(ref inf) = inference {
        q["confidence"] = json!(inf.confidence);
        q["reason"] = json!(inf.reason);
        q["drift"] = json!(inf.drift);
        q["adjustment"] = inf.adjustment.map_or(Value::Null, |v| json!(v));
    }
    if let Some(ref inf) = inference
        && (inf.adjustment.is_some() || inf.confidence == "low")
    {
        if out_status != "fallback" {
            out_status = "review".into();
        }
        out_note = inf.reason.clone();
    } else if verified {
        out_note = if has_edits {
            "已抽听并微调句界"
        } else {
            "已分段抽听核对"
        }
        .into();
        q["source"] = json!("reviewed");
        q["confidence"] = json!("high");
        q["reason"] = json!(out_note);
        if out_status == "review" {
            out_status = "ready".into();
        }
    }
    json!({"lines": lines, "status": out_status, "note": out_note, "quality": q})
}
