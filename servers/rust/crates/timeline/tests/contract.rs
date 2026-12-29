use echo_timeline::{compose, edited, signature, timeline};
use serde_json::json;
// Fault: ignoring either the bilingual clocks or the per-version edit signature.
#[test]
fn clocks_and_neighbor() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("lyrics.lrc"),
        "[00:04.00]窗外的灯火亮起来\n[00:09.00]Under the lights\n[00:15.00]End\n",
    )
    .unwrap();
    let data = timeline(dir.path(), 24.0);
    assert_eq!(data["lines"][1]["text"], "Under the lights");
    let lines = &data["lines"];
    let edit = json!({"hash":signature(lines),"points":{"1":9.5},"drift":[]});
    let out = edited(&data, &edit);
    assert_eq!(out["lines"][1]["start"].as_f64(), Some(9.5));
    assert_eq!(out["lines"][0]["start"].as_f64(), Some(4.0));
    let mut stale = edit.clone();
    stale["hash"] = json!("stale");
    assert_eq!(
        edited(&data, &stale)["lines"][1]["start"].as_f64(),
        Some(9.0)
    );
    assert!(compose(lines, &json!({"points":{"1":17.0},"drift":[]})).is_err());
}
