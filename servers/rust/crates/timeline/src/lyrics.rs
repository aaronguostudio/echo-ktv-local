use crate::alignment::assess;
use crate::util::{percentile_linear, round_dp, sha256_file};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Clone, Debug)]
struct LineRow {
    start: f64,
    end: f64,
    text: String,
    parts: Vec<(String, f64)>,
}

type VoiceProfile = ((f64, f64), Vec<(f64, f64)>);

#[derive(Clone, Eq, PartialEq, Hash)]
struct VoiceCacheKey {
    path: PathBuf,
    size: u64,
    mtime_nanos: u128,
    digest: String,
}

fn voice_cache() -> &'static Mutex<HashMap<VoiceCacheKey, Option<VoiceProfile>>> {
    static CACHE: OnceLock<Mutex<HashMap<VoiceCacheKey, Option<VoiceProfile>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn read_text_file(path: Option<&Path>) -> String {
    let Some(p) = path else { return String::new() };
    let Ok(meta) = fs::metadata(p) else {
        return String::new();
    };
    if !meta.is_file() || meta.len() > 2_000_000 {
        return String::new();
    }
    let Ok(bytes) = fs::read(p) else {
        return String::new();
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return String::new();
    };
    text.strip_prefix('\u{feff}').unwrap_or(&text).to_string()
}

fn scan_digits(b: &[u8], start: usize, max: usize) -> usize {
    let limit = (start + max).min(b.len());
    let mut j = start;
    while j < limit && b[j].is_ascii_digit() {
        j += 1;
    }
    j
}

fn split_lines_py(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .flat_map(|s| s.strip_suffix('\r').unwrap_or(s).split('\r'))
}

fn ass_seconds(value: &str) -> Result<f64, ()> {
    let mut it = value.split(':');
    let h = it.next().ok_or(())?.trim().parse::<i64>().map_err(|_| ())?;
    let m = it.next().ok_or(())?.trim().parse::<i64>().map_err(|_| ())?;
    let s = it.next().ok_or(())?.trim().parse::<f64>().map_err(|_| ())?;
    if it.next().is_some() {
        return Err(());
    }
    let res = (h as f64) * 3600.0 + (m as f64) * 60.0 + s;
    if res.is_finite() && (0.0..=86400.0).contains(&res) {
        Ok(res)
    } else {
        Err(())
    }
}

fn clean_ass(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        if let Some(close) = rest[open + 1..].find('}') {
            rest = &rest[open + 2 + close..];
        } else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.replace(r"\N", " ")
        .replace(r"\n", " ")
        .replace(r"\h", " ")
}

fn find_karaoke_tag(s: &str) -> Option<(usize, usize, u32)> {
    let mut off = 0;
    while let Some(ro) = s[off..].find('{') {
        let open = off + ro;
        let close = open + 1 + s[open + 1..].find('}')?;
        let inner = &s[open + 1..close];
        let b = inner.as_bytes();
        for i in 0..b.len() {
            if b[i] != b'\\' || !b.get(i + 1).is_some_and(|c| c.eq_ignore_ascii_case(&b'k')) {
                continue;
            }
            let ds = match (b.get(i + 2), b.get(i + 3)) {
                (Some(c), Some(d))
                    if (c.eq_ignore_ascii_case(&b'f') || c.eq_ignore_ascii_case(&b'o'))
                        && d.is_ascii_digit() =>
                {
                    i + 3
                }
                (Some(d), _) if d.is_ascii_digit() => i + 2,
                _ => continue,
            };
            let de = scan_digits(b, ds, 6);
            if let Ok(cs) = inner[ds..de].parse::<u32>() {
                return Some((open, close + 1, cs));
            }
        }
        off = close + 1;
    }
    None
}

fn parse_ass(text: &str) -> Vec<LineRow> {
    let (mut current, mut other) = (Vec::new(), Vec::new());
    for item in split_lines_py(text) {
        if !item.starts_with("Dialogue:") {
            continue;
        }
        let fields: Vec<&str> = item.splitn(10, ',').collect();
        if fields.len() != 10 {
            continue;
        }
        let style = fields[3].trim().to_ascii_lowercase();
        if style == "next" {
            continue;
        }
        let (Ok(start), Ok(end)) = (ass_seconds(fields[1]), ass_seconds(fields[2])) else {
            continue;
        };
        let body = fields[9];
        let plain = clean_ass(body);
        if end <= start || plain.trim().is_empty() {
            continue;
        }
        let (mut sections, mut cs_vals, mut rem) = (Vec::new(), Vec::new(), body);
        while let Some((open, after, cs)) = find_karaoke_tag(rem) {
            sections.push(&rem[..open]);
            cs_vals.push(cs);
            rem = &rem[after..];
        }
        sections.push(rem);
        let mut parts: Vec<(String, f64)> = cs_vals
            .iter()
            .zip(sections.iter().skip(1))
            .map(|(&cs, &seg)| (clean_ass(seg), (cs as f64) / 100.0))
            .collect();
        if !clean_ass(sections[0]).is_empty() {
            parts.clear();
        }
        let row = LineRow {
            start,
            end,
            text: plain,
            parts,
        };
        if style == "current" {
            current.push(row)
        } else {
            other.push(row)
        };
    }
    let mut chosen = if !current.is_empty() { current } else { other };
    chosen.sort_by(|a, b| a.start.total_cmp(&b.start));
    chosen
}

fn find_lrc_offset(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    for i in 0..b.len().saturating_sub(8) {
        if b[i] == b'[' && b[i + 1..i + 8].eq_ignore_ascii_case(b"offset:") {
            let rest = text[i + 8..].trim_start();
            let rb = rest.as_bytes();
            let d0 = usize::from(rb.first().is_some_and(|&c| c == b'+' || c == b'-'));
            let j = scan_digits(rb, d0, 8);
            if j > d0
                && rb.get(j) == Some(&b']')
                && let Ok(v) = rest[..j].parse::<i64>()
            {
                return Some(v);
            }
        }
    }
    None
}

fn parse_lrc_times(line: &str) -> (String, Vec<(u32, f64)>) {
    let (b, mut body, mut times) = (
        line.as_bytes(),
        String::with_capacity(line.len()),
        Vec::new(),
    );
    let (mut i, mut last) = (0, 0);
    while i < b.len() {
        if b[i] == b'[' {
            let m_end = scan_digits(b, i + 1, 3);
            if m_end > i + 1 && b.get(m_end) == Some(&b':') {
                let s0 = m_end + 1;
                let s_int = match (b.get(s0), b.get(s0 + 1)) {
                    (Some(b'0'..=b'5'), Some(c)) if c.is_ascii_digit() => Some(s0 + 2),
                    (Some(a), _) if a.is_ascii_digit() => Some(s0 + 1),
                    _ => None,
                };
                if let Some(mut j) = s_int {
                    if b.get(j) == Some(&b'.') {
                        let k = scan_digits(b, j + 1, b.len());
                        if k > j + 1 {
                            j = k;
                        }
                    }
                    if b.get(j) == Some(&b']')
                        && let (Ok(m), Ok(s)) = (
                            line[i + 1..m_end].parse::<u32>(),
                            line[s0..j].parse::<f64>(),
                        )
                    {
                        body.push_str(&line[last..i]);
                        times.push((m, s));
                        i = j + 1;
                        last = i;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    body.push_str(&line[last..]);
    (body.trim().to_string(), times)
}

fn is_lrc_credit(body: &str) -> bool {
    ["作词", "作曲", "作詞", "编曲", "編曲", "制作人", "製作人"]
        .iter()
        .any(|p| {
            body.strip_prefix(p)
                .is_some_and(|r| r.trim_start().starts_with([':', '：']))
        })
}

fn parse_lrc(text: &str) -> Vec<LineRow> {
    let advance = find_lrc_offset(text).map_or(0.0, |v| (v as f64) / 1000.0);
    let mut entries = Vec::new();
    for item in split_lines_py(text) {
        let (body, times) = parse_lrc_times(item);
        if body.is_empty() || is_lrc_credit(&body) {
            continue;
        }
        for (m, s) in times {
            let start = ((m as f64) * 60.0 + s - advance).max(0.0);
            if start < 1.0 && (body.contains(" - ") || body.contains('：')) {
                continue;
            }
            entries.push(LineRow {
                start,
                end: start + 6.0,
                text: body.clone(),
                parts: Vec::new(),
            });
        }
    }
    entries.sort_by(|a, b| a.start.total_cmp(&b.start));
    for i in 0..entries.len().saturating_sub(1) {
        let gap = entries[i + 1].start - entries[i].start;
        if gap > 6.0 && gap <= 11.0 {
            entries[i].end = entries[i + 1].start;
        }
    }
    entries
}

fn compute_voice(path: &Path) -> Option<VoiceProfile> {
    let mut child = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-t", "720", "-ac", "1", "-ar", "8000", "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(4);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let raw = reader.join().ok()?;
    if !status.is_some_and(|s| s.success()) || raw.len() / 4 < 8000 {
        return None;
    }
    let n_frames = (raw.len() / 4) / 400;
    let energy: Vec<f64> = (0..n_frames)
        .map(|f| {
            let base = f * 1600;
            let sum: f64 = (0..400)
                .map(|s| {
                    let v =
                        f32::from_le_bytes(raw[base + s * 4..base + s * 4 + 4].try_into().unwrap())
                            as f64;
                    v * v
                })
                .sum();
            sum / 400.0
        })
        .collect();
    let rms: Vec<f64> = energy
        .chunks_exact(2)
        .map(|c| ((c[0] + c[1]) / 2.0).sqrt())
        .collect();
    if rms.len() < 10 {
        return None;
    }
    let peak = percentile_linear(&rms[..rms.len().min(1800)], 95.0);
    if !peak.is_finite() || peak < 0.002 {
        return None;
    }
    let mut starts = [0.0f64; 3];
    for (idx, strength) in [0.15, 0.20, 0.25].into_iter().enumerate() {
        let thresh = peak * strength;
        starts[idx] = (0..=rms.len() - 10)
            .find(|&i| rms[i..i + 10].iter().filter(|&&r| r >= thresh).count() >= 7)
            .map(|i| (i as f64) / 10.0)?;
    }
    let opening = (
        starts[0].min(starts[1]).min(starts[2]),
        starts[0].max(starts[1]).max(starts[2]),
    );
    let q_thresh = (0.05 * peak).max(0.0015);
    let quiet: Vec<bool> = energy.iter().map(|&e| e.sqrt() < q_thresh).collect();
    let (mut gaps, mut i) = (Vec::new(), 0);
    while i < quiet.len() {
        if quiet[i] {
            let a = i;
            while i < quiet.len() && quiet[i] {
                i += 1;
            }
            if i - a >= 20
                && a >= 10
                && i + 10 < quiet.len()
                && quiet[a - 10..a].iter().filter(|&&q| q).count() <= 6
                && quiet[i..i + 10].iter().filter(|&&q| q).count() <= 6
            {
                gaps.push(((a as f64) / 20.0, (i as f64) / 20.0));
            }
        } else {
            i += 1;
        }
    }
    Some((opening, gaps))
}

fn voice_profile(vocals: Option<&Path>) -> Option<VoiceProfile> {
    let path = vocals?;
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let key = (meta.len() <= 16_000_000)
        .then(|| sha256_file(path).ok())
        .flatten()
        .map(|digest| VoiceCacheKey {
            path: path.to_path_buf(),
            size: meta.len(),
            mtime_nanos,
            digest,
        });
    if let Some(ref k) = key
        && let Ok(guard) = voice_cache().lock()
        && let Some(cached) = guard.get(k)
    {
        return cached.clone();
    }
    let computed = compute_voice(path);
    if let Some(k) = key
        && let Ok(mut guard) = voice_cache().lock()
    {
        if guard.len() >= 64 {
            guard.clear();
        }
        guard.insert(k, computed.clone());
    }
    computed
}

fn is_cjk(c: char) -> bool {
    ('\u{3400}'..='\u{9fff}').contains(&c)
}

fn is_soft_credit_text(text: &str) -> bool {
    let trimmed = text.trim();
    let Some(dash_pos) = trimmed.find(['-', '–', '—']) else {
        return false;
    };
    let dash_len = trimmed[dash_pos..].chars().next().unwrap().len_utf8();
    let (left, right) = (&trimmed[..dash_pos], &trimmed[dash_pos + dash_len..]);
    let has_ws = left.chars().last().is_some_and(char::is_whitespace)
        && right.chars().next().is_some_and(char::is_whitespace);
    let (l, r) = (left.trim_end(), right.trim_start());
    let (lc, rc) = (l.chars().count(), r.chars().count());
    has_ws
        && (1..=16).contains(&lc)
        && (1..=16).contains(&rc)
        && l.chars().all(is_cjk)
        && r.chars().all(is_cjk)
}

fn strip_card(mut rows: Vec<LineRow>) -> Vec<LineRow> {
    if rows.len() > 1 && rows[1].start - rows[0].start > 12.0 && is_soft_credit_text(&rows[0].text)
    {
        rows.remove(0);
    }
    rows
}

fn matching_text(a: &[LineRow], b: &[LineRow]) -> bool {
    let norm = |t: &str| {
        t.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| norm(&x.text) == norm(&y.text))
}

fn after_dialogue(
    rows: &[LineRow],
    raw: &[LineRow],
    pauses: &[(f64, f64)],
    duration: f64,
) -> Option<Vec<LineRow>> {
    if raw.is_empty() || duration - rows.last()?.start < 45.0 || !matching_text(rows, raw) {
        return None;
    }
    for &(a, b) in pauses {
        if b - a < 10.0
            || !(a < raw[0].start && raw[0].start < b)
            || raw.iter().filter(|l| a < l.start && l.start < b).count() < 3
        {
            continue;
        }
        let shift = b - raw[0].start;
        let tail = duration - raw.last()?.start - shift;
        if !(2.0 < tail && tail < 24.0) {
            continue;
        }
        if pauses.iter().any(|&(s, e)| {
            b + 10.0 <= e && e - s >= 1.4 && raw.iter().any(|l| (l.start + shift - e).abs() < 0.4)
        }) {
            return Some(
                raw.iter()
                    .map(|r| LineRow {
                        start: r.start + shift,
                        end: r.end + shift,
                        ..r.clone()
                    })
                    .collect(),
            );
        }
    }
    None
}

fn parse_header_shift(header: &str) -> f64 {
    let mut rem = header;
    while let Some(pos) = rem.find("shift=") {
        rem = &rem[pos + 6..];
        let b = rem.as_bytes();
        let d0 = usize::from(b.first().is_some_and(|&c| c == b'+' || c == b'-'));
        let mut j = scan_digits(b, d0, 4);
        if j > d0 {
            if b.get(j) == Some(&b'.') {
                let k = scan_digits(b, j + 1, b.len());
                if k > j + 1 {
                    j = k;
                }
            }
            if let Ok(v) = rem[..j].parse::<f64>() {
                return v;
            }
        }
    }
    0.0
}

fn parse_header_anchors(header: &str) -> Option<(u64, u64)> {
    let mut rem = header;
    while let Some(pos) = rem.find("anchors=") {
        rem = &rem[pos + 8..];
        let b = rem.as_bytes();
        let j = scan_digits(b, 0, 6);
        if j > 0 && b.get(j) == Some(&b'/') {
            let k = scan_digits(b, j + 1, 6);
            if k > j + 1
                && let (Ok(a), Ok(n)) = (rem[..j].parse::<u64>(), rem[j + 1..k].parse::<u64>())
            {
                return Some((a, n));
            }
        }
    }
    None
}

fn select(
    rows: Vec<LineRow>,
    raw: Vec<LineRow>,
    header: &str,
    opening: Option<(f64, f64)>,
    pauses: &[(f64, f64)],
    duration: f64,
) -> (Vec<LineRow>, &'static str, &'static str) {
    if rows.is_empty() {
        return if !raw.is_empty() {
            (raw, "review", "使用原始逐行歌词，字间时间为估算")
        } else {
            (Vec::new(), "missing", "暂无独立歌词")
        };
    }
    let delta = parse_header_shift(header);
    let sparse = parse_header_anchors(header).is_some_and(|(a, b)| (a as f64) < 0.25 * (b as f64));
    let stable = opening.is_some_and(|(lo, hi)| hi - lo <= 0.8);
    let opening_matches = |t: f64| {
        stable && opening.is_some_and(|(lo, hi)| (t - lo).abs().max((t - hi).abs()) <= 1.25)
    };

    if rows.last().unwrap().start >= duration {
        if !raw.is_empty()
            && raw.last().unwrap().start < duration
            && matching_text(&rows, &raw)
            && (!stable || opening_matches(raw[0].start))
        {
            return (raw, "fallback", "校准后超出片尾，已恢复同版原始歌词");
        }
        if delta != 0.0
            && rows[0].start - delta >= 0.0
            && rows.last().unwrap().start - delta < duration
            && opening_matches(rows[0].start - delta)
        {
            let adjusted = rows
                .into_iter()
                .map(|r| LineRow {
                    start: r.start - delta,
                    end: r.end - delta,
                    ..r
                })
                .collect();
            return (adjusted, "fallback", "已撤回越界偏移，请试听核对");
        }
        return (rows, "review", "歌词超出片尾，请核对版本");
    }
    if delta < -15.0
        && duration.is_finite()
        && let Some(recovered) = after_dialogue(&rows, &raw, pauses, duration)
    {
        return (
            recovered,
            "fallback",
            "开场含对白，已按两处起唱点调整，请试听",
        );
    }
    if duration.is_finite()
        && delta.abs() > 20.0
        && duration - rows.last().unwrap().end > (0.2 * duration).max(45.0)
    {
        return (rows, "review", "尾段较长，请核对歌词版本");
    }
    if sparse
        || (opening.is_some() && !opening_matches(rows[0].start))
        || (opening.is_none() && delta.abs() > 3.0)
    {
        return (rows, "review", "人声定位不确定，可手动微调");
    }
    let note = if rows.iter().any(|r| !r.parts.is_empty()) {
        "逐字歌词"
    } else {
        "逐行歌词"
    };
    (rows, "ready", note)
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || ('\u{00c0}'..='\u{00ff}').contains(&c)
}

fn tokenize_plain_line(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let (n, mut i, mut out) = (chars.len(), 0, Vec::new());
    while i < n {
        let start = i;
        while i < n && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        if is_word_char(chars[i]) {
            while i < n && is_word_char(chars[i]) {
                i += 1;
            }
            while i + 1 < n && matches!(chars[i], '\'' | '’' | '-') && is_word_char(chars[i + 1])
            {
                i += 1;
                while i < n && is_word_char(chars[i]) {
                    i += 1;
                }
            }
        } else {
            i += 1;
        }
        while i < n && chars[i].is_whitespace() {
            i += 1;
        }
        out.push(chars[start..i].iter().collect());
    }
    out
}

fn fit_pause(words: &mut [Value], text: &str, pauses: &[(f64, f64)]) {
    if words.len() < 4 || !text.chars().any(is_cjk) {
        return;
    }
    let splits: Vec<usize> = words[..words.len() - 1]
        .iter()
        .enumerate()
        .filter_map(|(idx, w)| {
            w.get("text")?
                .as_str()?
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '，' | '。' | '！' | '？' | '、' | '；'))
                .then_some(idx + 1)
        })
        .collect();
    if splits.len() != 1 || !(2..=words.len() - 2).contains(&splits[0]) {
        return;
    }
    let i = splits[0];
    let (start, split, end) = (
        words[0]["start"].as_f64().unwrap(),
        words[i]["start"].as_f64().unwrap(),
        words.last().unwrap()["end"].as_f64().unwrap(),
    );
    let fits: Vec<(f64, f64)> = pauses
        .iter()
        .copied()
        .filter(|&(a, b)| start + 0.65 <= a && a <= split && split <= b && b <= end - 0.65)
        .collect();
    if fits.len() != 1 {
        return;
    }
    let (a, b) = fits[0];
    if (a - start) < 0.4 * (split - start) || (end - b) < 0.4 * (end - split) {
        return;
    }
    let (left, right) = words.split_at_mut(i);
    for (group, t0, t1) in [(left, start, a), (right, b, end)] {
        let (x, y) = (
            group[0]["start"].as_f64().unwrap(),
            group.last().unwrap()["end"].as_f64().unwrap(),
        );
        if y == x {
            continue;
        }
        for w in group.iter_mut() {
            for field in ["start", "end"] {
                let val = w[field].as_f64().unwrap();
                w[field] = json!(round_dp(t0 + (val - x) / (y - x) * (t1 - t0), 3));
            }
        }
    }
}

fn render(rows: &[LineRow], duration: f64, pauses: &[(f64, f64)]) -> Vec<Value> {
    let mut lines = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let next_start = rows.get(i + 1).map_or(duration, |r| r.start);
        let start = round_dp(row.start, 3);
        let mut end = round_dp(row.end.min(next_start).min(duration), 3);
        if end <= start {
            continue;
        }
        let total: f64 = row.parts.iter().map(|(_, t)| *t).sum();
        let (parts, factor): (Vec<(String, f64)>, f64) =
            if total == 0.0 || row.parts.iter().any(|(s, t)| !s.is_empty() && *t == 0.0) {
                let units = tokenize_plain_line(&row.text);
                let len = units.len().max(1) as f64;
                (
                    units.into_iter().map(|s| (s, 1.0)).collect(),
                    (end - start) / len,
                )
            } else {
                (row.parts.clone(), ((end - start) / total).min(1.0))
            };
        let (mut words, mut cursor) = (Vec::new(), start);
        for (text, length) in parts {
            let a = round_dp(cursor, 3);
            cursor += length * factor;
            let b = round_dp(cursor, 3).min(end);
            if !text.is_empty() && b > a {
                words.push(json!({"text": text, "start": a, "end": b}));
            }
        }
        let joined: String = words
            .iter()
            .filter_map(|w| w.get("text").and_then(Value::as_str))
            .collect();
        if words.is_empty() || joined != row.text {
            words = vec![json!({"text": row.text, "start": start, "end": end})];
        }
        if !pauses.is_empty() && !row.parts.is_empty() {
            fit_pause(&mut words, &row.text, pauses);
        }
        if !row.parts.is_empty() {
            let last_end = words.last().unwrap()["end"].as_f64().unwrap();
            if end - last_end > 6.0 {
                end = round_dp(last_end + 0.8, 3);
            }
        }
        lines.push(json!({"start": start, "end": end, "text": row.text, "words": words}));
    }
    lines
}

/// Only accept captions that can produce visible lyrics on this track.
pub fn has_usable_timeline(ext: &str, text: &str, duration: f64) -> bool {
    let rows = strip_card(if ext == "lrc" {
        parse_lrc(text)
    } else {
        parse_ass(text)
    });
    let end = if duration.is_finite() && duration > 0.0 {
        duration
    } else {
        f64::INFINITY
    };
    !render(&rows, end, &[]).is_empty()
}

pub fn timeline_paths(
    ass: Option<&Path>,
    vocals: Option<&Path>,
    duration: f64,
    raw_lrc: Option<&Path>,
) -> Value {
    let duration = if !duration.is_finite() || duration <= 0.0 {
        f64::INFINITY
    } else {
        duration
    };
    let derived_lrc = raw_lrc.map(Path::to_path_buf).or_else(|| {
        ass.filter(|a| a.file_name().is_some())
            .map(|a| a.with_extension("lrc"))
    });
    let reviewed_path = ass
        .filter(|a| a.file_name().is_some())
        .map(|a| a.with_extension("reviewed.lrc"));
    let evidence_path = ass
        .filter(|a| a.file_name().is_some())
        .map(|a| a.with_extension("anchors.json"));

    let reviewed = strip_card(parse_lrc(&read_text_file(reviewed_path.as_deref())));
    if !reviewed.is_empty()
        && reviewed.last().unwrap().start < duration
        && reviewed.windows(2).all(|w| w[0].start < w[1].start)
    {
        return assess(
            render(&reviewed, duration, &[]),
            "ready",
            "此版本已抽听校准，字间时间为估算",
            "reviewed",
            "",
            None,
            duration,
        );
    }

    let text = read_text_file(ass);
    let rows = strip_card(parse_ass(&text));
    let had_ass = !rows.is_empty();
    let raw = strip_card(parse_lrc(&read_text_file(derived_lrc.as_deref())));
    let (opening, pauses) = if had_ass {
        voice_profile(vocals).map_or((None, Vec::new()), |(op, ps)| (Some(op), ps))
    } else {
        (None, Vec::new())
    };
    let header: String = text.chars().take(500).collect();
    let (selected, status, base_note) = select(rows, raw, &header, opening, &pauses, duration);
    let refine = status == "ready" && header.contains("; vocal-aligned:");
    let lines = render(&selected, duration, if refine { &pauses } else { &[] });
    if lines.is_empty() {
        return assess(
            Vec::new(),
            "missing",
            "暂无可用的同步歌词",
            "none",
            "",
            None,
            duration,
        );
    }
    let source = if status == "fallback" {
        "fallback"
    } else if had_ass {
        "ass"
    } else {
        "lrc"
    };
    let note = if source == "ass" && header.contains("; echo-asr-v1") {
        if status == "ready" {
            "AI 识别歌词，个别字词可能有误".into()
        } else {
            format!("AI 识别歌词，{base_note}")
        }
    } else {
        base_note.into()
    };
    assess(
        lines,
        status,
        &note,
        source,
        &read_text_file(evidence_path.as_deref()),
        vocals.filter(|p| p.is_file()),
        duration,
    )
}

pub fn timeline_folder(folder: &Path, duration: f64) -> Value {
    let ass = folder.join("lyrics.ass");
    let (m4a, wav) = (folder.join("vocals.m4a"), folder.join("vocals.wav"));
    let vocals = if m4a.is_file() {
        Some(m4a.as_path())
    } else if wav.is_file() {
        Some(wav.as_path())
    } else {
        None
    };
    timeline_paths(Some(&ass), vocals, duration, None)
}
