mod caption;
mod inbox;
mod local_import;
mod media_io;
mod open_songs;
mod practice;

use serde_json::Value;
use std::path::Path;

pub fn entries(root: &Path) -> Vec<Value> {
    inbox::entries(root)
}

pub fn open_songs() -> Vec<Value> {
    open_songs::list()
}

pub fn install(
    root: &Path,
    source: &str,
    id: &str,
    stage: &dyn Fn(&str),
    storage_ok: &dyn Fn() -> bool,
) -> Result<String, (String, String)> {
    media_io::check_storage(root, storage_ok)?;
    match source {
        "practice" => {
            if id != practice::TRACK_ID {
                return Err(media_io::err("unavailable", "请从列表选择歌曲"));
            }
            practice::install(root, stage, storage_ok)
        }
        "inbox" => inbox::install(root, id, stage, storage_ok),
        "open" => open_songs::install(root, id, stage, storage_ok),
        _ => Err(media_io::err("unavailable", "请从列表选择歌曲")),
    }
}

#[cfg(test)]
mod tests;
