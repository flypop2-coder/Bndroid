"""Temporary Android documents and a release-pinned external editor workflow."""
import hashlib
from pathlib import Path
import re
import time

from android_checkpoint import identity, require
from android_share import MAX_BYTES
from linux_runtime_evidence import parse_marker

APK = Path(__file__).resolve().parents[1] / ".bndroid/demos/TextPad-v1.31.4.apk"
DIGEST = "9eefb40d1fd51e21c8bc1aab31e3e9c53a096437e1e12bfac9208d6ce4928448"
SIGNER = "93d4bac4b1ee73e5e6d089409975101649d358e0ec06b8489d96ff2ebd55286a"
INPUTS = ("alpine", "cove")
SAVE = (350, 1455)
NAMES = ("draft", "create", "saved", "rewritten")
SAMPLE = Path(__file__).resolve().parents[1] / "fixtures/art-runtime/notes/example.txt"
ORIGINAL = dict(size=109, mime="text/plain",
                sha256="16c4791e50489385596d87fa52fa357768ba15b523d2cdf0eff862bc1b6901ff",
                name_sha256="e7cb632359a2be17c1008b50f9ec85691cd5d66834d5fe8f63ef65ceb06682ee")
OVERFLOW = (674, 112)
SELECT = (326, 1006)
EDIT_NAMES = ("menu", "open", "selected", "original", "saved", "rewritten")


def verify_seed(facts):
    require(facts == [ORIGINAL], "自动改写仅使用仓库的 example.txt 示例。编辑自己的文件时请省略 --capture。")


def verify(name, digest, signers):
    require(name == "com.maxistar.textpad" and digest == DIGEST and list(signers) == [SIGNER],
            "该演示需要上游正式发布的 TextPad 1.31.4 单 APK。")


def sha(value):
    return hashlib.sha256(value.encode()).hexdigest()


def output(text, package, state):
    require(package.get("create_document") is True and package.get("save_to") is True
            and not any(k in package for k in ("share_out", "share_action", "flow", "tcp", "peer"))
            and state and state["slot"] == identity(package, "share-out").hex()
            and state["input"]["generation"] == 0 and state["output"]["generation"] == 1)
    end = parse_marker(text, "APK_PROCESS_END")
    require(end and "PREVIEW_LOCAL_INCOMPLETE" not in text and "PREVIEW_LOCAL_WRITE_ERROR" not in text,
            "文档未写完、为空或超出导出容量。")
    prefix = f"ANDROID_LOG pid={end['pid']} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    rows = [s[len(prefix):] for s in text.splitlines() if s.startswith(prefix)]
    outputs = [r for r in rows if r.startswith("LOCAL_OUTPUT ")]
    if not outputs and package.get("screen") == "window":
        require(not any(r.startswith("LOCAL_WRITE ") for r in rows), "没有取得已写入的文档。")
        return None
    editing = package.get("edit_copy") is True
    if editing:
        items = package.get("picker")
        from android_document import valid
        require(type(items) is list and len(items) == 1 and valid(items[0]) and items[0]["size"] <= MAX_BYTES)
        action = "LOCAL_COPIED export=1 bytes=" + str(items[0]["size"])
    else:
        action = "LOCAL_CREATED export=1"
    starts = [row for row in rows if row.startswith(("LOCAL_CREATED ", "LOCAL_COPIED "))]
    require(len(outputs) == 1 and starts == [action] and "LOCAL_COPY_ERROR" not in rows)
    match = re.fullmatch(r"LOCAL_OUTPUT kind=(text|stream) bytes=([1-9]\d{0,6}) sha256=([a-f0-9]{64})", outputs[0])
    require(match and int(match[2]) <= MAX_BYTES)
    start, end = rows.index(action), rows.index(outputs[0])
    prompt = r"PICKER_REQUEST kind=open matches=1 limit=(?:1|8)" if editing else "PICKER_REQUEST kind=create matches=0 limit=1"
    requests = [r for r in rows[:start] if r.startswith(("PICKER_REQUEST ", "PICKER_RESULT "))]
    require(requests and re.fullmatch(prompt, requests[-1]) and 0 < start < end
            and rows[start+1] == "PICKER_RESULT count=1"
            and any(r.startswith("LOCAL_WRITE mode=") for r in rows[start+2:end]))
    if editing and int(match[2]) == items[0]["size"] and match[3] == items[0]["sha256"]:
        # Several editors probe rw access even when a file is just viewed.
        # A read-only session and a change followed by undo leave no export.
        return None
    return dict(kind=match[1], bytes=int(match[2]), sha256=match[3])


def open_action(text, pid=None):
    source = str(pid) if pid else r"\d+"
    rows = re.findall(r"^ANDROID_LOG pid=" + source + r" buffer=0 priority=4 tag=bndroid-preview "
                      r"message=PREVIEW_MENU id=menu_document_open x=(\d+) y=(\d+)$", text, re.M)
    if len(rows) == 1:
        x, y = map(int, rows[0])
        if 0 < x < 720 and 56 < y < 1552:
            return x, y
    return None


def play(qmp, read, grab, deadline, editing=False):
    from mobile_ui_qmp import key_press, tap

    def wait(start, pattern):
        until = min(time.monotonic()+28, deadline)
        while time.monotonic() < until:
            log = read()[start:]
            if re.search(pattern, log, re.M | re.S):
                return
            if re.search(r"PREVIEW_EXCEPTION|PREVIEW_LOCAL_WRITE_ERROR|FATAL EXCEPTION|APK_SESSION_FAILED|kernel panic:|APK_SCREEN_CLOSED", log):
                break
            time.sleep(.08)
        grab("editor-interrupted")
        raise RuntimeError("Missing editor feedback " + pattern)

    sequence = 0

    def press(value):
        nonlocal sequence
        start = len(read())
        sequence += 1
        key_press(qmp, value)
        wait(start, rf"^APK_KEY_FRAME seq=\d+ events={sequence}$")

    if editing:
        start = len(read())
        tap(qmp, *OVERFLOW)
        wait(start, r"message=PREVIEW_PANEL_FRAME seq=\d+\n")
        time.sleep(.4)
        grab("menu")
        target = open_action(read()[start:])
        require(target, "Missing document open action in the overflow menu")
        start = len(read())
        tap(qmp, *target)
        wait(start, r"message=PREVIEW_PICKER_FRAME state=open seq=\d+\n")
        grab("open")
        start = len(read())
        tap(qmp, *SELECT)
        wait(start, r"message=PREVIEW_PICKER_FRAME state=selected_1 seq=\d+\n")
        grab("selected")
        start = len(read())
        tap(qmp, *SAVE)
        wait(start, r"message=PREVIEW_LOCAL_READ size=109\n")
        time.sleep(1.2)
        grab("original")

    for i, sample in enumerate(INPUTS):
        if i or editing:
            press("ctrl+a")
        for letter in sample:
            press(letter)
        if not i and not editing:
            grab("draft")
        start = len(read())
        press("ctrl+s")
        if not i and not editing:
            wait(start, r"message=PREVIEW_PICKER_FRAME state=open seq=\d+\n")
            grab("create")
            start = len(read())
            tap(qmp, *SAVE)
        wait(start, "message=PREVIEW_LOCAL_CHECK sha256=" + sha(sample) + "\n")
        time.sleep(.7)
        grab("rewritten" if i else "saved")


def proof(text, pid, closed, package):
    editing = package.get("edit_copy") is True
    if (not package.get("create_document") or package.get("picker") != ([ORIGINAL] if editing else [])
            or package["package"] != "com.maxistar.textpad" or package["sha256"] != DIGEST
            or package["signer_sha256"] != SIGNER or closed.get("touches") != ("4" if editing else "1")
            or "PREVIEW_LOCAL_WRITE_ERROR" in text or "PREVIEW_LOCAL_INCOMPLETE" in text):
        return False
    start = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    receipt = [s[len(start):] for s in text.splitlines() if s.startswith(start + "LOCAL_")]
    keys = sum(map(len, INPUTS)) + (4 if editing else 3)
    action = open_action(text, pid) if editing else None
    if editing and not action:
        return False
    targets = [OVERFLOW, action, SELECT, SAVE] if editing else [SAVE]
    if (re.findall(r"^APK_KEY_FRAME seq=\d+ events=(\d+)$", text, re.M) != [str(i+1) for i in range(keys)]
            or [s for s in text.splitlines() if s.startswith("APK_POINTER ")] !=
               [f"APK_POINTER action={n} x={x} y={y}" for x, y in targets for n in (0, 1)]):
        return False
    create = start + ("PICKER_REQUEST kind=open matches=1 limit=1\n" if editing
                      else "PICKER_REQUEST kind=create matches=0 limit=1\n")
    result = start + "PICKER_RESULT count=1\n"
    if (text.count(create) != 1 or text.count(result) != 1 or not text.index(create) <
            text.find(f"APK_POINTER action=1 x={SAVE[0]} y={SAVE[1]}") < text.index(result) < text.find(start + "LOCAL_TAKE mode=3\n")):
        return False
    exported = int(bool(package.get("save_to")))
    expected = ([f"LOCAL_CHECK sha256={ORIGINAL['sha256']}", f"LOCAL_COPIED export={exported} bytes=109"]
                if editing else [f"LOCAL_CREATED export={exported}"])
    expected.append("LOCAL_TAKE mode=3")
    if editing:
        if "LOCAL_READ size=109" not in receipt or receipt.index("LOCAL_READ size=109") > 4:
            return False
        expected.extend(("LOCAL_WRITE mode=rw", "LOCAL_CLOSED bytes=109",
                         "LOCAL_CHECK sha256=" + ORIGINAL["sha256"]))
    for sample in INPUTS:
        expected.extend(("LOCAL_WRITE mode=wt", "LOCAL_CLOSED bytes=" + str(len(sample)), "LOCAL_CHECK sha256=" + sha(sample)))
    return ([s for s in receipt if not s.startswith(("LOCAL_READ ", "LOCAL_OUTPUT "))] == expected
            and "LOCAL_READ size=6" in receipt and len(receipt) >= 10
            and receipt[-1] == "LOCAL_OUTPUT kind=text bytes=4 sha256=" + sha(INPUTS[-1]))


def review(folder, text, package):
    from android_preview import capture_pixels
    end, closed = parse_marker(text, "APK_PROCESS_END"), parse_marker(text, "APK_SCREEN_CLOSED")
    require(end and closed and proof(text, end["pid"], closed, package), "TextPad write receipts mismatch")
    names = EDIT_NAMES if package.get("edit_copy") else NAMES
    images = {n: capture_pixels(folder / (n + ".png")) for n in names}
    body = slice(920 * 2160, 1517 * 2160)
    editor = slice(110 * 2160, 628 * 2160)
    if package.get("edit_copy"):
        require(images["open"][body] != images["selected"][body] != images["original"][body]
                and images["original"][editor] != images["saved"][editor],
                "TextPad failed to display the existing document")
    else:
        require(images["create"][body] != images["draft"][body] and images["create"][body] != images["saved"][body],
                "TextPad failed to display the new document")
    require(images["saved"][editor] != images["rewritten"][editor], "TextPad failed to display edited text")
    return {name + ".png" for name in names}
