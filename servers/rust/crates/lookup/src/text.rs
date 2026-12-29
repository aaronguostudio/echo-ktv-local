use lru::LruCache;
use opencc_fmmseg::OpenCC;
use pinyin_pro::options::{
    NonZh, PatternKind, PinyinOptions, PinyinOutput, ToneType, TypeMode, VMode,
};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, LazyLock, Mutex};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::canonical_combining_class;

pub const CHINESE: &[&str] = &["国语", "粤语", "闽南语", "闽南", "台语"];

pub const ALIASES: &[(&str, &str)] = &[
    ("周杰伦", "Jay Chou"),
    ("陈奕迅", "Eason Chan"),
    ("张学友", "Jacky Cheung"),
    ("林俊杰", "JJ Lin"),
    ("王菲", "Faye Wong"),
    ("刘德华", "Andy Lau"),
    ("陈百强", "Danny Chan"),
    ("邓丽君", "Teresa Teng"),
    ("黄莺莺", "Tracy Huang"),
    ("姜育恒", "Jiang Yu Heng"),
    ("张惠妹", "A-Mei"),
    ("蔡依林", "Jolin Tsai"),
    ("张国荣", "Leslie Cheung"),
    ("孙燕姿", "Stefanie Sun"),
    ("王力宏", "Wang Leehom"),
    ("张信哲", "Jeff Chang"),
    ("林忆莲", "Sandy Lam"),
    ("李宗盛", "Jonathan Lee"),
    ("周华健", "Wakin Chau"),
    ("伍佰", "Wu Bai"),
    ("苏打绿", "Sodagreen"),
    ("莫文蔚", "Karen Mok"),
    ("邓紫棋", "G.E.M."),
    ("张韶涵", "Angela Chang"),
    ("五月天", "Mayday"),
    ("梁静茹", "Fish Leong"),
    ("陶喆", "David Tao"),
    ("许美静", "Mavis Hee"),
    ("张宇", "Phil Chang"),
    ("潘越云", "Michelle Pan"),
    ("优客李林", "Ukulele"),
    ("黄舒骏", "Huang Shu Jun"),
    ("黄家驹", "Wong Ka Kui"),
    ("蔡琴", "Tsai Chin"),
    ("李克勤", "Hacken Lee"),
    ("谭咏麟", "Alan Tam"),
    ("黎明", "Leon Lai"),
    ("郭富城", "Aaron Kwok"),
    ("许茹芸", "Valen Hsu"),
    ("刘若英", "Rene Liu"),
    ("范玮琪", "Christine Fan"),
    ("任贤齐", "Richie Jen"),
    ("林志炫", "Terry Lin"),
    ("周传雄", "Steve Chou"),
    ("罗大佑", "Lo Ta-yu"),
];

const ALTERNATE_NAMES: &[(&str, &str)] = &[
    ("阿黛尔", "Adele"),
    ("阿黛儿", "Adele"),
    ("泰勒斯威夫特", "Taylor Swift"),
    ("霉霉", "Taylor Swift"),
    ("艾德希兰", "Ed Sheeran"),
    ("黄老板", "Ed Sheeran"),
    ("披头士", "The Beatles"),
    ("皇后乐队", "Queen"),
    ("酷玩乐队", "Coldplay"),
    ("老鹰乐队", "Eagles"),
    ("迈克尔杰克逊", "Michael Jackson"),
    ("贾斯汀比伯", "Justin Bieber"),
    ("碧昂丝", "Beyonce"),
    ("后街男孩", "Backstreet Boys"),
    ("beatles", "The Beatles"),
    ("swift", "Taylor Swift"),
    ("taylor", "Taylor Swift"),
    ("sheeran", "Ed Sheeran"),
    ("beyoncé", "Beyonce"),
    ("céline dion", "Celine Dion"),
];

const LANGUAGES: &[(&str, &str)] = &[
    ("english", "英语"),
    ("english songs", "英语"),
    ("英文", "英语"),
    ("英语", "英语"),
    ("英语歌", "英语"),
    ("英文歌", "英语"),
    ("中文", "中文"),
    ("中文歌", "中文"),
    ("华语", "中文"),
    ("chinese", "中文"),
    ("国语", "国语"),
    ("普通话", "国语"),
    ("mandarin", "国语"),
    ("粤语", "粤语"),
    ("广东话", "粤语"),
    ("cantonese", "粤语"),
    ("korean", "韩语"),
    ("韩文", "韩语"),
    ("韩语", "韩语"),
];

pub static EDITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[（(](?:[^()（）]*(?:版|伴奏|现场画面|导唱|男调|女调|和声|视频|MV|KTV|live|remix))[）)]$",
    )
    .expect("edition regex")
});

pub static PRESENTATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\A(?:mv|ktv|原|原唱|字幕|视频|拼音|和声|伴奏|(?:轻声|合唱)?导唱|(?:动态)?歌词|现场画面|星空|[男女]调)\z",
    )
    .expect("presentation regex")
});

pub static PARTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*(?:[·、/&＆＋+]|\bfeat\.?)\s*").expect("parts regex"));

static OPENCC: LazyLock<OpenCC> = LazyLock::new(OpenCC::new);

static ALIAS_MAP: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| ALIASES.iter().copied().collect());

static LANG_MAP: LazyLock<HashMap<&'static str, &'static str>> =
    LazyLock::new(|| LANGUAGES.iter().copied().collect());

static LANG_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    let pat = lang_alternation();
    Regex::new(&format!(r"\A({pat})(?:\s+|:\s*)(.+)\z")).expect("lang before regex")
});

static LANG_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    let pat = lang_alternation();
    Regex::new(&format!(r"\A(.+?)(?:\s+|\()({pat})(?:版)?\)?\z")).expect("lang after regex")
});

fn lang_alternation() -> String {
    let mut keys: Vec<&str> = LANGUAGES.iter().map(|(k, _)| *k).collect();
    keys.sort_by_key(|k| std::cmp::Reverse(k.chars().count()));
    keys.into_iter()
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join("|")
}

#[derive(Debug)]
pub struct LabelInfo {
    pub stem: String,
    pub folded_stem: String,
    pub people: HashSet<String>,
    pub keys: HashSet<String>,
}

static NORM_CACHE: LazyLock<Mutex<LruCache<String, Arc<str>>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(8192).unwrap())));

static FOLD_CACHE: LazyLock<Mutex<LruCache<String, Arc<str>>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(32768).unwrap())));

static FORMS_CACHE: LazyLock<Mutex<LruCache<String, Arc<Vec<String>>>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(8192).unwrap())));

type LabelCache = LruCache<(String, String), Arc<LabelInfo>>;

static LABELS_CACHE: LazyLock<Mutex<LabelCache>> =
    LazyLock::new(|| Mutex::new(LruCache::new(NonZeroUsize::new(16384).unwrap())));

pub fn simplified(s: &str) -> String {
    OPENCC.t2s(s, false)
}

pub fn casefold(s: &str) -> String {
    let lower = s.to_lowercase();
    if !lower.contains(['ß', 'ς']) {
        return lower;
    }
    let mut out = String::with_capacity(lower.len());
    for ch in lower.chars() {
        match ch {
            'ß' => out.push_str("ss"),
            'ς' => out.push('σ'),
            _ => out.push(ch),
        }
    }
    out
}

pub fn has_han(s: &str) -> bool {
    s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}

pub fn normalize(value: &str) -> String {
    if let Ok(mut cache) = NORM_CACHE.lock()
        && let Some(hit) = cache.get(value)
    {
        return hit.to_string();
    }
    let nfkc: String = value.nfkc().collect();
    let folded_case = casefold(&nfkc);
    let simp = simplified(&folded_case);
    let mut out = String::with_capacity(simp.len());
    for ch in simp.chars() {
        let mapped = match ch {
            '祇' | '祗' => '只',
            '妳' => '你',
            other => other,
        };
        if mapped.is_alphanumeric() {
            out.push(mapped);
        }
    }
    if let Ok(mut cache) = NORM_CACHE.lock() {
        cache.put(value.to_owned(), Arc::<str>::from(out.as_str()));
    }
    out
}

pub fn folded(value: &str) -> String {
    if let Ok(mut cache) = FOLD_CACHE.lock()
        && let Some(hit) = cache.get(value)
    {
        return hit.to_string();
    }
    let norm = normalize(value);
    let out: String = norm
        .nfkd()
        .filter(|&c| canonical_combining_class(c) == 0)
        .collect();
    if let Ok(mut cache) = FOLD_CACHE.lock() {
        cache.put(value.to_owned(), Arc::<str>::from(out.as_str()));
    }
    out
}

fn pinyin_str(text: &str, pattern: PatternKind) -> String {
    let opts = PinyinOptions {
        pattern,
        tone_type: ToneType::None,
        type_mode: TypeMode::Str,
        non_zh: NonZh::Consecutive,
        v: VMode::V,
        separator: String::new(),
        ..PinyinOptions::default()
    };
    match pinyin_pro::pinyin(text, opts) {
        PinyinOutput::Str(s) => s,
        _ => String::new(),
    }
}

pub fn forms(value: &str) -> Arc<Vec<String>> {
    if let Ok(mut cache) = FORMS_CACHE.lock()
        && let Some(hit) = cache.get(value)
    {
        return Arc::clone(hit);
    }
    let base = folded(value);
    let mut set = HashSet::new();
    if !base.is_empty() {
        if has_han(&base) {
            let first = pinyin_str(&base, PatternKind::First);
            if !first.is_empty() {
                set.insert(first);
            }
            let full = pinyin_str(&base, PatternKind::Pinyin);
            if !full.is_empty() {
                set.insert(full);
            }
        }
        if let Some(&alias) = ALIAS_MAP.get(base.as_str()) {
            let fa = folded(alias);
            if !fa.is_empty() {
                set.insert(fa);
            }
        }
        set.insert(base);
    }
    let out = Arc::new(set.into_iter().collect());
    if let Ok(mut cache) = FORMS_CACHE.lock() {
        cache.put(value.to_owned(), Arc::clone(&out));
    }
    out
}

pub fn labels(artist: &str, title: &str) -> Arc<LabelInfo> {
    let key = (artist.to_owned(), title.to_owned());
    if let Ok(mut cache) = LABELS_CACHE.lock()
        && let Some(hit) = cache.get(&key)
    {
        return Arc::clone(hit);
    }
    let stem = EDITION.replace_all(title, "").trim().to_owned();
    let people_raw: Vec<&str> = PARTS.split(artist).filter(|x| !x.is_empty()).collect();
    let mut names = HashSet::with_capacity(people_raw.len() + 1);
    names.insert(artist);
    for &p in &people_raw {
        names.insert(p);
    }
    let mut artists = HashSet::new();
    for name in names {
        for f in forms(name).iter() {
            artists.insert(f.clone());
        }
    }
    let mut titles = HashSet::new();
    for f in forms(title).iter() {
        titles.insert(f.clone());
    }
    for f in forms(&stem).iter() {
        titles.insert(f.clone());
    }
    let mut keys =
        HashSet::with_capacity(artists.len() + titles.len() + artists.len() * titles.len() * 2);
    for a in &artists {
        for t in &titles {
            let mut at = String::with_capacity(a.len() + t.len());
            at.push_str(a);
            at.push_str(t);
            keys.insert(at);

            let mut ta = String::with_capacity(t.len() + a.len());
            ta.push_str(t);
            ta.push_str(a);
            keys.insert(ta);
        }
    }
    keys.extend(artists);
    keys.extend(titles);

    let folded_stem = folded(&stem);
    let people = people_raw.into_iter().map(folded).collect();
    let info = Arc::new(LabelInfo {
        stem,
        folded_stem,
        people,
        keys,
    });
    if let Ok(mut cache) = LABELS_CACHE.lock() {
        cache.put(key, Arc::clone(&info));
    }
    info
}

pub fn language_filter(raw: &str) -> (String, &'static str) {
    let nfkc: String = raw.nfkc().collect();
    let text = casefold(&simplified(&nfkc)).trim().to_owned();
    if let Some(&lang) = LANG_MAP.get(text.as_str()) {
        return (String::new(), lang);
    }
    if let Some(caps) = LANG_BEFORE.captures(&text)
        && let Some(&lang) = LANG_MAP.get(&caps[1])
    {
        return (caps[2].to_owned(), lang);
    }
    if let Some(caps) = LANG_AFTER.captures(&text)
        && let Some(&lang) = LANG_MAP.get(&caps[2])
    {
        return (caps[1].to_owned(), lang);
    }
    (text, "")
}

pub fn artist_alias(text: &str) -> String {
    for &(short, full) in ALTERNATE_NAMES {
        let full_lower = casefold(full);
        if text.contains(&full_lower) {
            continue;
        }
        if text.contains(short)
            && (!short.is_ascii() || text.split_whitespace().any(|w| w == short))
        {
            return text.replacen(short, full, 1);
        }
    }
    for &(local, english) in ALIASES {
        let eng_lower = casefold(english);
        if text.contains(local) && text.contains(&eng_lower) {
            return text.replacen(&eng_lower, "", 1);
        }
    }
    text.to_owned()
}
