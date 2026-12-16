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
        with_bars = (root + visit).replace("insets=0", "insets=56,48")
        self.assertTrue(window_proof(with_bars, "42", 1))
        self.assertFalse(window_proof(with_bars, "42"))
        self.assertFalse(window_proof(root, "42", 1))
        self.assertFalse(window_proof(with_bars.replace("56,48", "56,32", 1), "42", 1))
        for text in [root + root, visit + root, root + visit.split("\n")[0],
                     (root + visit).replace("child=1", "child=0"),
                     root.replace("pid=42", "pid=43"), root.replace("height=1600", "height=0")]:
            self.assertFalse(window_proof(text, "42"))

    def test_replaced_root_must_retire_before_reuse(self):
        log = prefix("42", "preview")
        rows = [log + METRICS + "0", log + "PREVIEW_ATTACHED display=0 focus=1",
                "APK_FRAME seq=1 touches=0", "APK_TASK_OPEN seq=1 visit=1",
                "APK_TASK_REPLACE seq=1 visit=1 depth=1", log + "PREVIEW_RETIRING_PAUSED",
                "APK_TASK_STEP seq=1 visit=1 step=14", log + "PREVIEW_RETIRING_STOPPED",
                "APK_TASK_STEP seq=1 visit=1 step=15", log + "PREVIEW_RETIRED",
                "APK_TASK_STEP seq=1 visit=1 step=16", "APK_TASK_REPLACED seq=1 depth=0",
                log + METRICS + "0", log + "PREVIEW_ROOT_REPLACED"]
        record = "\n".join(rows) + "\n"
        self.assertTrue(window_proof(record, "42"))
        for i in range(3, len(rows)):
            self.assertFalse(window_proof("\n".join(rows[:i] + rows[i+1:]), "42"))
        for token in ("pid=42", "visit=1", "depth=0", "step=14", "seq=1 visit=1"):
            self.assertFalse(window_proof(record.replace(token, token+"3", 1), "42"))
        self.assertFalse(window_proof(record.replace("PAUSED", "STOPPED"), "42"))

    def test_range_switch_requires_all_three_labels_and_ignores_clock_changes(self):
        from android_task import range_pixels
        original = bytearray(2160*1600)
        large = original.copy()
        restored = original.copy()
        restored[380*2160] = 1
        for center in (642, 778, 914):
            self.assertFalse(range_pixels(original, large, restored))
            large[center*2160 + 700] = 1
        self.assertTrue(range_pixels(original, large, restored))
        restored[914*2160 + 700] = 1
        self.assertFalse(range_pixels(original, large, restored))

    def test_confirmation_requires_focused_centered_panel_and_both_dismissals(self):
        from android_task import counter_taps, panel_proof
        preview = prefix("42", "preview") + "PREVIEW_"
        app = prefix("42", "counter") + "COUNTER_"
        rows = [app + "PARENT_RESUMED count=6"]
        for show, hide, taps in [(34, 35, 8), (36, 37, 9)]:
            rows.extend([app + "RESET_PROMPT count=6",
                         preview + "PANEL type=1000 x=80 y=620 width=560 height=360 focus=1",
                         f"APK_FRAME seq={show} touches={taps}", preview + f"PANEL_FRAME seq={show}",
                         app + "RESET_DISMISSED count=6",
                         f"APK_FRAME seq={hide} touches={8 if taps == 8 else 10}",
                         preview + f"UNCOVERED_FRAME seq={hide}"])
        log = "\n".join(rows + ["APK_ACTIVITY_BACK seq=1"]) + "\n"
        self.assertEqual((counter_taps(10), counter_taps(11)), (8, 10))
        self.assertTrue(panel_proof(log, "42", 38))
        for old, new in (("focus=1", "focus=0"), ("width=560", "width=0"), ("x=80", "x=0"),
                         ("seq=34", "seq=35"), ("touches=10", "touches=9"), ("pid=42", "pid=99"),
                         ("DISMISSED count=6", "DISMISSED count=0")):
            self.assertFalse(panel_proof(log.replace(old, new), "42", 38))
        self.assertFalse(panel_proof(log, "42", 36))
        late = rows.copy()
        late[3], late[4] = late[4], late[3]
        self.assertFalse(panel_proof("\n".join(late + ["APK_ACTIVITY_BACK seq=1"]), "42", 38))

    def test_screen_heap_and_large_handoff_need_the_right_process_and_order(self):
        from android_catalog import heap_proof, assembly_proof
        heap = prefix("44", "preview") + "PREVIEW_HEAP max_bytes=41943040"
        text = "APK_BIND_SENT pid=4\n" + heap + "\nAPK_BOUND pid=4\n"
        self.assertTrue(heap_proof(text, "44"))
        from android_catalog import preview_heap_mib
        large = preview_heap_mib({"installed_bytes": 128 * 1024 * 1024})
        host = {"installed_bytes": 110 * 1024 * 1024}
        self.assertEqual(preview_heap_mib(host), 40)
        self.assertEqual(preview_heap_mib(dict(host, webview="com.google.android.webview")), 128)
        multi = {"installed_bytes": 384 * 1024 * 1024}
        self.assertEqual(preview_heap_mib(multi), 192)
        self.assertEqual(preview_heap_mib(dict(multi, webview="com.google.android.webview")), 224)
        self.assertFalse(heap_proof(text, "44", large))
        self.assertTrue(heap_proof(text.replace("41943040", "134217728"), "44", large))
        for log in (text + heap, text.replace("44 ", "45 "), text.replace("41943040", "16777216"),
                    text.replace("APK_BOUND ", "MISSING ")):
            self.assertFalse(heap_proof(log, "44"))
        part = "APK_PACKAGE_ASSEMBLED pid=4 parts=3 bytes=1119372\n"
        registered = "APK_REGISTERED pid=4 package=org.example\n"
        self.assertTrue(assembly_proof(part + registered, "4"))
        self.assertTrue(assembly_proof(registered, "4"))
        for log in (registered + part, part * 2 + registered, part.replace("parts=3", "parts=2") + registered,
                    part.replace("pid=4", "pid=5") + registered, part.replace("1119372", "1119375") + registered,
                    part.replace("parts=3 bytes=1119372", "parts=32 bytes=8388612") + registered):
            self.assertFalse(assembly_proof(log, "4"))

    def test_first_frame_retries_only_a_live_blank_screen(self):
        from unittest.mock import Mock, patch
        from android_preview import first_frame, UniformScreen
        with patch("android_preview.time.monotonic", return_value=10), patch("android_preview.time.sleep"):
            grab = Mock(side_effect=[UniformScreen(), b"visible"])
            self.assertEqual(first_frame(grab, lambda: "", 30), b"visible")
            self.assertEqual(grab.call_count, 2)
            for line in ("FATAL EXCEPTION", "APK_SCREEN_CLOSED", "PREVIEW_EXCEPTION",
                         "APK_SESSION_FAILED", "kernel panic:"):
                grab = Mock(side_effect=UniformScreen())
                with self.assertRaisesRegex(RuntimeError, "exited"):
                    first_frame(grab, lambda: line, 30)
                grab.assert_called_once_with("activity")
            with self.assertRaises(UniformScreen):
                first_frame(Mock(side_effect=UniformScreen()), lambda: "", 10)
            with self.assertRaises(OSError):
                first_frame(Mock(side_effect=OSError()), lambda: "", 30)

    def test_generic_capture_settle_time_is_finite_and_bounded(self):
        from android_preview import settle_seconds
        for value in ("-1", "61", "nan", "inf", "foo"):
            with self.assertRaises(ValueError):
                settle_seconds(value)
        self.assertEqual(settle_seconds("0.25"), 0.25)

    def test_storage_and_battery_need_framework_queries_and_sticky_callback(self):
        from android_catalog import device_proof
        tag = prefix("42", "counter")
        sticky = "APK_BATTERY_STICKY present=0 plugged=1"
        events = ["APK_ACTIVITY_SENT pid=42", "APK_STORAGE_VOLUME primary=1 info=0",
                  "APK_STORAGE_VOLUME primary=1 info=1", tag + "COUNTER_STORAGE_OK dirs=4 aliases=3 quota=1 isolated=1",
                  "APK_BATTERY_STATE present=0 charging=0", sticky, "APK_BATTERY_REGISTER tick=0", sticky,
                  "APK_BATTERY_UNREGISTER removed=1", tag + "COUNTER_BATTERY_OK present=0 ac=1 sticky=1",
                  "APK_SCREEN_CLOSED pid=5"]
        log = "\n".join(events)
        self.assertTrue(device_proof(log, "42"))
        for old, new in (("info=1", "info=0"), ("isolated=1", "isolated=0"), ("quota=1", "quota=0"),
                         (sticky, ""), ("pid=42 buffer", "pid=41 buffer"), ("sticky=1", "sticky=0")):
            self.assertFalse(device_proof(log.replace(old, new, 1), "42"))
        self.assertFalse(device_proof(log + "\nAPK_STORAGE_UNSUPPORTED code=31", "42"))

    def test_started_services_require_matching_callbacks_and_session_drain(self):
        from android_catalog import service_proof
        events = ["APK_ACTIVITY_SENT pid=42"]
        for index in range(3):
            name = "org.bndroid.counter.CountService" + ("$Session" if index else "")
            events.extend([f"APK_SERVICE_CREATE slot={index} name={name}", f"APK_SERVICE_START slot={index} id=1"])
            if index == 0:
                events.append("APK_SERVICE_START slot=0 id=2")
            if index == 1:
                events.append("APK_SERVICE_STOP slot=1 id=-1")
        events.extend(["APK_BINDING_BIND slot=2 rebind=0",
                       "APK_SERVICE_CREATE slot=3 name=org.bndroid.counter.CountService$BoundOnly",
                       "APK_BINDING_BIND slot=3 rebind=0"])

        def destroyed(index):
            return [prefix("42", "counter") + f"COUNTER_SERVICE_STOPPED instance={index+1} starts={1 if index else 2} count=0",
                    f"APK_SERVICE_DONE slot={index} kind=2 id=0 result=0"]
        for index in range(3):
            events.extend([f"APK_SERVICE_DONE slot={index} kind=0 id=0 result=0",
                           f"APK_SERVICE_DONE slot={index} kind=1 id=1 result=2"])
            if index == 0:
                events.extend(["APK_SERVICE_STOP slot=0 id=2", "APK_SERVICE_DONE slot=0 kind=1 id=2 result=2"])
            if index == 1:
                events.extend(destroyed(1))
        events.extend(destroyed(0) + [
            "APK_BINDING_PUBLISHED slot=2", "APK_BINDING_CONNECTED slot=2 client=0 null=0",
            "APK_BINDING_CONNECTED slot=2 client=1 null=0", "APK_BINDING_UNBIND slot=2",
            "APK_BINDING_FINISHED slot=2", "APK_BINDING_BIND slot=2 rebind=1",
            "APK_SERVICE_DONE slot=2 kind=3 id=0 result=0", "APK_BINDING_CONNECTED slot=2 client=0 null=0",
            "APK_BINDING_UNBIND slot=2", prefix("42", "counter") + "COUNTER_BINDING_OK reads=3 shared=1",
            "APK_SERVICE_DONE slot=2 kind=4 id=0 result=0", "APK_SERVICE_DONE slot=3 kind=0 id=0 result=0",
            "APK_BINDING_PUBLISHED slot=3", "APK_BINDING_CONNECTED slot=3 client=0 null=1",
            "APK_BINDING_UNBIND slot=3", "APK_SERVICE_DONE slot=3 kind=4 id=0 result=0",
            "APK_SERVICE_STOP slot=3 id=-1", prefix("42", "counter") + "COUNTER_BINDING_RELEASED null=1",
            "APK_SERVICE_DONE slot=3 kind=2 id=0 result=0",
            "APK_ACTIVITY_FINISH uid=10000", "APK_SERVICE_STOP slot=2 id=-1"]
                      + destroyed(2) + ["APK_ACTIVITY_PAUSED uid=10000"])
        log = "\n".join(events)
        self.assertTrue(service_proof(log, "42"))
        for old, new in (("pid=42 buffer", "pid=99 buffer"), ("slot=0 id=2", "slot=0 id=1"),
                         ("instance=2", "instance=1"), ("kind=2", "kind=0"), ("result=2", "result=4"),
                         ("rebind=1", "rebind=0"), ("client=1", "client=0"), ("reads=3", "reads=1"),
                         ("null=1", "null=0"),
                         ("APK_ACTIVITY_PAUSED", "APK_ACTIVITY_FINISH"), ("count=0", "count=7")):
            self.assertFalse(service_proof(log.replace(old, new, 1), "42"))
        self.assertFalse(service_proof(log + "\nAPK_SERVICE_REJECTED slot=1", "42"))

    def test_notification_channels_need_readback_blocked_post_and_removal(self):
        from android_catalog import channel_proof
        log = ("APK_ACTIVITY_SENT seq=1\nAPK_CHANNELS_SAVED count=2 total=2\n"
               "APK_NOTIFICATION_BLOCKED id=91\nAPK_CHANNELS_REMOVED total=1\nAPK_CHANNELS_REMOVED total=0\n"
               + prefix("42", "counter") + "COUNTER_CHANNELS_OK created=2 posted=0 removed=2\nAPK_SCREEN_CLOSED seq=2\n")
        self.assertTrue(channel_proof(log, "42"))
        for old, new in (("total=1", "total=2"), ("posted=0", "posted=2"), ("pid=42", "pid=4"),
                         ("id=91", "id=92"), ("APK_SCREEN_CLOSED", "APK_NOTIFICATION_UNSUPPORTED")):
            self.assertFalse(channel_proof(log.replace(old, new, 1), "42"))
        self.assertFalse(channel_proof(log + "APK_NOTIFICATION_UNSUPPORTED code=59\n", "42"))

    def test_background_policy_needs_both_denials_and_empty_queries(self):
        from android_catalog import background_proof
        log = ("APK_ACTIVITY_SENT seq=1\nAPK_JOB_DECLINED id=73 enqueue=0\nAPK_JOB_DECLINED id=73 enqueue=1\n"
               + prefix("42", "counter") + "COUNTER_BACKGROUND_OK jobs=0 shortcuts=0\nAPK_SCREEN_CLOSED seq=2\n")
        self.assertTrue(background_proof(log, "42"))
        for old, new in (("enqueue=1", "enqueue=0"), ("jobs=0", "jobs=2"), ("pid=42", "pid=4"),
                         ("id=73", "id=74"), ("APK_SCREEN_CLOSED", "APK_JOB_UNSUPPORTED")):
            self.assertFalse(background_proof(log.replace(old, new, 1), "42"))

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
