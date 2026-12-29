use crate::alignment::retime;
use crate::util::{is_truthy, json_f64, py_json_dumps, remap_lines, round_dp, sha256_hex};
use serde_json::{Value, json};

pub fn suggestion(data: &Value) -> Option<f64> {
    let q = data.get("quality").and_then(Value::as_object);
    let conf = q.and_then(|m| m.get("confidence")).and_then(Value::as_str);
    let anchors = q
        .and_then(|m| m.get("anchors"))
        .map_or(Some(0.0), json_f64)?;
    let delta = q.and_then(|m| m.get("adjustment")).and_then(json_f64)?;
    let drift = match q.and_then(|m| m.get("drift")) {
        None | Some(Value::Null) => None,
        Some(v) => Some(json_f64(v)?),
    };
    let has_lines = data
        .get("lines")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let confident = (conf == Some("high") && anchors >= 3.0)
        || (conf == Some("medium") && anchors >= 8.0 && drift.is_some());
    if confident
        && (0.1..=10.0).contains(&delta.abs())
        && drift.is_none_or(|d| d.abs() <= 0.5)
        && has_lines
    {
        Some(round_dp(delta, 3))
    } else {
        None
    }
}

pub fn signature(lines: &Value) -> String {
    let items: Vec<Value> = lines
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|r| {
                    Value::Array(vec![
                        r.get("start").cloned().unwrap_or(Value::Null),
                        r.get("end").cloned().unwrap_or(Value::Null),
                        r.get("text").cloned().unwrap_or(Value::Null),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();
    let encoded = py_json_dumps(&Value::Array(items), false);
    sha256_hex(encoded.as_bytes())[..20].to_string()
}

fn parse_drift_pair(val: &Value) -> Result<(f64, f64), String> {
    let arr = val
        .as_array()
        .filter(|a| a.len() == 2)
        .ok_or("Invalid drift pair")?;
    Ok((
        json_f64(&arr[0]).ok_or("Invalid drift number")?,
        json_f64(&arr[1]).ok_or("Invalid drift number")?,
    ))
}

fn warp(lines: &[Value], drift: &Value) -> Result<Vec<Value>, String> {
    let arr = drift
        .as_array()
        .filter(|a| a.len() == 2)
        .ok_or("Invalid drift")?;
    let ((lo, left), (hi, right)) = (parse_drift_pair(&arr[0])?, parse_drift_pair(&arr[1])?);
    let span = hi - lo;
    if span == 0.0 || !span.is_finite() {
        return Err("Zero drift span".into());
    }
    remap_lines(lines, true, |t| {
        let progress = ((t - lo) / span).clamp(0.0, 1.0);
        Ok(round_dp(t + left + (right - left) * progress, 3))
    })
}

pub fn compose(lines: &Value, record: &Value) -> Result<Value, String> {
    let mut current = lines.as_array().ok_or("Lines must be an array")?.clone();
    let rec = record.as_object().ok_or("Record must be an object")?;
    if is_truthy(rec.get("drift")) {
        current = warp(&current, rec.get("drift").unwrap())?;
    }
    if is_truthy(rec.get("points")) {
        let pts = rec
            .get("points")
            .and_then(Value::as_object)
            .ok_or("Points must be an object")?;
        let mut changes = Vec::with_capacity(pts.len());
        for (k, v) in pts {
            changes.push((
                k.trim().parse::<usize>().map_err(|_| "Invalid line key")?,
                json_f64(v).ok_or("Invalid point time")?,
            ));
        }
        current = retime(&current, &changes, 7.25)?;
    }
    Ok(Value::Array(current))
}

pub fn edited(data: &Value, record: &Value) -> Value {
    let raw_lines = data.get("lines").cloned().unwrap_or_else(|| json!([]));
    let mut lines = raw_lines.clone();
    let mut effective = None;

    if raw_lines.as_array().is_some_and(|a| !a.is_empty())
        && let Some(rec_obj) = record.as_object()
        && !rec_obj.is_empty()
        && rec_obj.get("hash").and_then(Value::as_str) == Some(signature(&raw_lines).as_str())
        && let Ok(composed) = compose(&raw_lines, record)
    {
        lines = composed;
        effective = Some(rec_obj);
    }

    let mut edits: Vec<i64> = effective
        .and_then(|e| e.get("points"))
        .and_then(Value::as_object)
        .map(|pts| {
            pts.keys()
                .filter_map(|k| k.trim().parse::<i64>().ok())
                .collect()
        })
        .unwrap_or_default();
    edits.sort_unstable();
    let drift = effective
        .and_then(|e| e.get("drift"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let suggested = if effective.is_some() {
        Value::Null
    } else {
        suggestion(data).map_or(Value::Null, |v| json!(v))
    };

    let mut out = data.as_object().cloned().unwrap_or_default();
    let stamp = signature(&lines);
    out.insert("lines".into(), lines);
    out.insert("stamp".into(), json!(stamp));
    out.insert("edits".into(), json!(edits));
    out.insert("drift".into(), drift);
    out.insert("suggestedOffset".into(), suggested);
    Value::Object(out)
}
