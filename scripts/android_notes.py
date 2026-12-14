"""Drive the notebook through QEMU keyboard and tablet events."""
import re
import time

from mobile_ui_qmp import key_press, tap

# Type "Bndroid", newline, "43", backspace, "2".
KEYS = ("B", "n", "d", "r", "o", "i", "d", "ret", "4", "3", "backspace", "2")
SPLIT = 7
COPY = ("ctrl+a", "ctrl+c", "ctrl+a", "backspace", "ctrl+v")
CUT = ("ctrl+a", "ctrl+x", "ctrl+v", "ctrl+z", "ctrl+y")
CLIP_KEYS = KEYS[:SPLIT] + COPY + KEYS[SPLIT:] + CUT
CLIP_STEPS = {len(CLIP_KEYS) - 5: "typed", len(CLIP_KEYS) - 3: "cut",
              len(CLIP_KEYS) - 2: "pasted", len(CLIP_KEYS) - 1: "undone"}
# Cancel one composition, then page out and back before committing the phrase.
COMPOSE = ("f2", "n", "i", "x", "backspace", "esc", "n", "i", "h", "a", "o",
           "right", "left", "1", "f2")
PINYIN_KEYS = CLIP_KEYS[:-len(CUT)] + COMPOSE + CUT
PINYIN_STEPS = {n + len(COMPOSE): label for n, label in CLIP_STEPS.items()}
PINYIN_STEPS[len(PINYIN_KEYS) - len(CUT) - 2] = "pinyin"
CLIP_READY = "NOTE_CLIP_READY unicode=1 html_rejected=1 empty=1"
CLIP_COPIED = "NOTE_CLIP_COPIED changes=1"
CLIP_CUT = "NOTE_CLIP_CUT changes=2"
CLIP_CLEARED = "NOTE_CLIP_CLEARED changes=3"
ACTIONS = (("save", "first", " version=1 total=1"),
           ("save", "saved", " version=2 total=2"),
           ("clear", "cleared", ""),
           ("restore", "restored", " version=2 total=2"),
           ("previous", "previous", " version=1 total=2"),
           ("next", "latest", " version=2 total=2"))
DATABASE = "NOTE_SQLITE_OK wal=1 reopen=1 rollback=1 integrity=1 versions=2"


def entry_keys(clipboard, pinyin):
    return PINYIN_KEYS if pinyin else CLIP_KEYS if clipboard else KEYS


def editor_proof(text, pid, frames, clipboard=False, pinyin=False, touch=False, search=False, multilingual=False):
    if touch:
        from android_touch_keys import touch_proof
        if not pinyin or not touch_proof(text, pid, frames, search, multilingual):
            return False
        # A second composition uses only the tablet, after the verified
        # keyboard and SQLite steps. Keep historical keyboard counts stable.
        text = text[:text.index("APK_POINTER action=0 ", text.index(DATABASE))]
    keys = list(re.finditer(r"^APK_KEY_FRAME seq=(\d+) events=(\d+)$", text, re.MULTILINE))
    count = len(entry_keys(clipboard, pinyin))
    if len(keys) != count or [int(k[2]) for k in keys] != list(range(1, count + 1)):
        return False
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-notes message="
    if pinyin:
        prefix_ime = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PINYIN_"
        start = len(CLIP_KEYS) - len(CUT)
        expected = ((0, "MODE enabled=1"), (COMPOSE.index("esc"), "CANCEL"),
                    (COMPOSE.index("1"), "COMMIT"), (len(COMPOSE) - 1, "MODE enabled=0"))
        markers = list(re.finditer(r"^ANDROID_LOG pid=\d+ .*?message=PREVIEW_PINYIN_.*$", text, re.MULTILINE))
        if not clipboard or len(markers) != len(expected):
            return False
        for marker, (pos, action) in zip(markers, expected):
            if (marker[0] != prefix_ime + action or
                    not keys[start + pos - 1].start() < marker.start() < keys[start + pos].start()):
                return False
    if clipboard:
        expected = [CLIP_READY, CLIP_COPIED, CLIP_CUT, CLIP_CLEARED]
        markers = list(re.finditer(r"^ANDROID_LOG pid=\d+ .*? tag=bndroid-notes message=NOTE_CLIP_.*$",
                                   text, re.MULTILINE))
        if [m[0] for m in markers] != [prefix + step for step in expected]:
            return False
        ready, copied, cut, cleared = [m.start() for m in markers]
        if not (ready < keys[0].start() and keys[SPLIT].start() < copied < keys[SPLIT + 2].start()
                and keys[-5].start() < cut < keys[-3].start()
                and text.find(prefix + "NOTE_SAVED") < cleared < text.find(prefix + "NOTE_CLEARED")):
            return False
    sequence = [(k.start(), int(k[1])) for k in keys[:SPLIT]]
    for index, (_, label, details) in enumerate(ACTIONS, 1):
        line = prefix + "NOTE_" + label.upper() + details
        if text.splitlines().count(line) != 1:
            return False
        offset = text.index(line)
        picture = re.compile(rf"^APK_FRAME seq=(\d+) touches={index}$", re.MULTILINE).search(text, offset)
        if not picture or offset <= sequence[-1][0]:
            return False
        sequence.append((picture.start(), int(picture[1])))
        if index == 1:
            sequence.extend((k.start(), int(k[1])) for k in keys[SPLIT:])
    if text.splitlines().count(prefix + DATABASE) != 1 or "NOTE_DATABASE_ERROR" in text:
        return False
    if not offset < text.index(prefix + DATABASE) < sequence[-1][0]:
        return False
    return all(start < end and 1 <= a < b <= frames
               for (start, a), (end, b) in zip([(-1, 1)] + sequence, sequence))


def toast_proof(text, pid, frames):
    """Correlate both Toast.Callback pairs with their accepted scanout frames."""
    if any(error in text for error in ("APK_TOAST_CALLBACK_FAILED", "APK_NOTIFICATION_UNSUPPORTED")):
        return False
    owner = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag="
    note = owner + "bndroid-notes message="
    preview = owner + "bndroid-preview message="
    events = [line for line in text.splitlines() if any(label in line for label in
              ("NOTE_NOTIFICATIONS_", "PREVIEW_TOAST_", "NOTE_TOAST_", "APK_TOAST_HIDE "))]
    if len(events) != 11 or events[0] != note + "NOTE_NOTIFICATIONS_DISABLED":
        return False
    ordered = [events[0]]
    last = 0
    for i, cause in enumerate(("cancel", "timeout"), 1):
        _, action, details = ACTIONS[i - 1]
        ordered.append(note + "NOTE_" + action.upper() + details)
        start = 1 + (i - 1) * 5
        presented, shown, removed, reason, hidden = events[start:start + 5]
        if (shown != note + f"NOTE_TOAST_SHOWN version={i}"
                or hidden != note + f"NOTE_TOAST_HIDDEN version={i}"):
            return False
        elapsed = re.fullmatch(rf"APK_TOAST_HIDE id={i} reason={cause} elapsed_ms=(\d+)", reason)
        if not elapsed or int(elapsed[1]) < (900 if i == 1 else 2000):
            return False
        for event, visible in ((presented, 1), (removed, 0)):
            match = re.fullmatch(re.escape(preview) + rf"PREVIEW_TOAST_FRAME seq=(\d+) visible={visible}", event)
            if not match or not last < int(match[1]) <= frames:
                return False
            last = int(match[1])
            ordered.extend([f"APK_FRAME seq={last} touches={i}", event])
            ordered.extend([shown] if visible else [reason, hidden])
    ordered.append(note + "NOTE_CLEARED")
    return [line for line in text.splitlines() if line in ordered] == ordered


def verify_toast(visible, hidden):
    # Only the pill and its lettering intersect this part of the empty editor.
    if len(visible) != 720 * 1600 * 3 or len(hidden) != len(visible):
        raise ValueError("Unexpected toast framebuffer extent")
    offsets = [2160 * y + 3 * x for y in range(1172, 1234) for x in range(270, 450)]
    if (sum(hidden[p] - visible[p] > 100 for p in offsets) < 7000
            or sum(visible[p] > 220 for p in offsets) < 100):
        raise RuntimeError("Missing notebook toast background or lettering")


def database_proof(text, pid):
    rows = re.findall(r"^APK_PRIVATE_IO pid=(\d+) locks=(\d+) shared_maps=(\d+)(?: private_maps=\d+)?$", text, re.MULTILINE)
    return len(rows) == 1 and rows[0][0] == pid and int(rows[0][1]) > 0 and int(rows[0][2]) > 0


def text_lines(pixels, pinyin=False):
    # The frozen 320 dpi notebook has a blinking caret immediately after
    # "42". Exclude its four columns, the action buttons and the status.
    if len(pixels) != 720 * 1600 * 3:
        raise ValueError("Unexpected notebook framebuffer extent")
    # The empty editor also blinks at x=80..83. Exclude that stripe
    # and the caret after the one-line first revision.
    # On the first CJK commit the next line's cursor starts at y=374
    # (x=203..206), above the glyphs. It must not leak into line one.
    first = b"".join(pixels[y*2160 + 84*3:y*2160 + 217*3] for y in range(323, 374))
    second = b"".join(pixels[y*2160 + 80*3:y*2160 + 123*3] for y in range(386, 435))
    if pinyin:
        hanzi = b"".join(pixels[y*2160 + 132*3:y*2160 + 199*3] for y in range(386, 435))
        return first, second, hanzi
    return first, second


def verify_text(regions):
    typed = regions["typed"]
    previous = regions["previous"]
    if (any(regions[name] != typed for name in ("saved", "restored", "latest"))
            or any(a == b for a, b in zip(typed, regions["cleared"]))
            or previous != regions["first"] or previous[0] != typed[0]
            or (regions["cleared"] != regions["initial"] if "initial" in regions
                else previous[1:] != regions["cleared"][1:])):
        raise RuntimeError("Guest text regions do not match both saved notebook versions")
    if "cut" in regions and (regions["cut"] != regions["cleared"] or regions["undone"] != regions["cut"]
                             or regions["pasted"] != typed):
        raise RuntimeError("Guest clipboard, undo or redo did not match the editor")
    if "pinyin" in regions:
        # The CJK font raises the line height on commit. Compare preedit
        # with the same ASCII-only layout, before F2 changed the overlay.
        before = regions["digits"]
        if (regions["pinyin"] != before or before[0] != typed[0]
                or before[1] == previous[1] or before[2] != previous[2]):
            raise RuntimeError("Uncommitted pinyin changed the notebook text")


def verify_pinyin(pixels):
    # A matching strip, selected candidate and contrasting text from one palette.
    from android_key_colors import PALETTES
    if len(pixels) != 720 * 1600 * 3:
        raise ValueError("Unexpected pinyin framebuffer extent")

    def count(x0, y0, x1, y1, rgb):
        return sum(pixels[y*2160 + x0*3:y*2160 + x1*3].count(rgb) for y in range(y0, y1))

    if not any(count(40, 1410, 680, 1470, palette.strip) >= 28000
               and count(40, 1484, 146, 1550, palette.selected) >= 4300
               and count(70, 1496, 150, 1540, palette.selected_ink) >= 200
               for palette in PALETTES):
        raise RuntimeError("Missing pinyin candidate bar or first candidate")


def edit(qmp, read, grab, deadline, pinyin=False, touch=False, search=False, multilingual=False, initial=None, ime=False):
    def wait(pattern, offset):
        limit = min(deadline, time.monotonic() + 12)
        while time.monotonic() < limit:
            text = read()[offset:]
            if any(key in text for key in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED", "NOTE_DATABASE_ERROR", "NOTE_SEARCH_FAILED")):
                raise RuntimeError("Notebook stopped during input")
            if re.search(pattern, text, re.MULTILINE | re.DOTALL):
                return
            time.sleep(0.05)
        raise TimeoutError("Notebook input did not reach the screen")

    text = read()
    owners = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=3 tag=AndroidRuntime "
                        r"message=Calling main entry android\.app\.ActivityThread *$", text, re.MULTILINE)
    if len(owners) != 1:
        raise RuntimeError("Missing unique ActivityThread")
    prefix = rf"^ANDROID_LOG pid={owners[0]} buffer=0 priority=4 tag="
    matches = re.findall(prefix + r"bndroid-preview message=PREVIEW_CONTROL id=(save|clear|restore|previous|next) "
                         r"x=(\d+) y=(\d+)$", text, re.MULTILINE)
    controls = {name: (int(x), int(y)) for name, x, y in matches}
    if (len(matches) != 5 or set(controls) != {key for key, _, _ in ACTIONS}
            or any(not 0 <= x < 720 or not 0 <= y < 1600 for x, y in controls.values())):
        raise RuntimeError("Expected five notebook controls")
    regions = {}
    # A localized placeholder can wrap onto the second line. Compare the
    # cleared editor with the original empty editor, including its own hint.
    if initial is not None:
        regions["initial"] = text_lines(initial, pinyin)

    def click(touch):
        control, action, details = ACTIONS[touch - 1]
        offset = len(read())
        tap(qmp, *controls[control])
        wait(prefix + rf"bndroid-notes message=NOTE_{action.upper()}{details}$.*?^APK_FRAME seq=\d+ touches={touch}$",
             offset)
        if touch == 2:
            wait(prefix + "bndroid-notes message=" + CLIP_CLEARED + "$", offset)
        if control == "save":
            wait(prefix + rf"bndroid-notes message=NOTE_TOAST_SHOWN version={touch}$", offset)
            if touch == 2:
                visible = grab("toast")
            wait(prefix + rf"bndroid-notes message=NOTE_TOAST_HIDDEN version={touch}$", offset)
        pixels = grab(action)
        if touch == 2:
            verify_toast(visible, pixels)
        regions[action] = text_lines(pixels, pinyin)

    steps = PINYIN_STEPS if pinyin else CLIP_STEPS
    for count, key in enumerate(entry_keys(True, pinyin), 1):
        if count == SPLIT + 1:
            click(1)
        offset = len(read())
        key_press(qmp, key)
        wait(rf"^APK_KEY_FRAME seq=\d+ events={count}$", offset)
        if count == 1 and not re.search(prefix + "bndroid-preview message=PREVIEW_EDITOR_CONNECTED display=0$",
                                        read(), re.MULTILINE):
            raise RuntimeError("The focused editor has no Android input connection")
        if key in ("ctrl+c", "ctrl+x"):
            step = CLIP_COPIED if key == "ctrl+c" else CLIP_CUT
            wait(prefix + "bndroid-notes message=" + step + "$", offset)
        if pinyin and count == len(CLIP_KEYS) - len(CUT):
            regions["digits"] = text_lines(grab("digits", save=False), True)
        if count in steps:
            label = steps[count]
            pixels = grab(label)
            if label == "pinyin":
                verify_pinyin(pixels)
            regions[label] = text_lines(pixels, pinyin)
    for touch in range(2, len(ACTIONS) + 1):
        click(touch)
    verify_text(regions)
    if touch:
        from android_touch_keys import type_on_screen
        type_on_screen(qmp, read, grab, wait, owners[0], multilingual)
    if search:
        from android_note_search import restore
        restore(qmp, read, grab, wait, owners[0], regions["first"], multilingual, ime)
