"""Drive the notebook through QEMU keyboard and tablet events."""
import re
import time

from mobile_ui_qmp import tap

# Type "Bndroid", newline, "43", backspace, "2".
KEYS = ("B", "n", "d", "r", "o", "i", "d", "ret", "4", "3", "backspace", "2")
SPLIT = 7
COPY = ("ctrl+a", "ctrl+c", "ctrl+a", "backspace", "ctrl+v")
CUT = ("ctrl+a", "ctrl+x", "ctrl+v", "ctrl+z", "ctrl+y")
CLIP_KEYS = KEYS[:SPLIT] + COPY + KEYS[SPLIT:] + CUT
CLIP_STEPS = {len(CLIP_KEYS) - 5: "typed", len(CLIP_KEYS) - 3: "cut",
              len(CLIP_KEYS) - 2: "pasted", len(CLIP_KEYS) - 1: "undone"}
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


def editor_proof(text, pid, frames, clipboard=False):
    keys = list(re.finditer(r"^APK_KEY_FRAME seq=(\d+) events=(\d+)$", text, re.MULTILINE))
    count = len(CLIP_KEYS if clipboard else KEYS)
    if len(keys) != count or [int(k[2]) for k in keys] != list(range(1, count + 1)):
        return False
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-notes message="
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


def database_proof(text, pid):
    rows = re.findall(r"^APK_PRIVATE_IO pid=(\d+) locks=(\d+) shared_maps=(\d+)$", text, re.MULTILINE)
    return len(rows) == 1 and rows[0][0] == pid and int(rows[0][1]) > 0 and int(rows[0][2]) > 0


def text_lines(pixels):
    # The frozen 320 dpi notebook has a blinking caret immediately after
    # "42". Exclude its four columns, the action buttons and the status.
    if len(pixels) != 720 * 1600 * 3:
        raise ValueError("Unexpected notebook framebuffer extent")
    # Exclude the caret after the one-line first revision as well.
    first = b"".join(pixels[y*2160 + 80*3:y*2160 + 217*3] for y in range(323, 380))
    second = b"".join(pixels[y*2160 + 80*3:y*2160 + 123*3] for y in range(386, 435))
    return first, second


def verify_text(regions):
    typed = regions["typed"]
    previous = regions["previous"]
    if (any(regions[name] != typed for name in ("saved", "restored", "latest"))
            or any(a == b for a, b in zip(typed, regions["cleared"]))
            or previous != regions["first"] or previous[0] != typed[0]
            or previous[1] != regions["cleared"][1]):
        raise RuntimeError("Guest text regions do not match both saved notebook versions")
    if "cut" in regions and (regions["cut"] != regions["cleared"] or regions["undone"] != regions["cut"]
                             or regions["pasted"] != typed):
        raise RuntimeError("Guest clipboard, undo or redo did not match the editor")


def edit(qmp, read, grab, deadline):
    def wait(pattern, offset):
        limit = min(deadline, time.monotonic() + 12)
        while time.monotonic() < limit:
            text = read()[offset:]
            if any(key in text for key in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED", "NOTE_DATABASE_ERROR")):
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

    def click(touch):
        control, action, details = ACTIONS[touch - 1]
        offset = len(read())
        tap(qmp, *controls[control])
        wait(prefix + rf"bndroid-notes message=NOTE_{action.upper()}{details}$.*?^APK_FRAME seq=\d+ touches={touch}$",
             offset)
        if touch == 2:
            wait(prefix + "bndroid-notes message=" + CLIP_CLEARED + "$", offset)
        regions[action] = text_lines(grab(action))

    for count, key in enumerate(CLIP_KEYS, 1):
        if count == SPLIT + 1:
            click(1)
        offset = len(read())
        combo = (["shift"] if key.isupper() else []) + key.lower().split("+")
        for down in (True, False):
            qmp.input_events([{"type": "key", "data": {"down": down,
                               "key": {"type": "qcode", "data": code}}}
                              for code in (combo if down else reversed(combo))])
        wait(rf"^APK_KEY_FRAME seq=\d+ events={count}$", offset)
        if count == 1 and not re.search(prefix + "bndroid-preview message=PREVIEW_EDITOR_CONNECTED display=0$",
                                        read(), re.MULTILINE):
            raise RuntimeError("The focused editor has no Android input connection")
        if key in ("ctrl+c", "ctrl+x"):
            step = CLIP_COPIED if key == "ctrl+c" else CLIP_CUT
            wait(prefix + "bndroid-notes message=" + step + "$", offset)
        if count in CLIP_STEPS:
            label = CLIP_STEPS[count]
            regions[label] = text_lines(grab(label))
    for touch in range(2, len(ACTIONS) + 1):
        click(touch)
    verify_text(regions)
