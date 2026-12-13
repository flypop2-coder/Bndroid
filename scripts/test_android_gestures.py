"""Regression checks for desktop launch and Android task receipts."""
from unittest import TestCase
from unittest.mock import patch

import android_demo as demo
from android_gestures import proof
from android_history import label


class Gestures(TestCase):
    def setUp(self):
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
        events = [f"APK_KEY_FRAME seq={key} events={key}" for key in range(1, 7)]
        events += [
            "APK_POINTER action=0 x=360 y=1584", "APK_POINTER action=1 x=360 y=1518",
            "APK_FRAME seq=7 touches=1",
            "APK_POINTER action=0 x=360 y=14", "APK_POINTER action=1 x=360 y=816",
            prefix + "SHADE opened", "APK_FRAME seq=8 touches=2",
            "APK_POINTER action=0 x=8 y=720", "APK_POINTER action=1 x=380 y=720",
            prefix + "EDGE_BACK", prefix + "SHADE closed", "APK_FRAME seq=9 touches=3",
            "APK_POINTER action=0 x=360 y=1584", "APK_POINTER action=1 x=360 y=1130",
            "APK_OVERVIEW_PARK depth=0", prefix + "PARENT_PAUSED",
            "APK_OVERVIEW_PAUSED depth=0", prefix + "PARENT_STOPPED",
            "APK_OVERVIEW_STOPPED depth=0", "APK_FRAME seq=10 touches=4",
            prefix + "OVERVIEW_FRAME seq=10",
            "APK_POINTER action=0 x=360 y=775", "APK_FRAME seq=11 touches=4",
            prefix + "OVERVIEW_FRAME seq=11", "APK_POINTER action=1 x=360 y=775",
            "APK_OVERVIEW_RESTORE depth=0", prefix + "OVERVIEW_RETURN",
            "APK_OVERVIEW_RESUMED depth=0", prefix + "PARENT_RESTORED",
            "APK_FRAME seq=12 touches=5", prefix + "PARENT_FRAME seq=12",
            "APK_POINTER action=0 x=360 y=14", "APK_POINTER action=1 x=360 y=816",
            prefix + "SHADE opened", "APK_FRAME seq=13 touches=6",
            "APK_POINTER action=0 x=520 y=380", "APK_POINTER action=1 x=520 y=380",
            "APK_OVERVIEW_PARK depth=0", prefix + "PARENT_PAUSED",
            "APK_OVERVIEW_PAUSED depth=0", prefix + "PARENT_STOPPED",
            "APK_OVERVIEW_STOPPED depth=0", "APK_FRAME seq=14 touches=7",
            prefix + "OVERVIEW_FRAME seq=14",
            "APK_POINTER action=0 x=360 y=1040", "APK_POINTER action=1 x=360 y=495",
            prefix + "OVERVIEW_CLOSE", "APK_OVERVIEW_RESTORE depth=0", prefix + "OVERVIEW_RETURN",
            "APK_OVERVIEW_RESUMED depth=0", prefix + "PARENT_RESTORED",
            "APK_ACTIVITY_FINISH uid=10000 seq=1 caller_pid=4", "APK_KEYBOARD events=6 display=0",
        ]
        self.log = "\n".join(events) + "\n"
        self.closed = dict(touches="8", frames="14")

    def test_requires_matching_foreground_and_manager_callbacks(self):
        self.assertTrue(proof(self.log, "42", self.closed))
        self.assertFalse(proof(self.log, "43", self.closed))
        for item in ("PARENT_PAUSED", "PARENT_STOPPED", "PARENT_RESTORED", "EDGE_BACK",
                     "APK_OVERVIEW_RESUMED depth=0", "x=360 y=1130", "APK_KEY_FRAME seq=5",
                     "APK_FRAME seq=10", "PARENT_FRAME seq=12", "OVERVIEW_CLOSE", "APK_FRAME seq=14"):
            with self.subTest(item=item):
                self.assertFalse(proof(self.log.replace(item, ""), "42", self.closed))
        self.assertFalse(proof(self.log, "42", dict(self.closed, frames="11")))
        self.assertFalse(proof(self.log, "42", dict(self.closed, touches="4")))

    def test_desktop_is_independent_of_android_sdk(self):
        with patch.object(demo.subprocess, "run") as run, patch.object(demo, "preflight") as sdk:
            demo.launch("desktop", capture=True)
            run.assert_called_once_with([str(demo.ROOT / "scripts/run-mobile-ui.sh"), "--headless"], check=True)
            sdk.assert_not_called()
        for name in ("desktop", "gestures"):
            with self.assertRaises(ValueError):
                demo.launch(name, profile="default")

    def test_language_selection_reaches_guest(self):
        with patch.object(demo.subprocess, "run") as run:
            demo.launch("desktop", locale="ko-KR")
            self.assertEqual(run.call_args.args[0][-2:], ["--locale", "ko-KR"])
        with patch.object(demo.fcntl, "flock"), patch.object(demo, "environment", return_value={}), \
                patch.object(demo, "preflight"), \
                patch.object(demo, "run_demo") as run:
            demo.launch("gestures", locale="ja-JP")
            self.assertEqual(run.call_args.args[1]["BNDROID_ANDROID_LOCALE"], "ja-JP")
        with self.assertRaises(ValueError):
            demo.launch("desktop", locale="invalid")

    def test_notebook_uses_a_separate_temporary_capture(self):
        env = {}
        with patch.object(demo, "run") as run:
            demo.run_demo("gestures", env, True)
            run.assert_called_once_with("notes", {"BNDROID_APK_GESTURES": "1"}, True)
        self.assertEqual(env, {})
        self.assertEqual(label(dict(status="framework-apk-passed",
                                    checks=["edge-back", "task-resume", "draft-restored", "shade"])), "手势与草稿恢复")
