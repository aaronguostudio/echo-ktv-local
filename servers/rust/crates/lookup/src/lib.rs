mod catalog;
mod ready;
mod text;

use serde_json::Value;
use std::path::Path;

pub fn lookup(path: &Path, query: &str, songs: &[Value]) -> (Vec<String>, Vec<Value>) {
    let rows = catalog::search(path, query, 75);
    ready::match_rows(path, query, songs, &rows)
}

pub fn match_rows(
    path: &Path,
    query: &str,
    songs: &[Value],
    rows: &[Value],
) -> (Vec<String>, Vec<Value>) {
    ready::match_rows(path, query, songs, rows)
}

pub fn folded(s: &str) -> String {
    text::folded(s)
}

pub fn simplified(s: &str) -> String {
    text::simplified(s)
}

pub fn stats(path: &Path) -> Value {
    catalog::stats(path)
}

pub fn contains(p: &Path, artist: &str, title: &str, lang: &str) -> bool {
    catalog::contains(p, artist, title, lang)
}
