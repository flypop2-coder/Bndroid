"""Reject stale, reordered or unrelated window and keyboard callbacks."""
import unittest

from android_window import FOCUS, METRICS, focus_proof, prefix, window_proof


class WindowTests(unittest.TestCase):
    def test_attachments_require_independent_metrics_and_a_first_frame(self):
        base = prefix("42", "preview")
        root = (base + METRICS + "0\n" + base + "PREVIEW_ATTACHED display=0 focus=1\n"
                + "APK_FRAME seq=1 touches=0\n")
        visit = "APK_TASK_OPEN seq=1 visit=1\n" + base + METRICS + "1\n" + base + "PREVIEW_CHILD_ATTACHED\n"
        self.assertTrue(window_proof(root, "42"))
        self.assertTrue(window_proof(root + visit, "42"))
        for text in [root + root, visit + root, root + visit.split("\n")[0],
                     (root + visit).replace("child=1", "child=0"),
                     root.replace("pid=42", "pid=43"), root.replace("height=1600", "height=0")]:
            self.assertFalse(window_proof(text, "42"))

    def test_focus_click_and_keyboard_to_touch_handoff(self):
        base = prefix("42", "counter")
        log = (base + "Displayed count=0\nAPK_FRAME seq=1 touches=0\nAPK_TOUCH_MODE display=0 enabled=0\n")
        for index, (_, event) in enumerate(FOCUS, 1):
            log += base + event + f"\nAPK_KEY_FRAME seq={index+1} events={index}\n"
        log += ("APK_POINTER action=0 x=40 y=50\nAPK_TOUCH_MODE display=0 enabled=1\n"
                "APK_POINTER action=1 x=40 y=50\n")
        self.assertTrue(focus_proof(log, "42"))
        self.assertFalse(focus_proof(log, "41"))
        for old, new in [("increment", "reset"), ("events=3", "events=5"), ("seq=4", "seq=3"),
                         ("enabled=1", "enabled=0"), ("count=1", "count=2"), ("action=0", "action=1")]:
            self.assertFalse(focus_proof(log.replace(old, new), "42"))


if __name__ == "__main__":
    unittest.main()
