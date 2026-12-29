"""Acceptance tests for playback, measured against authored clocks and real sound."""
import math
import struct
import tempfile
import unittest
import wave
from pathlib import Path

from lyrics import timeline


def event(start, end, text, style="Current"):
    return f"Dialogue: 0,0:00:{start:05.2f},0:00:{end:05.2f},{style},,0,0,0,,{text}\n"


class PlaybackTiming(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.ass = self.folder / "lyrics.ass"
        self.lrc = self.ass.with_suffix(".lrc")
        self.audio = self.folder / "vocals.wav"

    def vocal(self, start):
        # Known transition to sustained sound without using a production detector.
        with wave.open(str(self.audio), "wb") as wav:
            wav.setparams((1, 2, 8000, 0, "NONE", ""))
            wav.writeframes(b'\x00\x00' * int(8000 * start))
            wav.writeframes(b''.join(struct.pack("<h", int(9000 * math.sin(i / 4)))
                                       for i in range(16000)))

    def test_skip_preview_preserve_absolute_word_times_spaces_and_punctuation(self):
        self.ass.write_text(event(0, 5, "预告", "Next") +
                            event(5, 9, r"{\kf30}来{\kf120}吧, {\kf50}hey") +
                            event(9, 11, "见 面"))
        rows = timeline(self.ass, self.audio, 12)["lines"]
        self.assertEqual([r['text'] for r in rows], ["来吧, hey", "见 面"])
        self.assertEqual(rows[0]['words'], [
            dict(text="来", start=5.0, end=5.3),
            dict(text="吧, ", start=5.3, end=6.5),
            dict(text="hey", start=6.5, end=7.0)])
        self.assertEqual("".join(w['text'] for w in rows[1]['words']), "见 面")

    def test_no_stale_data_after_same_path_replaced_or_removed(self):
        self.assertEqual(timeline(self.ass, self.audio, 10)['status'], "missing")
        self.ass.write_text(event(1, 4, '旧'))
        self.assertEqual(timeline(self.ass, self.audio, 10)['lines'][0]['text'], '旧')
        self.ass.write_text(event(1, 4, '新版本'))
        self.assertEqual(timeline(self.ass, self.audio, 10)['lines'][0]['text'], '新版本')
        self.ass.unlink()
        self.assertFalse(timeline(self.ass, self.audio, 10)['lines'])

    def test_same_version_raw_lyrics_rescue_clipped_warp_both_directions(self):
        self.vocal(2)
        self.ass.write_text("; vocal-aligned: fit=warp shift=+21.00 anchors=5/7 drift=0.18\n"
                            + event(23, 27, r"{\k80}风{\k100}起")
                            + event(28, 34, "纸鸢"))
        self.lrc.write_text("[00:02.05]风起\n[00:07.15]纸鸢\n")
        result = timeline(self.ass, self.audio, 24)
        self.assertEqual(result['status'], "fallback")
        self.assertEqual([r['start'] for r in result['lines']], [2.05, 7.15])
        self.assertEqual(result['lines'][0]['words'][0]['start'], 2.05)
        # The same title can have another language's lyrics, even at the same length.
        self.lrc.write_text("[00:02.05]风起\n[00:07.15]另一个版本\n")
        reverse = timeline(self.ass, self.audio, 24)
        self.assertEqual([r['start'] for r in reverse['lines']], [2, 7])
        self.assertEqual(reverse['lines'][-1]['text'], "纸鸢")
        untouched = self.folder / "other.ass"
        untouched.write_text(event(1, 2, '其他歌'))
        self.assertEqual(timeline(untouched, self.audio, 24)['lines'][0]['start'], 1)

    def test_do_not_undo_large_shift_when_video_intro_is_real(self):
        self.vocal(24)
        self.ass.write_text("; vocal-aligned: fit=warp shift=+22.00 anchors=9/11 drift=0.08\n"
                            + event(24, 27, "河边") + event(28, 32, "再见"))
        self.lrc.write_text("[00:02.00]河边\n[00:06.00]再见\n")
        data = timeline(self.ass, self.audio, 33)
        self.assertEqual(data['status'], 'ready')
        self.assertEqual([r['start'] for r in data['lines']], [24, 28])

    def test_underdetermined_timestamp_kept_for_review_not_moved(self):
        self.vocal(2)
        self.ass.write_text("; vocal-aligned: fit=shift shift=+6.90 anchors=2/23 drift=1.20\n"
                            + event(9, 12, '窗外') + event(13, 16, '星光'))
        data = timeline(self.ass, self.audio, 28)
        self.assertEqual(data['status'], 'review')
        self.assertEqual(data['lines'][0]['start'], 9)

    def test_no_ghost_or_overlapping_line_after_track_end(self):
        self.ass.write_text(event(2, 8, r"{\k350}山{\k350}水") + event(5, 9, "山水") +
                            event(11, 14, "尾声") + "Dialogue: 0,bad,bad,Current,,0,0,0,,oops\n")
        data = timeline(self.ass, self.audio, 6.7)
        self.assertEqual(data["status"], "review")
        self.assertEqual([(r['start'], r['end']) for r in data['lines']], [(2, 5), (5, 6.7)])
        self.assertEqual([w['text'] for w in data['lines'][0]['words']], ["山", "水"])
        for row in data['lines']:
            for word in row['words']:
                self.assertTrue(row['start'] <= word['start'] < word['end'] <= row['end'])

    def test_lrc_only_supports_repeated_lines_unknown_duration_no_ass_or_audio(self):
        self.lrc.write_text("[ar:匿名]\n[00:01.03][00:08.04]晴 天\n[00:05]hello, world\n")
        data = timeline(self.ass, None, 0)
        self.assertEqual([line['start'] for line in data['lines']], [1.03, 5, 8.04])
        self.assertEqual([line['text'] for line in data['lines']], ['晴 天', 'hello, world', '晴 天'])

    def test_unreadable_audio_and_bad_fields_do_not_stop_playback(self):
        self.audio.write_bytes(b"no audio")
        self.ass.write_bytes(b"\xff\xfe\x87")
        self.assertEqual(timeline(self.ass, self.audio, -1)['status'], "missing")
        self.ass.write_text("Dialogue: 0,0:00:NaN,0:00:13,Current,,0,0,0,,nan\n" +
                            event(2, 8, "晚安", "Default"))
        self.assertEqual(timeline(self.ass, self.audio, 12)['lines'][0]['text'], "晚安")

    def test_soft_credit_before_first_line_removed_only_when_unambiguous(self):
        self.ass.write_text(event(2, 24, "歌名 - 歌者") + event(24, 26, "真歌词") +
                            event(27, 30, "左岸 - 右岸"))
        data = timeline(self.ass, None, 40)
        self.assertEqual([r['text'] for r in data['lines']], ["真歌词", "左岸 - 右岸"])
        self.assertEqual(data['lines'][0]['start'], 24)
        self.ass.write_text(event(2, 5, "左岸 - 右岸") + event(5, 7, "下一行"))
        self.assertEqual(len(timeline(self.ass, None, 8)['lines']), 2)

    def test_gap_sweep_follows_vocals_only_for_machine_timed_cjk_clauses(self):
        header = "; vocal-aligned: fit=warp shift=+0.10 anchors=18/21 drift=0.10\n"
        first = event(1, 7, r"{\kf100}落{\kf100}日{\kf100}后 {\kf100}看{\kf100}星{\kf100}辰")
        next_line = event(7, 10, r"{\kf150}你{\kf150}好")
        self.ass.write_text(header + first + next_line)
        tone = b''.join(struct.pack("<h", int(9000 * math.sin(i / 4))) for i in range(8000))
        def write_vocals(gap):
            with wave.open(str(self.audio), "wb") as wav:
                wav.setparams((1, 2, 8000, 0, "NONE", ""))
                wav.writeframes(bytes(16000) + tone * 2 + gap + tone * 6)
        write_vocals(bytes(24000))
        corrected = timeline(self.ass, self.audio, 11)["lines"]
        words = corrected[0]['words']
        self.assertEqual((words[0]['start'], words[-1]['end']), (1, 7))
        self.assertAlmostEqual(words[2]['end'], 3, delta=.1)
        self.assertAlmostEqual(words[3]['start'], 4.5, delta=.1)
        self.assertEqual(corrected[1]['words'][0]['end'], 8.5)
        self.ass.write_text(first + next_line)
        self.assertEqual(timeline(self.ass, self.audio, 11)['lines'][0]['words'][3]['start'], 4)
        self.ass.write_text(header + first + next_line)
        write_vocals(tone)
        self.assertEqual(timeline(self.ass, self.audio, 11)['lines'][0]['words'][3]['start'], 4)

    def test_long_missing_final_section_after_major_adjustment_deserves_review(self):
        self.vocal(2)
        self.ass.write_text("; vocal-aligned: fit=warp shift=-32.00 anchors=15/40 drift=0.6\n"
                            + event(2, 6, '第一行') + event(32, 39, '最后一行'))
        self.assertEqual(timeline(self.ass, self.audio, 110)['status'], "review")
        self.assertEqual(timeline(self.ass, self.audio, 48)['status'], "ready")

    def test_spoken_intro_recovery_requires_original_words_and_second_anchor(self):
        # Narration at 2s, real singing at 38s, another pause ending at 50s.
        self.ass.write_text("; vocal-aligned: fit=warp shift=-21.00 anchors=3/7 drift=0.1\n"
                            + event(2, 6, '山') + event(6, 10, '水') + event(10, 14, '风')
                            + event(14, 18, '云') + "Dialogue: 0,0:01:38,0:01:40,Current,,0,0,0,,月\n")
        self.lrc.write_text("[00:23]山\n[00:27]水\n[00:31]风\n[00:35]云\n[01:59]月\n")
        tone = b''.join(struct.pack("<h", int(9000 * math.sin(i / 4))) for i in range(8000))
        def write_vocals(gap):
            with wave.open(str(self.audio), "wb") as wav:
                wav.setparams((1, 2, 8000, 0, "NONE", ""))
                wav.writeframes(bytes(32000) + tone * 19 + bytes(17 * 16000) + tone * 10
                                + gap + tone * 96)
        write_vocals(bytes(2 * 16000))
        data = timeline(self.ass, self.audio, 146)
        self.assertEqual(data['status'], "fallback")
        self.assertEqual([r['start'] for r in data['lines']], [38, 42, 46, 50, 134])
        write_vocals(tone * 2)
        self.assertEqual(timeline(self.ass, self.audio, 146)['lines'][0]['start'], 2)
        write_vocals(bytes(2 * 16000))
        self.lrc.write_text("[00:23]山\n[00:27]水\n[00:31]风\n[00:35]云\n[01:59]另\n")
        self.assertEqual(timeline(self.ass, self.audio, 146)['lines'][0]['start'], 2)

    def test_reviewed_sidecar_overrides_wrong_text_only_for_its_own_video(self):
        self.ass.write_text(event(3, 6, "旧版"))
        other = self.folder / "other.ass"
        other.write_text(event(3, 6, "未改"))
        self.assertEqual(timeline(self.ass, None, 11)['lines'][0]['text'], "旧版")
        reviewed = self.ass.with_suffix(".reviewed.lrc")
        reviewed.write_text("[offset:-1250]\n[00:02]新版\n[00:08]结尾\n")
        data = timeline(self.ass, None, 11)
        self.assertEqual(data["status"], "ready")
        self.assertEqual([(r["start"], r["text"]) for r in data["lines"]],
                         [(3.25, "新版"), (9.25, "结尾")])
        self.assertEqual(timeline(other, None, 11)['lines'][0]['text'], "未改")
        reviewed.write_text("[offset:1000]\n[00:02]提前\n")
        self.assertEqual(timeline(self.ass, None, 11)['lines'][0]['start'], 1)
        reviewed.write_text("[00:02]截断\n[00:20]越界\n")
        self.assertEqual(timeline(self.ass, None, 11)['lines'][0]['text'], "旧版")
        reviewed.unlink()
        self.assertEqual(timeline(self.ass, None, 11)['lines'][0]['text'], "旧版")

    def test_long_interlude_releases_finished_sweep_without_losing_next_line(self):
        self.ass.write_text("; vocal-aligned: fit=shift shift=+0.0 anchors=10/12\n"
                            + event(2, 32, r"{\kf120}归{\kf180}来")
                            + event(32, 37, r"{\kf200}山{\kf200}河"))
        rows = timeline(self.ass, None, 40)["lines"]
        self.assertGreaterEqual(rows[0]['end'], 5)
        self.assertLess(rows[0]['end'], 7)
        self.assertEqual((rows[1]['start'], rows[1]['end']), (32, 37))
