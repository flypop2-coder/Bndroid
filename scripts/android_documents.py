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
    require(len(outputs) == 1 and rows.count("LOCAL_CREATED export=1") == 1)
    match = re.fullmatch(r"LOCAL_OUTPUT kind=(text|stream) bytes=([1-9]\d{0,6}) sha256=([a-f0-9]{64})", outputs[0])
    require(match and int(match[2]) <= MAX_BYTES)
    start, end = rows.index("LOCAL_CREATED export=1"), rows.index(outputs[0])
    require(0 < start < end and any(r == "PICKER_REQUEST kind=create matches=0 limit=1" for r in rows[:start])
            and rows[start+1] == "PICKER_RESULT count=1"
            and any(r.startswith("LOCAL_WRITE mode=") for r in rows[start+2:end]))
    return dict(kind=match[1], bytes=int(match[2]), sha256=match[3])


def play(qmp, read, grab, deadline):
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

    for i, sample in enumerate(INPUTS):
        if i:
            press("ctrl+a")
        for letter in sample:
            press(letter)
        if not i:
            grab("draft")
        start = len(read())
        press("ctrl+s")
        if not i:
            wait(start, r"message=PREVIEW_PICKER_FRAME state=open seq=\d+\n")
            grab("create")
            start = len(read())
            tap(qmp, *SAVE)
        wait(start, "message=PREVIEW_LOCAL_CHECK sha256=" + sha(sample) + "\n")
        time.sleep(.7)
        grab("rewritten" if i else "saved")


def proof(text, pid, closed, package):
    if (not package.get("create_document") or package.get("picker") != []
            or package["package"] != "com.maxistar.textpad" or package["sha256"] != DIGEST
            or package["signer_sha256"] != SIGNER or closed.get("touches") != "1"
            or "PREVIEW_LOCAL_WRITE_ERROR" in text or "PREVIEW_LOCAL_INCOMPLETE" in text):
        return False
    start = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_"
    receipt = [s[len(start):] for s in text.splitlines() if s.startswith(start + "LOCAL_")]
    keys = sum(map(len, INPUTS)) + 3
    if (re.findall(r"^APK_KEY_FRAME seq=\d+ events=(\d+)$", text, re.M) != [str(i+1) for i in range(keys)]
            or [s for s in text.splitlines() if s.startswith("APK_POINTER ")] !=
               [f"APK_POINTER action={n} x={SAVE[0]} y={SAVE[1]}" for n in (0, 1)]):
        return False
    create = start + "PICKER_REQUEST kind=create matches=0 limit=1\n"
    result = start + "PICKER_RESULT count=1\n"
    if (text.count(create) != 1 or text.count(result) != 1 or not text.index(create) <
            text.find("APK_POINTER action=1 ") < text.index(result) < text.find(start + "LOCAL_TAKE mode=3\n")):
        return False
    expected = ["LOCAL_CREATED export=" + str(int(bool(package.get("save_to")))), "LOCAL_TAKE mode=3"]
    for sample in INPUTS:
        expected.extend(("LOCAL_WRITE mode=wt", "LOCAL_CLOSED bytes=" + str(len(sample)), "LOCAL_CHECK sha256=" + sha(sample)))
    return ([s for s in receipt if not s.startswith(("LOCAL_READ ", "LOCAL_OUTPUT "))] == expected
            and "LOCAL_READ size=6" in receipt and len(receipt) >= 10
            and receipt[-1] == "LOCAL_OUTPUT kind=text bytes=4 sha256=" + sha(INPUTS[-1]))


def review(folder, text, package):
    from android_preview import capture_pixels
    end, closed = parse_marker(text, "APK_PROCESS_END"), parse_marker(text, "APK_SCREEN_CLOSED")
    require(end and closed and proof(text, end["pid"], closed, package), "TextPad write receipts mismatch")
    images = {n: capture_pixels(folder / (n + ".png")) for n in NAMES}
    body = slice(920 * 2160, 1517 * 2160)
    require(images["create"][body] != images["draft"][body] and images["create"][body] != images["saved"][body]
            and images["saved"][110*2160:628*2160] != images["rewritten"][110*2160:628*2160],
            "TextPad failed to display the document or edited text")
    return {name + ".png" for name in NAMES}
