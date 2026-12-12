"""Exercise a real stroke on the SDK Paint Activity through QEMU's tablet."""
import re
import time

from mobile_ui_qmp import touch_down, touch_move, touch_up

COMPONENT = "com.android.egg.paint.PaintActivity"
# Frozen API 36.1 arm64 emulator build BP41.250916.009.A1 / 14246511.
EXPECTED = "c1a8d15e2ccd10543333534294622aa074fbfe9f3c00df904a176fc2f2721155"


def check_stroke(before, after):
    """Require visible change along the path, not a toolbar or an unrelated animation."""
    if len(before) != 720 * 1600 * 3 or len(before) != len(after):
        raise ValueError("Unexpected screen extent")
    for x in (200, 360, 520):
        changes = 0
        for y in range(720, 881):
            offset = (720 * y + x - 32) * 3
            changes += sum(a != b for a, b in zip(before[offset:offset + 192], after[offset:offset + 192]))
        if changes < 48:
            raise RuntimeError("Stroke did not change the canvas at x=" + str(x))


def draw(qmp, read, grab, first, deadline):
    start = len(read())
    touch_down(qmp, 160, 800)
    try:
        for x in range(200, 561, 40):
            touch_move(qmp, x, 800)
    finally:
        touch_up(qmp)
    pattern = (r"^APK_POINTER action=0 x=160 y=800\n.*?"
               r"^APK_POINTER action=1 x=560 y=800\n.*?"
               r"^APK_FRAME seq=\d+ touches=1$")
    while time.monotonic() < deadline:
        text = read()[start:]
        if any(key in text for key in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED")):
            raise RuntimeError("Guest failed during stroke")
        if re.search(pattern, text, re.MULTILINE | re.DOTALL):
            check_stroke(first, grab("stroke"))
            return
        time.sleep(0.05)
    raise TimeoutError("Timed out waiting for a frame after the stroke")
