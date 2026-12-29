use echo_lookup::{contains, folded, lookup, match_rows, simplified, stats};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

fn init_catalog_db(path: &Path) -> Connection {
    let conn = Connection::open(path).expect("open sqlite");
    conn.execute_batch(
        "CREATE TABLE metadata (name TEXT PRIMARY KEY, value ANY);
         CREATE TABLE tracks (
             id INTEGER PRIMARY KEY,
             title TEXT NOT NULL,
             artist TEXT NOT NULL,
             lang TEXT NOT NULL,
             name TEXT NOT NULL,
             cap TEXT NOT NULL,
             full TEXT NOT NULL,
             popularity INTEGER NOT NULL
         );
         CREATE TABLE terms (
             key TEXT NOT NULL,
             song INTEGER NOT NULL,
             role INTEGER NOT NULL,
             popularity INTEGER NOT NULL
         );
         CREATE INDEX idx_terms_key ON terms(key);",
    )
    .expect("create schema");
    conn
}

#[allow(clippy::too_many_arguments)]
fn insert_track(
    conn: &Connection,
    id: i64,
    title: &str,
    artist: &str,
    lang: &str,
    name: &str,
    cap: &str,
    full: &str,
    popularity: i64,
    artist_keys: &[(&str, i64)],
) {
    conn.execute(
        "INSERT INTO tracks (id, title, artist, lang, name, cap, full, popularity)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, title, artist, lang, name, cap, full, popularity],
    )
    .expect("insert track");
    // role 0: normalized title
    conn.execute(
        "INSERT INTO terms (key, song, role, popularity) VALUES (?1, ?2, 0, ?3)",
        params![name, id, popularity],
    )
    .expect("insert role 0");
    // role 2: title cap & full pinyin
    for k in [cap, full] {
        if !k.is_empty() {
            conn.execute(
                "INSERT INTO terms (key, song, role, popularity) VALUES (?1, ?2, 2, ?3)",
                params![k, id, popularity],
            )
            .expect("insert role 2");
        }
    }
    // role 1/3: artist names and initials/pinyin
    for (k, role) in artist_keys {
        conn.execute(
            "INSERT INTO terms (key, song, role, popularity) VALUES (?1, ?2, ?3, ?4)",
            params![k, id, role, popularity],
        )
        .expect("insert artist term");
    }
    // role 4: 2-char bigrams of title name for substring search
    let chars: Vec<char> = name.chars().collect();
    for pair in chars.windows(2) {
        let bigram: String = pair.iter().collect();
        conn.execute(
            "INSERT INTO terms (key, song, role, popularity) VALUES (?1, ?2, 4, ?3)",
            params![bigram, id, popularity],
        )
        .expect("insert role 4");
    }
}

// Fault: missing OpenCC t2s or variant/accent/NFKC folding breaks Traditional, accented, and variant text.
#[test]
fn simplified_opencc_t2s_and_folded_variants() {
    assert_eq!(simplified("張學友 你最珍貴"), "张学友 你最珍贵");
    assert_eq!(simplified("陳奕迅 英語 國語 粵語"), "陈奕迅 英语 国语 粤语");
    // Isolation: plain simplified / ASCII passes through unchanged, and plain t2s does not apply catalog-only variant map.
    assert_eq!(simplified("Taylor Swift 姊妹"), "Taylor Swift 姊妹");
    assert_eq!(simplified("祇"), "祇");

    assert_eq!(folded("祇想一生跟你走"), "只想一生跟你走");
    assert_eq!(folded("祗有妳"), "只有你");
    assert_eq!(folded("Taylór Swift"), "taylorswift");
    assert_eq!(
        folded("For He’s a Jolly Good Fellow"),
        "forhesajollygoodfellow"
    );
    assert_eq!(folded("ＡＢＣ_123-!"), "abc123");
    assert_eq!(folded("你最珍貴（和聲版）"), "你最珍贵和声版");
}

// Fault: missing pinyin initials/full or polyphone segmentation loses romanized and reversed searches.
#[test]
fn pinyin_initials_full_and_polyphone_forms() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("missing.sqlite");
    let songs = vec![
        json!({"artist": "张学友 · 高慧君", "title": "你最珍贵（和声版）", "id": "S0", "lang": "国语"}),
        json!({"artist": "海风乐队", "title": "星河试音", "id": "S1", "lang": ""}),
        json!({"artist": "张惠妹", "title": "姊妹", "id": "S2", "lang": "国语"}),
        json!({"artist": "陈奕迅", "title": "十年（拼音版）", "id": "S3", "lang": "国语"}),
        json!({"artist": "王菲", "title": "容易受伤的女人", "id": "S4", "lang": "粤语"}),
        json!({"artist": "DJ小鱼", "title": "dj你最珍贵", "id": "S5", "lang": "国语"}),
    ];

    for (q, expected) in [
        ("張學友 你最珍貴", "S0"),
        ("你最珍贵 高慧君", "S0"),
        ("高慧君 你最珍贵", "S0"),
        ("zxy nzzg", "S0"),
        ("nzzg zxy", "S0"),
        ("zhangxueyou nizuizhengui", "S0"),
        ("XHSY", "S1"),
        ("hfyd", "S1"),
        ("haifengyuedui", "S1"),
        ("張惠妹 姊妹", "S2"),
        ("zhm zm", "S2"),
        ("CYX SN", "S3"),
        ("ryssdnr", "S4"),
        ("rongyishoushangdenvren", "S4"),
        ("djnzzg", "S5"),
    ] {
        let (local, items) = lookup(&p, q, &songs);
        assert_eq!(local, vec![expected], "query {q}");
        assert!(
            items.is_empty(),
            "missing db should yield empty items for {q}"
        );
    }
}

// Fault: ignoring artist aliases or bilingual MV paste misses valid local matches, or loose ASCII matching causes false positives.
#[test]
fn artist_aliases_and_bilingual_paste() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("missing.sqlite");
    let songs = vec![
        json!({"artist": "Taylor Swift", "title": "Love Story", "id": "TS", "lang": "英语"}),
        json!({"artist": "张学友 · 高慧君", "title": "你最珍贵（和声版）", "id": "ZXY", "lang": "国语"}),
        json!({"artist": "周杰伦", "title": "青花瓷", "id": "ZJL", "lang": "国语"}),
        json!({"artist": "Ed Sheeran", "title": "Perfect", "id": "ED", "lang": "英语"}),
    ];

    for (q, expected) in [
        ("霉霉 Love Story", "TS"),
        ("Taylór Swift love story", "TS"),
        ("swift love story", "TS"),
        ("Jacky Cheung 你最珍贵", "ZXY"),
        ("张学友 Jacky Cheung 你最珍贵", "ZXY"),
        ("Jay Chou 青花瓷", "ZJL"),
        ("黄老板 Perfect", "ED"),
    ] {
        assert_eq!(lookup(&p, q, &songs).0, vec![expected], "query {q}");
    }

    // Boundary & isolation: ASCII alias "swift" must require word boundary; "swiftly Love Story" and "lovestoryswift" must not alias to Taylor Swift.
    assert!(lookup(&p, "swiftly Love Story", &songs).0.is_empty());
    assert!(lookup(&p, "lovestoryswift", &songs).0.is_empty());
    // Wrong artist must never coerce to matching title.
    assert!(lookup(&p, "王菲 你最珍贵", &songs).0.is_empty());
}

// Fault: ignoring language filters or dialect boundaries returns wrong-language or wrong-dialect local songs.
#[test]
fn language_filters_and_dialect_symmetry() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("missing.sqlite");
    let songs = vec![
        json!({"artist": "Taylor Swift", "title": "Love Story", "id": "EN1", "lang": "英语"}),
        json!({"artist": "Sample", "title": "For He's a Jolly Good Fellow", "id": "EN2", "lang": "英语"}),
        json!({"artist": "歌手", "title": "曲名", "id": "YUE", "lang": "粤语"}),
        json!({"artist": "歌手", "title": "曲名", "id": "GUO", "lang": "国语"}),
        json!({"artist": "海风乐队", "title": "星河试音", "id": "UNTAG", "lang": ""}),
    ];

    assert_eq!(lookup(&p, "English Love Story", &songs).0, vec!["EN1"]);
    assert_eq!(
        lookup(&p, "中文 Love Story", &songs).0,
        Vec::<String>::new()
    );
    assert_eq!(lookup(&p, "英語", &songs).0, vec!["EN1", "EN2"]);
    // Symmetry: prefix, suffix, and parenthesized dialect filters in both directions.
    assert_eq!(lookup(&p, "曲名 国语", &songs).0, vec!["GUO"]);
    assert_eq!(lookup(&p, "国语: 曲名", &songs).0, vec!["GUO"]);
    assert_eq!(lookup(&p, "歌手 曲名 粤语", &songs).0, vec!["YUE"]);
    assert_eq!(lookup(&p, "歌手 曲名(粤语版)", &songs).0, vec!["YUE"]);
    // Untagged Han song is allowed under broad "中文" filter, but NOT under specific dialect without catalog proof.
    assert_eq!(lookup(&p, "中文 星河试音", &songs).0, vec!["UNTAG"]);
    assert_eq!(lookup(&p, "国语 星河试音", &songs).0, Vec::<String>::new());

    // Symmetry: explicit language filter + verified local songs with reversed order.
    let rows = vec![
        json!({"artist": "王菲", "title": "容易受伤的女人", "lang": "粤语"}),
        json!({"artist": "王菲", "title": "容易受伤的女人", "lang": "国语"}),
    ];
    let local = vec![
        json!({"artist": "王菲", "title": "容易受伤的女人", "lang": "国语", "id": "国语"}),
        json!({"artist": "王菲", "title": "容易受伤的女人", "lang": "粤语", "id": "粤语"}),
    ];
    for lang in ["国语", "粤语"] {
        let (hits, out) = match_rows(&p, &format!("{lang} 王菲 容易受伤的女人"), &local, &rows);
        assert_eq!(hits, vec![lang], "lang {lang}");
        let expected_ready: Vec<Value> = rows
            .iter()
            .map(|r| {
                if r["lang"] == lang {
                    json!([lang])
                } else {
                    json!([])
                }
            })
            .collect();
        let actual_ready: Vec<Value> = out.iter().map(|r| r["ready"].clone()).collect();
        assert_eq!(actual_ready, expected_ready, "ready for {lang}");
    }
}

// Fault: conflating remix/dance editions with plain or presentation editions in either direction.
#[test]
fn edition_and_presentation_ambiguity_both_directions() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("missing.sqlite");
    let songs = vec![
        json!({"artist": "刘德华", "lang": "国语", "title": "忘情水（现场画面）", "id": "plain"}),
        json!({"artist": "刘德华", "lang": "国语", "title": "忘情水（DJR7版）", "id": "remix"}),
        json!({"artist": "刘德华", "lang": "国语", "title": "忘情水", "edition": "慢四版", "id": "dance"}),
        json!({"artist": "Taylor Swift", "lang": "英语", "title": "Love Story", "id": "ts"}),
    ];
    let rows = vec![
        json!({"artist": "刘德华", "lang": "国语", "title": "忘情水"}),
        json!({"artist": "刘德华", "lang": "国语", "title": "忘情水(DJR7版)"}),
        json!({"artist": "刘德华", "lang": "国语", "title": "忘情水(慢四版)"}),
        json!({"artist": "刘德华", "lang": "国语", "title": "忘情水(DJ子平版)"}),
        json!({"artist": "Taylor Swift", "lang": "英语", "title": "Love Story(劲嗨版)"}),
    ];

    let mut reversed = songs.clone();
    reversed.reverse();
    for sources in [&songs, &reversed] {
        let (_, selected) = match_rows(&p, "刘德华 忘情水", sources, &rows);
        let ready: Vec<Value> = selected.iter().map(|r| r["ready"].clone()).collect();
        assert_eq!(
            ready,
            vec![
                json!(["plain"]),
                json!(["remix"]),
                json!(["dance"]),
                json!([]),
                json!([]),
            ]
        );
    }
}

// Fault: duet matching attaches wrong singer or omits explicit empty ready list on non-matching rows.
#[test]
fn duet_membership_and_explicit_empty_ready() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("missing.sqlite");
    let songs = vec![
        json!({"artist": "张学友 · 高慧君", "title": "你最珍贵（和声版）", "id": "DUET", "lang": "国语"}),
        json!({"artist": "Taylor Swift", "title": "Love Story", "id": "TS", "lang": "英语"}),
    ];
    let rows = vec![
        json!({"artist": "张学友 / 高慧君", "title": "你最珍贵", "lang": "国语", "extra": 1}),
        json!({"artist": "张学友", "title": "你最珍贵", "lang": "国语"}),
        json!({"artist": "张学友 / 另一位", "title": "你最珍贵", "lang": "国语"}),
        json!({"artist": "王菲", "title": "你最珍贵", "lang": "国语"}),
        json!({"artist": "Mariah Carey", "title": "Love Story", "lang": "英语"}),
        json!({"artist": "Taylor Swift", "title": "Love Story", "lang": "英语"}),
    ];

    let (_, out) = match_rows(&p, "你最珍贵", &songs, &rows);
    let ready: Vec<Value> = out.iter().map(|r| r["ready"].clone()).collect();
    assert_eq!(
        ready,
        vec![
            json!(["DUET"]),
            json!(["DUET"]),
            json!([]),
            json!([]),
            json!([]),
            json!(["TS"]),
        ]
    );
    // Isolation: extra fields on rows are preserved.
    assert_eq!(out[0]["extra"], json!(1));
}

// Fault: untagged local track either falsely picks a dialect when catalog is ambiguous or fails when catalog is unambiguous.
#[test]
fn untagged_dialect_ambiguity_and_unambiguous_catalog_resolution() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("catalog.sqlite");
    {
        let conn = init_catalog_db(&p);
        insert_track(
            &conn,
            1,
            "容易受伤的女人",
            "王菲",
            "粤语",
            "容易受伤的女人",
            "ryssdnr",
            "rongyishoushangdenvren",
            900,
            &[("王菲", 1), ("wf", 3), ("wangfei", 3)],
        );
        insert_track(
            &conn,
            2,
            "容易受伤的女人",
            "王菲",
            "国语",
            "容易受伤的女人",
            "ryssdnr",
            "rongyishoushangdenvren",
            800,
            &[("王菲", 1), ("wf", 3), ("wangfei", 3)],
        );
        insert_track(
            &conn,
            3,
            "十年",
            "陈奕迅",
            "国语",
            "十年",
            "sn",
            "shinian",
            950,
            &[("陈奕迅", 1), ("cyx", 3), ("chenyixun", 3)],
        );
    }

    let versions = [
        json!({"title": "容易受伤的女人", "artist": "王菲", "lang": "粤语"}),
        json!({"title": "容易受伤的女人", "artist": "王菲", "lang": "国语"}),
    ];
    let rev_versions = [versions[1].clone(), versions[0].clone()];
    let local_ambig = vec![json!({"artist": "王菲", "title": "容易受伤的女人", "id": "local"})];

    // Symmetry: ambiguous song must never bind to either dialect regardless of visible subset or order.
    for subset in [
        &versions[..],
        &rev_versions[..],
        &versions[..1],
        &versions[1..],
    ] {
        let (hits, out) = match_rows(&p, "王菲 容易受伤的女人", &local_ambig, subset);
        assert_eq!(hits, vec!["local"]);
        assert!(out.iter().all(|r| r["ready"] == json!([])));
    }

    // Unambiguous song resolves from catalog even when local song has no lang tag.
    let local_unambig =
        vec![json!({"artist": "陈奕迅", "title": "十年（拼音版）", "id": "pinyin"})];
    let (hits, items) = lookup(&p, "CYX SN", &local_unambig);
    assert_eq!(hits, vec!["pinyin"]);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["ready"], json!(["pinyin"]));
}

// Fault: SQLite catalog lookup, ranking, browse filters, recording_language fix, contains, stats, or limit-75 cap breaks.
#[test]
fn sqlite_catalog_lookup_browse_contains_stats_and_limit() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("nope.sqlite");
    assert_eq!(stats(&missing), json!({"songs": 0, "artists": 0}));
    assert!(!contains(&missing, "周杰伦", "青花瓷", "国语"));

    let db_path = root.path().join("catalog.sqlite");
    {
        let conn = init_catalog_db(&db_path);
        conn.execute_batch("BEGIN").unwrap();
        conn.execute(
            "INSERT INTO metadata (name, value) VALUES ('songs', 120)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO metadata (name, value) VALUES ('artists', 85)",
            [],
        )
        .unwrap();
        insert_track(
            &conn,
            1,
            "青花瓷",
            "周杰伦",
            "国语",
            "青花瓷",
            "qhc",
            "qinghuaci",
            1000,
            &[("周杰伦", 1), ("zjl", 3), ("zhoujielun", 3), ("jaychou", 1)],
        );
        // Duplicate identity row with lower popularity should be deduplicated in search results.
        insert_track(
            &conn,
            2,
            "青花瓷",
            "周杰伦",
            "国语",
            "青花瓷",
            "qhc",
            "qinghuaci",
            500,
            &[("周杰伦", 1), ("zjl", 3)],
        );
        // Language fix: KATSEYE / Touch stored as 韩语 must surface as 英语.
        insert_track(
            &conn,
            3,
            "Touch",
            "KATSEYE",
            "韩语",
            "touch",
            "touch",
            "touch",
            900,
            &[("katseye", 1)],
        );
        // English browse filtering: remix and non-ASCII English title should be excluded; varied singers kept.
        insert_track(
            &conn,
            4,
            "Love Story (Remix)",
            "Taylor Swift",
            "英语",
            "lovestoryremix",
            "",
            "",
            999,
            &[("taylorswift", 1)],
        );
        insert_track(
            &conn,
            5,
            "Love Story",
            "Taylor Swift",
            "英语",
            "lovestory",
            "",
            "",
            950,
            &[("taylorswift", 1)],
        );
        insert_track(
            &conn,
            6,
            "Blank Space",
            "Taylor Swift",
            "英语",
            "blankspace",
            "",
            "",
            940,
            &[("taylorswift", 1)],
        );
        insert_track(
            &conn,
            7,
            "纯音乐",
            "NoAscii",
            "英语",
            "纯音乐",
            "cyy",
            "chunyinyue",
            930,
            &[("noascii", 1)],
        );
        // Add 80 distinct Mandarin tracks to verify limit 75 on browse and search.
        for i in 0..80 {
            let id = 100 + i;
            let artist = format!("歌手{i}");
            let title = format!("星光曲{i}");
            insert_track(
                &conn,
                id,
                &title,
                &artist,
                "国语",
                &title,
                "xgq",
                "xingguangqu",
                800 - i,
                &[(&artist, 1)],
            );
        }
        conn.execute_batch("COMMIT").unwrap();
    }

    assert_eq!(stats(&db_path), json!({"songs": 120, "artists": 85}));

    // contains: exact match, wrong lang/artist/title, empty inputs, and KATSEYE language fix.
    assert!(contains(&db_path, "周杰伦", "青花瓷", "国语"));
    assert!(!contains(&db_path, "周杰伦", "青花瓷", "粤语"));
    assert!(!contains(&db_path, "王菲", "青花瓷", "国语"));
    assert!(!contains(&db_path, "", "青花瓷", "国语"));
    assert!(!contains(&db_path, "周杰伦", "", "国语"));
    assert!(contains(&db_path, "KATSEYE", "Touch", "英语"));
    assert!(!contains(&db_path, "KATSEYE", "Touch", "韩语"));

    // Pair query in both orders + deduplication + local annotation.
    let songs = vec![json!({"artist": "周杰伦", "title": "青花瓷", "id": "L1", "lang": "国语"})];
    for q in ["zjl qhc", "qhc zjl", "周杰伦青花瓷", "青花瓷周杰伦"] {
        let (local, items) = lookup(&db_path, q, &songs);
        assert_eq!(local, vec!["L1"], "local for {q}");
        assert_eq!(items.len(), 1, "deduped catalog items for {q}");
        assert_eq!(items[0]["title"], "青花瓷");
        assert_eq!(items[0]["ready"], json!(["L1"]));
    }

    // KATSEYE Touch search returns corrected language "英语", and is filtered out of "韩语" browse.
    let (_, touch_items) = lookup(&db_path, "KATSEYE Touch", &[]);
    assert_eq!(touch_items.len(), 1);
    assert_eq!(touch_items[0]["lang"], "英语");
    let (_, ko_browse) = lookup(&db_path, "韩语", &[]);
    assert!(ko_browse.is_empty());

    // English browse excludes remix, non-ASCII title, and duplicate singers.
    let (_, en_browse) = lookup(&db_path, "English", &[]);
    assert_eq!(en_browse.len(), 1);
    assert_eq!(en_browse[0]["title"], "Love Story");

    // Alias lookup against SQLite catalog (霉霉 -> Taylor Swift): exact pair (priority 0) ranks before prefix pair (priority 4).
    let (_, alias_items) = lookup(&db_path, "霉霉 Love Story", &[]);
    assert_eq!(alias_items.len(), 2);
    assert_eq!(alias_items[0]["artist"], "Taylor Swift");
    assert_eq!(alias_items[0]["title"], "Love Story");
    assert_eq!(alias_items[1]["title"], "Love Story (Remix)");
    let (_, sub_items) = lookup(&db_path, "花瓷", &[]);
    assert_eq!(sub_items.len(), 1);
    assert_eq!(sub_items[0]["title"], "青花瓷");

    // Limit 75 cap on catalog lookup and browse.
    let (_, capped_browse) = lookup(&db_path, "国语", &[]);
    assert_eq!(capped_browse.len(), 75);
    let (_, capped_search) = lookup(&db_path, "星光", &[]);
    assert_eq!(capped_search.len(), 75);
}

// Fault: match_rows ignores passed-in rows or opens/fails on DB when songs already have lang.
#[test]
fn match_rows_uses_given_rows_without_db_when_lang_present() {
    let root = tempfile::tempdir().unwrap();
    let corrupt = root.path().join("corrupt.sqlite");
    fs::write(&corrupt, b"not a valid sqlite database").unwrap();

    let songs = vec![json!({"artist": "周杰伦", "title": "青花瓷", "id": "L1", "lang": "国语"})];
    let rows = vec![json!({"artist": "周杰伦", "title": "青花瓷", "lang": "国语"})];
    let (local, out) = match_rows(&corrupt, "zjl qhc", &songs, &rows);
    assert_eq!(local, vec!["L1"]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["ready"], json!(["L1"]));
}

// Fault: corrupt/empty optional index breaks local search, or replacing/removing index serves stale cached dialect.
#[test]
fn stale_corrupt_and_replaced_optional_index() {
    let root = tempfile::tempdir().unwrap();
    let db_path = root.path().join("catalog.sqlite");

    let local_tagged =
        vec![json!({"artist": "陈奕迅", "title": "十年（拼音版）", "id": "T1", "lang": "国语"})];
    // 0-byte empty file and corrupt file must not break local lookup, stats, or contains.
    fs::write(&db_path, b"").unwrap();
    assert_eq!(stats(&db_path), json!({"songs": 0, "artists": 0}));
    assert!(!contains(&db_path, "陈奕迅", "十年", "国语"));
    assert_eq!(lookup(&db_path, "陳奕迅 十年", &local_tagged).0, vec!["T1"]);

    fs::write(&db_path, b"corrupt sqlite bytes").unwrap();
    assert_eq!(stats(&db_path), json!({"songs": 0, "artists": 0}));
    assert!(!contains(&db_path, "陈奕迅", "十年", "国语"));
    assert_eq!(lookup(&db_path, "陳奕迅 十年", &local_tagged).0, vec!["T1"]);
    fs::remove_file(&db_path).unwrap();

    // First catalog: unambiguous single dialect (国语) for 王菲 容易受伤的女人.
    let tmp1 = root.path().join("v1.sqlite");
    {
        let conn = init_catalog_db(&tmp1);
        insert_track(
            &conn,
            1,
            "容易受伤的女人",
            "王菲",
            "国语",
            "容易受伤的女人",
            "ryssdnr",
            "rongyishoushangdenvren",
            800,
            &[("王菲", 1), ("wf", 3)],
        );
    }
    fs::rename(&tmp1, &db_path).unwrap();

    let untagged = vec![json!({"artist": "王菲", "title": "容易受伤的女人", "id": "U1"})];
    let guo_row = vec![json!({"artist": "王菲", "title": "容易受伤的女人", "lang": "国语"})];

    let (_, out_v1) = match_rows(&db_path, "王菲 容易受伤的女人", &untagged, &guo_row);
    assert_eq!(out_v1[0]["ready"], json!(["U1"]));

    // Replace catalog at the SAME path with an ambiguous two-dialect index -> cache must NOT serve stale 国语.
    let tmp2 = root.path().join("v2.sqlite");
    {
        let conn = init_catalog_db(&tmp2);
        insert_track(
            &conn,
            1,
            "容易受伤的女人",
            "王菲",
            "国语",
            "容易受伤的女人",
            "ryssdnr",
            "rongyishoushangdenvren",
            800,
            &[("王菲", 1), ("wf", 3)],
        );
        insert_track(
            &conn,
            2,
            "容易受伤的女人",
            "王菲",
            "粤语",
            "容易受伤的女人",
            "ryssdnr",
            "rongyishoushangdenvren",
            900,
            &[("王菲", 1), ("wf", 3)],
        );
    }
    fs::rename(&tmp2, &db_path).unwrap();

    let (_, out_v2) = match_rows(&db_path, "王菲 容易受伤的女人", &untagged, &guo_row);
    assert_eq!(out_v2[0]["ready"], json!([]));

    // Removing the index file must also clear dialect resolution immediately.
    fs::remove_file(&db_path).unwrap();
    let (_, out_removed) = match_rows(&db_path, "王菲 容易受伤的女人", &untagged, &guo_row);
    assert_eq!(out_removed[0]["ready"], json!([]));
}

// Fault: warm cached lookups leak state across queries or perturb an unaffected neighbor song.
#[test]
fn warm_lookup_consistency_and_independent_neighbor() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("missing.sqlite");
    let songs = vec![
        json!({"artist": "张学友 · 高慧君", "title": "你最珍贵（和声版）", "id": "A", "lang": "国语"}),
        json!({"artist": "林俊杰", "title": "江南", "id": "NEIGHBOR", "lang": "国语"}),
    ];

    for _ in 0..5 {
        assert_eq!(lookup(&p, "zxy nzzg", &songs).0, vec!["A"]);
        assert_eq!(lookup(&p, "jj lin jiangnan", &songs).0, vec!["NEIGHBOR"]);
    }

    // Ranking order: exact match (rank 0) precedes substring match (rank 2).
    let ranked_songs = vec![
        json!({"artist": "歌手A", "title": "十年之后", "id": "SUB", "lang": "国语"}),
        json!({"artist": "陈奕迅", "title": "十年", "id": "EXACT", "lang": "国语"}),
    ];
    assert_eq!(lookup(&p, "十年", &ranked_songs).0, vec!["EXACT", "SUB"]);
}
