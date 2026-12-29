use echo_timeline::{compose, edited, signature, suggestion, timeline};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

fn event(start: f64, end: f64, text: &str, style: &str) -> String {
    format!("Dialogue: 0,0:00:{start:05.2},0:00:{end:05.2},{style},,0,0,0,,{text}\n")
}

fn write_wav(path: &Path, pcm_samples: &[i16]) {
    let data_bytes = (pcm_samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&8000u32.to_le_bytes()); // sample rate
    buf.extend_from_slice(&16000u32.to_le_bytes()); // byte rate
    buf.extend_from_slice(&2u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in pcm_samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    fs::write(path, buf).unwrap();
}

fn tone_samples(seconds: usize) -> Vec<i16> {
    (0..seconds * 8000)
        .map(|i| (9000.0 * (i as f64 / 4.0).sin()) as i16)
        .collect()
}

fn write_vocal_onset(path: &Path, start_sec: f64) {
    let mut samples = vec![0i16; (8000.0 * start_sec) as usize];
    samples.extend(tone_samples(2));
    write_wav(path, &samples);
}

// Independent SHA-256 for building anchor fixtures without calling production internals.
fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(data))
}

fn write_alignment_ass(dir: &Path, times: &[f64], lang: &str) {
    let name = if lang == "zh" {
        "春风"
    } else {
        "Springtime "
    };
    let mut text = String::from("; vocal-aligned: fit=shift shift=+0.45 anchors=2/12\n");
    for (n, &start) in times.iter().enumerate() {
        let end = start + 3.0;
        text.push_str(&format!(
            "Dialogue: 0,0:00:{start:05.2},0:00:{end:05.2},Current,,0,0,0,,{{\\kf150}}{name}{{\\kf150}}{n}\n"
        ));
    }
    fs::write(dir.join("lyrics.ass"), text).unwrap();
}

fn write_anchor_doc(dir: &Path, vocals: &Path, times: &[f64], overrides: Value) {
    let source = timeline(dir, 58.0);
    let lines = source["lines"].as_array().unwrap();
    let texts: Vec<Value> = lines.iter().map(|r| r["text"].clone()).collect();
    let clocks: Vec<Value> = lines
        .iter()
        .map(|r| json!([r["start"], r["end"]]))
        .collect();
    let anchors: Vec<Value> = times
        .iter()
        .enumerate()
        .map(|(i, &t)| json!([i, t]))
        .collect();
    let mut doc = json!({
        "version": 1,
        "voice": sha256_hex(&fs::read(vocals).unwrap()),
        "text": sha256_hex(serde_json::to_string(&texts).unwrap().as_bytes()),
        "clock": sha256_hex(serde_json::to_string(&clocks).unwrap().as_bytes()),
        "anchors": anchors,
    });
    if let Value::Object(map) = overrides {
        for (k, v) in map {
            doc[k] = v;
        }
    }
    fs::write(
        dir.join("lyrics.anchors.json"),
        serde_json::to_string(&doc).unwrap(),
    )
    .unwrap();
}

// Fault: including Next preview lines, losing absolute \kf word clocks, or corrupting UTF-8/BOM/spaces.
#[test]
fn ass_preview_word_times_spaces_punctuation_and_cjk() {
    let dir = tempfile::tempdir().unwrap();
    let content = format!(
        "\u{feff}{}{}{}",
        event(0.0, 5.0, "预告", "Next"),
        event(5.0, 9.0, r"{\kf30}来{\kf120}吧, {\kf50}hey", "Current"),
        event(9.0, 11.0, r"见\N面", "Current")
    );
    fs::write(dir.path().join("lyrics.ass"), content).unwrap();
    let data = timeline(dir.path(), 12.0);
    assert_eq!(data["status"], "ready");
    assert_eq!(data["note"], "逐字歌词");
    assert_eq!(data["quality"]["source"], "ass");
    let lines = data["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["text"], "来吧, hey");
    assert_eq!(lines[1]["text"], "见 面");
    assert_eq!(
        lines[0]["words"],
        json!([
            {"text": "来", "start": 5.0, "end": 5.3},
            {"text": "吧, ", "start": 5.3, "end": 6.5},
            {"text": "hey", "start": 6.5, "end": 7.0},
        ])
    );
    let joined: String = lines[1]["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["text"].as_str().unwrap())
        .collect();
    assert_eq!(joined, "见 面");
}

// Fault: returning stale lines after source changes or keeping an old correction active on replaced LRC.
#[test]
fn no_stale_data_and_source_change_deactivates_old_correction() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(timeline(dir.path(), 10.0)["status"], "missing");

    let lrc = dir.path().join("lyrics.lrc");
    fs::write(&lrc, "[00:04.00]第一版\n[00:10.00]第二句\n").unwrap();
    let first = timeline(dir.path(), 20.0);
    assert_eq!(first["lines"][0]["text"], "第一版");

    let record = json!({
        "hash": signature(&first["lines"]),
        "points": {"1": 10.5},
        "drift": [],
    });
    let active = edited(&first, &record);
    assert_eq!(active["lines"][1]["start"].as_f64(), Some(10.5));
    assert_eq!(active["edits"], json!([1]));

    // User replaces the LRC source; old correction must now be inactive and not mutate the new lyrics.
    fs::write(&lrc, "[00:04.00]全新版本\n[00:10.00]新的第二句\n").unwrap();
    let second = timeline(dir.path(), 20.0);
    assert_eq!(second["lines"][0]["text"], "全新版本");
    let inactive = edited(&second, &record);
    assert_eq!(inactive["lines"][1]["start"].as_f64(), Some(10.0));
    assert_eq!(inactive["edits"], json!([]));
    assert_eq!(inactive["drift"], json!([]));
    assert_eq!(inactive["stamp"], signature(&second["lines"]));

    fs::remove_file(&lrc).unwrap();
    let removed = timeline(dir.path(), 20.0);
    assert_eq!(removed["status"], "missing");
    assert_eq!(removed["lines"].as_array().unwrap().len(), 0);
}

// Fault: dropping zero-time cues, dropping lines when duration<=0, or failing on repeated LRC timestamps.
#[test]
fn zero_time_unknown_duration_and_repeated_lrc() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("lyrics.lrc"),
        "[ar:匿名]\n[00:00.00]零点开场\n[00:00.50]歌名 - 歌手\n[00:01.03][00:08.04]晴 天\n[00:03.00]作词：张三\n[00:05]hello, world\n",
    )
    .unwrap();
    let data = timeline(dir.path(), 0.0);
    assert_eq!(data["status"], "review");
    assert_eq!(data["quality"]["source"], "lrc");
    let lines = data["lines"].as_array().unwrap();
    let starts: Vec<f64> = lines.iter().map(|r| r["start"].as_f64().unwrap()).collect();
    let texts: Vec<&str> = lines.iter().map(|r| r["text"].as_str().unwrap()).collect();
    assert_eq!(starts, vec![0.0, 1.03, 5.0, 8.04]);
    assert_eq!(texts, vec!["零点开场", "晴 天", "hello, world", "晴 天"]);

    // NaN duration also leaves the end open.
    assert_eq!(
        timeline(dir.path(), f64::NAN)["lines"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

// Fault: keeping ghost/overlapping lines past duration, crashing on bad UTF-8/NaN, or stripping real lyrics.
#[test]
fn invalid_cues_track_end_clipping_and_title_card_boundary() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("vocals.wav"), b"not audio").unwrap();
    fs::write(dir.path().join("lyrics.ass"), b"\xff\xfe\x87").unwrap();
    assert_eq!(timeline(dir.path(), -1.0)["status"], "missing");

    fs::write(
        dir.path().join("lyrics.ass"),
        format!(
            "Dialogue: 0,0:00:NaN,0:00:13,Current,,0,0,0,,nan\n{}{}{}Dialogue: 0,bad,bad,Current,,0,0,0,,oops\n",
            event(2.0, 8.0, r"{\k350}山{\k350}水", "Current"),
            event(5.0, 9.0, "山水", "Current"),
            event(11.0, 14.0, "尾声", "Current"),
        ),
    )
    .unwrap();
    let data = timeline(dir.path(), 6.7);
    assert_eq!(data["status"], "review");
    let lines = data["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        (lines[0]["start"].as_f64(), lines[0]["end"].as_f64()),
        (Some(2.0), Some(5.0))
    );
    assert_eq!(
        (lines[1]["start"].as_f64(), lines[1]["end"].as_f64()),
        (Some(5.0), Some(6.7))
    );
    for row in lines {
        let r_start = row["start"].as_f64().unwrap();
        let r_end = row["end"].as_f64().unwrap();
        for w in row["words"].as_array().unwrap() {
            let ws = w["start"].as_f64().unwrap();
            let we = w["end"].as_f64().unwrap();
            assert!(r_start <= ws && ws < we && we <= r_end);
        }
    }

    // Symmetry for soft credit stripping: >12s gap strips credit card, <=12s gap keeps real lyric.
    fs::write(
        dir.path().join("lyrics.ass"),
        format!(
            "{}{}{}",
            event(2.0, 24.0, "歌名 - 歌者", "Current"),
            event(24.0, 26.0, "真歌词", "Current"),
            event(27.0, 30.0, "左岸 - 右岸", "Current"),
        ),
    )
    .unwrap();
    let stripped = timeline(dir.path(), 40.0);
    assert_eq!(stripped["lines"].as_array().unwrap().len(), 2);
    assert_eq!(stripped["lines"][0]["text"], "真歌词");

    fs::write(
        dir.path().join("lyrics.ass"),
        format!(
            "{}{}",
            event(2.0, 5.0, "左岸 - 右岸", "Current"),
            event(5.0, 7.0, "下一行", "Current"),
        ),
    )
    .unwrap();
    let kept = timeline(dir.path(), 8.0);
    assert_eq!(kept["lines"].as_array().unwrap().len(), 2);
    assert_eq!(kept["lines"][0]["text"], "左岸 - 右岸");
}

// Fault: ignoring reviewed sidecar, inverting offset sign, accepting invalid reviewed LRC, or leaking to neighbor.
#[test]
fn reviewed_sidecar_precedence_offset_symmetry_and_isolation() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    fs::write(
        dir_a.path().join("lyrics.ass"),
        event(3.0, 6.0, "旧版", "Current"),
    )
    .unwrap();
    fs::write(
        dir_b.path().join("lyrics.ass"),
        event(3.0, 6.0, "邻居未改", "Current"),
    )
    .unwrap();

    let reviewed = dir_a.path().join("lyrics.reviewed.lrc");
    fs::write(&reviewed, "[offset:-1250]\n[00:02]新版\n[00:08]结尾\n").unwrap();
    let delayed = timeline(dir_a.path(), 11.0);
    assert_eq!(delayed["status"], "ready");
    assert_eq!(delayed["quality"]["source"], "reviewed");
    assert_eq!(delayed["quality"]["confidence"], "high");
    assert_eq!(delayed["lines"][0]["start"].as_f64(), Some(3.25));
    assert_eq!(delayed["lines"][0]["text"], "新版");
    assert_eq!(delayed["lines"][1]["start"].as_f64(), Some(9.25));

    // Isolation: neighboring song folder is completely unaffected.
    assert_eq!(timeline(dir_b.path(), 11.0)["lines"][0]["text"], "邻居未改");

    // Symmetry: positive offset advances timestamps.
    fs::write(&reviewed, "[offset:1000]\n[00:02]提前\n").unwrap();
    assert_eq!(
        timeline(dir_a.path(), 11.0)["lines"][0]["start"].as_f64(),
        Some(1.0)
    );

    // Out-of-bounds reviewed sidecar falls back to ASS.
    fs::write(&reviewed, "[00:02]截断\n[00:20]越界\n").unwrap();
    assert_eq!(timeline(dir_a.path(), 11.0)["lines"][0]["text"], "旧版");

    // Non-monotonic (duplicate start) reviewed sidecar is rejected.
    fs::write(&reviewed, "[00:02]重复1\n[00:02]重复2\n").unwrap();
    assert_eq!(timeline(dir_a.path(), 11.0)["lines"][0]["text"], "旧版");
}

// Fault: failing clipped-warp LRC rescue/shift undo or wrongly undoing a genuine late intro.
#[test]
fn vocal_fallback_rescue_and_real_intro_preservation() {
    let dir = tempfile::tempdir().unwrap();
    let vocals = dir.path().join("vocals.wav");
    write_vocal_onset(&vocals, 2.0);
    fs::write(
        dir.path().join("lyrics.ass"),
        format!(
            "; vocal-aligned: fit=warp shift=+21.00 anchors=5/7 drift=0.18\n{}{}",
            event(23.0, 27.0, r"{\k80}风{\k100}起", "Current"),
            event(28.0, 34.0, "纸鸢", "Current"),
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("lyrics.lrc"),
        "[00:02.05]风起\n[00:07.15]纸鸢\n",
    )
    .unwrap();
    let rescued = timeline(dir.path(), 24.0);
    assert_eq!(rescued["status"], "fallback");
    assert_eq!(rescued["lines"][0]["start"].as_f64(), Some(2.05));
    assert_eq!(rescued["lines"][1]["start"].as_f64(), Some(7.15));

    // Mismatched LRC text withdraws ASS delta instead of using wrong LRC text.
    fs::write(
        dir.path().join("lyrics.lrc"),
        "[00:02.05]风起\n[00:07.15]另一个版本\n",
    )
    .unwrap();
    let withdrawn = timeline(dir.path(), 24.0);
    assert_eq!(withdrawn["status"], "fallback");
    assert_eq!(withdrawn["lines"][0]["start"].as_f64(), Some(2.0));
    assert_eq!(withdrawn["lines"][1]["text"], "纸鸢");

    // Symmetry: real late intro keeps the large positive shift as ready.
    let dir_intro = tempfile::tempdir().unwrap();
    write_vocal_onset(&dir_intro.path().join("vocals.wav"), 24.0);
    fs::write(
        dir_intro.path().join("lyrics.ass"),
        format!(
            "; vocal-aligned: fit=warp shift=+22.00 anchors=9/11 drift=0.08\n{}{}",
            event(24.0, 27.0, "河边", "Current"),
            event(28.0, 32.0, "再见", "Current"),
        ),
    )
    .unwrap();
    fs::write(
        dir_intro.path().join("lyrics.lrc"),
        "[00:02.00]河边\n[00:06.00]再见\n",
    )
    .unwrap();
    let intro = timeline(dir_intro.path(), 33.0);
    assert_eq!(intro["status"], "ready");
    assert_eq!(intro["lines"][0]["start"].as_f64(), Some(24.0));
}

// Fault: failing CJK pause sweep refinement, spoken intro recovery, or long interlude release.
#[test]
fn vocal_pause_sweep_spoken_intro_and_long_interlude() {
    let dir = tempfile::tempdir().unwrap();
    let header = "; vocal-aligned: fit=warp shift=+0.10 anchors=18/21 drift=0.10\n";
    let first = event(
        1.0,
        7.0,
        r"{\kf100}落{\kf100}日{\kf100}后 {\kf100}看{\kf100}星{\kf100}辰",
        "Current",
    );
    let next = event(7.0, 10.0, r"{\kf150}你{\kf150}好", "Current");
    fs::write(
        dir.path().join("lyrics.ass"),
        format!("{header}{first}{next}"),
    )
    .unwrap();

    let mut samples = vec![0i16; 8000]; // 1s silence
    samples.extend(tone_samples(2)); // 2s singing (1..3s)
    samples.extend(vec![0i16; 12000]); // 1.5s pause (3..4.5s)
    samples.extend(tone_samples(6)); // 6s singing (4.5..10.5s)
    write_wav(&dir.path().join("vocals.wav"), &samples);

    let refined = timeline(dir.path(), 11.0);
    let words = refined["lines"][0]["words"].as_array().unwrap();
    assert!((words[2]["end"].as_f64().unwrap() - 3.0).abs() <= 0.1);
    assert!((words[3]["start"].as_f64().unwrap() - 4.5).abs() <= 0.1);
    assert_eq!(refined["lines"][1]["words"][0]["end"].as_f64(), Some(8.5));

    // Without vocal-aligned header, do NOT modify word sweep.
    fs::write(dir.path().join("lyrics.ass"), format!("{first}{next}")).unwrap();
    let plain = timeline(dir.path(), 11.0);
    assert_eq!(plain["lines"][0]["words"][3]["start"].as_f64(), Some(4.0));

    // Long interlude releases finished sweep without dropping next line.
    let dir_interlude = tempfile::tempdir().unwrap();
    fs::write(
        dir_interlude.path().join("lyrics.ass"),
        format!(
            "; echo-asr-v1\n{}{}",
            event(2.0, 32.0, r"{\kf120}归{\kf180}来", "Current"),
            event(32.0, 37.0, r"{\kf200}山{\kf200}河", "Current"),
        ),
    )
    .unwrap();
    let interlude = timeline(dir_interlude.path(), 40.0);
    assert_eq!(interlude["note"], "AI 识别歌词，个别字词可能有误");
    let end0 = interlude["lines"][0]["end"].as_f64().unwrap();
    assert!(end0 >= 5.0 && end0 < 7.0);
    assert_eq!(interlude["lines"][1]["start"].as_f64(), Some(32.0));
}

// Fault: wrong TV sign on adjustment, issuing blanket shift under drift, or skipping middle-third check.
#[test]
fn alignment_anchors_opposite_shifts_drift_and_middle_gate() {
    let dir = tempfile::tempdir().unwrap();
    let vocals = dir.path().join("vocals.wav");
    write_wav(&vocals, &vec![0i16; 8000]);
    let times: Vec<f64> = (0..12).map(|i| 5.0 + 4.0 * i as f64).collect();

    for lang in ["en", "zh"] {
        let _ = fs::remove_file(dir.path().join("lyrics.anchors.json"));
        write_alignment_ass(dir.path(), &times, lang);
        write_anchor_doc(dir.path(), &vocals, &times, json!({}));
        let base = timeline(dir.path(), 58.0);
        assert!(base["quality"]["adjustment"].is_null());

        for delta in [1.25, -1.25] {
            let shifted: Vec<f64> = times.iter().map(|t| t + delta).collect();
            write_alignment_ass(dir.path(), &shifted, lang);
            let out = timeline(dir.path(), 58.0);
            let adj = out["quality"]["adjustment"].as_f64().unwrap();
            assert!(
                (adj - (-delta)).abs() <= 0.06,
                "lang={lang} delta={delta} adj={adj}"
            );
            assert!(out["quality"]["drift"].as_f64().unwrap().abs() <= 0.03);
            assert_eq!(out["lines"][2]["start"].as_f64(), Some(times[2] + delta));
        }
    }

    // Drift stretch and compress both set low confidence and withhold adjustment.
    write_alignment_ass(dir.path(), &times, "zh");
    write_anchor_doc(dir.path(), &vocals, &times, json!({}));
    for dir_sign in [1.0, -1.0] {
        let stretched: Vec<f64> = times
            .iter()
            .enumerate()
            .map(|(i, &t)| t + dir_sign * (2.4 * i as f64 / 11.0 - 1.2))
            .collect();
        write_alignment_ass(dir.path(), &stretched, "zh");
        let q = &timeline(dir.path(), 58.0)["quality"];
        assert_eq!(q["confidence"], "low");
        assert!(q["adjustment"].is_null());
        assert!((q["drift"].as_f64().unwrap() - (-dir_sign * 2.4)).abs() <= 0.03);
    }

    // Matching ends without middle-third anchor must abstain; adding middle anchor succeeds.
    write_alignment_ass(dir.path(), &times, "zh");
    for (middle, indices) in [
        (false, vec![0usize, 1, 2, 3, 8, 9, 10, 11]),
        (true, vec![0usize, 1, 2, 5, 8, 9, 10, 11]),
    ] {
        let anchors: Vec<Value> = indices
            .iter()
            .map(|&i| json!([i, times[i] + 0.55]))
            .collect();
        write_anchor_doc(dir.path(), &vocals, &times, json!({"anchors": anchors}));
        let q = &timeline(dir.path(), 58.0)["quality"];
        if middle {
            assert!((q["adjustment"].as_f64().unwrap() - 0.55).abs() <= 0.01);
        } else {
            assert!(q["adjustment"].is_null());
            assert!(q["drift"].is_null());
        }
    }
}

// Fault: breaking word ratios on anchor edit, moving neighbor lines, or failing to expire edits on voice/clock change.
#[test]
fn alignment_manual_edits_word_ratios_expiry_and_reviewed_precedence() {
    let dir = tempfile::tempdir().unwrap();
    let vocals = dir.path().join("vocals.wav");
    write_wav(&vocals, &vec![0i16; 8000]);
    let times: Vec<f64> = (0..12).map(|i| 5.0 + 4.0 * i as f64).collect();
    write_alignment_ass(dir.path(), &times, "zh");
    write_anchor_doc(
        dir.path(),
        &vocals,
        &times,
        json!({"listened": [0, 2, 5, 8, 11], "edits": [[3, 17.6]]}),
    );

    let out = timeline(dir.path(), 58.0);
    assert_eq!(out["status"], "ready");
    assert_eq!(out["quality"]["source"], "reviewed");
    assert_eq!(out["quality"]["confidence"], "high");
    assert_eq!(out["lines"][3]["start"].as_f64(), Some(17.6));
    assert!((out["lines"][3]["words"][0]["end"].as_f64().unwrap() - 18.875).abs() <= 0.001);
    // Isolation: untouched neighbor lines keep exact original onsets.
    assert_eq!(out["lines"][0]["start"].as_f64(), Some(5.0));
    assert_eq!(out["lines"][7]["start"].as_f64(), Some(33.0));

    // Clock change expires manual anchor edits.
    let shifted: Vec<f64> = times.iter().map(|t| t + 0.1).collect();
    write_alignment_ass(dir.path(), &shifted, "zh");
    assert_eq!(
        timeline(dir.path(), 58.0)["lines"][3]["start"].as_f64(),
        Some(17.1)
    );

    // Voice audio change expires anchor document completely.
    write_alignment_ass(dir.path(), &times, "zh");
    fs::write(&vocals, b"changed voice").unwrap();
    let untouched = timeline(dir.path(), 58.0);
    assert_eq!(untouched["quality"]["anchors"], 0);
    assert_eq!(untouched["lines"][3]["start"].as_f64(), Some(17.0));
}

// Fault: mismatching Python signature() due to separators, float vs int JSON serialization, or UTF-8 escaping.
#[test]
fn signature_matches_python_exact_serialization() {
    assert_eq!(signature(&json!([])), "4f53cda18c2baa0c0354");
    assert_eq!(
        signature(&json!([
            {"start": 4.0, "end": 9.0, "text": "窗外的灯火亮起来"},
            {"start": 9.0, "end": 15.0, "text": "Under the lights"},
            {"start": 15.0, "end": 21.0, "text": "End"},
        ])),
        "9c51b6b935ab96b066c3"
    );
    assert_eq!(
        signature(&json!([
            {"start": 4.0, "end": 9.5, "text": "窗外的灯火亮起来"},
            {"start": 9.5, "end": 15.0, "text": "Under the lights"},
            {"start": 15.0, "end": 21.0, "text": "End"},
        ])),
        "2fda9d9f05700e3f2071"
    );
    assert_eq!(
        signature(&json!([{"start": 4, "end": 9, "text": "a"}])),
        "6796ec7f419be7610f4e"
    );
    assert_eq!(
        signature(&json!([{"start": 4.0, "end": 9.0, "text": "a"}])),
        "7ac46d9ed5979fb6c669"
    );
    assert_eq!(
        signature(&json!([{"start": 0.0, "end": 4.5, "text": "zero 零"}])),
        "4db5d00c16aba98a85ad"
    );
    assert_eq!(
        signature(&json!([{"text": "only"}])),
        "1447928c0d24c5b4b4ef"
    );
}

// Fault: wrong drift interpolation/edges, order of warp+points, accepting backwards/over-limit edits, or breaking null record.
#[test]
fn compose_and_edited_warp_points_limits_backwards_and_neighbors() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("lyrics.lrc"),
        "[00:10.00]Test\n[00:20.00]One\n[00:50.00]Two\n[01:20.00]Three\n[01:50.00]Four\n",
    )
    .unwrap();
    let data = timeline(dir.path(), 140.0);
    let lines = &data["lines"];

    // Null record returns full UI envelope unchanged.
    let null_out = edited(&data, &Value::Null);
    assert_eq!(null_out["stamp"], signature(lines));
    assert_eq!(null_out["edits"], json!([]));
    assert_eq!(null_out["drift"], json!([]));
    assert!(null_out["suggestedOffset"].is_null());

    // Symmetry: +1.2 and -1.2 drift interpolate inside and hold constant outside.
    for sign in [1.0, -1.0] {
        let rec = json!({"hash": signature(lines), "points": {}, "drift": [[20.0, 0.0], [80.0, 1.2 * sign]]});
        let out = edited(&data, &rec);
        let starts: Vec<f64> = out["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["start"].as_f64().unwrap())
            .collect();
        assert_eq!(
            starts,
            vec![
                10.0,
                20.0,
                50.0 + 0.6 * sign,
                80.0 + 1.2 * sign,
                110.0 + 1.2 * sign
            ]
        );
        assert_eq!(
            out["lines"][2]["words"][0]["start"].as_f64(),
            Some(50.0 + 0.6 * sign)
        );
    }

    // Combined drift + manual point: manual point stays absolute while drift shapes neighbors.
    let combined = compose(
        lines,
        &json!({"drift": [[20.0, 0.0], [80.0, 1.2]], "points": {"2": 50.4}}),
    )
    .unwrap();
    let c_starts: Vec<f64> = combined
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["start"].as_f64().unwrap())
        .collect();
    assert_eq!(c_starts, vec![10.0, 20.0, 50.4, 81.2, 111.2]);

    // Backwards edit, <0.10s collision, negative start, past last end, and >7.25s shift all error.
    assert!(compose(lines, &json!({"points": {"1": 55.0}, "drift": []})).is_err());
    assert!(compose(lines, &json!({"points": {"1": 10.05}, "drift": []})).is_err());
    assert!(compose(lines, &json!({"points": {"0": -0.5}, "drift": []})).is_err());
    assert!(compose(lines, &json!({"points": {"4": 116.5}, "drift": []})).is_err());
    assert!(compose(lines, &json!({"points": {"2": 57.3}, "drift": []})).is_err());
    assert!(compose(lines, &json!({"points": {"2": 42.7}, "drift": []})).is_err());

    // Tight neighbors (within max_shift=7.25): gap <0.10s and backwards order must fail; >=0.10s succeeds.
    let tight = json!([
        {"start": 10.0, "end": 12.0, "text": "a", "words": [{"text": "a", "start": 10.0, "end": 12.0}]},
        {"start": 12.0, "end": 15.0, "text": "b", "words": [{"text": "b", "start": 12.0, "end": 15.0}]},
        {"start": 15.0, "end": 18.0, "text": "c", "words": [{"text": "c", "start": 15.0, "end": 18.0}]}
    ]);
    assert!(compose(&tight, &json!({"points": {"1": 10.05}, "drift": []})).is_err());
    assert!(compose(&tight, &json!({"points": {"1": 9.5}, "drift": []})).is_err());
    assert_eq!(
        compose(&tight, &json!({"points": {"1": 10.125}, "drift": []})).unwrap()[1]["start"]
            .as_f64(),
        Some(10.125)
    );
}

// Fault: suggesting offsets when confidence/anchors/drift/magnitude bounds fail or when an edit is active.
#[test]
fn edited_suggested_offset_gates_and_suppression() {
    let base_lines = json!([
        {"start": 4.0, "end": 8.0, "text": "one", "words": [{"text": "one", "start": 4.0, "end": 8.0}]},
        {"start": 9.0, "end": 13.0, "text": "two", "words": [{"text": "two", "start": 9.0, "end": 13.0}]}
    ]);
    let make = |conf: &str, anchors: i64, adj: f64, drift: Value| {
        json!({
            "lines": base_lines,
            "status": "review",
            "note": "",
            "quality": {
                "source": "ass",
                "confidence": conf,
                "reason": "",
                "adjustment": adj,
                "drift": drift,
                "anchors": anchors,
            }
        })
    };

    // Boundary: medium requires >=8 anchors and non-null drift <= 0.5.
    assert!(
        edited(&make("medium", 7, 0.55, json!(0.3)), &Value::Null)["suggestedOffset"].is_null()
    );
    assert!(
        edited(&make("medium", 8, 0.55, Value::Null), &Value::Null)["suggestedOffset"].is_null()
    );
    assert_eq!(
        edited(&make("medium", 8, 0.55, json!(0.5)), &Value::Null)["suggestedOffset"].as_f64(),
        Some(0.55)
    );
    assert!(
        edited(&make("medium", 8, 0.55, json!(0.51)), &Value::Null)["suggestedOffset"].is_null()
    );

    // Boundary: high requires >=3 anchors, allows null drift, magnitude in [0.1, 10.0].
    assert!(
        edited(&make("high", 2, -1.65, Value::Null), &Value::Null)["suggestedOffset"].is_null()
    );
    assert_eq!(
        edited(&make("high", 3, -1.65, Value::Null), &Value::Null)["suggestedOffset"].as_f64(),
        Some(-1.65)
    );
    assert!(edited(&make("high", 3, 0.09, json!(0.0)), &Value::Null)["suggestedOffset"].is_null());
    assert!(
        edited(&make("high", 3, -10.01, json!(0.0)), &Value::Null)["suggestedOffset"].is_null()
    );

    // Active edit suppresses suggestedOffset.
    let eligible = make("high", 8, -1.65, json!(0.05));
    let active_rec = json!({"hash": signature(&base_lines), "points": {"1": 9.2}, "drift": []});
    assert!(edited(&eligible, &active_rec)["suggestedOffset"].is_null());
}

// Fault: failing spoken intro recovery with second anchor, underdetermined anchor review, or long missing tail check.
#[test]
fn spoken_intro_recovery_underdetermined_and_long_tail() {
    // Underdetermined anchors stay in review without moving start.
    let dir_u = tempfile::tempdir().unwrap();
    write_vocal_onset(&dir_u.path().join("vocals.wav"), 2.0);
    fs::write(
        dir_u.path().join("lyrics.ass"),
        format!(
            "; vocal-aligned: fit=shift shift=+6.90 anchors=2/23 drift=1.20\n{}{}",
            event(9.0, 12.0, "窗外", "Current"),
            event(13.0, 16.0, "星光", "Current"),
        ),
    )
    .unwrap();
    let under = timeline(dir_u.path(), 28.0);
    assert_eq!(under["status"], "review");
    assert_eq!(under["lines"][0]["start"].as_f64(), Some(9.0));

    // Long missing final section after major shift => review vs ready symmetry.
    let dir_t = tempfile::tempdir().unwrap();
    write_vocal_onset(&dir_t.path().join("vocals.wav"), 2.0);
    fs::write(
        dir_t.path().join("lyrics.ass"),
        format!(
            "; vocal-aligned: fit=warp shift=-32.00 anchors=15/40 drift=0.6\n{}{}",
            event(2.0, 6.0, "第一行", "Current"),
            event(32.0, 39.0, "最后一行", "Current"),
        ),
    )
    .unwrap();
    assert_eq!(timeline(dir_t.path(), 110.0)["status"], "review");
    assert_eq!(timeline(dir_t.path(), 48.0)["status"], "ready");

    // Spoken intro recovery requires original matching words AND second pause anchor.
    let dir_s = tempfile::tempdir().unwrap();
    fs::write(
        dir_s.path().join("lyrics.ass"),
        format!(
            "; vocal-aligned: fit=warp shift=-21.00 anchors=3/7 drift=0.1\n{}{}{}{}Dialogue: 0,0:01:38,0:01:40,Current,,0,0,0,,月\n",
            event(2.0, 6.0, "山", "Current"),
            event(6.0, 10.0, "水", "Current"),
            event(10.0, 14.0, "风", "Current"),
            event(14.0, 18.0, "云", "Current"),
        ),
    )
    .unwrap();
    fs::write(
        dir_s.path().join("lyrics.lrc"),
        "[00:23]山\n[00:27]水\n[00:31]风\n[00:35]云\n[01:59]月\n",
    )
    .unwrap();
    let vocals = dir_s.path().join("vocals.wav");
    let build_spoken = |gap: Vec<i16>| {
        let mut s = vec![0i16; 16000]; // 2s silence
        s.extend(tone_samples(19)); // 2..21s narration
        s.extend(vec![0i16; 17 * 8000]); // 21..38s silence
        s.extend(tone_samples(10)); // 38..48s verse
        s.extend(gap); // 48..50s pause or tone
        s.extend(tone_samples(96)); // 50..146s rest
        write_wav(&vocals, &s);
    };
    build_spoken(vec![0i16; 2 * 8000]);
    let recovered = timeline(dir_s.path(), 146.0);
    assert_eq!(recovered["status"], "fallback");
    let starts: Vec<f64> = recovered["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["start"].as_f64().unwrap())
        .collect();
    assert_eq!(starts, vec![38.0, 42.0, 46.0, 50.0, 134.0]);

    // Without second pause, do not shift.
    build_spoken(tone_samples(2));
    assert_eq!(
        timeline(dir_s.path(), 146.0)["lines"][0]["start"].as_f64(),
        Some(2.0)
    );

    // With mismatched LRC word, do not shift even when pause exists.
    build_spoken(vec![0i16; 2 * 8000]);
    fs::write(
        dir_s.path().join("lyrics.lrc"),
        "[00:23]山\n[00:27]水\n[00:31]风\n[00:35]云\n[01:59]另\n",
    )
    .unwrap();
    assert_eq!(
        timeline(dir_s.path(), 146.0)["lines"][0]["start"].as_f64(),
        Some(2.0)
    );
}

// Fault: accepting tampered/noisy/undistributed anchor docs, or letting anchors beat reviewed.lrc, or wrong direct suggestion().
#[test]
fn alignment_abstention_abandoned_review_reviewed_precedence_and_suggestion() {
    let dir = tempfile::tempdir().unwrap();
    let vocals = dir.path().join("vocals.wav");
    write_wav(&vocals, &vec![0i16; 8000]);
    let times: Vec<f64> = (0..12).map(|i| 5.0 + 4.0 * i as f64).collect();
    write_alignment_ass(dir.path(), &times, "zh");

    // Without evidence, does not invent confidence or anchors.
    let no_ev = timeline(dir.path(), 58.0);
    assert_eq!(no_ev["quality"]["source"], "ass");
    assert_eq!(no_ev["quality"]["anchors"], 0);
    assert!(no_ev["quality"]["adjustment"].is_null());

    // Too few points, alternating noise, duplicates, and negative index all abstain.
    let noisy: Vec<Value> = times
        .iter()
        .enumerate()
        .map(|(i, &t)| json!([i, t + if i % 2 == 0 { 1.0 } else { -1.0 }]))
        .collect();
    let short: Vec<Value> = times[..4]
        .iter()
        .enumerate()
        .map(|(i, &t)| json!([i, t + 0.9]))
        .collect();
    let dup: Vec<Value> = vec![json!([1, 8.8]); 10];
    let bad_idx = vec![json!([-1, 3.5]), json!([0, 5.0])];
    for pts in [short, noisy, dup, bad_idx] {
        write_anchor_doc(dir.path(), &vocals, &times, json!({"anchors": pts}));
        let q = &timeline(dir.path(), 58.0)["quality"];
        assert!(q["adjustment"].is_null());
        assert!(q["drift"].is_null());
    }

    // Broken JSON and out-of-range edit are ignored safely.
    fs::write(dir.path().join("lyrics.anchors.json"), "{bad").unwrap();
    assert_eq!(timeline(dir.path(), 58.0)["quality"]["anchors"], 0);
    write_anchor_doc(
        dir.path(),
        &vocals,
        &times,
        json!({"listened": [0, 3, 5, 8, 11], "edits": [[3, 25.0]]}),
    );
    assert_eq!(
        timeline(dir.path(), 58.0)["lines"][3]["start"].as_f64(),
        Some(17.0)
    );

    // Abandoned (undistributed) review cannot promote or apply edits.
    write_anchor_doc(
        dir.path(),
        &vocals,
        &times,
        json!({"listened": [0, 1, 2, 3, 4], "edits": [[3, 17.6]]}),
    );
    let abandoned = timeline(dir.path(), 58.0);
    assert_eq!(abandoned["status"], "review");
    assert_eq!(abandoned["lines"][3]["start"].as_f64(), Some(17.0));

    // Reviewed LRC always beats even valid distributed anchors + edits.
    write_anchor_doc(
        dir.path(),
        &vocals,
        &times,
        json!({"listened": [0, 2, 6, 8, 11], "edits": [[3, 17.6]]}),
    );
    fs::write(
        dir.path().join("lyrics.reviewed.lrc"),
        "[00:04]亲自复核\n[00:12]下一句\n",
    )
    .unwrap();
    let rev = timeline(dir.path(), 58.0);
    assert_eq!(rev["quality"]["source"], "reviewed");
    assert_eq!(rev["quality"]["confidence"], "high");
    assert_eq!(rev["lines"][0]["text"], "亲自复核");
    assert_eq!(rev["quality"]["anchors"], 0);

    // Direct suggestion() API checks.
    assert_eq!(
        suggestion(&json!({
            "lines": [{"start": 3.0}],
            "quality": {"confidence": "high", "anchors": 3, "adjustment": -1.6544, "drift": 0.05}
        })),
        Some(-1.654)
    );
    assert_eq!(
        suggestion(&json!({
            "lines": [],
            "quality": {"confidence": "high", "anchors": 8, "adjustment": 1.0, "drift": 0.0}
        })),
        None
    );
}
