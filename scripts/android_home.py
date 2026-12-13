"""Check a round trip through Home in one real Android task and display."""
import re
import time

from android_gestures import DISMISS, DRAGS, RECENT, TAP
from android_preview import capture_pixels
from linux_runtime_evidence import parse_marker
from mobile_ui_qmp import drag, key_press, tap

HOME = (360, 1584, 360, 720)
ICON = (122, 1418)
# Name (if captured), gesture, acknowledged screen. Coordinates are in scanout pixels.
DESKTOP = (("home", HOME, "HOME"), ("home_controls", DRAGS[1], "CONTROL"),
           ("home_back", DRAGS[2], "HOME"))
RETURN = ("returned", ICON, "PARENT")
DRAFT = (("cancelled", DRAGS[0], ""), ("shade", DRAGS[1], ""), ("back", DRAGS[2], ""),
         ("overview", DRAGS[3], "OVERVIEW"), ("resumed", TAP, "PARENT"), *DESKTOP,
         ("calculator", (280, 1418), "CALCULATOR"),
         ("", (441, 994), "CALCULATOR"), ("", (602, 798), "CALCULATOR"),
         ("product", (602, 1386), "CALCULATOR"),
         ("copied", (556, 433), "CALCULATOR"), ("home_again", DRAGS[2], "HOME"), RETURN,
         ("", DRAGS[1], ""), ("from_shade", RECENT, "OVERVIEW"), ("", DISMISS, "FINISH"))
APK = (*DESKTOP, ("recent", (440, 1418), "OVERVIEW"), ("dock", (360, 1430), "HOME"), RETURN)


def steps(mode):
    if mode not in ("draft", "apk"):
        raise ValueError("Unknown Home check")
    return DRAFT if mode == "draft" else APK


def names(mode):
    result = ["activity"] + [name for name, _, _ in steps(mode) if name]
    if mode == "draft":
        result.extend(("draft", "pasted", "undo", "reference"))
    return result


def play(qmp, read, grab, deadline, mode):
    def action(event, args, pattern, description):
        start = len(read())
        event(qmp, *args)
        until = min(deadline, time.monotonic() + 28)
        while time.monotonic() < until:
            log = read()[start:]
            if re.search(pattern, log, re.MULTILINE | re.DOTALL):
                return
            if re.search(r"PREVIEW_EXCEPTION|PREVIEW_HOME_DECLINED|APK_SESSION_FAILED|FATAL EXCEPTION|"
                         r"APK_SCREEN_CLOSED|kernel panic:", log):
                break
            time.sleep(0.09)
        raise RuntimeError("Missing Home acknowledgement for " + description)

    def key(value, count):
        action(key_press, (value,), rf"^APK_KEY_FRAME seq=\d+ events={count}$", "editor input")

    if mode == "draft":
        for i, value in enumerate("alpine", 1):
            key(value, i)
        grab("draft")
    for i, (name, points, screen) in enumerate(steps(mode), 1):
        if name == "product":
            # Combine touch and hardware keys without typing into the paused editor.
            key("7", 7)
        if screen == "FINISH":
            marker = "^APK_ACTIVITY_FINISH "
        elif screen:
            marker = (rf"^APK_FRAME seq=(\d+) touches={i}$.*?"
                      rf"^ANDROID_LOG pid=\d+ .*?message=PREVIEW_{screen}_FRAME seq=\1$")
        else:
            marker = rf"^APK_FRAME seq=\d+ touches={i}$"
        action(tap if len(points) == 2 else drag, points, marker, name or f"touch {i}")
        if name:
            grab(name)
        if mode == "draft" and name == "returned":
            key("ctrl+v", 8)
            grab("pasted")
            # Independent reference for the actual glyphs after inserting the result.
            key("ctrl+z", 9)
            grab("undo")
            key("4", 10)
            key("2", 11)
            grab("reference")


def _events(mode, name, screen, index):
    # One system park, no Activity resumes while exploring the dock or calculator.
    if name in ("home", "overview", "from_shade"):
        app = name == "home"
        return ((["APK_MOVE_TO_BACK depth=0 non_root=1"] if app else [])
                + ["APK_OVERVIEW_PARK depth=0"] + (["HOME_PARK"] if app else [])
                + ["PARENT_PAUSED", "APK_OVERVIEW_PAUSED depth=0", "PARENT_STOPPED",
                   "APK_OVERVIEW_STOPPED depth=0"])
    if screen in ("PARENT", "FINISH"):
        return (["OVERVIEW_CLOSE"] if screen == "FINISH" else []) + [
            "APK_OVERVIEW_RESTORE depth=0", "OVERVIEW_RETURN", "APK_OVERVIEW_RESUMED depth=0", "PARENT_RESTORED"]
    if name in ("shade", "home_controls") or (mode == "draft" and index == len(DRAFT) - 2):
        return ["SHADE opened"]
    if name == "back":
        return ["EDGE_BACK", "SHADE closed"]
    if name == "home_back":
        return ["SHADE closed"]
    if name == "copied":
        return ["CALC_COPY verified=1"]
    return []


def proof(text, pid, closed, mode):
    plan = steps(mode)
    if closed.get("touches") != str(len(plan)):
        return False
    keys = 11 if mode == "draft" else 0
    if (re.findall(r"^APK_KEY_FRAME seq=\d+ events=(\d+)$", text, re.M)
            != [str(i+1) for i in range(keys)]
            or re.findall(r"^APK_KEYBOARD events=(\d+) display=0$", text, re.M) != ([str(keys)] if keys else [])):
        return False
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    rows = text.splitlines()
    downs = [i for i, row in enumerate(rows) if row.startswith("APK_POINTER ")]
    if len(downs) != 2*len(plan):
        return False
    last_seq = 0
    for i, (name, points, screen) in enumerate(plan, 1):
        down, up = downs[2*i-2:2*i]
        for action, at, point in ((0, down, points[:2]), (1, up, points[-2:])):
            if rows[at] != f"APK_POINTER action={action} x={point[0]} y={point[1]}":
                return False
        segment = rows[up+1:downs[2*i] if 2*i < len(downs) else len(rows)]
        key_events = [int(m[1]) for line in segment if (m := re.fullmatch(r"APK_KEY_FRAME seq=\d+ events=(\d+)", line))]
        if mode == "draft":
            expected_keys = [7] if points == (602, 798) else [8, 9, 10, 11] if name == "returned" else []
            if key_events != expected_keys:
                return False
        events = []
        expected = _events(mode, name, screen, i)
        acknowledged = False
        seq = 0
        for line in segment:
            if line.startswith(("APK_OVERVIEW_", "APK_MOVE_TO_BACK ")):
                events.append(line)
            elif line.startswith("APK_FRAME "):
                match = re.fullmatch(rf"APK_FRAME seq=(\d+) touches={i}", line)
                if match:
                    seq = int(match[1])
                    if not screen and events == expected:
                        acknowledged = True
            elif line.startswith(prefix):
                label = line[len(prefix):]
                frame = re.fullmatch(r"([A-Z]+)_FRAME seq=(\d+)", label)
                if frame:
                    if frame[1] == screen and int(frame[2]) == seq and events == expected:
                        acknowledged = True
                elif label.startswith(("PARENT_", "OVERVIEW_", "SHADE ", "EDGE_BACK", "CALC_COPY ", "HOME_PARK")):
                    events.append(label)
            elif line.startswith("APK_ACTIVITY_FINISH ") and screen == "FINISH":
                acknowledged = events == expected
        if not acknowledged or events != expected:
            return False
        if screen != "FINISH":
            if not last_seq < seq <= int(closed["frames"]):
                return False
            last_seq = seq
    return (text.count("\nAPK_MOVE_TO_BACK ") == 1 and text.count("\nAPK_OVERVIEW_PARK ") ==
            text.count("\nAPK_OVERVIEW_RESTORE ") == (3 if mode == "draft" else 1))


def screens(images, mode):
    def area(name, left, top, right, bottom):
        pixels = images[name]
        return b"".join(pixels[y*2160+left*3:y*2160+right*3] for y in range(top, bottom))

    dock = lambda name: area(name, 32, 1352, 688, 1535)
    # The clock hand changes between captures across a minute boundary,
    # and the calendar tile at midnight. Still compare the labels, icon
    # surrounds, both right-hand shortcuts and the entire dock exactly.
    def shortcuts(name):
        return (area(name, 80, 518, 640, 660) + area(name, 338, 420, 640, 518)
                + area(name, 185, 420, 220, 518))
    if (dock("home") != dock("home_back") or shortcuts("home") != shortcuts("home_back")
            or shortcuts("home") == shortcuts("home_controls") or dock("home") == dock("returned")):
        return False
    if mode == "apk":
        # A clock or cursor may change. Require a meaningful stationary body,
        # with both a distinct task preview and an actual return to that app.
        a = area("activity", 24, 170, 696, 1370)
        b = area("returned", 24, 170, 696, 1370)
        sample = a[::21]
        return (len(set(sample)) >= 3 and dock("dock") == dock("home") != dock("recent")
                and shortcuts("home") != shortcuts("recent") and shortcuts("home") != shortcuts("activity")
                and sum(x != y for x, y in zip(sample, b[::21])) <= len(sample)//20)
    draft = lambda name: area(name, 84, 323, 153, 380)
    # Ignore the blinking insertion bars after "alpine" and "alpine42".
    # Both glyphs fall strictly between these two x positions.
    result = lambda name: area(name, 191, 330, 229, 377)
    return (draft("activity") != draft("draft")
            and all(draft(n) == draft("draft") for n in ("cancelled", "back", "resumed", "returned", "pasted"))
            and result("pasted") == result("reference") != result("returned") == result("undo")
            and shortcuts("shade") != shortcuts("back") == shortcuts("draft")
            and dock("home_again") == dock("home") and shortcuts("overview") != shortcuts("home")
            and area("calculator", 60, 260, 660, 364) != area("product", 60, 260, 660, 364)
            and area("product", 460, 399, 655, 464) != area("copied", 460, 399, 655, 464)
            and area("from_shade", 181, 521, 242, 547) == area("overview", 181, 521, 242, 547)
            and area("from_shade", 250, 521, 275, 547) != area("overview", 250, 521, 275, 547))


def review(folder, text, mode):
    closed = parse_marker(text, "APK_SCREEN_CLOSED")
    end = parse_marker(text, "APK_PROCESS_END")
    if not closed or not end or not proof(text, end["pid"], closed, mode):
        raise ValueError("Missing task callbacks or Home input")
    captures = {name: capture_pixels(folder / (name + ".png")) for name in names(mode)}
    if not screens(captures, mode):
        raise ValueError("The Home and app captures disagree")
    return {name + ".png" for name in captures}
