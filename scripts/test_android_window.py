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

    def test_generic_capture_settle_time_is_finite_and_bounded(self):
        from android_preview import settle_seconds
        for value in ("-1", "61", "nan", "inf", "foo"):
            with self.assertRaises(ValueError):
                settle_seconds(value)
        self.assertEqual(settle_seconds("0.25"), 0.25)

    def test_power_proof_needs_authorized_acquire_and_release(self):
        from android_catalog import power_proof
        log = ("APK_ACTIVITY_SENT seq=1\nAPK_POWER_ACQUIRE level=1\nAPK_POWER_RELEASE timeout=0\n"
               "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-counter "
               "message=COUNTER_POWER_OK partial=1 processes=1 notifications=0 thermal=0\nAPK_SCREEN_CLOSED seq=2\n")
        self.assertTrue(power_proof(log, "42"))
        for old, new in (("timeout=0", "timeout=1"), ("processes=1", "processes=2"),
                         ("pid=42", "pid=43"), ("APK_POWER_ACQUIRE level=1\n", "")):
            self.assertFalse(power_proof(log.replace(old, new, 1), "42"))
        self.assertFalse(power_proof(log + "APK_POWER_ACQUIRE level=1\n", "42"))

    def test_alarm_requires_firing_and_completion_in_the_same_session(self):
        from android_catalog import alarm_proof
        log = ("APK_ACTIVITY_SENT seq=1\nAPK_ALARM_SET elapsed=0 live=1\nAPK_ALARM_CANCEL live=0\n"
               + "APK_ALARM_SET elapsed=1 live=1\n" * 2 + "APK_ALARM_FIRE elapsed=1\n"
               + prefix("42", "counter") + "COUNTER_ALARM_OK thread=main elapsed=1\n"
               + "APK_ALARM_COMPLETE live=0\nAPK_SCREEN_CLOSED pid=5\n")
        self.assertTrue(alarm_proof(log, "42"))
        for old, new in (("CANCEL", "SET"), ("elapsed=1", "elapsed=0"), ("pid=42", "pid=7"),
                         ("COMPLETE", "FAILED"), ("FIRE", ""), ("thread=main", "thread=worker")):
            self.assertFalse(alarm_proof(log.replace(old, new, 1), "42"))

    def test_content_observation_and_repeated_widget_teardown(self):
        from android_catalog import observer_proof
        base = prefix("42", "counter")
        register = "APK_CONTENT_REGISTER descendants=1\n"
        release = "APK_CONTENT_UNREGISTER removed=1\n"
        empty = "APK_CONTENT_NOTIFY uris=1 delivered=0\n"
        log = (register + empty * 3 + "APK_CONTENT_NOTIFY uris=2 delivered=1\n" + release + empty
               + base + "COUNTER_OBSERVER_OK uris=2 siblings=0 self=0 isolated=1\n")
        widget = ("APK_RECEIVER_REGISTER tick=0\n" + register + base + "COUNTER_CLOCK_ATTACHED\n"
                  + "APK_RECEIVER_UNREGISTER removed=1\n" + release + base + "COUNTER_CLOCK_DETACHED\n")
        self.assertFalse(observer_proof(log + widget, "42"))
        log += widget * 2
        self.assertTrue(observer_proof(log, "42"))
        for old, new in ((empty, ""), ("pid=42", "pid=43"), ("delivered=0", "delivered=1"),
                         ("uris=2", "uris=1"), ("removed=1", "removed=0"), ("tick=0", "tick=1")):
            self.assertFalse(observer_proof(log.replace(old, new, 1), "42"))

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
