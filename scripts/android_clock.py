"""Exercise the pinned SDK Clock's tabs through the QEMU tablet."""
import re
import time

from mobile_ui_qmp import tap

COMPONENT = "com.android.deskclock.DeskClock"
EXPECTED = "2aba6cf39d5184dc6d5668e8cb3a1cea091388d0359bdeeeed25fde818d3dcb5"
PACKAGE = "com.google.android.deskclock"
SIGNER = "f0fd6c5b410f25cb25c3b53346c8972fae30f8ee7411df910480ad6b2d60db83"
TABS = (("stopwatch", 504), ("timer", 360), ("clock", 216))
ACTIONS = (("stopwatch", 504, 1520), ("running", 360, 1312), ("paused", 360, 1312),
           ("zero", 148, 1312), ("timer", 360, 1520), ("clock", 216, 1520))
SCREENS = tuple(name for name, _, _ in ACTIONS) + ("elapsed",)


def eligible(package):
    return (package.get("screen") == "capture" and package.get("explicit_main") is True
            and package.get("launcher") == COMPONENT and package.get("package") == PACKAGE
            and package.get("sha256") == EXPECTED and package.get("signer_sha256") == SIGNER
            and not package.get("configuration_splits") and not package.get("split_count"))


def controls(text, pid):
    found = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-preview "
                       r"message=PREVIEW_CONTROL id=tab_menu_(stopwatch|timer|clock) x=(\d+) y=(\d+)$",
                       text, re.MULTILINE)
    return (len(found) == len(TABS) and set(found) == {(pid, tab, str(x), "1520") for tab, x in TABS})


def clock_proof(package, text, pid, closed):
    if not eligible(package) or not controls(text, pid) or closed.get("touches") != str(len(ACTIONS)):
        return False
    # Only the display broker emits these records. A down packet can cause
    # a redraw with the previous touch count before the matching up packet.
    phase = count = animated = last = 0
    seen = False
    for row in text.splitlines():
        if row.startswith("APK_POINTER "):
            if count >= len(ACTIONS) or (not phase and not seen):
                return False
            _, x, y = ACTIONS[count]
            if row != f"APK_POINTER action={phase} x={x} y={y}":
                return False
            if phase:
                count += 1
                seen = False
            phase ^= 1
        elif row.startswith("APK_FRAME "):
            frame = re.fullmatch(rf"APK_FRAME seq=(\d+) touches={count}", row)
            if not frame or not last < int(frame[1]) <= int(closed.get("frames", 0)):
                return False
            last = int(frame[1])
            seen = True
            if count == 2 and not phase:
                animated += 1
    return count == len(ACTIONS) and seen and animated >= 3 and last == int(closed.get("frames", 0))


def check_body(pixels):
    # The app's original splash already contains the toolbar and the tabs.
    # Require lit pixels inside its content, excluding the tip and action button.
    if len(pixels) != 720 * 1600 * 3:
        raise ValueError("Invalid Clock capture")
    area = pixels[160*2160:1150*2160:12]
    if sum(b > 125 for b in area) < 300:
        raise RuntimeError("Clock screen has no visible content")


def digits(pixels):
    # Whole seconds and hundredths inside the watch. Excludes the animated ring.
    return b"".join(pixels[row*2160+630:row*2160+1530:3] for row in range(525, 765))


def visible_time(grab, name, deadline, *, save=True):
    # Clock blinks the digits while paused. Sample the visible phase, then
    # verify a second visible reading independently after at least a second.
    stop = min(deadline, time.monotonic() + 6)
    while time.monotonic() < stop:
        pixels = grab(name, save=save)
        if sum(value > 125 for value in digits(pixels)) >= 1000:
            return pixels
        time.sleep(0.15)
    raise TimeoutError("No visible stopwatch reading for " + name)


def navigate_clock(qmp, read, grab, first, deadline, package):
    text = read()
    owners = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                        r"message=Calling main entry android\.app\.ActivityThread *$", text, re.MULTILINE)
    if not eligible(package) or len(owners) != 1 or not controls(text, owners[0]):
        raise RuntimeError("Missing Clock identity or tab controls")
    check_body(first)
    previous = first
    initial = None
    for count, (name, x, y) in enumerate(ACTIONS, 1):
        start = len(read())
        tap(qmp, x, y)
        ready = None
        while time.monotonic() < deadline:
            part = read()[start:]
            if any(marker in part for marker in ("FATAL EXCEPTION", "PREVIEW_EXCEPTION ", "kernel panic:", "APK_SESSION_FAILED")):
                raise RuntimeError("Clock failed opening " + name)
            if ready is None and re.search(rf"^APK_FRAME seq=\d+ touches={count}$", part, re.MULTILINE):
                ready = time.monotonic() + (5 if y == 1520 else 2)
            if ready is not None and time.monotonic() >= ready:
                break
            time.sleep(0.1)
        else:
            raise TimeoutError("No frame after opening " + name)
        pixels = visible_time(grab, name, deadline) if name == "paused" else grab(name)
        check_body(pixels)
        if y == 1520 and sum(a != b for a, b in zip(previous[160*2160:1150*2160:12],
                                                    pixels[160*2160:1150*2160:12])) < 400:
            raise RuntimeError("Clock tab did not change the displayed content")
        if name == "stopwatch":
            initial = digits(pixels)
        elif name == "running":
            time.sleep(1.6)
            later = grab("elapsed")
            check_body(later)
            if len({initial, digits(pixels), digits(later)}) != 3:
                raise RuntimeError("Stopwatch did not advance")
        elif name == "paused":
            time.sleep(1.3)
            if digits(pixels) == initial or digits(pixels) != digits(visible_time(grab, "held", deadline, save=False)):
                raise RuntimeError("Stopwatch did not hold a nonzero paused time")
        elif name == "zero" and digits(pixels) != initial:
            raise RuntimeError("Stopwatch did not reset")
        previous = pixels
