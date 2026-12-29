use crate::text::{CHINESE, artist_alias, language_filter, normalize};
use regex::Regex;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

static BROWSE_EXCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)混音|翻唱|伴奏|cover[：:]|remix").expect("browse regex"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileStamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime_sec: i64,
    mtime_nsec: i64,
    ctime_sec: i64,
    ctime_nsec: i64,
}

pub fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileStamp {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime_sec: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
            ctime_sec: meta.ctime(),
            ctime_nsec: meta.ctime_nsec(),
        })
    }
    #[cfg(not(unix))]
    {
        use std::time::UNIX_EPOCH;
        let dur = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        Some(FileStamp {
            dev: 0,
            ino: 0,
            len: meta.len(),
            mtime_sec: dur.map_or(0, |d| d.as_secs() as i64),
            mtime_nsec: dur.map_or(0, |d| i64::from(d.subsec_nanos())),
            ctime_sec: 0,
            ctime_nsec: 0,
        })
    }
}

pub fn recording_language<'a>(artist: &str, title: &str, lang: &'a str) -> &'a str {
    match (artist, title, lang) {
        ("KATSEYE", "Touch", "韩语") => "英语",
        _ => lang,
    }
}

fn sqlite_uri(path: &Path) -> Option<String> {
    let resolved = fs::canonicalize(path).ok()?;
    let raw = resolved.to_str()?;
    let mut encoded = String::with_capacity(raw.len() + 32);
    encoded.push_str("file:");
    for ch in raw.chars() {
        match ch {
            '%' => encoded.push_str("%25"),
            '?' => encoded.push_str("%3F"),
            '#' => encoded.push_str("%23"),
            _ => encoded.push(ch),
        }
    }
    encoded.push_str("?mode=ro&immutable=1");
    Some(encoded)
}

fn open_readonly(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    let uri = sqlite_uri(path)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(&uri, flags).ok()?;
    let _ = db.pragma_update(None, "mmap_size", 268_435_456i64);
    Some(db)
}

pub fn stats(path: &Path) -> Value {
    let default = || json!({"songs": 0, "artists": 0});
    let Some(db) = open_readonly(path) else {
        return default();
    };
    let Ok(mut stmt) = db.prepare("SELECT name, value FROM metadata") else {
        return default();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        let name: String = row.get(0)?;
        let val = match row.get_ref(1)? {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(i) => Value::from(i),
            ValueRef::Real(f) => Value::from(f),
            ValueRef::Text(b) => Value::String(String::from_utf8_lossy(b).into_owned()),
            ValueRef::Blob(_) => Value::Null,
        };
        Ok((name, val))
    }) else {
        return default();
    };
    let mut map = Map::new();
    for entry in rows {
        let Ok((k, v)) = entry else {
            return default();
        };
        map.insert(k, v);
    }
    Value::Object(map)
}

pub fn contains(path: &Path, artist: &str, title: &str, lang: &str) -> bool {
    if artist.is_empty() || title.is_empty() {
        return false;
    }
    let Some(db) = open_readonly(path) else {
        return false;
    };
    let Ok(mut stmt) = db.prepare(
        "SELECT t.lang FROM terms k JOIN tracks t ON t.id=k.song
         WHERE k.key=?1 AND k.role=0 AND t.artist=?2 AND t.title=?3",
    ) else {
        return false;
    };
    let key = normalize(title);
    let Ok(rows) = stmt.query_map((&key, artist, title), |row| {
        Ok(row.get::<_, Option<String>>(0)?.unwrap_or_default())
    }) else {
        return false;
    };
    for raw in rows.flatten() {
        if recording_language(artist, title, &raw) == lang {
            return true;
        }
    }
    false
}

pub fn search(path: &Path, q: &str, limit: usize) -> Vec<Value> {
    let trimmed: String = q.trim().chars().take(150).collect();
    let (text, language) = language_filter(&trimmed);
    let limit = limit.min(100);
    if limit == 0 {
        return Vec::new();
    }
    let Some(db) = open_readonly(path) else {
        return Vec::new();
    };
    if !language.is_empty() && text.is_empty() {
        return browse(&db, language, limit);
    }
    let key = normalize(&text);
    if key.is_empty() {
        return Vec::new();
    }
    let alias = normalize(&artist_alias(&text));
    let mut rows = if !alias.is_empty() && alias != key {
        find(&db, &alias, limit, language)
    } else {
        Vec::new()
    };
    if rows.is_empty() {
        rows = find(&db, &key, limit, language);
    }
    rows
}

fn allowed_languages(language: &str) -> Vec<&str> {
    if language == "中文" {
        CHINESE.to_vec()
    } else {
        vec![language]
    }
}

fn browse(db: &Connection, language: &str, limit: usize) -> Vec<Value> {
    let languages = allowed_languages(language);
    let slots = vec!["?"; languages.len()].join(",");
    let sql = format!(
        "SELECT title,artist,lang FROM tracks
         WHERE lang IN ({slots}) AND artist!='' ORDER BY popularity DESC LIMIT 600"
    );
    let Ok(mut stmt) = db.prepare(&sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(params_from_iter(languages.iter()), |row| {
        Ok((
            row.get::<_, Option<String>>(0)?.unwrap_or_default(),
            row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        ))
    }) else {
        return Vec::new();
    };

    let mut result = Vec::new();
    let mut singers = HashSet::new();
    for (title, artist, raw_lang) in rows.flatten() {
        let lang = recording_language(&artist, &title, &raw_lang).to_owned();
        if !languages.iter().any(|&l| l == lang) {
            continue;
        }
        if singers.contains(&artist) || BROWSE_EXCLUDE.is_match(&title) {
            continue;
        }
        if lang == "英语" && !title.bytes().any(|b| b.is_ascii_alphabetic()) {
            continue;
        }
        singers.insert(artist.clone());
        result.push(json!({"title": title, "artist": artist, "lang": lang}));
        if result.len() >= limit {
            break;
        }
    }
    result
}

#[derive(Clone, Copy)]
struct Score {
    priority: u8,
    popularity: f64,
    song: i64,
}

impl Score {
    fn cmp_rank(&self, other: &Self) -> std::cmp::Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| other.popularity.total_cmp(&self.popularity))
            .then_with(|| self.song.cmp(&other.song))
    }
}

fn add_score(scores: &mut HashMap<i64, Score>, song: i64, priority: u8, popularity: f64) {
    let cand = Score {
        priority,
        popularity,
        song,
    };
    match scores.get(&song) {
        Some(prev) if prev.cmp_rank(&cand).is_le() => {}
        _ => {
            scores.insert(song, cand);
        }
    }
}

fn find(db: &Connection, key: &str, limit: usize, language: &str) -> Vec<Value> {
    let mut scores: HashMap<i64, Score> = HashMap::new();

    let mut parts: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (byte_idx, _) in key.char_indices().skip(1) {
        let (first, last) = key.split_at(byte_idx);
        parts.entry(first).or_default().insert(last);
        parts.entry(last).or_default().insert(first);
    }

    if !parts.is_empty() {
        let keys_vec: Vec<&str> = parts.keys().copied().collect();
        let slots = vec!["?"; keys_vec.len()].join(",");
        let sql = format!(
            "SELECT k.key,k.song,k.popularity,t.name,t.cap,t.full
             FROM terms k JOIN tracks t ON t.id=k.song
             WHERE k.key IN ({slots}) AND k.role IN (1,3)"
        );
        if let Ok(mut stmt) = db.prepare(&sql)
            && let Ok(rows) = stmt.query_map(params_from_iter(keys_vec.iter()), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                    row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                ))
            })
        {
            for (artist_key, song, pop, title, initials, full) in rows.flatten() {
                if let Some(wanted_set) = parts.get(artist_key.as_str()) {
                    let artist_one = artist_key.chars().count() == 1;
                    for &wanted in wanted_set {
                        if wanted == title || wanted == initials || wanted == full {
                            let prio = if artist_one || wanted.chars().count() == 1 {
                                3
                            } else {
                                0
                            };
                            add_score(&mut scores, song, prio, pop);
                        } else if title.starts_with(wanted)
                            || initials.starts_with(wanted)
                            || full.starts_with(wanted)
                        {
                            add_score(&mut scores, song, 4, pop);
                        } else if title.contains(wanted) {
                            add_score(&mut scores, song, 6, pop);
                        }
                    }
                }
            }
        }
    }

    let budget = (limit * 4).max(60);
    if let Ok(mut stmt) = db.prepare(
        "SELECT song,role,popularity FROM terms WHERE key=?1 AND role<4
         ORDER BY popularity DESC LIMIT ?2",
    ) && let Ok(rows) = stmt.query_map((key, budget as i64), |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
        ))
    }) {
        for (song, role, pop) in rows.flatten() {
            let prio = match role {
                0 | 1 => 1,
                2 | 3 => 2,
                _ => continue,
            };
            add_score(&mut scores, song, prio, pop);
        }
    }

    if scores.len() < budget {
        let upper = format!("{key}\u{10ffff}");
        if let Ok(mut stmt) = db.prepare(
            "SELECT song,role,popularity FROM terms
             WHERE key>?1 AND key<?2 AND role<4
             ORDER BY popularity DESC LIMIT ?3",
        ) && let Ok(rows) = stmt.query_map((key, &upper, budget as i64), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
            ))
        }) {
            for (song, role, pop) in rows.flatten() {
                add_score(&mut scores, song, if role < 2 { 5 } else { 7 }, pop);
            }
        }
    }

    if key.chars().count() >= 2 && scores.len() < budget {
        let prefix2: String = key.chars().take(2).collect();
        if let Ok(mut stmt) = db.prepare(
            "SELECT k.song,k.popularity FROM terms k JOIN tracks t ON t.id=k.song
             WHERE k.key=?1 AND k.role=4 AND instr(t.name,?2)>0
             ORDER BY k.popularity DESC LIMIT ?3",
        ) && let Ok(rows) = stmt.query_map((&prefix2, key, budget as i64), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<f64>>(1)?.unwrap_or(0.0),
            ))
        }) {
            for (song, pop) in rows.flatten() {
                add_score(&mut scores, song, 8, pop);
            }
        }
    }

    let mut ranked: Vec<Score> = scores.into_values().collect();
    ranked.sort_by(Score::cmp_rank);

    let allowed = if language.is_empty() {
        Vec::new()
    } else {
        allowed_languages(language)
    };
    let Ok(mut fetch) = db.prepare("SELECT title,artist,lang,name FROM tracks WHERE id=?1") else {
        return Vec::new();
    };
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let mut found = Vec::new();
    for score in ranked {
        let Ok((title, artist, raw_lang, name)) = fetch.query_row([score.song], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            ))
        }) else {
            continue;
        };
        let lang = recording_language(&artist, &title, &raw_lang).to_owned();
        if !allowed.is_empty() && !allowed.iter().any(|&l| l == lang) {
            continue;
        }
        let identity = (name, normalize(&artist), lang.clone());
        if seen.insert(identity) {
            found.push(json!({"title": title, "artist": artist, "lang": lang}));
            if found.len() >= limit {
                break;
            }
        }
    }
    found
}
