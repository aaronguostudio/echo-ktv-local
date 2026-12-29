"""A permissively licensed track still has to be the recorded version."""

import unittest
import tempfile
from pathlib import Path
from unittest.mock import patch
import open_songs
from media import MediaError


class OpenSource(unittest.TestCase):
    def test_no_lyric_or_audio_replacement(self):
        self.assertTrue(open_songs.MANIFEST)
        for ext in (".lrc", "-backing.mp3"):
            with self.subTest(ext=ext), tempfile.TemporaryDirectory() as td:
                root = Path(td)
                vid = next(iter(open_songs.MANIFEST))
                call = []

                def changed(slug, requested):
                    call.append(requested)
                    return b"Wrong version"

                with patch("open_songs._fetch", side_effect=changed):
                    options = open_songs.MANIFEST[vid]
                    if ext.endswith("mp3"):
                        import hashlib

                        options = (*options[:3], hashlib.sha256(b"Wrong version").hexdigest())
                    with patch.dict(open_songs.MANIFEST, {vid: options}):
                        with self.assertRaisesRegex(MediaError, "变化"):
                            open_songs.install(vid, root, lambda _: None)
                self.assertEqual(call[-1], ext)
                self.assertEqual(list(root.iterdir()), [])
