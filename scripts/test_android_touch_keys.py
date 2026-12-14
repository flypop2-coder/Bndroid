"""Keyboard hit tests and tablet traces stay independent of the UI implementation."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from android_notes import ACTIONS, DATABASE
from android_touch_keys import LANGUAGE_MATCH, LANGUAGE_STEPS, MATCH, TOUCH_STEPS, touch_proof, verify_keys


class TouchKeyboardTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "requires Java")
    def test_gesture_capture_and_fixed_tablet_positions(self):
        source = Path(__file__).resolve().parents[1] / "user/android-preview/TouchKeys.java"
        with tempfile.TemporaryDirectory() as tmp:
            test = Path(tmp) / "TouchChecks.java"
            test.write_text("""package org.bndroid.preview;
class TouchChecks {
    static void verify(TouchKeys keys) {
        for (TouchKeys.Key k : keys.cells()) {
            assert k.width > 0 && k.left >= 0 && k.left + k.width <= 720;
            assert k.top >= 0 && k.top + TouchKeys.ROW <= TouchKeys.HEIGHT - 48;
            assert keys.target(k.left + k.width/2, keys.top() + k.top + TouchKeys.ROW/2) == k.value;
        }
    }
    public static void main(String[] args) {
        TouchKeys keys = new TouchKeys();
        assert keys.target(360, 1400) == TouchKeys.NONE;
        keys.open(400, false);
        assert keys.top() == 1152;
        verify(keys);
        assert !keys.down(360, 1151);
        assert keys.target(669, 1538) == TouchKeys.HIDE;
        assert keys.target(360, 1551) == ' ';
        for (int y=1552; y<1600; y++) assert keys.target(360, y) == TouchKeys.PANEL;
        assert keys.down(61, 1430);
        keys.place(1240);
        assert keys.top() == 1152;
        assert keys.track(61, 1430, true) == TouchKeys.SHIFT;
        keys.toggleShift();
        verify(keys);
        assert keys.down(430, 1430);
        assert keys.track(430, 1430, true) == 'B';
        keys.resetShift();
        assert keys.down(430, 1430);
        keys.track(20, 303, false);
        assert keys.track(430, 1430, true) == TouchKeys.NONE;
        assert keys.down(360, 1542);
        keys.close();
        assert keys.captured();
        keys.open(900, false);
        assert keys.track(360, 1542, true) == TouchKeys.NONE;
        assert !keys.captured();
        keys.toggleLayer();
        verify(keys);
        assert keys.target(45, 1214) == '1';
        keys.toggleShift();
        verify(keys);
        keys.toggleLayer();
        verify(keys);
        assert keys.target(145,1538) == TouchKeys.LANGUAGE;
        StringBuilder text = new StringBuilder();
        for (int i = 0; i < args.length; i += 2)
            text.append((char) keys.target(Integer.parseInt(args[i]), Integer.parseInt(args[i+1])));
        assert text.toString().equals("nihao");
        keys.place(1240);
        assert keys.top() == 0;
        assert keys.down(45, 62) && keys.track(45, 62, true) == 'q';
        assert keys.target(0, 448) == TouchKeys.NONE;
        keys.open(400, true);
        assert keys.symbols() && keys.target(115,1214) == '2';
    }
}
""", encoding="utf-8")
            subprocess.run(["javac", "--release", "8", "-encoding", "UTF-8", "-d", tmp, source, test], check=True)
            points = [str(n) for x, y, _ in TOUCH_STEPS[10:15] for n in (x, y)]
            subprocess.run(["java", "-ea", "-cp", tmp, "org.bndroid.preview.TouchChecks", *points], check=True)

    def test_multilingual_touch_needs_app_text_and_real_keyboard_insets(self):
        prefix = "ANDROID_LOG pid=48 buffer=0 priority=4 tag="
        note = prefix + "bndroid-notes message="
        preview = prefix + "bndroid-preview message=PREVIEW_"
        events = {
            1: [preview + "TOUCH_KEYS visible=1", note + "NOTE_IME bottom=524"],
            10: [preview + "PINYIN_MODE enabled=1", preview + "INPUT_MODE PINYIN"],
            11: [note + "NOTE_IME bottom=630"],
            16: [note + MATCH, preview + "PINYIN_COMMIT", note + "NOTE_IME bottom=524"],
            17: [preview + "PINYIN_MODE enabled=0", preview + "INPUT_MODE KANA"],
            18: [note + "NOTE_IME bottom=630"],
            25: [preview + "KANA_COMMIT", note + "NOTE_IME bottom=524"],
            26: [preview + "INPUT_MODE HANGUL"],
            32: [note + LANGUAGE_MATCH],
            33: [preview + "TOUCH_KEYS visible=0", note + "NOTE_IME bottom=0"],
        }
        lines = [note + DATABASE, "APK_FRAME seq=200 touches=6"]
        for i, (x, y, _) in enumerate(LANGUAGE_STEPS, 1):
            lines.extend(f"APK_POINTER action={phase} x={x} y={y}" for phase in (0, 1))
            lines.extend(events.get(i, []))
            lines.append(f"APK_FRAME seq={200+i} touches={len(ACTIONS)+i}")
        lines.append("APK_SCREEN_CLOSED pid=5 app_pid=4 frames=233 touches=39")
        text = "\n".join(lines) + "\n"
        self.assertTrue(touch_proof(text, "48", 233, multilingual=True))
        for marker in (LANGUAGE_MATCH, "KANA_COMMIT", "INPUT_MODE HANGUL", "NOTE_IME bottom=630", "NOTE_IME bottom=0"):
            self.assertFalse(touch_proof(text.replace(marker, "missing"), "48", 233, multilingual=True))

    def test_touch_gestures_need_ordered_frames_and_same_app_text(self):
        prefix = "ANDROID_LOG pid=48 buffer=0 priority=4 tag="
        note = prefix + "bndroid-notes message="
        preview = prefix + "bndroid-preview message=PREVIEW_"
        events = {1: [preview + "TOUCH_KEYS visible=1"], 10: [preview + "PINYIN_MODE enabled=1"],
                  16: [note + MATCH, preview + "PINYIN_COMMIT"], 17: [preview + "TOUCH_KEYS visible=0"]}
        records = [note + DATABASE, "APK_FRAME seq=200 touches=6"]
        for n, (x, y, _) in enumerate(TOUCH_STEPS, 1):
            records.extend([f"APK_POINTER action={a} x={x} y={y}" for a in (0, 1)])
            records.extend(events.get(n, []))
            records.append(f"APK_FRAME seq={200+n} touches={len(ACTIONS)+n}")
        records.append("APK_SCREEN_CLOSED pid=5 app_pid=4 frames=217 touches=23")
        text = "\n".join(records) + "\n"
        self.assertTrue(touch_proof(text, "48", 217))
        for i in range(len(records)):
            without = "\n".join(records[:i] + records[i + 1:]) + "\n"
            self.assertFalse(touch_proof(without, "48", 217), records[i])
        for before, after in (("x=360", "x=359"), ("seq=204", "seq=203"), ("48", "49"),
                              (note + MATCH, "APK_KEY_FRAME seq=216 events=38\n" + note + MATCH)):
            self.assertFalse(touch_proof(text.replace(before, after), "48", 217))
        with self.assertRaises(ValueError):
            verify_keys({})
