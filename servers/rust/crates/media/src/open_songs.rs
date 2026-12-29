use crate::local_import::import_file;
use crate::media_io::{
    MediaErr, check_space, check_storage, ensure_dir_700, err, report_stage, run_command_raw,
    storage_io_err,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use tempfile::Builder;

// (slug, display title, backing mp3 sha256, timed lrc sha256)
pub(crate) const TRACKS: [(&str, &str, &str, &str); 16] = [
    (
        "auld-lang-syne",
        "Auld Lang Syne",
        "8413267d8311d9d22a0a0b10072d3dd7b16b3c884108a0dce11313bc6c59bc41",
        "e3cdd84a07049c4babcb436220ac1dc7ff6c5b68cefc524ff3cd6e54ee5c0f32",
    ),
    (
        "jingle-bells",
        "Jingle Bells",
        "4f5ef94bc06c54dc1c1e9ac174afc1eee3390fe2fb2279d16c22605d4e43a5bb",
        "168bcc4223276dea1f31fc4b7466ace6e059b5f1a51ee0e8b5102d311fe3fd3c",
    ),
    (
        "we-wish-you-a-merry-christmas",
        "We Wish You a Merry Christmas",
        "bf75e36e023513df60d25e787c2bb0237ad126428eb1ca26ad41f39751837999",
        "71aa2a11ebc650a701b6073e7aa0d6a3e150b0a8e68d65588d47b95e3aace9b1",
    ),
    (
        "happy-birthday",
        "Happy Birthday to You",
        "042844eb0bd443f793f81ede69c38397347a386dc391eaa5fce2bc77f8333fd9",
        "b0a47557b2306a02c86fafe2406fe3f7d6379f8e29b6cf9ee581465138c3421b",
    ),
    (
        "amazing-grace",
        "Amazing Grace",
        "296af7e29ee7aacdf201102d5e4f697200d70145cda8b1d5aca62bab4743b25b",
        "2d99051cc7280eb26078ec8876dc60113096155f40be20ce721682608d6e5501",
    ),
    (
        "danny-boy",
        "Danny Boy",
        "6023102702a5108e238253ea69c99eddaed9ffe629a04868b6981aa52ba09b08",
        "321ed05b8ca03850f2cb9195aceff19b4aea1ef163747eddd14bc9ee3dd9d378",
    ),
    (
        "silent-night",
        "Silent Night",
        "ca76c91a86e74eec99d925475132a7e75a18264d58268e91bd5021c1e57ca6c8",
        "41e4cf8c93c839c4483a31bb0fe79bba77cb82f53289a53f259ff9f3e6f27388",
    ),
    (
        "oh-susanna",
        "Oh! Susanna",
        "37dcccbf53ca352803aeb8e06caa8a14ba40cef88c722da2b8475954587adf0f",
        "74a0d0cfb8c604ffe18a11dbd3ad07015c15fd091bcfe4f6c4888cc3d81c1fcd",
    ),
    (
        "my-bonnie",
        "My Bonnie Lies over the Ocean",
        "cd1adb0b5c17adba77bdd8593ded604e3c650bff556eb8761d26e1bf662aa802",
        "117bd6396ea84ed3fddc5d982efa530d86f832ace5cef5855d07a04bcbd415fc",
    ),
    (
        "when-the-saints-go-marching-in",
        "When the Saints Go Marching In",
        "4a87ba6e14b51661c4bb310586e253fb0416a411d7caa6e78988d7e73bceda24",
        "7c5fc7bba515d2f99a57974025cbac4e1964947e7017e778c81fc32cb9521002",
    ),
    (
        "red-river-valley",
        "Red River Valley",
        "495c6e7c9e807cc3ada534cbd97c6c7bca82d8d362ce0f1fa5f2535d932b4e66",
        "aa1bcfff88d7f03e7827c4128f569571c9de29d9e498001f5e59351d1529b42f",
    ),
    (
        "scarborough-fair",
        "Scarborough Fair",
        "e07f1e16121f8e75b6941aa84aa69cb6ba0a02d3b7603777bb57e08407bd0131",
        "adcd91b96adf2a92b150a7e3924492ec4dc5e2da143a0c6cda9ad02f7c4a30eb",
    ),
    (
        "drunken-sailor",
        "Drunken Sailor",
        "9752d2428e05d38a0321175f4aedcb77ca0903993f0b9535397ce7a833209611",
        "252c8da2169207ef9472668550c8faab96f8f61f2f8ea928607bf65ab85de1cd",
    ),
    (
        "for-hes-a-jolly-good-fellow",
        "For He's a Jolly Good Fellow",
        "aa6a44c1257ebf680f48c9dd9b77c8ced9b73417f6a30dfebe2aeb939a96f561",
        "81740b4649e7cfe4b769651907c3cdf76ba52858e54ad55894ff76bdf21e1d5b",
    ),
    (
        "deck-the-halls",
        "Deck the Halls",
        "451cb49418037f6da9088b17b6762baeca9af6e99b43091a5db82eae368972ff",
        "a3839d191e1d98b018a901275170f756263b3cb9a171cde1ebec9796d857918a",
    ),
    (
        "joy-to-the-world",
        "Joy to the World",
        "78fd73f04b0792334c99c5bf3038b2546c6efcc7a8836e48112e347c9d259ce1",
        "7151b1c91300bf4d0217e4fd1305df0ad9e27da29dae5736b93681ed69c5b845",
    ),
];

pub(crate) fn local_id(mp3_hex: &str) -> String {
    let mp3_bytes = hex::decode(mp3_hex).expect("valid pinned hex digest");
    let mut hasher = Sha256::new();
    hasher.update(b"accompaniment");
    hasher.update(mp3_bytes);
    format!("L{}", &URL_SAFE.encode(hasher.finalize())[..10])
}

pub fn list() -> Vec<Value> {
    TRACKS
        .iter()
        .map(|&(_, title, mp3, _)| {
            json!({
                "id": local_id(mp3),
                "title": title,
                "artist": "RocketKaraoke",
                "kind": "伴奏",
                "lang": "英语",
                "source": "open",
                "license": "CC BY 4.0",
            })
        })
        .collect()
}

pub(crate) fn curl_args(slug: &str, ext: &str, limit: usize) -> Vec<OsString> {
    let url = format!("https://updates.rocketkaraoke.com/songs/{slug}/{slug}{ext}");
    [
        "-q",
        "--proto",
        "=https",
        "--silent",
        "--fail",
        "--max-time",
        "22",
        "--max-filesize",
        &limit.to_string(),
        "--",
        &url,
    ]
    .into_iter()
    .map(OsString::from)
    .collect()
}

fn fetch(slug: &str, ext: &str) -> Result<Vec<u8>, MediaErr> {
    let limit = if ext.ends_with(".mp3") {
        6_000_000
    } else {
        64_000
    };
    match run_command_raw("curl", &curl_args(slug, ext, limit), 25) {
        Err(Ok(ErrorKind::NotFound)) => Err(err("dependency", "主机缺少 curl，请检查安装")),
        Err(_) => Err(err("network", "暂时无法连接授权曲库，请稍后重试")),
        Ok(out) if matches!(out.code, Some(6 | 7 | 28 | 52 | 56)) => {
            Err(err("network", "暂时无法连接授权曲库，请稍后重试"))
        }
        Ok(out) if out.code != Some(0) || out.stdout.is_empty() || out.stdout.len() > limit => {
            Err(err("unavailable", "授权曲目暂时无法访问，请先点本地歌曲"))
        }
        Ok(out) => Ok(out.stdout),
    }
}

pub(crate) fn install_spec_with_fetch<F>(
    root: &Path,
    vid: &str,
    spec: (&str, &str, &str, &str),
    stage: &dyn Fn(&str),
    storage_ok: &dyn Fn() -> bool,
    mut fetch_fn: F,
) -> Result<String, MediaErr>
where
    F: FnMut(&str, &str) -> Result<Vec<u8>, MediaErr>,
{
    let (slug, title, mp3_sha256, lrc_sha256) = spec;
    check_storage(root, storage_ok)?;
    ensure_dir_700(root)?;
    check_space(root)?;
    let tmp = Builder::new()
        .prefix(".open-")
        .tempdir_in(root)
        .map_err(storage_io_err)?;
    let target = tmp
        .path()
        .join(format!("RocketKaraoke - {title} [伴奏].mp3"));
    for (ext, expected, output, label) in [
        (
            ".lrc",
            lrc_sha256,
            target.with_extension("lrc"),
            "获取同步歌词",
        ),
        ("-backing.mp3", mp3_sha256, target.clone(), "获取授权伴奏"),
    ] {
        report_stage(root, label, stage, storage_ok)?;
        let body = fetch_fn(slug, ext)?;
        if hex::encode(Sha256::digest(&body)) != expected {
            return Err(err(
                "unavailable",
                "歌源文件有变化，已暂停导入以免版本不匹配",
            ));
        }
        fs::write(&output, &body).map_err(storage_io_err)?;
    }
    report_stage(root, "正在生成电视播放文件", stage, storage_ok)?;
    let installed_id = import_file(&target, root, false, storage_ok)?;
    if installed_id != vid {
        return Err(err("processing", "文件版本不匹配，请检查曲库"));
    }
    Ok(installed_id)
}

pub fn install(
    root: &Path,
    vid: &str,
    stage: &dyn Fn(&str),
    storage_ok: &dyn Fn() -> bool,
) -> Result<String, MediaErr> {
    check_storage(root, storage_ok)?;
    let Some(&spec) = TRACKS.iter().find(|t| local_id(t.2) == vid) else {
        return Err(err("unavailable", "未收录此版本"));
    };
    install_spec_with_fetch(root, vid, spec, stage, storage_ok, fetch)
}
