"""Capture actual QEMU scanout and inject taps through its virtio devices."""
import hashlib
import re
import struct
import time
import zlib

from mobile_ui_demo import ppm_pixels
from mobile_ui_qmp import Qmp, screenshot, tap


def png(pixels):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + pixels[y:y + 2160] for y in range(0, len(pixels), 2160))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 720, 1600, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def capture_pixels(path):
    """Decode only our own single-IDAT, unfiltered RGB scanout format."""
    maximum = (2160 + 1) * 1600
    with path.open("rb") as source:
        data = source.read(maximum + 8192)
    try:
        decoder = zlib.decompressobj()
        rows = decoder.decompress(data[41:-16], maximum + 1)
    except zlib.error as error:
        raise ValueError("Invalid capture data") from error
    template = png(b"")
    if (not decoder.eof or decoder.unused_data or len(rows) != maximum or any(rows[::2161])
            or data[:33] != template[:33] or data[37:41] != b"IDAT"
            or int.from_bytes(data[33:37], "big") != len(data) - 57
            or data[-12:] != template[-12:] or zlib.crc32(data[37:-16]) != int.from_bytes(data[-16:-12], "big")):
        raise ValueError("Unexpected capture format")
    return b"".join(rows[i + 1:i + 2161] for i in range(0, maximum, 2161))


def settle_seconds(value):
    seconds = float(value)
    if not 0 <= seconds <= 60:
        raise ValueError("截图等待时间应在 0 到 60 秒之间")
    return seconds


class UniformScreen(RuntimeError):
    """The guest has submitted a frame without any visible content."""


def first_frame(grab, read, deadline):
    # Some Activities submit a solid window background before the first
    # fragment draw. Retry only that transient case within the capture budget.
    until = min(deadline, time.monotonic() + 15)
    while True:
        try:
            return grab("activity")
        except UniformScreen:
            remaining = until - time.monotonic()
            if remaining <= 0:
                raise
            log = read()
            if any(marker in log for marker in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED",
                                                "APK_SCREEN_CLOSED", "PREVIEW_EXCEPTION")):
                raise RuntimeError("APK exited before drawing content")
            time.sleep(min(0.5, remaining))


def capture(socket, artifacts, package, deadline):
    qmp = Qmp(str(socket), timeout=10)
    serial = artifacts / "serial.log"
    records = {}
    close_key = "f12"

    def grab(name, *, save=True):
        path = artifacts / (name + ".ppm")
        screenshot(qmp, str(path))
        pixels = ppm_pixels(path)
        if pixels == pixels[:3] * (720 * 1600):
            raise UniformScreen("Guest returned a uniform screen")
        if save:
            data = png(pixels)
            path.with_suffix(".png").write_bytes(data)
            records[name + ".png"] = hashlib.sha256(data).hexdigest()
        path.unlink()
        return pixels

    def read():
        return serial.read_text(errors="replace").replace("\r", "")

    try:
        if not any(package.get(name + "_demo") for name in ("paint", "notes", "counter")):
            # A first draw may only contain a splash screen. Leave the app's
            # looper running while it inflates fragments and loads local data.
            ready = time.monotonic() + settle_seconds(package.get("settle_seconds", 5))
            if ready >= deadline:
                raise TimeoutError("No time to wait for the APK screen")
            while (remaining := ready - time.monotonic()) > 0:
                log = read()
                if any(marker in log for marker in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED")):
                    raise RuntimeError("APK failed while waiting for its screen")
                time.sleep(min(0.2, remaining))
        first = first_frame(grab, read, deadline)
        if package.get("entry_intent") and package.get("vcard"):
            from android_contacts import card_capture, card_screen
            if card_capture(package):
                until = min(deadline, time.monotonic() + 30)
                while not card_screen(first):
                    if time.monotonic() >= until:
                        raise RuntimeError("The expected contact name, phone or email did not appear")
                    time.sleep(0.5)
                    first = first_frame(grab, read, until)
        if package.get("exercise"):
            from android_exercise import play
            play(qmp, read, grab, deadline, package, artifacts)
            return records
        if package.get("reader_demo"):
            from android_reader import play, verify_session
            verify_session(package)
            play(qmp, read, grab, first, deadline)
            return records
        if package.get("album_tour"):
            from android_album import play
            play(qmp, read, grab, deadline)
            return records
        if package.get("textpad_demo"):
            from android_documents import play
            play(qmp, read, grab, deadline, editing=bool(package.get("edit_copy")))
            return records
        if package.get("notification_demo"):
            from android_notifications import play
            play(qmp, read, grab, deadline)
            return records
        if package.get("picker_demo"):
            from android_picker import play
            play(qmp, read, grab, deadline)
            return records
        if package.get("share_action"):
            from android_share import play
            play(qmp, read, grab, package, deadline)
            return records
        if package.get("home_check"):
            from android_home import play
            play(qmp, read, grab, deadline, package["home_check"])
            if package["home_check"] == "draft":
                close_key = None
            return records
        if package.get("gestures"):
            from android_gestures import play
            play(qmp, read, grab, first, deadline)
            close_key = None  # The verified card dismissal already finished the Activity.
            return records
        if "flow" in package:
            from android_flow import play
            play(qmp, read, grab, deadline, package)
            return records
        if package.get("contacts_demo"):
            from android_contacts import navigate
            navigate(qmp, read, grab, first, deadline, package)
            return records
        if package.get("clock_demo"):
            from android_clock import navigate_clock
            navigate_clock(qmp, read, grab, first, deadline, package)
            return records
        if package.get("paint_demo"):
            from android_paint import draw
            draw(qmp, read, grab, first, deadline)
            return records
        if package.get("notes_demo"):
            from android_notes import edit
            version = int(package["version"])
            edit(qmp, read, grab, deadline, version >= 6, version >= 8, version >= 9, version >= 13, first, ime=version >= 14)
            return records
        if not package["counter_demo"]:
            return records
        log = read()
        owners = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                            r"message=Calling main entry android\.app\.ActivityThread *$", log, re.MULTILINE)
        targets = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-preview "
                             r"message=PREVIEW_CONTROL id=(increment|reset|details) x=(\d+) y=(\d+)$", log, re.MULTILINE)
        controls = {name: (int(x), int(y)) for _, name, x, y in targets}
        if (len(owners) != 1 or len(targets) != 3 or set(controls) != {"increment", "reset", "details"}
                or {t[0] for t in targets} != set(owners)
                or any(not 0 <= x < 720 or not 0 <= y < 1600 for x, y in controls.values())):
            raise RuntimeError("Expected three controls on the Counter Activity")

        def presented(prefix):
            while time.monotonic() < deadline:
                text = read()[start:]
                if any(x in text for x in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED", "APK_TASK_SCHEDULE_FAILED")):
                    raise RuntimeError("Guest failed during task navigation")
                if re.search(rf"^ANDROID_LOG pid={owners[0]} buffer=0 priority=4 tag=bndroid-preview "
                             rf"message=PREVIEW_{prefix}_FRAME seq=\d+$", text, re.MULTILINE):
                    return text
                time.sleep(0.05)
            raise TimeoutError("Timed out waiting for " + prefix + " Activity")

        def point(log, name):
            hits = re.findall(rf"^ANDROID_LOG pid={owners[0]} buffer=0 priority=4 tag=bndroid-preview "
                              rf"message=PREVIEW_CONTROL id={name} x=(\d+) y=(\d+)$", log, re.MULTILINE)
            if len(hits) != 1 or int(hits[0][0]) >= 720 or int(hits[0][1]) >= 1600:
                raise RuntimeError("Missing Activity control " + name)
            return tuple(map(int, hits[0]))

        def back():
            qmp.command({"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": "esc"}]}})

        from android_task import counter_taps
        version = int(package["version"])
        if version >= 6:
            from android_window import navigate
            navigate(qmp, read, deadline, owners[0])
        for touches, key, value in ((1, "increment", 1), (counter_taps(version), "reset", 0)):
            start = len(read())
            if key == "reset" and version >= 11:
                # A focused panel owns Back until it is dismissed. The first
                # dismissal must reveal the same count, then confirm by touch.
                tap(qmp, *controls[key])
                presented("PANEL")
                popup = grab("confirm")
                if popup[645*2160:930*2160] == updated[645*2160:930*2160]:
                    raise RuntimeError("Missing reset panel")
                start = len(read())
                back()
                presented("UNCOVERED")
                if grab("retained")[:row*2160] != updated[:row*2160]:
                    raise RuntimeError("Back did not retain the count")
                start = len(read())
                tap(qmp, *controls[key])
                dialog = presented("PANEL")
                start = len(read())
                tap(qmp, *point(dialog, "confirm_reset"))
                presented("UNCOVERED")
            else:
                tap(qmp, *controls[key])
            while time.monotonic() < deadline:
                text = read()[start:]
                if "FATAL EXCEPTION" in text or "kernel panic:" in text:
                    raise RuntimeError("Guest failed during input")
                if re.search(rf"^APK_FRAME seq=\d+ touches={touches}$", text, re.MULTILINE):
                    line = (f"ANDROID_LOG pid={owners[0]} buffer=0 priority=4 tag=bndroid-counter "
                            f"message=Displayed count={value}")
                    if text.splitlines().count(line) != 1:
                        time.sleep(0.05)
                        continue
                    break
                time.sleep(0.05)
            else:
                raise TimeoutError("Timed out waiting for Counter and its frame after a tap")
            pixels = grab(key)
            # Count text is above all controls. Checking this area excludes
            # pressed-state or ripple changes to the tapped button.
            row = min(y for x, y in controls.values()) - 70
            if row <= 0 or (pixels[:row*2160] == first[:row*2160]) != (value == 0):
                raise RuntimeError("Counter text did not change or reset in the guest screen")
            if value == 1:
                start = len(read())
                tap(qmp, *controls["details"])
                presented("CHILD")
                child = grab("details")
                if child[:row*2160] == pixels[:row*2160]:
                    raise RuntimeError("Child Activity did not change the display")
                start = len(read())
                back()
                presented("PARENT")
                restored = grab("returned")
                if restored[:row*2160] != pixels[:row*2160]:
                    raise RuntimeError("Returning to the parent lost the displayed count")

                # A second visit gets a different request code and child token.
                start = len(read())
                tap(qmp, *controls["details"])
                child_log = presented("CHILD")
                if version >= 7:
                    start = len(read())
                    tap(qmp, *point(child_log, "steps"))
                    picker_log = presented("CHILD")
                    picker = grab("steps")
                    if picker[:row*2160] == child[:row*2160]:
                        raise RuntimeError("Step picker did not replace the details screen")
                    if version >= 29:
                        from android_task import range_pixels
                        changed = []
                        for name in ("large", "small"):
                            start = len(read())
                            tap(qmp, *point(picker_log, "range"))
                            picker_log = presented("TOP")
                            changed.append(grab(name))
                        if not range_pixels(picker, *changed):
                            raise RuntimeError("Step range failed to change and return on the same Activity")
                    start = len(read())
                    tap(qmp, *point(picker_log, "five"))
                    child_log = presented("PARENT")
                    chosen = grab("chosen")
                    # The selection changes the middle of the Apply button.
                    x, y = point(child_log, "apply")
                    def label(pixels):
                        if not 140 <= x <= 580 or not 32 <= y <= 1568:
                            raise RuntimeError("Invalid apply button bounds")
                        return b"".join(pixels[r*2160 + (x-140)*3:r*2160 + (x+140)*3]
                                        for r in range(y - 32, y + 32))
                    if label(child) == label(chosen):
                        raise RuntimeError("Selected step did not update the action")
                    start = len(read())
                    tap(qmp, *point(child_log, "steps"))
                    presented("CHILD")
                    start = len(read())
                    back()
                    child_log = presented("PARENT")
                    if label(grab("kept")) != label(chosen):
                        raise RuntimeError("Cancelling a second selection lost the saved step")
                start = len(read())
                tap(qmp, *point(child_log, "apply"))
                presented("PARENT")
                updated = grab("updated")
                if updated[:row*2160] in (restored[:row*2160], first[:row*2160], child[:row*2160]):
                    raise RuntimeError("Activity result did not update the parent count")
        # Exercise the Activity's Back path on Counter after the last
        # verified shot. Other apps and failed captures use direct finish.
        close_key = "esc"
        return records
    finally:
        try:
            def send(key):
                qmp.command({"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": key}]}})
            if close_key is not None:
                send(close_key)
            if close_key == "esc":
                # A missing callback should fail the run promptly, without
                # waiting for the interactive ten-minute session limit.
                until = min(deadline, time.monotonic() + 15)
                while time.monotonic() < until:
                    text = read()
                    if any(marker in text for marker in ("APK_ACTIVITY_FINISH ", "FATAL EXCEPTION",
                                                         "APK_SESSION_FAILED", "kernel panic:")):
                        break
                    time.sleep(0.1)
                else:
                    send("f12")
                    raise RuntimeError("Counter did not finish in response to Back")
        finally:
            qmp.close()
