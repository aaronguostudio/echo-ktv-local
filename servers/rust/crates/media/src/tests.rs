use super::{entries, install, open_songs};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const LRC_ZH: &str = "[00:00.42]风吹过山坡\r\n[00:01.60]夜空很蓝\r\n";
const ASS_ZH: &str = "[Events]\r\nDialogue: 0,0:00:00.26,0:00:01.86,Default,,0,0,0,,星光闪烁\r\n";

fn synth_wav(path: &Path, freq: u32, secs: u32) {
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency={freq}:duration={secs}"),
        ])
        .arg(path)
        .status()
        .expect("ffmpeg must be installed");
    assert!(status.success(), "ffmpeg failed to synthesize wav");
}

fn synth_mp4(path: &Path, freq: u32, secs: u32) {
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=black:s=320x240:r=24:d={secs}"),
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency={freq}:duration={secs}"),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-shortest",
        ])
        .arg(path)
        .status()
        .expect("ffmpeg must be installed");
    assert!(status.success(), "ffmpeg failed to synthesize mp4");
}

fn snapshot_dir(folder: &Path) -> BTreeMap<String, (Vec<u8>, i64, i64)> {
    let mut map = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().unwrap();
        let bytes = fs::read(entry.path()).unwrap();
        map.insert(name, (bytes, meta.mtime(), meta.mtime_nsec()));
    }
    map
}

fn probe_duration(path: &Path, stream: &str) -> f64 {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            &format!("{stream}:0"),
            "-show_entries",
            "stream=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("ffprobe must be installed");
    assert!(out.status.success());
    let val: Value = serde_json::from_slice(&out.stdout).unwrap();
    val["streams"][0]["duration"]
        .as_str()
        .unwrap()
        .parse::<f64>()
        .unwrap()
}

// Fault: entries exposes non-backing mixes, symlinks, hidden files, paths, unsorted items, or skips t2s.
#[test]
fn entries_backing_only_sorted_t2s_no_paths_and_rejects_symlinks() {
    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();

    let outside = root.path().join("secret.mp4");
    fs::write(&outside, b"secret").unwrap();
    symlink(&outside, inbox.join("Artist - Linked [伴奏].mp4")).unwrap();
    fs::create_dir(inbox.join("Artist - Dir [伴奏].mp4")).unwrap();
    fs::write(inbox.join(".hidden - Song [伴奏].wav"), b"hidden").unwrap();
    fs::write(inbox.join("Unlabelled [伴奏].wav"), b"bad").unwrap();
    fs::write(inbox.join("Band - Vocal [原唱].wav"), b"vocal").unwrap();
    fs::write(inbox.join("Band - Plain.mp3"), b"plain").unwrap();
    fs::write(inbox.join("Band - Scene [Backing] Live.wav"), b"live").unwrap();
    fs::write(inbox.join("not a song.txt"), b"txt").unwrap();

    fs::write(inbox.join("周杰倫 - 晴天 [伴奏].wav"), b"jay").unwrap();
    fs::write(inbox.join("Band - Scene [Backing].wav"), b"scene").unwrap();
    fs::write(inbox.join("Artist - Alpha 【伴奏】.flac"), b"alpha").unwrap();

    let rows = entries(root.path());
    assert_eq!(rows.len(), 3);
    let summary: Vec<(&str, &str, &str, &str)> = rows
        .iter()
        .map(|r| {
            (
                r["artist"].as_str().unwrap(),
                r["title"].as_str().unwrap(),
                r["kind"].as_str().unwrap(),
                r["format"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("Artist", "Alpha", "伴奏", "FLAC"),
            ("Band", "Scene", "伴奏", "WAV"),
            ("周杰伦", "晴天", "伴奏", "WAV"),
        ]
    );
    let dumped = serde_json::to_string(&rows).unwrap();
    assert!(!dumped.contains(root.path().to_str().unwrap()));
    for row in &rows {
        assert_eq!(row["source"], "inbox");
        assert!(row["id"].as_str().unwrap().starts_with('I'));
        assert_eq!(row["id"].as_str().unwrap().len(), 11);
        assert_eq!(row["recording"].as_str().unwrap().len(), 32);
    }

    // Symlinked inbox directory must return empty and refuse installs.
    let moved = root.path().join("other");
    fs::rename(&inbox, &moved).unwrap();
    symlink(&moved, &inbox).unwrap();
    assert!(entries(root.path()).is_empty());
    let err = install(
        root.path(),
        "inbox",
        rows[0]["id"].as_str().unwrap(),
        &|_| {},
        &|| true,
    )
    .unwrap_err();
    assert_eq!(err.0, "unavailable");
}

// Fault: inbox import fails on real audio, reprocesses repeats, misses late captions, or mutates a neighbor.
#[test]
fn inbox_install_real_audio_repeat_late_captions_and_neighbor_isolation() {
    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();

    let song = inbox.join("海风 - 山坡 [伴奏].wav");
    let neighbor = inbox.join("邻居 - 留下 [伴奏].wav");
    synth_wav(&song, 619, 2);
    synth_wav(&neighbor, 440, 2);
    let song_orig_bytes = fs::read(&song).unwrap();

    let list1 = entries(root.path());
    assert_eq!(list1.len(), 2);
    let song_entry = list1.iter().find(|e| e["title"] == "山坡").unwrap();
    let neighbor_entry = list1.iter().find(|e| e["title"] == "留下").unwrap();
    let song_token = song_entry["id"].as_str().unwrap().to_string();
    let neighbor_token = neighbor_entry["id"].as_str().unwrap().to_string();

    let stages = std::sync::Mutex::new(Vec::<String>::new());
    let song_id = install(
        root.path(),
        "inbox",
        &song_token,
        &|s| stages.lock().unwrap().push(s.to_string()),
        &|| true,
    )
    .unwrap();
    assert!(song_id.starts_with('L'));
    assert_eq!(song_id.len(), 11);
    assert!(stages.lock().unwrap().iter().any(|s| s == "准备已有伴奏"));

    let neighbor_id = install(root.path(), "inbox", &neighbor_token, &|_| {}, &|| true).unwrap();
    assert_ne!(song_id, neighbor_id);

    let song_dir = root.path().join(&song_id);
    let neighbor_dir = root.path().join(&neighbor_id);
    assert!(!song_dir.join("vocals.m4a").exists());
    assert!(probe_duration(&song_dir.join("instrumental.mp4"), "a") > 1.5);
    let meta: Value =
        serde_json::from_slice(&fs::read(song_dir.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(meta["lyrics"], false);
    assert_eq!(meta["local"], true);
    assert_eq!(meta["kind"], "伴奏");

    // Repeat install returns same ID without changing video files or neighbor.
    let neighbor_before = snapshot_dir(&neighbor_dir);
    let mut song_media_before = snapshot_dir(&song_dir);
    song_media_before.remove("metadata.json");
    let repeat_id = install(root.path(), "inbox", &song_token, &|_| {}, &|| true).unwrap();
    assert_eq!(repeat_id, song_id);
    assert_eq!(snapshot_dir(&neighbor_dir), neighbor_before);

    // Add late GB18030 .LRC caption: old token must fail, new token adds captions without touching video/neighbor.
    let (gb_bytes, _, had_err) = encoding_rs::GB18030.encode(LRC_ZH);
    assert!(!had_err);
    let lrc_path = song.with_extension("LRC");
    fs::write(&lrc_path, gb_bytes.as_ref()).unwrap();

    let old_err = install(root.path(), "inbox", &song_token, &|_| {}, &|| true).unwrap_err();
    assert_eq!(old_err.0, "unavailable");

    let list2 = entries(root.path());
    let song_entry2 = list2.iter().find(|e| e["title"] == "山坡").unwrap();
    assert_ne!(song_entry2["id"], song_entry["id"]);
    assert_eq!(song_entry2["recording"], song_entry["recording"]);

    let late_id = install(
        root.path(),
        "inbox",
        song_entry2["id"].as_str().unwrap(),
        &|_| {},
        &|| true,
    )
    .unwrap();
    assert_eq!(late_id, song_id);
    let meta2: Value =
        serde_json::from_slice(&fs::read(song_dir.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(meta2["lyrics"], true);
    let installed_lrc = fs::read_to_string(song_dir.join("lyrics.lrc")).unwrap();
    assert!(installed_lrc.contains("风吹过山坡"));

    // Media files and original inbox files and neighbor remain untouched.
    assert_eq!(fs::read(&song).unwrap(), song_orig_bytes);
    assert_eq!(fs::read(&lrc_path).unwrap(), gb_bytes.as_ref());
    assert_eq!(snapshot_dir(&neighbor_dir), neighbor_before);
    let song_after = snapshot_dir(&song_dir);
    for (k, v) in &song_media_before {
        assert_eq!(song_after.get(k), Some(v), "video file {k} was modified");
    }

    // Subsequent caption edit must NOT overwrite already-installed captions.
    let protected_snap = snapshot_dir(&song_dir);
    fs::write(song.with_extension("ass"), ASS_ZH).unwrap();
    let list3 = entries(root.path());
    let song_entry3 = list3.iter().find(|e| e["title"] == "山坡").unwrap();
    let id3 = install(
        root.path(),
        "inbox",
        song_entry3["id"].as_str().unwrap(),
        &|_| {},
        &|| true,
    )
    .unwrap();
    assert_eq!(id3, song_id);
    assert_eq!(snapshot_dir(&song_dir), protected_snap);

    // Changing neighbor produces a distinct new recording without affecting the first song.
    synth_wav(&neighbor, 520, 2);
    let list4 = entries(root.path());
    let neighbor_entry2 = list4.iter().find(|e| e["title"] == "留下").unwrap();
    assert_ne!(neighbor_entry2["recording"], neighbor_entry["recording"]);
    let neighbor_id2 = install(
        root.path(),
        "inbox",
        neighbor_entry2["id"].as_str().unwrap(),
        &|_| {},
        &|| true,
    )
    .unwrap();
    assert_ne!(neighbor_id2, neighbor_id);
    assert_eq!(snapshot_dir(&song_dir), protected_snap);
}

// Fault: bad late captions corrupt state, or non-UTF8 / LRC variants fail, or one bad sibling masks a good sibling.
#[test]
fn late_captions_validation_encodings_and_sibling_symmetry() {
    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();
    let song = inbox.join("海风 - 山坡 [伴奏].wav");
    synth_wav(&song, 619, 2);

    let token = entries(root.path())[0]["id"].as_str().unwrap().to_string();
    let song_id = install(root.path(), "inbox", &token, &|_| {}, &|| true).unwrap();
    let folder = root.path().join(&song_id);
    let initial = snapshot_dir(&folder);

    // Bad late captions must be rejected without modifying the installed recording.
    let lrc = song.with_extension("lrc");
    for broken in [
        b"\xff\xfeA".as_slice(),
        b"[04:20.01]outside the song".as_slice(),
        b"not timed at all".as_slice(),
    ] {
        fs::write(&lrc, broken).unwrap();
        let tok = entries(root.path())[0]["id"].as_str().unwrap().to_string();
        let err = install(root.path(), "inbox", &tok, &|_| {}, &|| true).unwrap_err();
        assert_eq!(err.0, "processing", "broken caption should fail cleanly");
        assert_eq!(snapshot_dir(&folder), initial);
    }
    fs::remove_file(&lrc).unwrap();

    // Encoding and LRC format variants.
    let utf16le: Vec<u8> = LRC_ZH
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let utf16be: Vec<u8> = ASS_ZH
        .encode_utf16()
        .flat_map(|u| u.to_be_bytes())
        .collect();
    let (big5_bytes, _, _) = encoding_rs::BIG5.encode("[00:00.45]風吹向海邊\r[00:01.25]今夜的星光");
    let (cp1252_bytes, _, _) = encoding_rs::WINDOWS_1252.encode("[00:00.30]L\u{2019}été au café");
    let variants: Vec<(&str, Vec<u8>, &str)> = vec![
        ("lrc", utf16le, "风吹过山坡"),
        ("ass", utf16be, "星光闪烁"),
        ("lrc", big5_bytes.into_owned(), "風吹向海邊"),
        ("lrc", cp1252_bytes.into_owned(), "L\u{2019}été au café"),
        ("lrc", b"[00:00:54]Blue sky".to_vec(), "Blue sky"),
        (
            "lrc",
            b"[00:00.28]<00:00.28>Blue <00:00.81>sky".to_vec(),
            "Blue sky",
        ),
    ];
    for (idx, (ext, bytes, expected)) in variants.into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let ib = dir.path().join("待导入");
        fs::create_dir(&ib).unwrap();
        let s = ib.join(format!("歌手{idx} - 曲目 [伴奏].wav"));
        fs::copy(&song, &s).unwrap();
        fs::write(s.with_extension(ext), &bytes).unwrap();
        let tok = entries(dir.path())[0]["id"].as_str().unwrap().to_string();
        let id = install(dir.path(), "inbox", &tok, &|_| {}, &|| true).unwrap();
        let out = fs::read_to_string(dir.path().join(&id).join(format!("lyrics.{ext}"))).unwrap();
        assert!(
            out.contains(expected),
            "variant {idx} missing {expected}: {out}"
        );
        assert_eq!(fs::read(s.with_extension(ext)).unwrap(), bytes);
    }

    // Symmetry: one broken sibling must not block or masquerade as the valid sibling (both directions).
    for (good_ext, good_body, bad_ext) in [("ass", ASS_ZH, "lrc"), ("lrc", LRC_ZH, "ass")] {
        let dir = tempfile::tempdir().unwrap();
        let ib = dir.path().join("待导入");
        fs::create_dir(&ib).unwrap();
        let s = ib.join("对称 - 测试 [伴奏].wav");
        fs::copy(&song, &s).unwrap();
        fs::write(s.with_extension(good_ext), good_body).unwrap();
        fs::write(s.with_extension(bad_ext), b"not timed").unwrap();
        let tok = entries(dir.path())[0]["id"].as_str().unwrap().to_string();
        let id = install(dir.path(), "inbox", &tok, &|_| {}, &|| true).unwrap();
        let out_dir = dir.path().join(&id);
        assert!(out_dir.join(format!("lyrics.{good_ext}")).is_file());
        assert!(!out_dir.join(format!("lyrics.{bad_ext}")).exists());
    }
}

// Fault: practice track fails offline, produces silent/clipped/wrong-length audio, or accepts forged IDs.
#[test]
fn practice_install_synthesizes_playable_36s_arrangement_with_cues() {
    let root = tempfile::tempdir().unwrap();
    let stages = std::sync::Mutex::new(Vec::<String>::new());
    let id = install(
        root.path(),
        "practice",
        "EchoTrial01",
        &|s| stages.lock().unwrap().push(s.to_string()),
        &|| true,
    )
    .unwrap();
    assert!(id.starts_with('L'));
    assert_eq!(id.len(), 11);
    assert!(
        stages
            .lock()
            .unwrap()
            .iter()
            .any(|s| s == "正在准备试唱伴奏")
    );

    let folder = root.path().join(&id);
    assert!(!folder.join("vocals.m4a").exists());
    let meta: Value =
        serde_json::from_slice(&fs::read(folder.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(meta["practice"], true);
    assert_eq!(meta["title"], "灯火亮起来");
    assert_eq!(meta["artist"], "Echo KTV");
    assert_eq!(meta["kind"], "伴奏");
    assert_eq!(meta["lyrics"], true);

    let lrc = fs::read_to_string(folder.join("lyrics.lrc")).unwrap();
    let lrc_lines: Vec<&str> = lrc.lines().collect();
    assert_eq!(lrc_lines.len(), 8);
    assert!(lrc_lines[0].starts_with("[00:04.00]") && lrc_lines[0].contains("灯火"));
    assert!(
        lrc_lines[7].starts_with("[00:32.00]") && lrc_lines[7].to_lowercase().contains("lights")
    );

    // Decode instrumental.mp4 and verify real non-silent, non-clipped 36s audio.
    let pcm = Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(folder.join("instrumental.mp4"))
        .args(["-ar", "8000", "-ac", "1", "-f", "f32le", "-"])
        .output()
        .unwrap();
    assert!(pcm.status.success());
    let samples: Vec<f32> = pcm
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect();
    let dur = samples.len() as f64 / 8000.0;
    assert!((dur - 36.0).abs() <= 0.25, "expected ~36s, got {dur}");
    for sec in [2usize, 16, 32] {
        let bar = &samples[sec * 8000..(sec + 1) * 8000];
        let mean = bar.iter().map(|&x| x as f64).sum::<f64>() / bar.len() as f64;
        let var = bar.iter().map(|&x| (x as f64 - mean).powi(2)).sum::<f64>() / bar.len() as f64;
        let std = var.sqrt();
        let max_abs = bar.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(std > 0.01, "silent bar at {sec}s (std={std})");
        assert!(max_abs < 1.0, "clipped audio at {sec}s (max={max_abs})");
    }

    // Repeat install is deterministic and returns the exact same ID.
    let id2 = install(root.path(), "practice", "EchoTrial01", &|_| {}, &|| true).unwrap();
    assert_eq!(id2, id);

    // Cross-source / unknown practice IDs must be rejected.
    let open_id = open_songs()[0]["id"].as_str().unwrap().to_string();
    assert!(install(root.path(), "practice", &open_id, &|_| {}, &|| true).is_err());
    assert!(install(root.path(), "open", "EchoTrial01", &|_| {}, &|| true).is_err());
}

// Fault: open_songs exposes wrong count, metadata, or mismatched local IDs vs Python reference.
#[test]
fn open_songs_manifest_exact_ids_and_unknown_rejection() {
    let songs = open_songs();
    assert_eq!(songs.len(), 16);
    assert_eq!(songs[0]["id"], "LoXbVZXQb2L");
    assert_eq!(songs[0]["title"], "Auld Lang Syne");
    assert_eq!(songs[0]["artist"], "RocketKaraoke");
    assert_eq!(songs[0]["kind"], "伴奏");
    assert_eq!(songs[0]["lang"], "英语");
    assert_eq!(songs[0]["source"], "open");
    assert_eq!(songs[0]["license"], "CC BY 4.0");
    assert_eq!(songs[1]["id"], "LHkw6npDoVH");
    assert_eq!(songs[2]["id"], "LV_bcdzlGVt");
    assert_eq!(songs[15]["id"], "LBhef_RWael");
    assert_eq!(songs[15]["title"], "Joy to the World");

    let root = tempfile::tempdir().unwrap();
    let err = install(root.path(), "open", "L0000000000", &|_| {}, &|| true).unwrap_err();
    assert_eq!(err.0, "unavailable");
    assert!(fs::read_dir(root.path()).unwrap().next().is_none());
}

// Fault: install writes to a disconnected/wrong drive or fails to re-check storage_ok before publish.
#[test]
fn storage_ok_and_unmounted_volumes_protect_against_wrong_drive() {
    let parent = tempfile::tempdir().unwrap();
    let missing_root = parent.path().join("disconnected");
    let err = install(&missing_root, "practice", "EchoTrial01", &|_| {}, &|| false).unwrap_err();
    assert_eq!(err.0, "storage_offline");
    assert!(!missing_root.exists());

    // Flip storage_ok to false only after staging tempdir (.local-*) exists, proving the
    // pre-publish re-check runs after FFmpeg conversion and blocks atomic publish.
    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();
    let song = inbox.join("硬盘 - 校验 [伴奏].wav");
    synth_wav(&song, 440, 2);
    let token = entries(root.path())[0]["id"].as_str().unwrap().to_string();

    let saw_staging = AtomicBool::new(false);
    let calls = AtomicUsize::new(0);
    let root_path = root.path().to_path_buf();
    let err = install(root.path(), "inbox", &token, &|_| {}, &|| {
        calls.fetch_add(1, Ordering::SeqCst);
        let staging_exists = fs::read_dir(&root_path)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(".local-"));
        if staging_exists {
            saw_staging.store(true, Ordering::SeqCst);
            return false;
        }
        true
    })
    .unwrap_err();
    assert_eq!(err.0, "storage_offline");
    assert!(
        saw_staging.load(Ordering::SeqCst),
        "storage_ok was never re-checked after staging"
    );
    assert!(
        calls.load(Ordering::SeqCst) >= 2,
        "storage_ok was not re-checked"
    );
    let published: Vec<_> = fs::read_dir(root.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with('L'))
        .collect();
    assert!(
        published.is_empty(),
        "recording published despite storage_ok=false"
    );

    // Unmounted /Volumes/<missing> must be rejected even if storage_ok returns true.
    let unmounted = Path::new("/Volumes/EchoKTVMissingDriveTest999/media");
    let err = install(unmounted, "practice", "EchoTrial01", &|_| {}, &|| true).unwrap_err();
    assert_eq!(err.0, "storage_offline");
}

// Fault: MP4 video backing fails import/remuxing, or corrupt/wrong files are imported.
#[test]
fn video_mp4_import_and_corrupt_file_rejection() {
    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();

    let video = inbox.join("Video - Clip [backing].mp4");
    synth_mp4(&video, 330, 2);
    let bad = inbox.join("Corrupt - File [backing].mp4");
    fs::write(&bad, b"not a real video").unwrap();

    let rows = entries(root.path());
    assert_eq!(rows.len(), 2);
    let good_tok = rows.iter().find(|r| r["title"] == "Clip").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let bad_tok = rows.iter().find(|r| r["title"] == "File").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let err = install(root.path(), "inbox", &bad_tok, &|_| {}, &|| true).unwrap_err();
    assert_eq!(err.0, "processing");

    let vid = install(root.path(), "inbox", &good_tok, &|_| {}, &|| true).unwrap();
    let folder = root.path().join(&vid);
    assert!(probe_duration(&folder.join("original.mp4"), "v") > 1.5);
    assert!(probe_duration(&folder.join("instrumental.mp4"), "a") > 1.5);

    // Traversal and unknown tokens must be rejected cleanly.
    for bogus in ["..", "../outside", "0000000000a"] {
        let err = install(root.path(), "inbox", bogus, &|_| {}, &|| true).unwrap_err();
        assert_eq!(err.0, "unavailable");
    }
}

// Fault: open_songs accepts modified lyrics/audio assets or loosens curl flags (e.g. allows redirects or HTTP).
#[test]
fn open_songs_pinned_hash_rejection_and_curl_restrictions() {
    use crate::open_songs::{TRACKS, curl_args, install_spec_with_fetch, local_id};
    use sha2::{Digest, Sha256};

    let args: Vec<String> = curl_args("auld-lang-syne", "-backing.mp3", 6_000_000)
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert!(args.contains(&"-q".to_string()));
    assert!(args.windows(2).any(|w| w == ["--proto", "=https"]));
    assert!(args.windows(2).any(|w| w == ["--max-time", "22"]));
    assert!(args.windows(2).any(|w| w == ["--max-filesize", "6000000"]));
    assert!(!args.iter().any(|a| a == "-L" || a == "--location"));
    assert_eq!(
        args.last().unwrap(),
        "https://updates.rocketkaraoke.com/songs/auld-lang-syne/auld-lang-syne-backing.mp3"
    );

    // Reject both tampered .lrc and tampered -backing.mp3 without leaving files in root.
    let wrong_hash = hex::encode(Sha256::digest(b"Wrong version"));
    for ext in [".lrc", "-backing.mp3"] {
        let root = tempfile::tempdir().unwrap();
        let base = TRACKS[0];
        let vid = local_id(base.2);
        let lrc_pin = if ext == "-backing.mp3" {
            wrong_hash.as_str()
        } else {
            base.3
        };
        let mut requested = Vec::new();
        let err = install_spec_with_fetch(
            root.path(),
            &vid,
            (base.0, base.1, base.2, lrc_pin),
            &|_| {},
            &|| true,
            |_slug, req_ext| {
                requested.push(req_ext.to_string());
                Ok(b"Wrong version".to_vec())
            },
        )
        .unwrap_err();
        assert_eq!(err.0, "unavailable");
        assert!(err.1.contains("变化"), "unexpected hint: {}", err.1);
        assert_eq!(requested.last().unwrap(), ext);
        assert!(fs::read_dir(root.path()).unwrap().next().is_none());
    }

    // Synthetic matching asset pair succeeds end-to-end offline via the same pinned verifier.
    let synth_dir = tempfile::tempdir().unwrap();
    let mp3_path = synth_dir.path().join("synth.mp3");
    let st = Command::new("ffmpeg")
        .args([
            "-y",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=2",
            "-c:a",
            "libmp3lame",
            "-b:a",
            "128k",
        ])
        .arg(&mp3_path)
        .status()
        .unwrap();
    assert!(st.success());
    let mp3_bytes = fs::read(&mp3_path).unwrap();
    let lrc_bytes = b"[00:00.50]Synthetic open song\n".to_vec();
    let mp3_pin = hex::encode(Sha256::digest(&mp3_bytes));
    let lrc_pin = hex::encode(Sha256::digest(&lrc_bytes));
    let vid = local_id(&mp3_pin);
    let root = tempfile::tempdir().unwrap();
    let stages = std::sync::Mutex::new(Vec::<String>::new());
    let installed = install_spec_with_fetch(
        root.path(),
        &vid,
        ("synth-open", "Synthetic Open", &mp3_pin, &lrc_pin),
        &|s| stages.lock().unwrap().push(s.to_string()),
        &|| true,
        |_slug, req_ext| {
            if req_ext == ".lrc" {
                Ok(lrc_bytes.clone())
            } else {
                Ok(mp3_bytes.clone())
            }
        },
    )
    .unwrap();
    assert_eq!(installed, vid);
    assert_eq!(
        *stages.lock().unwrap(),
        vec!["获取同步歌词", "获取授权伴奏", "正在生成电视播放文件"]
    );
    assert!(root.path().join(&vid).join("lyrics.lrc").is_file());
    assert!(root.path().join(&vid).join("instrumental.mp4").is_file());
}

// Fault: disk error during late caption publish leaves orphan caption files or corrupts metadata.json.
#[test]
fn late_caption_publish_rollback_and_protected_manual_files() {
    use crate::local_import::publish_missing_with_hook;

    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();
    let song = inbox.join("回滚 - 测试 [伴奏].wav");
    synth_wav(&song, 523, 2);

    let tok = entries(root.path())[0]["id"].as_str().unwrap().to_string();
    let vid = install(root.path(), "inbox", &tok, &|_| {}, &|| true).unwrap();
    let folder = root.path().join(&vid);
    let before = snapshot_dir(&folder);
    let prev_meta: Value =
        serde_json::from_slice(&fs::read(folder.join("metadata.json")).unwrap()).unwrap();

    // Simulate failure when atomically replacing metadata.json: newly written sidecars must roll back.
    let staged_dir = tempfile::tempdir().unwrap();
    let staged_lrc = staged_dir.path().join("lyrics.lrc");
    let staged_ass = staged_dir.path().join("lyrics.ass");
    let staged_meta = staged_dir.path().join("metadata.json");
    fs::write(&staged_lrc, LRC_ZH).unwrap();
    fs::write(&staged_ass, ASS_ZH).unwrap();
    let mut updated = prev_meta.clone();
    updated["lyrics"] = Value::Bool(true);
    fs::write(&staged_meta, serde_json::to_vec(&updated).unwrap()).unwrap();

    let err = publish_missing_with_hook(
        &folder,
        &prev_meta,
        &[staged_ass.clone(), staged_lrc.clone()],
        &staged_meta,
        root.path(),
        &|| true,
        |_src, _dst| Err(std::io::Error::other("simulated disk full")),
    )
    .unwrap_err();
    assert_eq!(err.0, "storage");
    assert_eq!(snapshot_dir(&folder), before);
    assert!(!folder.join("lyrics.lrc").exists());
    assert!(!folder.join("lyrics.ass").exists());

    // Manual/reviewed sidecars must protect the folder from automatic late caption writes.
    fs::write(song.with_extension("ass"), ASS_ZH).unwrap();
    for protected_name in ["lyrics.reviewed.lrc", "lyrics.anchors.json"] {
        let p = folder.join(protected_name);
        fs::write(&p, "人工记录").unwrap();
        let snap = snapshot_dir(&folder);
        let tok2 = entries(root.path())[0]["id"].as_str().unwrap().to_string();
        assert_eq!(
            install(root.path(), "inbox", &tok2, &|_| {}, &|| true).unwrap(),
            vid
        );
        assert_eq!(snapshot_dir(&folder), snap);
        fs::remove_file(&p).unwrap();
    }

    // Once manual marker is absent, retry succeeds cleanly.
    let tok3 = entries(root.path())[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        install(root.path(), "inbox", &tok3, &|_| {}, &|| true).unwrap(),
        vid
    );
    assert!(folder.join("lyrics.ass").is_file());
    let final_meta: Value =
        serde_json::from_slice(&fs::read(folder.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(final_meta["lyrics"], true);
}

// Fault: concurrent late caption submissions race and fail or corrupt media files.
#[test]
fn concurrent_late_caption_submissions_serialize_safely() {
    let root = tempfile::tempdir().unwrap();
    let inbox = root.path().join("待导入");
    fs::create_dir(&inbox).unwrap();
    let song = inbox.join("并发 - 测试 [伴奏].wav");
    synth_wav(&song, 619, 2);

    let tok1 = entries(root.path())[0]["id"].as_str().unwrap().to_string();
    let vid = install(root.path(), "inbox", &tok1, &|_| {}, &|| true).unwrap();
    let folder = root.path().join(&vid);
    let mut media_before = snapshot_dir(&folder);
    media_before.remove("metadata.json");

    fs::write(song.with_extension("lrc"), LRC_ZH).unwrap();
    let tok2 = entries(root.path())[0]["id"].as_str().unwrap().to_string();

    let results: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let p = root.path();
                let t = tok2.as_str();
                s.spawn(move || install(p, "inbox", t, &|_| {}, &|| true).unwrap())
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(results, vec![vid.clone(), vid.clone()]);
    assert!(folder.join("lyrics.lrc").is_file());
    let after = snapshot_dir(&folder);
    for (k, v) in &media_before {
        assert_eq!(after.get(k), Some(v));
    }
}
