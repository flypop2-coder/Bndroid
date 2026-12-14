"""Drive the notebook's own history search and validate the selected revision."""
import re

from android_key_colors import PALETTES
from mobile_ui_qmp import key_press, tap

INPUT = ("b", "n", "d")
TAPS = 3
OLDER = (345, 855)
IMAGES = ("versions", "matches", "found")


def point(text, pid, control):
    tag = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CONTROL id={control} "
    hits = re.findall("^" + re.escape(tag) + r"x=(\d+) y=(\d+)$", text, re.M)
    if not hits or len(set(hits)) != 1:
        raise ValueError("Missing unique notebook button " + control)
    x, y = map(int, hits[0])
    if not (0 <= x < 720 and 0 <= y < 1600):
        raise ValueError("Notebook control is off screen")
    return x, y


def verify_search_keyboard(opened, results):
    def keys(image):
        if len(image) != 720 * 1600 * 3:
            raise ValueError("Invalid history screenshot dimensions")
        return max(image[1152 * 720 * 3:].count(colors.key) for colors in PALETTES)
    if keys(opened) < 110000 or keys(results) > 10000:
        raise ValueError("Expected a keyboard in search and an unobstructed result list")


def ime_proof(text, pid):
    """Correlate app calls, keyboard state, View insets and the next published frames."""
    host = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    app = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-notes message=NOTE_"
    if "APK_INPUT_METHOD_UNSUPPORTED" in text or "Ignoring showSoftInput()" in text:
        return False
    start = text.find(host + "PARENT_STOPPED\n")
    if start < 0:
        return False
    lines = text[start:].splitlines()
    expected = [
        app + "SEARCH_IME show=1 active=1", host + "TOUCH_KEYS visible=1",
        app + "SEARCH_INSETS visible=1 bottom=524",
        app + "SEARCH_IME hide=1 active=1", host + "TOUCH_KEYS visible=0",
        app + "SEARCH_INSETS visible=0 bottom=0", app + "EDITOR_RESUMED active=1 visible=0",
    ]
    if [line for line in lines if any(name in line for name in (
            "NOTE_SEARCH_IME ", "PREVIEW_TOUCH_KEYS ", "NOTE_SEARCH_INSETS ", "NOTE_EDITOR_RESUMED "))] != expected:
        return False
    shown, hide, hidden, resumed = (lines.index(expected[n]) for n in (2, 3, 5, 6))
    actions = [n for n, line in enumerate(lines) if line.startswith("APK_POINTER action=0 ")]
    presses = [n for n, line in enumerate(lines) if line.startswith("APK_KEY_FRAME ")]
    restore = host + "PARENT_RESTORED"
    return (len(actions) == 2 and len(presses) == len(INPUT) and restore in lines
            and shown < presses[0] <= presses[-1] < actions[0] < hide < hidden < actions[1] < lines.index(restore) < resumed
            and any(line.startswith("APK_FRAME ") for line in lines[shown:presses[0]])
            and any(line.startswith("APK_FRAME ") for line in lines[hidden:actions[1]]))


def restore(qmp, read, grab, wait, pid, first, multilingual=False, ime=False):
    from android_touch_keys import steps
    from android_notes import ACTIONS
    prior = len(ACTIONS) + len(steps(multilingual))
    from android_notes import PINYIN_KEYS, text_lines
    offset = len(read())
    tap(qmp, *point(read(), pid, "find_versions"))
    wait(rf"NOTE_INDEXED versions=2$.*?^APK_FRAME seq=\d+ touches={prior + 1}$", offset)
    opened = grab("versions")
    for number, key in enumerate(INPUT, len(PINYIN_KEYS) + 1):
        offset = len(read())
        key_press(qmp, key)
        wait(rf"^APK_KEY_FRAME seq=\d+ events={number}$", offset)
    offset = len(read())
    tap(qmp, *point(read(), pid, "search_versions"))
    wait(rf"NOTE_RESULTS matches=2 pages=2$.*?^APK_FRAME seq=\d+ touches={prior + 2}$", offset)
    results = grab("matches")
    if ime:
        verify_search_keyboard(opened, results)
    offset = len(read())
    tap(qmp, *OLDER)
    wait(rf"NOTE_FOUND version=1 total=2$.*?^APK_FRAME seq=\d+ touches={prior + 3}$", offset)
    if ime:
        wait(r"NOTE_EDITOR_RESUMED active=1 visible=0$", offset)
    if text_lines(grab("found"), True) != first:
        raise RuntimeError("Search result did not restore the selected SQLite revision")


def search_proof(text, pid, frames, multilingual=False):
    from android_notes import DATABASE, PINYIN_KEYS
    from android_touch_keys import steps
    from android_notes import ACTIONS
    prior = len(ACTIONS) + len(steps(multilingual))
    host = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message="
    app = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-notes message=NOTE_"
    before, sep, tail = text.partition(app + DATABASE.removeprefix("NOTE_") + "\n")
    starts = list(re.finditer("^APK_POINTER action=0 ", tail, re.M))
    if (not sep or len(starts) != len(steps(multilingual)) + TAPS or "NOTE_SEARCH_FAILED" in text
            or "PREVIEW_APPSEARCH_ERROR" in text or "PREVIEW_APPSEARCH_UNAVAILABLE" in text):
        return False
    tail = tail[starts[len(steps(multilingual))].start():]
    lines = tail.splitlines()
    try:
        positions = [point(before, pid, "find_versions"), point(tail, pid, "search_versions"), OLDER]
    except ValueError:
        return False
    pointers = [f"APK_POINTER action={phase} x={x} y={y}" for x, y in positions for phase in (0, 1)]
    if [line for line in lines if line.startswith("APK_POINTER ")] != pointers:
        return False
    # The frozen Android 16 client stops fetching when token zero is
    # returned. The first page comes from search, the second from getNextPage.
    ops = ["initialize", "setSchema", "removeByQuery", "putDocuments", "search", "getNextPage",
           "getDocuments", "persistToDisk"]
    logged = [host + f"PREVIEW_APPSEARCH operation={op} accepted=1" for op in ops]
    if [line for line in lines if "PREVIEW_APPSEARCH operation=" in line] != logged:
        return False
    task = "seq=1 visit=1"
    indexed = app + "INDEXED versions=2"
    results = app + "RESULTS matches=2 pages=2"
    markers = [pointers[1], "APK_TASK_OPEN " + task, host + "PREVIEW_PARENT_STOPPED",
               *logged[:4], indexed, pointers[2], pointers[3], *logged[4:6],
               results, pointers[4], pointers[5], logged[6], app + "PICKED version=1", logged[7],
               host + "PREVIEW_CHILD_DESTROYED", "APK_TASK_RESULT " + task, app + "FOUND version=1 total=2"]
    if [line for line in lines if line in markers] != markers:
        return False
    typing = lines[lines.index(indexed):lines.index(pointers[2])]
    choices = lines[lines.index(results):lines.index(pointers[4])]
    if not any(re.fullmatch(rf"APK_FRAME seq=\d+ touches={prior + 2}", line) for line in choices):
        return False
    keys = [line for line in lines if line.startswith("APK_KEY_FRAME ")]
    if len(keys) != len(INPUT):
        return False
    for n, key in enumerate(keys, len(PINYIN_KEYS) + 1):
        match = re.fullmatch(rf"APK_KEY_FRAME seq=(\d+) events={n}", key)
        if not match or key not in typing or f"APK_FRAME seq={match[1]} touches={prior + 1}" not in typing[:typing.index(key)]:
            return False
    touches, last = prior, 0
    for line in lines:
        if line.startswith("APK_POINTER action=1 "):
            touches += 1
        elif line.startswith("APK_FRAME "):
            frame = re.fullmatch(rf"APK_FRAME seq=(\d+) touches={touches}", line)
            if not frame or not last < int(frame[1]) <= frames:
                return False
            last = int(frame[1])
    return (last == frames and lines.count(host + "PREVIEW_PARENT_RESTORED") == 1
            and lines.count(host + "PREVIEW_CHILD_ATTACHED") == 1
            and f"APK_FRAME seq={last} touches={prior + 3}" in lines[lines.index(markers[-1]):]
            and sum(line.startswith("APK_SCREEN_CLOSED ") for line in lines) == 1)
