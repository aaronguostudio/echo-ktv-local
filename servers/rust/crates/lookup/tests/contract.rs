use echo_lookup::{lookup, match_rows};
use serde_json::json;
// Fault: only matching literal characters loses romanized or reversed duet searches.
// Another artist or an unknown dialect must never become the confirmed selection.
#[test]
fn duet_and_dialect() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("catalog.sqlite");
    let songs = vec![
        json!({"artist":"张学友 · 高慧君","title":"你最珍贵（和声版）","id":"A","lang":"国语"}),
        json!({"artist":"歌手","title":"你最珍贵","id":"B","lang":"粤语"}),
    ];
    for q in ["zxy nzzg", "你最珍貴 高慧君", "国语 你最珍贵"] {
        assert_eq!(lookup(&p, q, &songs).0, vec!["A"], "query {q}");
    }
    let rows = vec![
        json!({"artist":"张学友","title":"你最珍贵","lang":"国语"}),
        json!({"artist":"张学友","title":"你最珍贵","lang":"粤语"}),
    ];
    let (_, out) = match_rows(&p, "", &songs, &rows);
    assert_eq!(out[0]["ready"], json!(["A"]));
    assert_eq!(out[1]["ready"], json!([]));
}
