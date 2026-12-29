mod alignment;
mod lyrics;
mod repairs;
mod util;

use serde_json::Value;
use std::path::Path;

pub use lyrics::{has_usable_timeline, timeline_paths};
pub use repairs::{compose, edited, signature, suggestion};

pub fn timeline(folder: &Path, duration: f64) -> Value {
    lyrics::timeline_folder(folder, duration)
}
