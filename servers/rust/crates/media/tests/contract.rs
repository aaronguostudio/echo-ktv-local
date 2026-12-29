use echo_media::{entries, install, open_songs};
use std::fs;
// Fault: an unmarked mix is exposed, or updating a caption fails to expire the job.
#[test]
fn stable_recording_new_request() {
    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();
    let p = inbox.join("Songbird - Morning [backing].wav");
    fs::write(&p, b"test").unwrap();
    fs::write(inbox.join("Songbird - Wrong.mp3"), b"test").unwrap();
    let a = entries(root.path());
    assert_eq!(a.len(), 1);
    fs::write(p.with_extension("lrc"), "[00:01]Morning").unwrap();
    let b = entries(root.path());
    assert_ne!(a[0]["id"], b[0]["id"]);
    assert_eq!(a[0]["recording"], b[0]["recording"]);
    assert!(
        install(
            root.path(),
            "inbox",
            a[0]["id"].as_str().unwrap(),
            &|_| {},
            &|| true
        )
        .is_err()
    );
}
#[test]
fn licensed_selection() {
    // Fault: a different title or missing attribution was accidentally shipped.
    let v = open_songs();
    assert_eq!(v.len(), 16);
    assert_eq!(v[0]["title"], "Auld Lang Syne");
    assert_eq!(v[0]["license"], "CC BY 4.0");
}
