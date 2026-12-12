import time
import unittest
from unittest.mock import patch

from android_paint import check_stroke, draw


class StrokeTests(unittest.TestCase):
    def setUp(self):
        self.before = bytes(720 * 1600 * 3)
        self.after = bytearray(self.before)
        for y in (798, 799, 800):
            offset = (720 * y + 160) * 3
            self.after[offset:offset + 1200] = b"\xff" * 1200

    def test_stroke_requires_changed_pixels_across_the_canvas(self):
        check_stroke(self.before, self.after)
        with self.assertRaises(RuntimeError):
            check_stroke(self.before, b"\xff" * (720 * 3) + self.before[720 * 3:])
        with self.assertRaises(ValueError):
            check_stroke(self.before, b"")

    @patch("android_paint.touch_up")
    @patch("android_paint.touch_move")
    @patch("android_paint.touch_down")
    def test_waits_for_matching_release_and_frame(self, down, move, up):
        messages = iter(["", "APK_POINTER action=0 x=160 y=800\nAPK_POINTER action=1 x=560 y=800\n"
                             "APK_FRAME seq=13 touches=1\n"])
        draw(None, lambda: next(messages), lambda _: self.after, self.before, time.monotonic() + 1)
        down.assert_called_once_with(None, 160, 800)
        self.assertEqual(move.call_count, 10)
        up.assert_called_once_with(None)

    @patch("android_paint.touch_up")
    @patch("android_paint.touch_move", side_effect=OSError)
    @patch("android_paint.touch_down")
    def test_releases_pointer_on_transport_failure(self, down, move, up):
        with self.assertRaises(OSError):
            draw(None, lambda: "", None, self.before, time.monotonic() + 1)
        up.assert_called_once_with(None)


if __name__ == "__main__":
    unittest.main()
