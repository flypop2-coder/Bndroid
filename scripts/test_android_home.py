"""Home must preserve the stopped Activity and only resume from a verified user action."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from android_demo import launch
from android_home import names, proof


class Home(unittest.TestCase):
    def test_live_app_transition_receipts(self):
        prefix = "ANDROID_LOG pid=70 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
        log = []
        for i, (start, end, events, screen) in enumerate((
                ((360, 1584), (360, 720), (
                    "APK_MOVE_TO_BACK depth=0 non_root=1", "APK_OVERVIEW_PARK depth=0",
                    "HOME_PARK", "PARENT_PAUSED", "APK_OVERVIEW_PAUSED depth=0",
                    "PARENT_STOPPED", "APK_OVERVIEW_STOPPED depth=0"), "HOME"),
                ((360, 14), (360, 816), ("SHADE opened",), "CONTROL"),
                ((8, 720), (380, 720), ("SHADE closed",), "HOME"),
                ((440, 1418), (440, 1418), (), "OVERVIEW"),
                ((360, 1430), (360, 1430), (), "HOME"),
                ((122, 1418), (122, 1418), (
                    "APK_OVERVIEW_RESTORE depth=0", "OVERVIEW_RETURN",
                    "APK_OVERVIEW_RESUMED depth=0", "PARENT_RESTORED"), "PARENT")), 1):
            log.extend(f"APK_POINTER action={n} x={x} y={y}" for n, (x, y) in enumerate((start, end)))
            log.extend(event if event.startswith("APK_") else prefix + event for event in events)
            log.extend((f"APK_FRAME seq={i+4} touches={i}", prefix + f"{screen}_FRAME seq={i+4}"))
        text = "\n".join(log) + "\n"
        closed = dict(touches="6", frames="10")
        self.assertTrue(proof(text, "70", closed, "apk"))
        self.assertFalse(proof(text, "70", closed, "draft"))
        self.assertFalse(proof(text, "71", closed, "apk"))
        self.assertFalse(proof(text, "70", dict(closed, frames="9"), "apk"))
        for part in ("HOME_PARK", "non_root=1", "PARENT_STOPPED", "APK_OVERVIEW_RESUMED",
                     "SHADE closed", "APK_POINTER action=0 x=122", "APK_FRAME seq=6",
                     "OVERVIEW_FRAME seq=8", "PARENT_FRAME seq=10"):
            with self.subTest(part=part):
                self.assertFalse(proof(text.replace(part, "bad"), "70", closed, "apk"))
        self.assertNotIn("calculator", names("apk"))
        self.assertIn("pasted", names("draft"))

    def test_mixed_capture_rejected_before_launch(self):
        for kw in (dict(capture=False), dict(flow="flow.json"), dict(tcp=[]), dict(profile="work"),
                   dict(temporary_contacts=True), dict(share_out="/tmp")):
            with self.assertRaisesRegex(ValueError, "--check-home"):
                launch("apk", "not-needed.apk", check_home=True, **dict({"capture": True}, **kw))
        with self.assertRaisesRegex(ValueError, "--check-home"):
            launch("notes", check_home=True, capture=True)

    @unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "No host JDK")
    def test_calculator_decimal_and_error_handling(self):
        source = Path(__file__).resolve().parents[1] / "user/app-manager/preview/PocketMath.java"
        with tempfile.TemporaryDirectory() as d:
            probe = Path(d) / "Probe.java"
            probe.write_text("""package org.bndroid.preview;
class Probe {
    static void check(String keys, String expected) {
        PocketMath math = new PocketMath();
        for (String key : keys.split(" ")) math.press(key);
        String value = math.failed() ? "error" : math.display();
        if (!value.equals(expected)) throw new AssertionError(keys + " produced " + value);
    }
    public static void main(String[] args) {
        check("6 × 7 =", "42");
        PocketMath keys = new PocketMath();
        for (int scan : new int[]{7, 9, 71, 96}) keys.press(PocketMath.key(scan, scan == 9));
        if (!keys.display().equals("42") || PocketMath.key(9, false).equals("×")
                || PocketMath.key(6, true) == null || PocketMath.key(4, true) != null
                || PocketMath.key(88, false) != null) throw new AssertionError("scan codes");
        check(". 1 + . 2 =", "0.3");
        check("2 0 0 + 1 0 % =", "220");
        check("2 0 0 − 1 0 % × 2 =", "360");
        check("4 × 5 0 % =", "2");
        check("1 ÷ 3 =", "0.333333333333");
        check("9 − 3 = =", "3");
        check("2 + × 4 =", "8");
        check("3 + ± 2 =", "1");
        check("1 2 ⌫ 4 AC 8 ± =", "-8");
        check("1 ÷ 0 =", "error");
        check("1 ÷ 0 = 2 + 4 =", "6");
        check("1 ÷ 0 = AC", "0");
    }
}
""", encoding="utf-8")
            subprocess.run(["javac", "-encoding", "UTF-8", "-d", d, source, probe], check=True, timeout=30)
            subprocess.run(["java", "-cp", d, "org.bndroid.preview.Probe"], check=True, timeout=12)
