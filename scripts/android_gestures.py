"""Exercise the system gestures on the real virtio display and verify the task round trip."""
import re
import time

from mobile_ui_qmp import drag, key_press, tap

NAMES = ("activity", "draft", "cancelled", "shade", "back", "overview", "resumed", "from_shade")
DRAGS = ((360, 1584, 360, 1518), (360, 14, 360, 816), (8, 720, 380, 720), (360, 1584, 360, 1130))
TAP = (360, 775)
RECENT = (520, 380)
DISMISS = (360, 1040, 360, 495)


def screens(empty, first, cancelled, shade, back, overview, resumed, from_shade):
    # Ignore system bars, the editable caret, and the clock. Check the actual
    # panel and thumbnail areas as well as the editor's stationary controls.
    panel = slice(400 * 2160, 630 * 2160)
    controls = slice(750 * 2160, 1320 * 2160)

    def draft(pixels):
        return b"".join(pixels[y*2160+84*3:y*2160+153*3] for y in range(323, 380))
    return (draft(empty) != draft(first) == draft(cancelled) == draft(back) == draft(resumed)
            and first[panel] != shade[panel] and first[controls] != overview[controls]
            and overview[panel] != shade[panel] and first[controls] == back[controls] == resumed[controls]
            and first[panel] == back[panel] == resumed[panel]
            # Compare the app area of both cards above the blinking cursor.
            and overview[332*2160:500*2160] == from_shade[332*2160:500*2160])


def play(qmp, read, grab, first, deadline):
    images = [first]

    def action(event, args, marker, description):
        start = len(read())
        event(qmp, *args)
        until = min(deadline, time.monotonic() + 24)
        while True:
            log = read()[start:]
            if re.search(marker, log, re.MULTILINE | re.DOTALL):
                return
            if time.monotonic() > until or "PREVIEW_EXCEPTION" in log:
                raise RuntimeError("Missing gesture feedback for " + description)
            time.sleep(0.08)

    for count, key in enumerate("alpine", 1):
        action(key_press, (key,), rf"^APK_KEY_FRAME seq=\d+ events={count}$", "typing")
    images.append(grab("draft"))
    for index, (event, args, marker) in enumerate((
            (drag, DRAGS[0], r"^APK_FRAME seq=\d+ touches=1$"),
            (drag, DRAGS[1], r"PREVIEW_SHADE opened\n.*?^APK_FRAME seq=\d+ touches=2$"),
            (drag, DRAGS[2], r"PREVIEW_SHADE closed\n.*?^APK_FRAME seq=\d+ touches=3$"),
            (drag, DRAGS[3], r"PREVIEW_OVERVIEW_FRAME seq=\d+$"),
            (tap, TAP, r"PREVIEW_PARENT_FRAME seq=\d+$")), 2):
        action(event, args, marker, NAMES[index])
        images.append(grab(NAMES[index]))
    action(drag, DRAGS[1], r"PREVIEW_SHADE opened\n.*?^APK_FRAME seq=\d+ touches=6$", "second pull")
    action(tap, RECENT, r"PREVIEW_OVERVIEW_FRAME seq=\d+$", "Control Center shortcut")
    images.append(grab("from_shade"))
    if not screens(*images):
        raise RuntimeError("Could not confirm the same foreground controls after restoring the task")
    action(drag, DISMISS, r"^APK_ACTIVITY_FINISH ", "swipe to close")


def proof(text, pid, closed):
    pointers = (*DRAGS, TAP + TAP, DRAGS[1], RECENT + RECENT, DISMISS)
    expected = [f"APK_POINTER action={i} x={x} y={y}" for x0, y0, x1, y1 in pointers
                for i, (x, y) in enumerate(((x0, y0), (x1, y1)))]
    if (closed.get("touches") != "8" or expected != [s for s in text.splitlines() if s.startswith("APK_POINTER ")]
            or re.findall(r"^APK_KEY_FRAME seq=\d+ events=(\d+)$", text, re.MULTILINE) != list("123456")
            or text.count("APK_KEYBOARD events=6 display=0\n") != 1):
        return False
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    events = []
    for line in text.splitlines():
        if line.startswith(prefix):
            name = line[len(prefix):]
            if name.startswith(("SHADE ", "EDGE_BACK", "PARENT_", "OVERVIEW_")):
                label = name.split(" seq=")[0]
                # The held pointer and any drag moves repaint the parked card.
                if label != "OVERVIEW_FRAME" or events[-1:] != [label]:
                    events.append(label)
        elif line.startswith("APK_OVERVIEW_"):
            events.append(line)
    if events != [
            "SHADE opened", "EDGE_BACK", "SHADE closed", "APK_OVERVIEW_PARK depth=0", "PARENT_PAUSED",
            "APK_OVERVIEW_PAUSED depth=0", "PARENT_STOPPED", "APK_OVERVIEW_STOPPED depth=0",
            "OVERVIEW_FRAME", "APK_OVERVIEW_RESTORE depth=0", "OVERVIEW_RETURN",
            "APK_OVERVIEW_RESUMED depth=0", "PARENT_RESTORED", "PARENT_FRAME",
            "SHADE opened", "APK_OVERVIEW_PARK depth=0", "PARENT_PAUSED", "APK_OVERVIEW_PAUSED depth=0",
            "PARENT_STOPPED", "APK_OVERVIEW_STOPPED depth=0", "OVERVIEW_FRAME", "OVERVIEW_CLOSE",
            "APK_OVERVIEW_RESTORE depth=0", "OVERVIEW_RETURN", "APK_OVERVIEW_RESUMED depth=0",
            "PARENT_RESTORED"]:
        return False
    seq, position = 0, 0
    for name, touches in (("OVERVIEW", 4), ("PARENT", 5), ("OVERVIEW", 7)):
        line = re.compile("^" + re.escape(prefix + name) + r"_FRAME seq=(\d+)$", re.MULTILINE)
        frame = line.search(text, position)
        if not frame or not seq < int(frame[1]) <= int(closed["frames"]):
            return False
        seq = int(frame[1])
        if f"APK_FRAME seq={seq} touches={touches}\n" not in text[position:frame.start()]:
            return False
        position = frame.end()
    return 0 <= text.find(prefix + "OVERVIEW_CLOSE\n", position) < text.find("APK_ACTIVITY_FINISH ")
