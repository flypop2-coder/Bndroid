"""Verify app-owned Android notifications and the live phone tools in one session."""
import re
import time

from android_gestures import DRAGS
from android_home import HOME, ICON
from linux_runtime_evidence import parse_marker


def catalog(package, stage, text, pid):
    ready = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-preview "
                       r"message=PREVIEW_NOTIFICATIONS_READY$", text, re.M)
    if "notifications" not in package:
        return not ready and "notification_demo" not in package and "notifications" not in stage
    return (package["notifications"] is True and stage.get("notifications") == "1" and ready == [str(pid)]
            and package.get("screen") in ("capture", "window")
            and ("notification_demo" not in package or (package["notification_demo"] is True
                and package.get("package") == "org.bndroid.notes" and package["screen"] == "capture")))


def plan(text, *, include_timer=True, include_tools=True, include_finder=True, include_physical=True):
    points = set(re.findall(r"message=PREVIEW_CONTROL id=save x=(\d+) y=(\d+)$", text, re.M))
    if len(points) != 1:
        raise ValueError("No unique save button")
    save = tuple(map(int, points.pop()))
    if not (0 < save[0] < 720 and 0 < save[1] < 1600):
        raise ValueError("Save button outside the display")
    down, back = DRAGS[1:3]
    # Use the same physical keys in every locale. An empty result must
    # survive Return without launching the previous result or the app.
    finder = (("finder", (354, 687, 354, 1091), "FINDER"),
              ("", (115, 1214), "FINDER"), ("", (605, 1214), "FINDER"),
              ("found", (255, 1214), "FINDER"), ("", (45, 1214), "FINDER"),
              ("no-match", (572, 1527), "FINDER"), ("", (657, 1430), "FINDER"),
              ("world-search", (572, 1527), "WORLD"), ("", back, "HOME"),
              ("library", (350, 1060, 353, 472), "LIBRARY"),
              ("", (340, 1384), "FINDER"), ("", (115, 1214), "FINDER"),
              ("cleared", (628, 919), "FINDER"), ("", back, "HOME"),
              ("search-pill", (360, 1255), "FINDER"), ("", back, "HOME")) if include_finder else ()
    physical = (("keyboard-match", (503, 281), "CALENDAR"),
                ("", back, "HOME")) if include_finder and include_physical else ()
    live = (("timing", back, "HOME"), ("reopened-clock", (360, 36), "CLOCK")) if include_timer else ()
    tools = (("quick", (623, 10, 586, 1170), "QUICK"),
             ("quick-dim", (594, 271, 594, 497), "QUICK"), ("", (594, 258), "QUICK"),
             ("timer", (193, 401), "TIMER"), ("timer-minute", (352, 1172), "TIMER"),
             ("countdown", (519, 895), "TIMER"), ("countdown-home", back, "HOME"),
             ("timer-return", (360, 36), "TIMER"), ("timer-paused", (519, 895), "TIMER"),
             ("timer-clear", (203, 895), "TIMER"), ("world", (360, 257), "WORLD"),
             ("london", (510, 930), "WORLD"), ("convert", (570, 257), "CONVERT"),
             ("miles", (153, 1152), "CONVERT"), ("reverse", (367, 407), "CONVERT"),
             ("", back, "HOME"), ("style", (598, 670), "STYLE"),
             ("tinted", (449, 1169), "STYLE"), ("large", (585, 1300), "STYLE"),
             ("", (585, 1300), "STYLE"), ("", (110, 1016), "STYLE"),
             ("styled", (611, 895), "HOME")) if include_tools else ()
    # A tagged post is replaced in place. A tap delivers only the newest
    # immutable broadcast. A swipe on the subsequent post must not fire it.
    return (("", save, "NOTE_ALERT_ACTIVE revision=1 count=1"), ("first", down, "PREVIEW_SHADE opened"),
            ("", back, "PREVIEW_SHADE closed"), ("", save, "NOTE_ALERT_ACTIVE revision=2 count=1"),
            ("updated", down, "PREVIEW_SHADE opened"), ("tapped", (326, 1110), "NOTE_ALERT_TAPPED revision=2 left=0"),
            ("", save, "NOTE_ALERT_ACTIVE revision=3 count=1"), ("", down, "PREVIEW_SHADE opened"),
            ("empty", (572, 1140, 148, 1140), "PREVIEW_NOTIFICATIONS_ACTIVE count=0"),
            ("", back, "PREVIEW_SHADE closed"), ("home", HOME, "HOME"), *finder, *physical,
            ("month", (122, 457), "CALENDAR"), ("next", (536, 730, 159, 730), "CALENDAR"),
            ("today", (360, 1220), "CALENDAR"), ("", back, "HOME"),
            ("clock", (280, 457), "CLOCK"), ("", (202, 1310), "CLOCK"), *live,
            ("paused", (202, 1310), "CLOCK"), ("reset", (511, 1310), "CLOCK"), ("", back, "HOME"), *tools,
            ("walls", (440, 457), "WALLPAPER"), ("coast", (520, 576), "HOME"),
            ("languages", (598, 457), "LANGUAGE"), ("en", (360, 341), "HOME"),
            ("", (598, 457), "LANGUAGE"), ("zh", (360, 495), "HOME"),
            ("", (598, 457), "LANGUAGE"), ("ja", (360, 649), "HOME"),
            ("", (598, 457), "LANGUAGE"), ("ko", (360, 803), "HOME"),
            ("controls", down, "CONTROL"), ("light", (221, 380), "CONTROL"),
            ("dim", (616, 577, 332, 577), "CONTROL"), ("bright", (616, 577), "CONTROL"),
            ("rest", (569, 785), "REST"), ("awake", HOME, "HOME"), ("returned", ICON, "PARENT"))


def play(qmp, read, grab, deadline):
    from mobile_ui_qmp import drag, key_press, tap

    def wait(start, pattern):
        until = min(deadline, time.monotonic() + 30)
        while time.monotonic() < until:
            log = read()[start:]
            if re.search(pattern, log, re.M | re.S):
                return
            if re.search(r"PREVIEW_EXCEPTION|FATAL EXCEPTION|kernel panic:|APK_SESSION_FAILED|APK_SCREEN_CLOSED", log):
                break
            time.sleep(.08)
        raise RuntimeError("Missing notification or system UI event " + pattern)

    count = 0
    for i, (name, points, event) in enumerate(plan(read()), 1):
        if event.startswith("NOTE_ALERT_ACTIVE"):
            count += 1
            start = len(read())
            key_press(qmp, str(count))
            wait(start, rf"^APK_KEY_FRAME seq=\d+ events={count}$")
        if name == "keyboard-match":
            for key in ("ctrl+f", "r", "i", "l", "i"):
                count += 1
                start = len(read())
                key_press(qmp, key)
                wait(start, rf"^APK_KEY_FRAME seq=\d+ events={count}$")
            wait(start, r"message=PREVIEW_FINDER_FRAME seq=\d+$")
            grab("keyboard-query")
        if name == "paused":
            time.sleep(.75)
        if name == "reopened-clock":
            time.sleep(.5)
        if name == "timer-return":
            # The countdown renders whole seconds. Even on a fast guest,
            # let one visible tick elapse while Home is in front.
            time.sleep(1.15)
        start = len(read())
        (tap if len(points) == 2 else drag)(qmp, *points)
        if event.startswith(("NOTE_", "PREVIEW_")):
            wait(start, "message=" + re.escape(event) + r"\n")
            wait(start, rf"^APK_FRAME seq=\d+ touches={i}$")
            if name == "tapped":
                time.sleep(.5)
        else:
            wait(start, rf"^APK_FRAME seq=(\d+) touches={i}$.*?message=PREVIEW_{event}_FRAME seq=\1$")
        if name:
            grab(name)


def recorded_plan(text):
    # Runs recorded before the live stopwatch kept the clock in the foreground.
    return plan(text, include_timer="PREVIEW_LIVE_TIMER" in text,
                include_tools="PREVIEW_COUNTDOWN_RETURN" in text,
                include_finder="PREVIEW_FINDER_FRAME" in text,
                include_physical="APK_KEYBOARD events=8 display=0" in text)


def proof(text, pid, closed):
    try:
        expected = recorded_plan(text)
    except ValueError:
        return False
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-"
    pointers = [f"APK_POINTER action={n} x={x} y={y}" for _, points, _ in expected
                for n, (x, y) in enumerate((points[:2], points[-2:]))]
    keys = 8 if any(name == "keyboard-match" for name, _, _ in expected) else 3
    if (closed.get("touches") != str(len(expected))
            or text.count(f"APK_KEYBOARD events={keys} display=0\n") != 1
            or pointers != [line for line in text.splitlines() if line.startswith("APK_POINTER ")]
            or re.findall(r"^APK_KEY_FRAME seq=\d+ events=(\d+)$", text, re.M) != [str(i) for i in range(1, keys + 1)]
            or text.count("message=NOTE_ALERT_TAPPED ") != 1 or text.count("message=PREVIEW_NOTIFICATION_ACTION\n") != 1
            or text.count("APK_PENDING_SEND alarm=0 delivered=1 ") != 1
            or "PREVIEW_NOTIFICATIONS_UNREADABLE" in text or "PREVIEW_NOTIFICATION_EXPIRED" in text
            or re.findall(r"^APK_NOTIFICATION_(.*)$", text, re.M) != [
                "POST update=0 active=1", "POST update=1 active=1", "REMOVE count=1 active=0",
                "POST update=0 active=1", "REMOVE count=1 active=0"]):
        return False
    if "PREVIEW_COUNTDOWN" in text and (
            text.count(prefix + "preview message=PREVIEW_COUNTDOWN_RETURN\n") != 1 or
            re.findall(re.escape(prefix) + r"preview message=PREVIEW_COUNTDOWN phase=(\d+)$", text, re.M)
            != ["1", "2", "0"]):
        return False
    cursor = 0
    for i, (_, _, event) in enumerate(expected, 1):
        up = text.find(pointers[2*i-1] + "\n", cursor)
        end = text.find(pointers[2*i] + "\n", up) if i < len(expected) else len(text)
        if up < 0 or end < up:
            return False
        block = text[up:end]
        if not re.search(rf"^APK_FRAME seq=\d+ touches={i}$", block, re.M):
            return False
        source = "notes" if event.startswith("NOTE_") else "preview"
        label = event if event.startswith(("NOTE_", "PREVIEW_")) else "PREVIEW_" + event + "_FRAME seq="
        if prefix + source + " message=" + label not in block:
            return False
        cursor = end
    return True


def review(folder, text):
    from android_preview import capture_pixels
    end, closed = parse_marker(text, "APK_PROCESS_END"), parse_marker(text, "APK_SCREEN_CLOSED")
    if not end or not closed or not proof(text, end["pid"], closed):
        raise ValueError("Invalid notification or launcher receipts")
    pictures = {name: capture_pixels(folder / (name + ".png")) for name, _, _ in recorded_plan(text) if name}

    def area(name, left, top, right, bottom):
        return b"".join(pictures[name][y*2160+left*3:y*2160+right*3] for y in range(top, bottom))

    def body(name):
        return area(name, 85, 1146, 542, 1195)

    def page(name):
        return area(name, 68, 293, 654, 1052)

    def timer(name):
        return area(name, 90, 1070, 630, 1184)

    if "keyboard-match" in pictures:
        pictures["keyboard-query"] = capture_pixels(folder / "keyboard-query.png")
        if not (page("keyboard-match") == page("month")
                and area("keyboard-query", 66, 230, 560, 326) != area("found", 66, 230, 560, 326)
                and area("keyboard-query", 130, 888, 305, 951) != area("finder", 130, 888, 305, 951)):
            raise ValueError("Physical search or Calendar selection was not visible")
    if "finder" in pictures and not (
            len({area(n, 70, 240, 655, 817) for n in ("finder", "found", "no-match")}) == 3
            and area("finder", 42, 870, 663, 1548) == area("cleared", 42, 870, 663, 1548)
            == area("search-pill", 42, 870, 663, 1548)
            and area("finder", 42, 1110, 663, 1548) != area("library", 42, 1110, 663, 1548)
            and area("world-search", 32, 106, 680, 298) == area("world", 32, 106, 680, 298)):
        raise ValueError("Search input, empty result, world clock, reset or library was not visible")
    if "quick" in pictures and not (
            page("quick") != page("quick-dim")
            and area("countdown-home", 250, 12, 470, 73) != area("home", 250, 12, 470, 73)
            and page("timer") != page("timer-minute") == page("timer-clear")
            and page("countdown") != page("timer-return") != page("timer-paused")
            and page("world") != page("london")
            and len({page(n) for n in ("convert", "miles", "reverse")}) == 3
            and len({area(n, 40, 400, 680, 795) for n in ("style", "tinted", "large")}) == 3):
        raise ValueError("Control Center, timer, world clock, conversion or style did not update")
    if "timing" in pictures and not (
            area("timing",250,12,470,73) != area("home",250,12,470,73)
            and page("timing") != page("reopened-clock")
            and timer("reopened-clock") != timer("clock")):
        raise ValueError("Stopwatch did not stay live across Home")
    if not (len({body(n) for n in ("first", "updated", "empty")}) == 3
            and page("today") == page("month") != page("next")
            and timer("clock") == timer("reset") != timer("paused")
            and area("home", 32, 621, 688, 1160) != area("coast", 32, 621, 688, 1160)
            and len({area(n, 50, 521, 671, 575) for n in ("en", "zh", "ja", "ko")}) == 4
            and page("controls") != page("light") == page("bright") != page("dim")
            and page("rest") != page("awake")
            and area("returned", 84, 334, 101, 377) == area("tapped", 84, 334, 101, 377)):
        raise ValueError("Notification, calendar, clock, wallpaper, language or brightness did not change as expected")
    return {name + ".png" for name in pictures}
