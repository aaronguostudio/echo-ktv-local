"""Optional CC BY 4.0 karaoke from https://rocketkaraoke.com/songs/.

Recordings and synchronized lyrics stay outside the repository. Match both
assets to reviewed content, so a stale or replaced link cannot publish a
different edition. No arbitrary URL, redirects, account or search API.
"""

from pathlib import Path
from tempfile import TemporaryDirectory
import base64
import hashlib
import subprocess

# slug, display title, backing digest, timed lyric digest
TRACKS = (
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
)


def _local_id(digest):
    raw = hashlib.sha256(b"accompaniment" + bytes.fromhex(digest)).digest()
    return "L" + base64.urlsafe_b64encode(raw).decode("ascii")[:10]


MANIFEST = {_local_id(mp3): (slug, title, mp3, lrc) for slug, title, mp3, lrc in TRACKS}


def track(vid):
    if vid not in MANIFEST:
        return None
    return dict(
        id=vid,
        title=MANIFEST[vid][1],
        artist="RocketKaraoke",
        kind="伴奏",
        lang="英语",
        source="open",
        license="CC BY 4.0",
    )


def _fetch(slug, ext):
    """A single ordinary download of a reviewed HTTPS asset. No redirects or user config."""
    from media import MediaError

    url = f"https://updates.rocketkaraoke.com/songs/{slug}/{slug}{ext}"
    limit = 6_000_000 if ext.endswith(".mp3") else 64000
    try:
        proc = subprocess.run(
            [
                "curl",
                "-q",
                "--proto",
                "=https",
                "--silent",
                "--fail",
                "--max-time",
                "22",
                "--max-filesize",
                str(limit),
                "--",
                url,
            ],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=25,
            check=False,
        )
    except FileNotFoundError as exc:
        raise MediaError("dependency", "主机缺少 curl，请检查安装") from exc
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise MediaError("network", "暂时无法连接授权曲库，请稍后重试") from exc
    if proc.returncode in (6, 7, 28, 52, 56):
        raise MediaError("network", "暂时无法连接授权曲库，请稍后重试")
    if proc.returncode or not 0 < len(proc.stdout) <= limit:
        raise MediaError("unavailable", "授权曲目暂时无法访问，请先点本地歌曲")
    return proc.stdout


def install(vid, root, stage):
    from media import MediaError, _space
    from local_import import import_file

    if vid not in MANIFEST:
        raise MediaError("unavailable", "未收录此版本")
    slug, title, mp3, lrc = MANIFEST[vid]
    _space(root)
    with TemporaryDirectory(prefix=".open-", dir=root) as t:
        target = Path(t) / f"RocketKaraoke - {title} [伴奏].mp3"
        for ext, check, output, label in [
            (".lrc", lrc, target.with_suffix(".lrc"), "获取同步歌词"),
            ("-backing.mp3", mp3, target, "获取授权伴奏"),
        ]:
            stage(label)
            body = _fetch(slug, ext)
            if hashlib.sha256(body).hexdigest() != check:
                raise MediaError("unavailable", "歌源文件有变化，已暂停导入以免版本不匹配")
            output.write_bytes(body)
        stage("正在生成电视播放文件")
        result = import_file(target, root)
        if result["id"] != vid:
            raise MediaError("processing", "文件版本不匹配，请检查曲库")
        return result
