"""Drive the notebook's own history search and validate the selected revision."""
import re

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


def restore(qmp, read, grab, wait, pid, first, multilingual=False):
    from android_touch_keys import steps
    from android_notes import ACTIONS
    prior = len(ACTIONS) + len(steps(multilingual))
    from android_notes import PINYIN_KEYS, text_lines
    offset = len(read())
    tap(qmp, *point(read(), pid, "find_versions"))
    wait(rf"NOTE_INDEXED versions=2$.*?^APK_FRAME seq=\d+ touches={prior + 1}$", offset)
    grab("versions")
    for number, key in enumerate(INPUT, len(PINYIN_KEYS) + 1):
        offset = len(read())
        key_press(qmp, key)
        wait(rf"^APK_KEY_FRAME seq=\d+ events={number}$", offset)
    offset = len(read())
    tap(qmp, *point(read(), pid, "search_versions"))
    wait(rf"NOTE_RESULTS matches=2 pages=2$.*?^APK_FRAME seq=\d+ touches={prior + 2}$", offset)
    grab("matches")
    offset = len(read())
    tap(qmp, *OLDER)
    wait(rf"NOTE_FOUND version=1 total=2$.*?^APK_FRAME seq=\d+ touches={prior + 3}$", offset)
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
