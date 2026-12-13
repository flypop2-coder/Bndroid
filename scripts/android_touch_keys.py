"""Notebook v8 touch-keyboard capture, on the fixed software display."""
import re

from mobile_ui_qmp import tap

# Focus near the end of the restored note. Enter a space, shift+B, an
# intentionally wrong digit, Backspace and 1. Compose nihao by touch.
TOUCH_STEPS = (
    (360, 759, "keyboard"), (353, 1538, ""), (61, 1430, ""), (430, 1430, ""),
    (55, 1538, ""), (115, 1214, ""), (657, 1430, ""), (45, 1214, "symbols"),
    (55, 1538, ""), (145, 1538, ""), (500, 1430, ""), (535, 1214, ""),
    (430, 1322, ""), (80, 1322, ""), (605, 1214, "candidates"),
    (96, 1086, ""), (669, 1538, "mixed"),
)
IMAGES = tuple(name for _, _, name in TOUCH_STEPS if name)
MATCH = "NOTE_TOUCH_MATCH latin=1 number=1 pinyin=1"


def touch_proof(text, pid, frames, search=False):
    from android_notes import ACTIONS, DATABASE
    owner = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag="
    note, preview = owner + "bndroid-notes message=", owner + "bndroid-preview message="
    before, sep, after = text.partition(note + DATABASE + "\n")
    if search:
        from android_note_search import search_proof
        if not search_proof(text, pid, frames):
            return False
        # Verify all touch-keyboard steps up to the first history tap.
        boundary = list(re.finditer(r"^APK_POINTER action=0 ", after, re.M))
        after = after[:boundary[len(TOUCH_STEPS)].start()]
    if (not sep or "APK_KEY_FRAME " in after or "PREVIEW_TOUCH_KEYS " in before or "NOTE_TOUCH_MATCH " in before
            or after.count("APK_SCREEN_CLOSED ") != (0 if search else 1)):
        return False
    expected = {1: [preview + "PREVIEW_TOUCH_KEYS visible=1"],
                10: [preview + "PREVIEW_PINYIN_MODE enabled=1"],
                16: [note + MATCH, preview + "PREVIEW_PINYIN_COMMIT"],
                17: [preview + "PREVIEW_TOUCH_KEYS visible=0"]}
    # Keep both tablet edges and the first resulting frame for each action.
    count = phase = last = 0
    callbacks = []
    closed = False
    for line in after.splitlines():
        if line.startswith("APK_POINTER "):
            if count == len(TOUCH_STEPS) or phase > 1 or closed or not last:
                return False
            x, y, _ = TOUCH_STEPS[count]
            if line != f"APK_POINTER action={phase} x={x} y={y}":
                return False
            phase += 1
        elif any(key in line for key in ("PREVIEW_TOUCH_KEYS ", "PREVIEW_PINYIN_", "NOTE_TOUCH_MATCH ")):
            if phase != 2:
                return False
            callbacks.append(line)
        elif line.startswith("APK_FRAME "):
            touches = len(ACTIONS) + count + int(phase == 2)
            frame = re.fullmatch(rf"APK_FRAME seq=(\d+) touches={touches}", line)
            if closed or not frame or not last < int(frame[1]) <= frames:
                return False
            last = int(frame[1])
            if phase == 2:
                count += 1
                if callbacks != expected.get(count, []):
                    return False
                phase, callbacks = 0, []
        elif line.startswith("APK_SCREEN_CLOSED "):
            closed = line.endswith(f" frames={frames} touches={len(ACTIONS) + len(TOUCH_STEPS)}")
    complete = (not closed and last < frames) if search else (closed and last == frames)
    return complete and count == len(TOUCH_STEPS) and not callbacks and phase == 0


def verify_keys(images):
    if set(images) != set(IMAGES) or any(len(data) != 720 * 1600 * 3 for data in images.values()):
        raise ValueError("Missing touch keyboard image")

    def area(name, x, y, width, height):
        data = images[name]
        return b"".join(data[row*2160 + x*3:row*2160 + (x+width)*3] for row in range(y, y+height))

    white = bytes.fromhex("fcfefd")
    for name in ("keyboard", "symbols", "candidates"):
        if area(name, 0, 1152, 720, 448).count(white) < 110000:
            raise RuntimeError("Missing touch keyboard keys")
    if (area("keyboard", 12, 1170, 690, 80) == area("symbols", 12, 1170, 690, 80)
            or area("candidates", 40, 1047, 105, 76).count(bytes.fromhex("a3f0ce")) < 3600
            or area("mixed", 0, 1152, 720, 448).count(white) > 10000
            or area("keyboard", 240, 385, 190, 61) == area("mixed", 240, 385, 190, 61)):
        raise RuntimeError("Missing symbols, candidate, committed text or keyboard dismissal")


def type_on_screen(qmp, read, grab, wait, pid):
    from android_notes import ACTIONS
    images = {}
    for count, (x, y, name) in enumerate(TOUCH_STEPS, 1):
        offset = len(read())
        tap(qmp, x, y)
        wait(rf"^APK_FRAME seq=\d+ touches={len(ACTIONS) + count}$", offset)
        if name:
            images[name] = grab(name)
    if f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-notes message={MATCH}" not in read().splitlines():
        raise RuntimeError("Missing notebook touch-keyboard text")
    verify_keys(images)
