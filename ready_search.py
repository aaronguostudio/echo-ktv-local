"""Search and identify playable versions independently of an optional external catalog."""

import re
import unicodedata
from collections import defaultdict
from functools import lru_cache

from catalog import _CHINESE, ALIASES, _artist_alias, _language_filter, normalize

_EDITION = re.compile(
    r"[（(](?:[^()（）]*(?:版|伴奏|现场画面|导唱|男调|女调|和声|视频|MV|KTV|live|remix))[）)]$",
    re.IGNORECASE,
)
# A regular catalog entry can reuse local presentation and accompaniment
# variants. A named remix, dance cut, transliteration, etc. needs its own match.
_PRESENTATION = re.compile(
    r"mv|ktv|原|原唱|字幕|视频|拼音|和声|伴奏|(?:轻声|合唱)?导唱|(?:动态)?歌词|现场画面|星空|[男女]调"
)
_PARTS = re.compile(r"\s*(?:[·、/&＆＋+]|\bfeat\.?)\s*", re.IGNORECASE)
_HAN = re.compile(r"[\u3400-\u9fff]")


@lru_cache(32768)
def folded(value):
    return "".join(
        c for c in unicodedata.normalize("NFKD", normalize(value)) if not unicodedata.combining(c)
    )


@lru_cache(8192)
def forms(value):
    base = folded(value)
    out = {base}
    if _HAN.search(base):
        from pypinyin import Style, lazy_pinyin

        out.add("".join(lazy_pinyin(base, style=Style.FIRST_LETTER)))
        out.add("".join(lazy_pinyin(base)))
    if base in ALIASES:
        out.add(folded(ALIASES[base]))
    return out - {""}


@lru_cache(16384)
def labels(artist, title):
    stem = _EDITION.sub("", title).strip()
    people = tuple(x for x in _PARTS.split(artist) if x)
    names = {artist, *people}
    artists = {k for t in names for k in forms(t)}
    titles = forms(title) | forms(stem)
    joined = {s for a in artists for t in titles for s in (a + t, t + a)}
    return (stem, frozenset(map(folded, people)), titles | artists | joined)


def _edition(track):
    explicit = track.get("edition")
    if explicit:
        return folded(explicit).removesuffix("版")
    suffix = _EDITION.search(track["title"])
    return folded(suffix[0]).removesuffix("版") if suffix else ""


def _compatible_edition(requested, local):
    stored = _edition(local)
    if requested:
        return requested == stored
    return not stored or bool(_PRESENTATION.fullmatch(stored))


def _compatible_language(requested, spoken):
    return not requested or requested == spoken or (requested == "中文" and spoken in _CHINESE)


class ReadyIndex:
    def __init__(self, catalog):
        self.catalog = catalog
        self.dialect = lru_cache(maxsize=8192)(self._dialect)

    def _dialect(self, artist, stem):
        if not self.catalog.path.is_file():
            return ""
        # Use an unambiguous catalog label only. No inference about a singer from OCR.
        first = _PARTS.split(artist)[0]
        choices = {
            x["lang"]
            for x in self.catalog.search(first + " " + stem, 75)
            if x.get("lang")
            and folded(x["title"]) == folded(stem)
            and folded(first) in labels(x["artist"], x["title"])[1]
        }
        return next(iter(choices)) if len(choices) == 1 else ""

    def allows(self, requested, t, stem):
        if not requested:
            return True
        spoken = t.get("lang") or ""
        if not spoken:
            if not _HAN.search(t["title"] + t["artist"]):
                spoken = "英语" if re.search(r"[a-zA-Z]", t["title"]) else ""
            elif requested == "中文":
                spoken = "中文"
            else:
                spoken = self.dialect(t["artist"], stem)
        return _compatible_language(requested, spoken)

    def match(self, query, songs, rows):
        text, language = _language_filter(query)
        terms = {folded(text), folded(_artist_alias(text))} - {""}
        results = []
        identities = defaultdict(list)
        for song in songs:
            stem, people, keys = labels(song["artist"], song["title"])
            identities[folded(stem)].append((people, song))
            if not self.allows(language, song, stem):
                continue
            if not terms:
                if language:
                    results.append((1, song["id"]))
            elif not keys.isdisjoint(terms):
                results.append((0, song["id"]))
            elif any(q in value for q in terms for value in keys):
                results.append((2, song["id"]))
        info = []
        for row in rows:
            stem, people, _ = labels(row["artist"], row["title"])
            edition = _edition(row)
            ready = []
            for stored, t in identities[folded(stem)]:
                if not people or not people.issubset(stored):
                    continue
                if not _compatible_edition(edition, t):
                    continue
                # Broad text search is deliberately permissive. A picker is
                # for one specific recording, even if its sibling was filtered
                # out of this page. Never guess a dialect from title script.
                spoken = t.get("lang") or self.dialect(t["artist"], stem)
                if not _compatible_language(row.get("lang"), spoken):
                    continue
                if not _compatible_language(language, spoken):
                    continue
                ready.append(t["id"])
            # An explicit negative decision must survive the UI fallback.
            info.append(dict(row, ready=ready))
        return [vid for _, vid in sorted(results, key=lambda r: r[0])], info
