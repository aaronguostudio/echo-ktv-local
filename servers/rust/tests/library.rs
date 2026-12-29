// Fault: a cached library keeps an old title or drops its neighbor after imports.
use echo_ktv_rs::{jobs::sorted, storage::Tracks};
use serde_json::json;
#[test]
fn imported_tracks_replace_cached_entries_and_change_order_in_both_directions() {
    let mut tracks = Tracks::new();
    tracks.insert("b".into(), json!({"artist":"Echo","title":"Beta","id":"b"}));
    let titles = |library: &Tracks| {
        sorted(library)
            .iter()
            .map(|v| v["title"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&tracks), ["Beta"]);
    for (title, expected) in [
        ("Alpha", ["Alpha", "Beta"]),
        ("Gamma", ["Beta", "Gamma"]),
        ("Alpha", ["Alpha", "Beta"]),
    ] {
        tracks.insert("a".into(), json!({"artist":"Echo","title":title,"id":"a"}));
        assert_eq!(titles(&tracks), expected);
    }
}
