"""Reject substituted SDK input, unrelated taps, stale frames and empty Clock tabs."""
import unittest
from unittest.mock import patch

import android_clock as clock


class ClockTests(unittest.TestCase):
    def setUp(self):
        self.package = dict(sha256=clock.EXPECTED, signer_sha256=clock.SIGNER, screen="capture",
                            package=clock.PACKAGE, launcher=clock.COMPONENT, explicit_main=True)
        self.closed = dict(touches="6", frames="25")
        self.text = "".join(
            f"ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-preview "
            f"message=PREVIEW_CONTROL id=tab_menu_{name} x={x} y=1520\n" for name, x in clock.TABS)
        self.text += "APK_FRAME seq=1 touches=0\n"
        for count, (_, x, y) in enumerate(clock.ACTIONS, 1):
            self.text += (f"APK_POINTER action=0 x={x} y={y}\n"
                          f"APK_POINTER action=1 x={x} y={y}\n")
            if 2 <= count <= 4:
                states = ("RESET", "RUNNING", "PAUSED", "RESET")
                readings = [f"{{state={state}, accumulatedTime={5300 if state == 'PAUSED' else 0}}}"
                            for state in states]
                self.text += ("ANDROID_LOG pid=42 buffer=0 priority=4 tag=AlarmClock "
                              f"message=Adjusting stopwatch from Stopwatch {readings[count-2]} "
                              f"to Stopwatch {readings[count-1]}\n")
            self.text += f"APK_FRAME seq={count*3+7} touches={count}\n"
            if count == 2:
                self.text += "APK_FRAME seq=14 touches=2\nAPK_FRAME seq=15 touches=2\n"

    def test_clock_identity_and_order(self):
        self.assertTrue(clock.clock_proof(self.package, self.text, "42", self.closed))
        for old, wrong in (("pid=42", "pid=41"), ("x=504", "x=502"), ("5300", "5400"), ("action=1", "action=0"),
                           ("seq=13", "seq=10"), ("seq=16", "seq=27"), ("touches=2", "touches=3"),
                           ("seq=14", "seq=15"), ("x=148", "x=149"), ("y=1312", "y=1520")):
            self.assertFalse(clock.clock_proof(self.package, self.text.replace(old, wrong, 1), "42", self.closed))
        self.assertFalse(clock.clock_proof(self.package, self.text, "42", dict(self.closed, touches="2")))

    @patch("android_clock.tap")
    def test_substitutes_never_receive_input(self, tap):
        text = ("ANDROID_LOG pid=42 buffer=0 priority=3 tag=AndroidRuntime "
                "message=Calling main entry android.app.ActivityThread\n" + self.text)
        for key, value in (("sha256", "a"*64), ("signer_sha256", "b"*64), ("explicit_main", False),
                           ("launcher", clock.COMPONENT + "2"), ("package", "other.demo"),
                           ("screen", "window"), ("split_count", 1)):
            with self.assertRaises(RuntimeError):
                clock.navigate_clock(None, lambda: text, None, None, 0, dict(self.package, **{key: value}))
        tap.assert_not_called()

    @patch("android_clock.time.sleep")
    def test_pause_sampling_needs_visible_digits(self, sleep):
        from unittest.mock import Mock
        blank = bytes(720 * 1600 * 3)
        lit = bytearray(blank)
        lit[600*2160:640*2160] = b"\xff" * (40*2160)
        frame = Mock(side_effect=[blank, bytes(lit)])
        self.assertEqual(clock.visible_time(frame, "held", float("inf"), save=False), bytes(lit))
        self.assertEqual(frame.call_count, 2)
        frame.assert_called_with("held", save=False)
        with self.assertRaises(TimeoutError):
            clock.visible_time(frame, "paused", 0)

    def test_blank_content_rejected_even_with_toolbar(self):
        with self.assertRaises(RuntimeError):
            clock.check_body(b"\xff" * (160*2160) + bytes(1440*2160))
        with self.assertRaises(ValueError):
            clock.check_body(b"")
