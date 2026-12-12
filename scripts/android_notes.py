"""Drive the notebook through QEMU keyboard and tablet events."""
import re
import time

from mobile_ui_qmp import tap

# Type "Bndroid", newline, "43", backspace, "2".
KEYS = ("B", "n", "d", "r", "o", "i", "d", "ret", "4", "3", "backspace", "2")
ACTIONS = (("save", "saved"), ("clear", "cleared"), ("restore", "restored"))


def editor_proof(text, pid, frames):
    seen = [(int(seq), int(events)) for seq, events in
            re.findall(r"^APK_KEY_FRAME seq=(\d+) events=(\d+)$", text, re.MULTILINE)]
    if len(seen) != len(KEYS):
        return False
    previous = 1
    for count, (seq, events) in enumerate(seen, 1):
        if not previous < seq <= frames or count != events:
            return False
        previous = seq
    for index, (_, label) in enumerate(ACTIONS, 1):
        line = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-notes message=NOTE_{label.upper()}"
        if text.splitlines().count(line) != 1:
            return False
        picture = re.search(rf"^APK_FRAME seq=(\d+) touches={index}$", text.split(line, 1)[1], re.MULTILINE)
        if not picture or not previous < int(picture[1]) <= frames:
            return False
        previous = int(picture[1])
    return True


def text_lines(pixels):
    # The frozen 320 dpi notebook has a blinking caret immediately after
    # "42". Exclude its four columns, the action buttons and the status.
    if len(pixels) != 720 * 1600 * 3:
        raise ValueError("Unexpected notebook framebuffer extent")
    first = pixels[323 * 2160:380 * 2160]
    second = b"".join(pixels[y*2160 + 80*3:y*2160 + 123*3] for y in range(386, 435))
    return first, second


def verify_text(regions):
    typed = regions["typed"]
    if (regions["saved"] != typed or regions["restored"] != typed
            or any(a == b for a, b in zip(typed, regions["cleared"]))):
        raise RuntimeError("Both lines must disappear on clear and return on restore")


def edit(qmp, read, grab, deadline):
    def wait(pattern, offset):
        while time.monotonic() < deadline:
            text = read()[offset:]
            if any(key in text for key in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED")):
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
    matches = re.findall(prefix + r"bndroid-preview message=PREVIEW_CONTROL id=(save|clear|restore) "
                         r"x=(\d+) y=(\d+)$", text, re.MULTILINE)
    controls = {name: (int(x), int(y)) for name, x, y in matches}
    if len(matches) != 3 or set(controls) != {key for key, _ in ACTIONS}:
        raise RuntimeError("Expected three notebook controls")
    for count, key in enumerate(KEYS, 1):
        offset = len(read())
        combo = (["shift"] if key.isupper() else []) + [key.lower()]
        for down in (True, False):
            qmp.input_events([{"type": "key", "data": {"down": down,
                               "key": {"type": "qcode", "data": code}}}
                              for code in (combo if down else reversed(combo))])
        wait(rf"^APK_KEY_FRAME seq=\d+ events={count}$", offset)
        if count == 1 and not re.search(prefix + "bndroid-preview message=PREVIEW_EDITOR_CONNECTED display=0$",
                                        read(), re.MULTILINE):
            raise RuntimeError("The focused editor has no Android input connection")
    regions = {"typed": text_lines(grab("typed"))}
    for touch, (control, action) in enumerate(ACTIONS, 1):
        offset = len(read())
        tap(qmp, *controls[control])
        wait(prefix + rf"bndroid-notes message=NOTE_{action.upper()}$.*?^APK_FRAME seq=\d+ touches={touch}$", offset)
        regions[action] = text_lines(grab(action))
    verify_text(regions)
