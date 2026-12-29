use crate::media_io::{MediaErr, err};
use encoding_rs::{BIG5, GB18030, WINDOWS_1252};
use regex::Regex;
use std::sync::LazyLock;

static LRC_COLON_MS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(\d{1,3}:[0-5]?\d):(\d{2,3})\]").unwrap());
static LRC_INLINE_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<\d{1,3}:[0-5]?\d(?:\.\d+)?>").unwrap());
fn has_bad_controls(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\x00'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\x7f'..='\u{009f}'
        )
    })
}

fn has_pua(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{e000}'..='\u{f8ff}'))
}

fn has_cp1252_hint(text: &str) -> bool {
    let mut prev_ascii_alpha = false;
    for c in text.chars() {
        if prev_ascii_alpha
            && (matches!(c, '\u{0080}'..='\u{00ff}') || c == '\u{2018}' || c == '\u{2019}')
        {
            return true;
        }
        prev_ascii_alpha = c.is_ascii_alphabetic();
    }
    false
}

fn decode_utf16(bytes: &[u8], be: bool) -> Option<String> {
    let (chunks, rem) = bytes.as_chunks::<2>();
    if !rem.is_empty() {
        return None;
    }
    let units = chunks.iter().map(|&pair| {
        if be {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()
}

/// Decode caption bytes with the same encoding precedence and guards as Python local_import._caption_text.
pub fn decode_caption_text(data: &[u8]) -> Result<String, MediaErr> {
    let reject = || err("processing", "请将歌词文件保存为 UTF-8 后重试");
    if let Some(rest) = data.strip_prefix(&[0xff, 0xfe]) {
        let text = decode_utf16(rest, false).ok_or_else(reject)?;
        return if has_bad_controls(&text) {
            Err(reject())
        } else {
            Ok(text)
        };
    }
    if let Some(rest) = data.strip_prefix(&[0xfe, 0xff]) {
        let text = decode_utf16(rest, true).ok_or_else(reject)?;
        return if has_bad_controls(&text) {
            Err(reject())
        } else {
            Ok(text)
        };
    }
    if let Some(rest) = data.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        let text = std::str::from_utf8(rest).map_err(|_| reject())?;
        return if has_bad_controls(text) {
            Err(reject())
        } else {
            Ok(text.to_string())
        };
    }
    let head = &data[..data.len().min(32)];
    if head.contains(&0) {
        let be = data.starts_with(&[0]);
        let text = decode_utf16(data, be).ok_or_else(reject)?;
        return if has_bad_controls(&text) {
            Err(reject())
        } else {
            Ok(text)
        };
    }

    if let Ok(text) = std::str::from_utf8(data)
        && !has_bad_controls(text)
    {
        return Ok(text.to_string());
    }
    {
        let (cow, had_errors) = GB18030.decode_without_bom_handling(data);
        if !had_errors && !has_pua(&cow) && !has_bad_controls(&cow) {
            return Ok(cow.into_owned());
        }
    }
    {
        let (cow, had_errors) = BIG5.decode_without_bom_handling(data);
        if !had_errors && !has_bad_controls(&cow) {
            return Ok(cow.into_owned());
        }
    }
    {
        let undefined = data
            .iter()
            .any(|&b| matches!(b, 0x81 | 0x8d | 0x8f | 0x90 | 0x9d));
        if !undefined {
            let (cow, had_errors) = WINDOWS_1252.decode_without_bom_handling(data);
            if !had_errors && has_cp1252_hint(&cow) && !has_bad_controls(&cow) {
                return Ok(cow.into_owned());
            }
        }
    }
    Err(reject())
}

pub fn normalize_lrc(text: &str) -> String {
    let step1 = LRC_COLON_MS.replace_all(text, "[$1.$2]");
    LRC_INLINE_TAG.replace_all(&step1, "").into_owned()
}
