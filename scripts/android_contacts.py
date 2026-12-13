"""Foreground navigation of the signed Contacts APK from the local SDK."""
import re
import time

from mobile_ui_qmp import key_press, tap

PACKAGE = "com.google.android.contacts"
COMPONENT = "com.android.contacts.activities.PeopleActivity"
EXPECTED = "2b0d72b6af32a99074bf09e0c331c6179619b5aeb0e9d790dfec8734f1ddba22"
SIGNER = "609c2be652b16855743e427399d3b05ff57a82b09709bbb1dc3a9890a6dad478"
TABS = (("organize", 528), ("contacts", 190))
Y = 1514
SEARCH = (275, 64)
EXAMPLE = dict(count=3, rows=9, sha256="0375d77b83c362d4ffa7f195768e9cbd4609da9b0f4c82d0a86ef924884876a0")
KEYS = ("a", "d", "a", "backspace", "backspace", "backspace")


def eligible(package):
    return (package.get("package") == PACKAGE and package.get("launcher") == COMPONENT
            and package.get("sha256") == EXPECTED and package.get("signer_sha256") == SIGNER
            and package.get("explicit_main") is True and package.get("locale") == "zh-CN"
            and package.get("screen") == "capture" and package.get("temporary_contacts") == 1
            and not any(package.get(k) for k in ("split_apks", "configuration_splits", "split_count", "flow")))


def proof(package, text, pid, closed):
    positions = [(x, Y) for _, x in TABS]
    trace = package.get("contact_search", False)
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message="
    if trace:
        if trace is not True or package.get("vcard") != EXAMPLE or not search_proof(text, prefix):
            return False
        positions.append(SEARCH)
    if not eligible(package) or closed.get("touches") != str(len(positions)):
        return False
    ready = prefix + "PREVIEW_CONTACTS_READY grants=7 initial=" + str(package.get("vcard", {}).get("count", 0))
    if text.splitlines().count(ready) != 1:
        return False
    last = count = phase = 0
    visible = False
    for row in text.splitlines():
        if row.startswith("APK_POINTER "):
            if count >= len(positions) or (not phase and not visible):
                return False
            if row != f"APK_POINTER action={phase} x={positions[count][0]} y={positions[count][1]}":
                return False
            if phase:
                count += 1
                visible = False
            phase ^= 1
        elif row.startswith("APK_FRAME "):
            frame = re.fullmatch(rf"APK_FRAME seq=([1-9]\d*) touches={count}", row)
            if not frame or int(frame[1]) <= last:
                return False
            last = int(frame[1])
            visible = True
    return count == len(positions) and visible and str(last) == closed.get("frames")


def search_proof(text, prefix):
    keys = list(re.finditer(r"^APK_KEY_FRAME seq=(\d+) events=(\d+)$", text, re.M))
    if len(keys) != len(KEYS) or any(int(k[2]) != n for n, k in enumerate(keys, 1)):
        return False
    start = text.find(f"APK_POINTER action=1 x={SEARCH[0]} y={SEARCH[1]}\n")
    if not 0 <= start < text.find(prefix + "PREVIEW_EDITOR_CONNECTED display=0\n") < keys[0].start():
        return False
    if prefix + "PREVIEW_BOOK_DIRECTORIES personal=1 managed=0" not in text[start:keys[0].start()].splitlines():
        return False
    last = start
    for event in keys:
        at = text.find(f"APK_FRAME seq={event[1]} touches=3\n", last)
        if not last < at < event.start():
            return False
        last = event.start()
    query = prefix + "PREVIEW_BOOK_QUERY table=contacts filtered="
    keyboard = [line for line in text.splitlines() if line.startswith("APK_KEYBOARD ")]
    return (query + "0 rows=3" in text[:start].splitlines()
            and query + "1 rows=1" in text[keys[1].end():keys[3].start()].splitlines()
            and query + "1 rows=3" in text[keys[3].end():text.find("APK_KEYBOARD ")].splitlines()
            and keyboard == [f"APK_KEYBOARD events={len(KEYS)} display=0"]
            and text.find(keyboard[0]) > keys[-1].end())


def selected(pixels, center):
    # Sample the two wings of the Material selection pill, away from the
    # icon. A loading screen cannot satisfy both the pill and body checks.
    if len(pixels) != 720 * 1600 * 3:
        raise ValueError("Invalid Contacts capture")
    for x in (center - 39, center + 39):
        offsets = [(row * 720 + x) * 3 for row in range(Y - 10, Y + 11)]
        if sum(pixels[i + 2] - pixels[i] >= 21 for i in offsets) < 17:
            return False
    return True


def matches(pixels, center):
    other = TABS[1][1] if center == TABS[0][1] else TABS[0][1]
    return (selected(pixels, center) and not selected(pixels, other)
            and sum(b < 148 for b in pixels[120*2160:1350*2160:12]) > 500)


def body_difference(a, b):
    return sum(abs(x - y) > 25 for x, y in zip(a[120*2160:1350*2160:12], b[120*2160:1350*2160:12]))


def search_screens(first, opened, filtered, cleared):
    # Pinned SDK build and geometry. Check each sample avatar, one visible
    # result with a label, and the empty area below it. Ignore cursor blink.
    if any(len(p) != 720 * 1600 * 3 for p in (first, opened, filtered, cleared)):
        return False

    def ink(pixels, left, right, top, bottom):
        return sum(red < 148 for y in range(top, bottom)
                   for red in pixels[y*2160+left*3:y*2160+right*3:3])

    def empty(pixels):
        return (ink(pixels, 90, 267, 24, 107) > 1000
                and ink(pixels, 0, 720, 143, 1350) < 50)

    return (all(ink(first, 55, 159, y-60, y+60) > 150 for y in (375, 550, 730))
            and empty(opened) and empty(cleared)
            and 250 < ink(filtered, 90, 267, 24, 107) < 900
            and ink(filtered, 48, 161, 170, 265) > 150
            and ink(filtered, 175, 456, 170, 265) > 600
            and ink(filtered, 0, 720, 282, 1350) < 50)


def navigate(qmp, read, grab, first, deadline, package):
    if not eligible(package) or not matches(first, TABS[1][1]):
        raise RuntimeError("Missing Contacts list or wrong SDK application")
    for count, (name, x) in enumerate(TABS, 1):
        start = len(read())
        tap(qmp, x, Y)
        until = min(deadline, time.monotonic() + 32)
        while time.monotonic() < until:
            events = read()[start:]
            if any(m in events for m in ("FATAL EXCEPTION", "PREVIEW_EXCEPTION ", "kernel panic:", "APK_SESSION_FAILED")):
                raise RuntimeError("Contacts failed while opening " + name)
            if re.search(rf"^APK_FRAME seq=\d+ touches={count}$", events, re.M):
                pixels = grab(name)
                if matches(pixels, x):
                    changed = body_difference(first, pixels)
                    if (count == 1 and changed > 1200) or (count == 2 and changed < 400):
                        time.sleep(1)
                        final = grab(name)
                        if matches(final, x) and body_difference(final, pixels) < 400:
                            break
            time.sleep(0.6)
        else:
            raise TimeoutError("Missing Contacts tab or visible content for " + name)
    if package.get("contact_search"):
        if package.get("vcard") != EXAMPLE:
            raise ValueError("Contact search is limited to the fictional fixture")
        search(qmp, read, grab, first, deadline)


def search(qmp, read, grab, first, deadline):
    def wait(offset, pattern):
        until = min(time.monotonic() + 14, deadline)
        while time.monotonic() < until:
            part = read()[offset:]
            if any(marker in part for marker in ("FATAL EXCEPTION", "PREVIEW_EXCEPTION ", "APK_SESSION_FAILED",
                                                  "APK_TASK_REJECTED ", "kernel panic:")):
                raise RuntimeError("Unable to continue Contacts search")
            if re.search(pattern, part, re.M):
                return
            time.sleep(0.15)
        raise TimeoutError("Contact search did not reach the expected display state")

    offset = len(read())
    tap(qmp, *SEARCH)
    wait(offset, r"^APK_FRAME seq=\d+ touches=3$")
    time.sleep(3)
    opened = grab("search")
    for n, key in enumerate(KEYS, 1):
        offset = len(read())
        key_press(qmp, key)
        wait(offset, rf"^APK_KEY_FRAME seq=\d+ events={n}$")
        if n in (3, len(KEYS)):
            time.sleep(4)
            if n == 3:
                filtered = grab("filtered")
            else:
                cleared = grab("cleared")
                if not search_screens(first, opened, filtered, cleared):
                    raise RuntimeError("Expected three contacts, one search result and an empty search box")
