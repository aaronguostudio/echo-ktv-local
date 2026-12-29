"""Read-only local catalog and recording selection."""

from __future__ import annotations

import functools
import re
import sqlite3
import unicodedata
from contextlib import closing
from pathlib import Path

from opencc import OpenCC

from recordings import BVID, SHORT_ID

# Standalone installs have no full catalog or additional provider requests.
if Path(__file__).with_name("catalog_additions.py").is_file():
    import catalog_additions
else:
    catalog_additions = None

_T2S = OpenCC("t2s")
_S2T = OpenCC("s2t")
_VARIANTS = str.maketrans({"祇": "只", "祗": "只", "妳": "你"})
_NORMAL = re.compile(r"[\W_]+")
ALIASES = {
    "周杰伦": "Jay Chou",
    "陈奕迅": "Eason Chan",
    "张学友": "Jacky Cheung",
    "林俊杰": "JJ Lin",
    "王菲": "Faye Wong",
    "刘德华": "Andy Lau",
    "陈百强": "Danny Chan",
    "邓丽君": "Teresa Teng",
    "黄莺莺": "Tracy Huang",
    "姜育恒": "Jiang Yu Heng",
    "张惠妹": "A-Mei",
    "蔡依林": "Jolin Tsai",
    "张国荣": "Leslie Cheung",
    "孙燕姿": "Stefanie Sun",
    "王力宏": "Wang Leehom",
    "张信哲": "Jeff Chang",
    "林忆莲": "Sandy Lam",
    "李宗盛": "Jonathan Lee",
    "周华健": "Wakin Chau",
    "伍佰": "Wu Bai",
    "苏打绿": "Sodagreen",
    "莫文蔚": "Karen Mok",
    "邓紫棋": "G.E.M.",
    "张韶涵": "Angela Chang",
    "五月天": "Mayday",
    "梁静茹": "Fish Leong",
    "陶喆": "David Tao",
    "许美静": "Mavis Hee",
    "张宇": "Phil Chang",
    "潘越云": "Michelle Pan",
    "优客李林": "Ukulele",
    "黄舒骏": "Huang Shu Jun",
    "黄家驹": "Wong Ka Kui",
    "蔡琴": "Tsai Chin",
    "李克勤": "Hacken Lee",
    "谭咏麟": "Alan Tam",
    "黎明": "Leon Lai",
    "郭富城": "Aaron Kwok",
    "许茹芸": "Valen Hsu",
    "刘若英": "Rene Liu",
    "范玮琪": "Christine Fan",
    "任贤齐": "Richie Jen",
    "林志炫": "Terry Lin",
    "周传雄": "Steve Chou",
    "罗大佑": "Lo Ta-yu",
}


@functools.lru_cache(maxsize=8192)
def normalize(value: str) -> str:
    text = unicodedata.normalize("NFKC", value).casefold()
    return _NORMAL.sub("", _T2S.convert(text).translate(_VARIANTS))


# Query-time aliases work on the existing read-only index as well as fresh builds.
_ALTERNATE_NAMES = {
    "阿黛尔": "Adele",
    "阿黛儿": "Adele",
    "泰勒斯威夫特": "Taylor Swift",
    "霉霉": "Taylor Swift",
    "艾德希兰": "Ed Sheeran",
    "黄老板": "Ed Sheeran",
    "披头士": "The Beatles",
    "皇后乐队": "Queen",
    "酷玩乐队": "Coldplay",
    "老鹰乐队": "Eagles",
    "迈克尔杰克逊": "Michael Jackson",
    "贾斯汀比伯": "Justin Bieber",
    "碧昂丝": "Beyonce",
    "后街男孩": "Backstreet Boys",
    "beatles": "The Beatles",
    "swift": "Taylor Swift",
    "taylor": "Taylor Swift",
    "sheeran": "Ed Sheeran",
    "beyoncé": "Beyonce",
    "céline dion": "Celine Dion",
}
_LANGUAGES = {
    "english": "英语",
    "english songs": "英语",
    "英文": "英语",
    "英语": "英语",
    "英语歌": "英语",
    "英文歌": "英语",
    "中文": "中文",
    "中文歌": "中文",
    "华语": "中文",
    "chinese": "中文",
    "国语": "国语",
    "普通话": "国语",
    "mandarin": "国语",
    "粤语": "粤语",
    "广东话": "粤语",
    "cantonese": "粤语",
    "korean": "韩语",
    "韩文": "韩语",
    "韩语": "韩语",
}
_CHINESE = ("国语", "粤语", "闽南语", "闽南", "台语")
_LANGUAGE = "|".join(sorted(_LANGUAGES, key=len, reverse=True))


def _language_filter(text):
    text = _T2S.convert(unicodedata.normalize("NFKC", text)).casefold().strip()
    if text in _LANGUAGES:
        return "", _LANGUAGES[text]
    before = re.fullmatch(rf"({_LANGUAGE})(?:\s+|:\s*)(.+)", text)
    if before:
        return before[2], _LANGUAGES[before[1]]
    after = re.fullmatch(rf"(.+?)(?:\s+|\()({_LANGUAGE})(?:版)?\)?", text)
    if after:
        return after[1], _LANGUAGES[after[2]]
    return text, ""


def _artist_alias(text):
    for short, full in _ALTERNATE_NAMES.items():
        if full.casefold() in text:
            continue
        if short in text and (not short.isascii() or short in text.split()):
            return text.replace(short, full, 1)
    # Users often paste both Hanzi and the English artist name from an MV.
    for local, english in ALIASES.items():
        if local in text and english.casefold() in text:
            return text.replace(english.casefold(), "", 1)
    return text


def _browse(db, language, limit):
    """A language-only request shows varied singers rather than title substrings."""
    languages = _CHINESE if language == "中文" else (language,)
    slots = ",".join("?" for _ in languages)
    rows = db.execute(
        f"""
        SELECT title,artist,lang FROM tracks
        WHERE lang IN ({slots}) AND artist!='' ORDER BY popularity DESC LIMIT 600
    """,
        languages,
    )
    result, singers = [], set()
    for title, artist, lang in rows:
        lang = recording_language(artist, title, lang)
        if lang not in languages:
            continue
        if artist in singers or re.search(r"混音|翻唱|伴奏|cover[：:]|remix", title, re.IGNORECASE):
            continue
        if lang == "英语" and not re.search("[a-zA-Z]", title):
            continue
        singers.add(artist)
        result.append({"title": title, "artist": artist, "lang": lang})
        if len(result) >= limit:
            break
    return result


# Corrections apply only to an exact imported record. Alternate versions keep their own language.
_LANGUAGE_FIXES = {("KATSEYE", "Touch", "韩语"): "英语"}


def recording_language(artist, title, lang):
    return _LANGUAGE_FIXES.get((artist, title, lang), lang)


class Catalog:
    """Open a snapshot per request so rebuilding never blocks playback or search."""

    def __init__(self, index_path: Path):
        self.path = Path(index_path).expanduser().resolve()

    def _read(self):
        db = sqlite3.connect(self.path.as_uri() + "?mode=ro&immutable=1", uri=True)
        db.execute("PRAGMA mmap_size=268435456")
        return db

    def stats(self) -> dict:
        if not self.path.is_file():
            return {"songs": 0, "artists": 0}
        with closing(self._read()) as db:
            return dict(db.execute("SELECT name, value FROM metadata"))

    def contains(self, artist, title, lang):
        """Only start an automatic search for an exact row in this home's catalog."""
        if not artist or not title or not self.path.is_file():
            return False
        if catalog_additions and (artist, title, lang) in catalog_additions.EXACT:
            return True
        with closing(self._read()) as db:
            languages = db.execute(
                """SELECT t.lang FROM terms k JOIN tracks t ON t.id=k.song
                   WHERE k.key=? AND k.role=0 AND t.artist=? AND t.title=?""",
                (normalize(title), artist, title),
            )
            return any(recording_language(artist, title, raw) == lang for (raw,) in languages)

    def search(self, q: str, limit: int = 40) -> list[dict]:
        text, language = _language_filter(q.strip()[:150])
        limit = min(100, max(0, int(limit)))
        if not limit or not self.path.is_file():
            return []
        with closing(self._read()) as db:
            if language and not text:
                return _browse(db, language, limit)
            key = normalize(text)
            if not key:
                return []
            alias = normalize(_artist_alias(text))
            rows = _find(db, alias, limit, language) if alias and alias != key else []
            if not rows:
                rows = _find(db, key, limit, language)
            if catalog_additions:
                return catalog_additions.merge(text, language, rows, limit)
            return rows


def _find(db, key, limit, language=""):
    # Keep names, pinyin and substring tokens separate. A singer/title pair
    # must refer to the SAME source row, even in a duet or reverse input order.
    scores = {}

    def add(song, priority, popularity):
        score = (priority, -popularity, song)
        if song not in scores or score < scores[song]:
            scores[song] = score

    # Pair queries can omit spaces in Chinese or use "ZJL QHC".
    parts = {}
    for i in range(1, len(key)):
        first, last = key[:i], key[i:]
        parts.setdefault(first, set()).add(last)
        parts.setdefault(last, set()).add(first)
    if parts:
        slots = ",".join("?" for _ in parts)
        for artist_key, song, pop, title, initials, full in db.execute(
            f"""
            SELECT k.key,k.song,k.popularity,t.name,t.cap,t.full
            FROM terms k JOIN tracks t ON t.id=k.song
            WHERE k.key IN ({slots}) AND k.role IN (1,3)
        """,
            tuple(parts),
        ):
            for wanted in parts[artist_key]:
                if wanted in (title, initials, full):
                    add(song, 3 if len(wanted) == 1 or len(artist_key) == 1 else 0, pop)
                elif title.startswith(wanted) or initials.startswith(wanted) or full.startswith(wanted):
                    add(song, 4, pop)
                elif wanted in title:
                    add(song, 6, pop)

    budget = max(60, limit * 4)
    # Exact names beat initials. Initials can still find popular performers.
    for song, role, pop in db.execute(
        """
        SELECT song,role,popularity FROM terms WHERE key=? AND role<4
        ORDER BY popularity DESC LIMIT ?
    """,
        (key, budget),
    ):
        add(song, (1, 1, 2, 2)[role], pop)
    if len(scores) < budget:
        for song, role, pop in db.execute(
            """
            SELECT song,role,popularity FROM terms
            WHERE key>? AND key<? AND role<4
            ORDER BY popularity DESC LIMIT ?
        """,
            (key, key + "\U0010ffff", budget),
        ):
            add(song, 5 if role < 2 else 7, pop)
    if len(key) >= 2 and len(scores) < budget:
        for song, pop in db.execute(
            """
            SELECT k.song,k.popularity FROM terms k JOIN tracks t ON t.id=k.song
            WHERE k.key=? AND k.role=4 AND instr(t.name,?)>0
            ORDER BY k.popularity DESC LIMIT ?
        """,
            (key[:2], key, budget),
        ):
            add(song, 8, pop)
    seen = set()
    found = []
    for _, _, song in sorted(scores.values()):
        title, artist, lang, name = db.execute(
            "SELECT title,artist,lang,name FROM tracks WHERE id=?", (song,)
        ).fetchone()
        lang = recording_language(artist, title, lang)
        if language and lang not in (_CHINESE if language == "中文" else (language,)):
            continue
        identity = name, normalize(artist), lang
        if identity not in seen:
            seen.add(identity)
            found.append({"title": title, "artist": artist, "lang": lang})
            if len(found) >= limit:
                break
    return found


class SearchPaused(RuntimeError):
    """An index requested verification or a pause. Do not retain its response."""

    def __init__(self, code="held", diagnostic=None):
        super().__init__(code)
        self.code = code
        self.diagnostic = diagnostic or code


