"""Foreground navigation of the signed Contacts APK from the local SDK."""
import hashlib
import re
import time

from mobile_ui_qmp import key_press, tap

PACKAGE = "com.google.android.contacts"
COMPONENT = "com.android.contacts.activities.PeopleActivity"
CARD_COMPONENT = "com.google.android.apps.contacts.quickcontact.QuickContactActivity"
EXPECTED = "2b0d72b6af32a99074bf09e0c331c6179619b5aeb0e9d790dfec8734f1ddba22"
SIGNER = "609c2be652b16855743e427399d3b05ff57a82b09709bbb1dc3a9890a6dad478"
TABS = (("organize", 528), ("contacts", 190))
Y = 1514
SEARCH = (275, 64)
CLOSE_SEARCH = (48, 64)
FIRST_ROW = (267, 375)
EXAMPLE = dict(count=3, rows=9, sha256="0375d77b83c362d4ffa7f195768e9cbd4609da9b0f4c82d0a86ef924884876a0")
KEYS = ("a", "d", "a", "backspace", "backspace", "backspace")


def card_wire():
    from android_entry import encode
    return encode("view", "content://com.android.contacts/contacts/1", "vnd.android.cursor.item/contact")


def card_capture(package):
    from android_entry import receipt
    return (package.get("package") == PACKAGE and package.get("launcher") == CARD_COMPONENT
            and package.get("entry_intent") == receipt(card_wire())
            and package.get("sha256") == EXPECTED and package.get("signer_sha256") == SIGNER
            and package.get("screen") == "capture" and package.get("locale") == "zh-CN"
            and package.get("temporary_contacts") == 1 and package.get("vcard") == EXAMPLE
            and not any(package.get(k) for k in ("split_count", "flow", "contacts_demo")))


# The same three text regions in the reviewed list-to-detail capture and
# direct VIEW capture. Exclude icons, scrollbars and animated background.
CARD_LABELS = (
    (210, 565, 510, 643, "bc0cbde1ef2eadb2437c01cf5dd9c19c62bae10baf43ab65eba334fd587cea58"),
    (135, 946, 414, 989, "577c94174ff97638bcbce7ebf9df145a223bb4f77d8a42c43909001621ef51ae"),
    (135, 1092, 429, 1133, "96c07b402f69161b94fc9903d4df1213b26ffad9d6d7ab5697d881adbde4d4d5"),
)


def card_screen(pixels):
    if len(pixels) != 720 * 1600 * 3:
        return False
    for left, top, right, bottom, expected in CARD_LABELS:
        crop = b"".join(pixels[y * 2160 + left * 3:y * 2160 + right * 3] for y in range(top, bottom))
        if hashlib.sha256(crop).hexdigest() != expected:
            return False
    return True


def card_proof(text, pid, closed):
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message="
    record = prefix + "PREVIEW_BOOK_RECORD table=entities rows=3"
    before, found, after = text.partition(record + "\n")
    # The display broker logs only the first three untouched frames.
    # Later scanouts advance the acknowledged sequence in APK_SCREEN_CLOSED.
    frames = re.findall(r"^APK_FRAME seq=(\d+) touches=0$", before, re.M)
    return (bool(found) and prefix + "PREVIEW_INTENT kind=view " in before
            and closed.get("touches") == "0" and closed.get("frames", "").isdigit()
            and int(closed["frames"]) > max(map(int, frames), default=0)
            and "APK_POINTER " not in text and "APK_ROLE_SMS user=0 installed=0" in
            after.partition("APK_SCREEN_CLOSED ")[0].splitlines())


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
    detail = package.get("contact_detail", False)
    if "contact_detail" in package and (detail is not True or not trace or not detail_proof(text, prefix)):
        return False
    if trace:
        if trace is not True or package.get("vcard") != EXAMPLE or not search_proof(text, prefix, detail):
            return False
        positions.append(SEARCH)
        if detail:
            positions.extend((CLOSE_SEARCH, FIRST_ROW))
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


def search_proof(text, prefix, detail=False):
    keys = list(re.finditer(r"^APK_KEY_FRAME seq=(\d+) events=(\d+)$", text, re.M))
    expected = len(KEYS) + int(detail)
    if len(keys) != expected or any(int(k[2]) != n for n, k in enumerate(keys, 1)):
        return False
    start = text.find(f"APK_POINTER action=1 x={SEARCH[0]} y={SEARCH[1]}\n")
    if not 0 <= start < text.find(prefix + "PREVIEW_EDITOR_CONNECTED display=0\n") < keys[0].start():
        return False
    # Directory enumeration runs on a worker and can finish after the
    # first key frame. Require it during this search, before narrowing.
    if prefix + "PREVIEW_BOOK_DIRECTORIES personal=1 managed=0" not in text[start:keys[1].start()].splitlines():
        return False
    last = start
    for event in keys:
        touches = 5 if int(event[2]) > len(KEYS) else 3
        at = text.find(f"APK_FRAME seq={event[1]} touches={touches}\n", last)
        if not last < at < event.start():
            return False
        last = event.start()
    query = prefix + "PREVIEW_BOOK_QUERY table=contacts filtered="
    keyboard = [line for line in text.splitlines() if line.startswith("APK_KEYBOARD ")]
    return (query + "0 rows=3" in text[:start].splitlines()
            and query + "1 rows=1" in text[keys[1].end():keys[3].start()].splitlines()
            and query + "1 rows=3" in text[keys[3].end():text.find("APK_KEYBOARD ")].splitlines()
            and keyboard == [f"APK_KEYBOARD events={expected} display=0"]
            and text.find(keyboard[0]) > keys[-1].end())


def role_proof(text):
    """The SDK asks about membership and then the default SMS app in details."""
    tap = f"APK_POINTER action=1 x={FIRST_ROW[0]} y={FIRST_ROW[1]}"
    before, opened, after = text.partition(tap + "\n")
    details, end, _ = after.partition("APK_SCREEN_CLOSED ")
    return bool(opened and end and "APK_ROLE_QUERY held_query=1 result=0" in before.splitlines()
                and "APK_ROLE_SMS user=0 installed=0" in details.splitlines()
                and "No service published for: role" not in text and "APK_ROLE_UNSUPPORTED " not in text)


def detail_proof(text, prefix):
    # This APK loads its quick-contact fragment inside the existing list
    # Activity. Back should restore the list without destroying the root.
    if any(line.startswith(("APK_TASK_", "APK_CONTENT_START ", "APK_ACTIVITY_BACK ")) for line in text.splitlines()):
        return False
    close = text.find(f"APK_POINTER action=1 x={CLOSE_SEARCH[0]} y={CLOSE_SEARCH[1]}\n")
    tap = text.find(f"APK_POINTER action=1 x={FIRST_ROW[0]} y={FIRST_ROW[1]}\n")
    keys = [re.search(rf"^APK_KEY_FRAME seq=(\d+) events={n}$", text, re.M) for n in (6, 7)]
    if not all(keys) or not keys[0].end() < close < tap < keys[1].start():
        return False
    fragment = text[tap:keys[1].start()]
    lines = fragment.splitlines()
    operations = [prefix + f"PREVIEW_APPSEARCH operation={op} accepted=1"
                  for op in ("initialize", "setSchema")]
    if [line for line in lines if line in operations] != operations:
        return False
    data = prefix + "PREVIEW_BOOK_RECORD table=entities rows=3"
    restored = prefix + "PREVIEW_BOOK_QUERY table=contacts filtered=0 rows=3"
    if data not in lines or restored not in lines:
        return False
    frames = [re.fullmatch(r"APK_FRAME seq=(\d+) touches=5", line)
              for line in lines[lines.index(data) + 1:lines.index(restored)]]
    return any(match and int(match[1]) < int(keys[1][1]) for match in frames)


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


def ime_proof(text, pid):
    """Acknowledge the SDK app's own request only after presenting the keyboard."""
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag="
    preview = prefix + "bndroid-preview message=PREVIEW_"
    root = f"ANDROID_LOG pid={pid} buffer=0 priority=3 tag=ViewRootImpl message=WindowInsets changed: ime:"
    tracker = prefix + "ImeTracker message=" + PACKAGE + ":"
    start = text.find(f"APK_POINTER action=1 x={SEARCH[0]} y={SEARCH[1]}\n")
    close = text.find(f"APK_POINTER action=1 x={CLOSE_SEARCH[0]} y={CLOSE_SEARCH[1]}\n")
    end = text.find(f"APK_POINTER action=0 x={FIRST_ROW[0]} y={FIRST_ROW[1]}\n")
    if not 0 <= start < close < end or "APK_INPUT_METHOD_UNSUPPORTED" in text:
        return False
    search, leaving = text[start:close], text[close:end]
    request = re.search(r"^" + re.escape(tracker) + r"([0-9a-f]+): onRequestShow at ORIGIN_CLIENT reason SHOW_SOFT_INPUT ", search, re.M)
    if not request or "onFailed at PHASE_CLIENT" in search + leaving:
        return False

    def ordered(section, *patterns):
        lines = iter(section.splitlines())
        return all(any(re.fullmatch(pattern, line.rstrip()) for line in lines) for pattern in patterns)

    if not ordered(search[request.start():], re.escape(preview + "EDITOR_CONNECTED display=0"),
                   re.escape(preview + "TOUCH_KEYS visible=1"), re.escape(root + "[0,0,0,524]"),
                   r"APK_FRAME seq=\d+ touches=3", re.escape(tracker + request[1] + ": onShown"),
                   r"APK_KEY_FRAME seq=\d+ events=1"):
        return False

    # Losing editor focus can commit the hidden insets before Contacts'
    # posted hide request runs. In that case require the same tracker id to
    # confirm ALREADY_HIDDEN inside this tap, after a real hidden frame.
    hide = re.escape(tracker) + r"([0-9a-f]+): onRequestHide at ORIGIN_CLIENT reason HIDE_SOFT_INPUT .*"
    hidden = (re.escape(preview + "TOUCH_KEYS visible=0"), re.escape(root + "null"),
              r"APK_FRAME seq=\d+ touches=4")
    if ordered(leaving, hide, *hidden):
        return True
    late = re.search("^" + hide + "$", leaving, re.M)
    return bool(late and ordered(leaving[:late.start()], *hidden)
                and ordered(leaving[late.end():],
                            re.escape(tracker + late[1] + ": onCancelled at PHASE_CLIENT_ALREADY_HIDDEN"))
                and preview + "TOUCH_KEYS visible=1" not in leaving)


def keyboard_top(pixels):
    # Restrict the search exclusion to a recognizable docked preview keyboard.
    # Older captures have the entire content area available.
    bottom = pixels[1152*2160:]
    from android_key_colors import PALETTES
    for palette in PALETTES:
        if (bottom.count(palette.key) >= 110000 and bottom.count(palette.background) >= 70000
                and bottom.count(palette.action) >= 5500):
            strip = pixels[1076*2160:1144*2160]
            return 1076 if strip.count(palette.strip) > 30000 else 1152
    return 1350


def search_screens(first, opened, filtered, cleared):
    # Pinned SDK build and geometry. Check each sample avatar, one visible
    # result with a label, and the empty area below it. Ignore cursor blink.
    if any(len(p) != 720 * 1600 * 3 for p in (first, opened, filtered, cleared)):
        return False

    def ink(pixels, left, right, top, bottom):
        return sum(red < 148 for y in range(top, bottom)
                   for red in pixels[y*2160+left*3:y*2160+right*3:3])

    end = keyboard_top(opened)
    if keyboard_top(filtered) != end or keyboard_top(cleared) != end:
        return False

    def empty(pixels):
        return (ink(pixels, 90, 267, 24, 107) > 1000
                and ink(pixels, 0, 720, 143, end) < 50)

    return (all(ink(first, 55, 159, y-60, y+60) > 150 for y in (375, 550, 730))
            and empty(opened) and empty(cleared)
            and 250 < ink(filtered, 90, 267, 24, 107) < 900
            and ink(filtered, 48, 161, 170, 265) > 150
            and ink(filtered, 175, 456, 170, 265) > 600
            and ink(filtered, 0, 720, 282, end) < 50)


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
        if package.get("contact_detail"):
            visit(qmp, read, grab, first, deadline)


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
    wait(offset, r"message=PREVIEW_EDITOR_CONNECTED display=0$")
    search_start = offset
    time.sleep(3)
    opened = grab("search")
    for n, key in enumerate(KEYS, 1):
        offset = len(read())
        key_press(qmp, key)
        wait(offset, rf"^APK_KEY_FRAME seq=\d+ events={n}$")
        if n == 1:
            wait(search_start, r"message=PREVIEW_BOOK_DIRECTORIES personal=1 managed=0$")
        if n in (3, len(KEYS)):
            time.sleep(4)
            if n == 3:
                filtered = grab("filtered")
            else:
                cleared = grab("cleared")
                if not search_screens(first, opened, filtered, cleared):
                    raise RuntimeError("Expected three contacts, one search result and an empty search box")


def detail_screen(first, pixels):
    if len(pixels) != 720 * 1600 * 3:
        return False
    # A blank window, tab switch or progress indicator is insufficient.
    return (not selected(pixels, TABS[1][1]) and body_difference(first, pixels) > 1500
            # Name, phone and email appear asynchronously in this pinned APK.
            and all(sum(v < 148 for v in pixels[start*2160:end*2160:12]) > 320
                    for start, end in ((555, 650), (930, 1045), (1080, 1199))))


def visit(qmp, read, grab, first, deadline):
    def wait_for(offset, marker, name, check):
        until = min(time.monotonic() + 32, deadline)
        while time.monotonic() < until:
            part = read()[offset:]
            if any(s in part for s in ("FATAL EXCEPTION", "PREVIEW_EXCEPTION ", "kernel panic:",
                                       "APK_TASK_REJECTED ", "APK_TASK_SCHEDULE_FAILED", "APK_SESSION_FAILED")):
                raise RuntimeError("Contacts failed while opening " + name)
            if re.search(marker, part, re.M):
                pixels = grab(name)
                if check(pixels):
                    time.sleep(1.0)
                    stable = grab(name)
                    if check(stable) and body_difference(pixels, stable) < 300:
                        return
            time.sleep(0.5)
        grab(name)
        raise TimeoutError("Missing Contacts content for " + name)

    def restored(pixels):
        return matches(pixels, TABS[1][1]) and body_difference(first, pixels) < 400

    offset = len(read())
    tap(qmp, *CLOSE_SEARCH)
    wait_for(offset, r"^APK_FRAME seq=\d+ touches=4$", "list", restored)
    offset = len(read())
    tap(qmp, *FIRST_ROW)
    wait_for(offset, r"PREVIEW_BOOK_(?:RECORD|QUERY) table=entities (?:filtered=0 )?rows=3$",
             "detail", lambda p: detail_screen(first, p))
    offset = len(read())
    key_press(qmp, "esc")
    wait_for(offset, r"^APK_KEY_FRAME seq=\d+ events=7$", "returned", restored)
