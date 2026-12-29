use crate::catalog::{self, FileStamp, file_stamp};
use crate::text::{
    CHINESE, EDITION, LabelInfo, PARTS, PRESENTATION, artist_alias, folded, has_han, labels,
    language_filter,
};
use lru::LruCache;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

type DialectKey = (PathBuf, FileStamp, String, String);

static DIALECT_CACHE: LazyLock<Mutex<LruCache<DialectKey, String>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(8192).unwrap())));

fn str_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn edition(track: &Value) -> String {
    let explicit = str_field(track, "edition");
    let raw = if !explicit.is_empty() {
        folded(explicit)
    } else if let Some(m) = EDITION.find(str_field(track, "title")) {
        folded(m.as_str())
    } else {
        return String::new();
    };
    raw.strip_suffix('版').unwrap_or(&raw).to_owned()
}

fn compatible_edition(requested: &str, local: &Value) -> bool {
    let stored = edition(local);
    if !requested.is_empty() {
        return requested == stored;
    }
    stored.is_empty() || PRESENTATION.is_match(&stored)
}

fn compatible_language(requested: &str, spoken: &str) -> bool {
    requested.is_empty()
        || requested == spoken
        || (requested == "中文" && CHINESE.contains(&spoken))
}

fn dialect(path: &Path, artist: &str, stem: &str) -> String {
    let Some(stamp) = file_stamp(path) else {
        return String::new();
    };
    let key = (
        path.to_path_buf(),
        stamp,
        artist.to_owned(),
        stem.to_owned(),
    );
    if let Ok(mut cache) = DIALECT_CACHE.lock()
        && let Some(hit) = cache.get(&key)
    {
        return hit.clone();
    }
    let first = PARTS.split(artist).next().unwrap_or("");
    let folded_stem = folded(stem);
    let folded_first = folded(first);
    let query = format!("{first} {stem}");
    let mut choices = HashSet::new();
    for x in catalog::search(path, &query, 75) {
        let lang = str_field(&x, "lang");
        if lang.is_empty() {
            continue;
        }
        let x_title = str_field(&x, "title");
        let x_artist = str_field(&x, "artist");
        if folded(x_title) == folded_stem
            && labels(x_artist, x_title).people.contains(&folded_first)
        {
            choices.insert(lang.to_owned());
        }
    }
    let resolved = if choices.len() == 1 {
        choices.into_iter().next().unwrap_or_default()
    } else {
        String::new()
    };
    if let Ok(mut cache) = DIALECT_CACHE.lock() {
        cache.put(key, resolved.clone());
    }
    resolved
}

fn allows(path: &Path, requested: &str, song: &Value, stem: &str) -> bool {
    if requested.is_empty() {
        return true;
    }
    let lang = str_field(song, "lang");
    let spoken = if !lang.is_empty() {
        lang.to_owned()
    } else {
        let title = str_field(song, "title");
        let artist = str_field(song, "artist");
        if !has_han(title) && !has_han(artist) {
            if title.bytes().any(|b| b.is_ascii_alphabetic()) {
                "英语".to_owned()
            } else {
                String::new()
            }
        } else if requested == "中文" {
            "中文".to_owned()
        } else {
            dialect(path, artist, stem)
        }
    };
    compatible_language(requested, &spoken)
}

pub fn match_rows(
    path: &Path,
    query: &str,
    songs: &[Value],
    rows: &[Value],
) -> (Vec<String>, Vec<Value>) {
    let (text, language) = language_filter(query);
    let mut terms = Vec::new();
    let f_text = folded(&text);
    if !f_text.is_empty() {
        terms.push(f_text);
    }
    let f_alias = folded(&artist_alias(&text));
    if !f_alias.is_empty() && !terms.contains(&f_alias) {
        terms.push(f_alias);
    }

    let mut results: Vec<(u8, String)> = Vec::new();
    let mut identities: HashMap<String, Vec<(Arc<LabelInfo>, &Value)>> = HashMap::new();

    for song in songs {
        let artist = str_field(song, "artist");
        let title = str_field(song, "title");
        let info = labels(artist, title);
        if !rows.is_empty() {
            identities
                .entry(info.folded_stem.clone())
                .or_default()
                .push((Arc::clone(&info), song));
        }

        if !allows(path, language, song, &info.stem) {
            continue;
        }
        let id = str_field(song, "id");
        if terms.is_empty() {
            if !language.is_empty() {
                results.push((1, id.to_owned()));
            }
        } else if terms.iter().any(|q| info.keys.contains(q)) {
            results.push((0, id.to_owned()));
        } else if terms
            .iter()
            .any(|q| info.keys.iter().any(|v| v.contains(q.as_str())))
        {
            results.push((2, id.to_owned()));
        }
    }

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let r_artist = str_field(row, "artist");
        let r_title = str_field(row, "title");
        let r_lang = str_field(row, "lang");
        let r_info = labels(r_artist, r_title);
        let req_edition = edition(row);
        let mut ready = Vec::new();

        if !r_info.people.is_empty()
            && let Some(candidates) = identities.get(&r_info.folded_stem)
        {
            for (stored_info, song) in candidates {
                if !r_info.people.is_subset(&stored_info.people) {
                    continue;
                }
                if !compatible_edition(&req_edition, song) {
                    continue;
                }
                let s_lang = str_field(song, "lang");
                let spoken = if !s_lang.is_empty() {
                    s_lang.to_owned()
                } else {
                    dialect(path, str_field(song, "artist"), &r_info.stem)
                };
                if !compatible_language(r_lang, &spoken) {
                    continue;
                }
                if !compatible_language(language, &spoken) {
                    continue;
                }
                ready.push(Value::String(str_field(song, "id").to_owned()));
            }
        }

        let mut annotated = row.clone();
        if let Value::Object(ref mut map) = annotated {
            map.insert("ready".to_owned(), Value::Array(ready));
        }
        out.push(annotated);
    }

    results.sort_by_key(|(rank, _)| *rank);
    let local_ids = results.into_iter().map(|(_, id)| id).collect();
    (local_ids, out)
}
