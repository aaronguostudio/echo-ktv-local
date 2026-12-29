use serde_json::{Number, Value, json};
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::path::Path;

use sha2::{Digest, Sha256};

pub fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

pub fn round_dp(value: f64, places: i32) -> f64 {
    let factor = 10f64.powi(places);
    let rounded = (value * factor).round_ties_even() / factor;
    if rounded == 0.0 { 0.0 } else { rounded }
}

pub fn median(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    Some(if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    })
}

pub fn percentile_linear(values: &[f64], q: f64) -> f64 {
    if values.is_empty() || values.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let pos = (q / 100.0) * (sorted.len() - 1) as f64;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    sorted[lo] + (pos - lo as f64) * (sorted[hi] - sorted[lo])
}

fn push_py_number(out: &mut String, n: &Number) {
    if let Some(i) = n.as_i64() {
        let _ = write!(out, "{i}");
        return;
    }
    if let Some(u) = n.as_u64() {
        let _ = write!(out, "{u}");
        return;
    }
    let raw = serde_json::to_string(n).unwrap_or_else(|_| "0.0".into());
    if let Some(pos) = raw.find(['e', 'E']) {
        let (mantissa, exp) = (&raw[..pos], &raw[pos + 1..]);
        let (sign, digits) = if let Some(r) = exp.strip_prefix('-') {
            ('-', r)
        } else {
            ('+', exp.strip_prefix('+').unwrap_or(exp))
        };
        let _ = write!(out, "{mantissa}e{sign}{:0>2}", digits);
    } else {
        out.push_str(&raw);
    }
}

fn write_py_json(out: &mut String, value: &Value, compact: bool) {
    let (item_sep, kv_sep) = if compact { (",", ":") } else { (", ", ": ") };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => push_py_number(out, n),
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_default()),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                write_py_json(out, item, compact);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(item_sep);
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push_str(kv_sep);
                write_py_json(out, v, compact);
            }
            out.push('}');
        }
    }
}

pub fn py_json_dumps(value: &Value, compact: bool) -> String {
    let mut out = String::new();
    write_py_json(&mut out, value, compact);
    out
}

pub fn json_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64().filter(|v| v.is_finite()),
        _ => None,
    }
}

pub fn json_strict_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok())),
        _ => None,
    }
}

pub fn is_truthy(val: Option<&Value>) -> bool {
    match val {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(m)) => !m.is_empty(),
    }
}

pub fn remap_lines<F>(
    lines: &[Value],
    reject_neg: bool,
    mut mapped: F,
) -> Result<Vec<Value>, String>
where
    F: FnMut(f64) -> Result<f64, String>,
{
    let mut shift_obj = |obj: &Value| -> Result<Value, String> {
        let mut map = obj.as_object().ok_or("Expected object")?.clone();
        let s = map.get("start").and_then(json_f64).ok_or("Missing start")?;
        let e = map.get("end").and_then(json_f64).ok_or("Missing end")?;
        let (ns, ne) = (mapped(s)?, mapped(e)?);
        if (reject_neg && ns < 0.0) || ne <= ns {
            return Err("Collapsed or out-of-range cue".into());
        }
        map.insert("start".into(), json!(ns));
        map.insert("end".into(), json!(ne));
        Ok(Value::Object(map))
    };
    let mut out = Vec::with_capacity(lines.len());
    for row in lines {
        let mut shifted = shift_obj(row)?;
        let words = row
            .get("words")
            .and_then(Value::as_array)
            .ok_or("Missing words")?;
        let shifted_words: Result<Vec<Value>, String> = words.iter().map(&mut shift_obj).collect();
        shifted
            .as_object_mut()
            .unwrap()
            .insert("words".into(), Value::Array(shifted_words?));
        out.push(shifted);
    }
    Ok(out)
}
