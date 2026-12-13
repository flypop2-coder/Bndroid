"""Verify Android window bounds and keyboard focus from guest callbacks."""
import re
import time

from mobile_ui_qmp import key_press

METRICS = "PREVIEW_METRICS width=720 height=1600 density=320 insets=0 child="
FOCUS = (("tab", "COUNTER_FOCUS increment"), ("tab", "COUNTER_FOCUS reset"),
         ("shift+tab", "COUNTER_FOCUS increment"), ("ret", "Displayed count=1"),
         ("down", "COUNTER_FOCUS reset"), ("ret", "Displayed count=0"))


def prefix(pid, tag):
    return f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-{tag} message="


def window_proof(text, pid, bars=0):
    # Every newly attached window must agree with both WindowMetrics queries.
    # A parked parent retains its existing ViewRootImpl.
    log = prefix(pid, "preview")
    if type(bars) is not int or bars not in (0, 1):
        return False
    metrics = METRICS if not bars else METRICS.replace("insets=0", "insets=56,48")
    expected = [log + metrics + "0", log + "PREVIEW_ATTACHED display=0 focus=1"]
    child = [log + metrics + "1", log + "PREVIEW_CHILD_ATTACHED"]
    # A root can be retired after startActivity and before the new
    # window attaches. Its successor uses the existing display session.
    pending = {}
    for seq, visit, depth in re.findall(r"^APK_TASK_REPLACE seq=(\d+) visit=(\d+) depth=([1-7])$", text, re.M):
        if (seq, visit) in pending:
            return False
        pending[seq, visit] = int(depth)
    for seq, visit in re.findall(r"^APK_TASK_OPEN seq=(\d+) visit=(\d+)$", text, re.M):
        token = f"seq={seq} visit={visit}"
        expected.append(f"APK_TASK_OPEN {token}")
        depth = pending.pop((seq, visit), None)
        if depth:
            expected.append(f"APK_TASK_REPLACE {token} depth={depth}")
            for event, tag in enumerate(("RETIRING_PAUSED", "RETIRING_STOPPED", "RETIRED"), 14):
                expected += [log + "PREVIEW_" + tag, f"APK_TASK_STEP {token} step={event}"]
            expected.append(f"APK_TASK_REPLACED seq={seq} depth={depth-1}")
        expected += [log + metrics + "0", log + "PREVIEW_ROOT_REPLACED"] if depth == 1 else child
    if pending:
        return False
    relevant = re.compile(
        r"^APK_TASK_(?:OPEN |REPLACE|STEP .* step=1[456](?: |$))|"
        r"^ANDROID_LOG pid=\d+ .*? tag=bndroid-preview message=PREVIEW_"
        r"(?:METRICS|ATTACHED|CHILD_ATTACHED|ROOT_REPLACED|RETIRING|RETIRED)")
    rows = [row for row in text.splitlines() if relevant.match(row)]
    return (rows == expected
            and 0 <= text.find(expected[1]) < text.find("\nAPK_FRAME seq=1 touches=0\n"))


def focus_proof(text, pid):
    """One guest focus or click callback per key, then switch back to touch."""
    before, pointer, _ = text.partition("\nAPK_POINTER action=0 ")
    if not pointer:
        return False
    rows = before.splitlines()
    first = "APK_FRAME seq=1 touches=0"
    if first not in rows or rows.count("APK_TOUCH_MODE display=0 enabled=0") != 1:
        return False
    start = rows.index(first)
    mode = rows.index("APK_TOUCH_MODE display=0 enabled=0")
    if mode <= start:
        return False
    observed = [row for row in rows[start:] if re.match(
        r"^ANDROID_LOG pid=\d+ .*? tag=bndroid-counter message=(?:COUNTER_FOCUS |Displayed count=)", row)]
    expected = [prefix(pid, "counter") + step for _, step in FOCUS]
    if observed != expected:
        return False
    position = mode
    frame = 1
    for index, line in enumerate(expected, 1):
        try:
            action = rows.index(line, position + 1)
        except ValueError:
            return False
        matches = [(i, int(m[1])) for i, row in enumerate(rows)
                   if (m := re.fullmatch(rf"APK_KEY_FRAME seq=(\d+) events={index}", row))]
        if len(matches) != 1 or matches[0][0] <= action or matches[0][1] <= frame:
            return False
        position, frame = matches[0]
    down = text.index("\nAPK_POINTER action=0 ")
    return (text.count("\nAPK_TOUCH_MODE display=0 enabled=1\n") == 1
            and down < text.find("\nAPK_TOUCH_MODE display=0 enabled=1\n") < text.find("\nAPK_POINTER action=1 "))


def navigate(qmp, read, deadline, pid):
    for index, (key, marker) in enumerate(FOCUS, 1):
        offset = len(read())
        key_press(qmp, key)
        limit = min(deadline, time.monotonic() + 10)
        while time.monotonic() < limit:
            block = read()[offset:]
            if any(token in block for token in ("FATAL EXCEPTION", "kernel panic:", "APK_SESSION_FAILED")):
                raise RuntimeError("Guest failed during keyboard navigation")
            if (prefix(pid, "counter") + marker in block.splitlines()
                    and re.search(rf"^APK_KEY_FRAME seq=\d+ events={index}$", block, re.MULTILINE)):
                break
            time.sleep(0.05)
        else:
            raise TimeoutError(f"Missing focus or click from keyboard step {index}")
