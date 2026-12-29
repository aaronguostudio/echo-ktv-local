"""Exercise the dependency boundaries in fresh interpreters, independent of test order."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class Boundaries(unittest.TestCase):
    def imports(self, statements):
        with tempfile.TemporaryDirectory() as directory:
            script = """
import sys, json
sys.path.insert(0, sys.argv[1])
before = set(sys.modules)
exec(sys.argv[2])
print(json.dumps(sorted({s.split('.')[0] for s in set(sys.modules) - before})))
"""
            result = subprocess.run(
                [sys.executable, "-B", "-s", "-c", script, str(ROOT), statements],
                cwd=directory,
                env={k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "LC_ALL")}
                | {"ECHO_CORE": "1", "HOME": directory},
                capture_output=True,
                text=True,
                timeout=30,
            )
            self.assertEqual(result.returncode, 0, result.stderr[-900:])
            return set(json.loads(result.stdout))

    def test_empty_room_serves_state_before_search_and_audio_work(self):
        # Fault: first contact waits for the pinyin dictionary or audio analysis.
        loaded = self.imports("""
from pathlib import Path
from home import build
root = Path.home()
room = build(root / 'state', root / 'music', '127.0.0.1', 18975, worker=False)
response = room.test_client().get('/api/state')
assert response.status_code == 200 and response.get_json()['queue'] == []
""")
        for dependency in ("pypinyin", "numpy"):
            with self.subTest(dependency=dependency):
                self.assertFalse(dependency in loaded, f"Empty room loaded {dependency} before first use")

    def test_matching_and_timing_can_run_without_the_server(self):
        # Fault: a utility imports the HTTP service to read a default or access a live room.
        loaded = self.imports("import recordings, lyrics, lyrics_alignment, catalog, ready_search")
        accidental = loaded & {"home", "room", "flask", "waitress", "library_worker", "media_worker"}
        self.assertFalse(accidental, f"Matching and timing imported server dependencies {accidental}")

    def test_loading_the_local_player_does_not_start_a_full_runtime(self):
        # Fault: adding an eager import makes a fresh preview depend on models or host configuration.
        loaded = self.imports("import home, practice, local_import, open_songs, repairs")
        accidental = loaded & {
            "media_worker",
            "library_worker",
            "auto_prepare",
            "voice_check",
            "curation",
            "torch",
            "pikaraoke",
            "mlx_whisper",
            "yt_dlp",
        }
        self.assertFalse(accidental, f"Local preview imported optional host modules {accidental}")
