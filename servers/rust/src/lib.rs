//! Standalone room protocol. No HTTP types, browser assumptions or child process handles.
mod corrections;
pub mod jobs;
pub mod room;
pub mod storage;

use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug)]
pub struct Fault(pub u16, pub &'static str);
pub type Result<T> = std::result::Result<T, Fault>;
pub const OFFLINE: Fault = Fault(503, "请接回原来的曲库硬盘");
pub const MISSING: Fault = Fault(404, "没有找到这个本地版本");
pub const STALE: Fault = Fault(409, "已经换歌，请刷新");

impl From<std::io::Error> for Fault {
    fn from(_: std::io::Error) -> Self {
        Fault(500, "无法读写本机文件，请检查权限和剩余空间")
    }
}
fn token<const N: usize>() -> String {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("operating system random generator");
    hex::encode(buf)
}
fn millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn field<'a>(d: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    match d.get(key) {
        None => Ok(""),
        Some(Value::String(s)) if s.chars().count() <= max && !s.chars().any(|c| c < ' ') => {
            Ok(s.trim())
        }
        _ => Err(Fault(400, "请检查输入内容")),
    }
}
fn flag(d: &Value) -> Result<bool> {
    d["value"].as_bool().ok_or(Fault(400, "请选择开或关"))
}
fn round(n: f64) -> f64 {
    (n * 1000.).round_ties_even() / 1000.
}
fn number(v: &Value, min: f64, max: f64) -> Result<f64> {
    v.as_f64()
        .filter(|x| (min..=max).contains(x))
        .map(round)
        .ok_or(Fault(400, "数值超出范围，请刷新后重试"))
}
