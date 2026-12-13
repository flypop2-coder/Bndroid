"""Read-only candidates explicitly supplied to the Android picker."""
import base64
import time
import json
from pathlib import Path
import re

from android_document import load, valid

ROOT = Path(__file__).resolve().parents[1]
MAX_FILES = 8
MAX_TOTAL = 16 * 1024 * 1024
PREFIX = "system/etc/bndroid-pick-"
SAMPLES = (ROOT / "fixtures/art-runtime/notes/example.txt",
           ROOT / "docs/assets/bndroid-mobile-ui-home.png",
           ROOT / "fixtures/art-runtime/notes/weekend.txt")

# Version the expected bytes with the sample digests. Reviewing a saved
# capture must never depend on files in a different working tree.
DEMO_INPUTS = ("16c4791e50489385596d87fa52fa357768ba15b523d2cdf0eff862bc1b6901ff",
               "8e9bff2e2ff5961a5dcd4e817ed902d36bcf7470333188bfba65c9bc7034743d",
               "93026fc3a9047c54db4b5608736497348c6b50673fe37195599d6a0dce7f74c1")
DEMO_RESULT = "b39710109d123f0ee396af8de4a8dfca700020e9c4185c2ede2c084be29e6d83"


def candidate(path):
    path = Path(path).expanduser().absolute()
    data, facts = load(path)
    return path, data, facts


def prepare(paths):
    if not 1 <= len(paths) <= MAX_FILES:
        raise ValueError("文件选择器需要 1 到 8 个文件。")
    total = 0
    items = []
    seen = set()
    for source in paths:
        path, data, facts = candidate(source)
        total += len(data)
        if total > MAX_TOTAL or path in seen:
            raise ValueError("请选择不同的文件，总计不超过 16 MiB。")
        seen.add(path)
        items.append(dict(path=str(path), facts=facts))
    return json.dumps(items, separators=(",", ":"))


def stage(encoded, files):
    items = json.loads(encoded)
    if not isinstance(items, list) or not 1 <= len(items) <= MAX_FILES:
        raise ValueError("Invalid picker input")
    result = []
    props = [f"picker_count={len(items)}"]
    total = 0
    seen = set()
    staged = {}
    for index, item in enumerate(items):
        if (not isinstance(item, dict) or item.keys() != {"path", "facts"}
                or not isinstance(item["path"], str) or not valid(item["facts"])):
            raise ValueError("Invalid picker metadata")
        path, data, facts = candidate(item["path"])
        total += len(data)
        if total > MAX_TOTAL or path in seen or facts != item["facts"]:
            raise ValueError("文件内容、名称或大小发生变化，已停止导入。")
        seen.add(path)
        # Paths belong to the launcher. The guest gets numeric slots only.
        staged[f"{PREFIX}{index}.bin"] = data
        name = base64.b64encode(path.name.encode()).decode("ascii")
        for key, value in dict(facts, name=name).items():
            props.append(f"pick_{index}_{key}={value}")
        result.append(facts)
    if files.keys() & staged.keys():
        raise ValueError("Picker input collision")
    files.update(staged)
    return result, "\n".join(props) + "\n"


def catalog(package, stage, text, pid):
    facts = package.get("picker")
    stored = {key: value for key, value in package.get("inputs", {}).items() if key.startswith(PREFIX)}
    ready = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-preview "
                       r"message=PREVIEW_PICKER_READY count=(\d+)$", text, re.M)
    creating = package.get("create_document") is True
    editing = package.get("edit_copy") is True
    if (("edit_copy" in package) != editing or ("edit_copy" in stage) != editing
            or editing and (not creating or stage["edit_copy"] != "1")):
        return False
    if (("create_document" in package) != creating or ("create_document" in stage) != creating
            or creating and (stage["create_document"] != "1" or facts is None or package.get("notes_demo"))
            or "save_to" in package and (package["save_to"] is not True or not creating)
            or "textpad_demo" in package and (package["textpad_demo"] is not True or not creating)):
        return False
    if facts is None:
        return not stored and not ready and "picker" not in stage and "picker_demo" not in package
    low, high = (0, MAX_FILES - 1) if creating else (1, MAX_FILES)
    if (not isinstance(facts, list) or not low <= len(facts) <= high or not all(map(valid, facts))
            or sum(v["size"] for v in facts) > MAX_TOTAL or package.get("screen") not in ("capture", "window")
            or stage.get("picker") != str(len(facts)) or ready != [(str(pid), str(len(facts)))]
            or stored != {f"{PREFIX}{i}.bin": v["sha256"] for i, v in enumerate(facts)}):
        return False
    if editing and (len(facts) != 1 or facts[0]["size"] > 6*1024*1024):
        return False
    if "picker_demo" in package and (package["picker_demo"] is not True or package["package"] != "org.bndroid.notes"
            or [v["mime"] for v in facts] != ["text/plain", "image/png", "text/plain"]
            or tuple(v["sha256"] for v in facts) != DEMO_INPUTS):
        return False
    return not any(k in package for k in ("entry_intent", "document", "share_out", "tcp", "flow", "peer"))


def positions(text):
    points = set(re.findall(r"message=PREVIEW_CONTROL id=pick_files x=(\d+) y=(\d+)$", text, re.M))
    if len(points) != 1:
        raise ValueError("Missing or ambiguous picker button")
    button = tuple(map(int, points.pop()))
    if not (0 < button[0] < 720 and 0 < button[1] < 1600):
        raise ValueError("Picker button outside scanout")
    # Select then cancel, reopen, remove an item and select three in a new order.
    first, second, third = (326, 1006), (326, 1130), (326, 1254)
    return [(button, "open"), (first, "selected_1"), ((94, 811), "cancelled"),
            (button, "open"), (first, "selected_1"), (first, "selected_0"),
            (third, "selected_1"), (second, "selected_2"), (first, "selected_3"),
            ((350, 1455), "confirmed")]


def play(qmp, read, grab, deadline):
    from mobile_ui_qmp import tap, key_press

    def wait(start, pattern):
        until = min(time.monotonic() + 30, deadline)
        while time.monotonic() < until:
            text = read()[start:]
            if re.search(pattern, text, re.M | re.S):
                return
            if re.search(r"PREVIEW_EXCEPTION|NOTE_PICK_FAILED|APK_SESSION_FAILED|FATAL EXCEPTION|kernel panic:", text):
                break
            time.sleep(0.10)
        raise RuntimeError("Missing picker callback " + pattern)

    for count, letter in enumerate("abc", 1):
        start = len(read())
        key_press(qmp, letter)
        wait(start, rf"^APK_KEY_FRAME seq=\d+ events={count}$")
    grab("draft")
    for i, (point, state) in enumerate(positions(read())):
        start = len(read())
        tap(qmp, *point)
        if state == "cancelled":
            wait(start, r"message=NOTE_PICK_CANCELLED\n.*?message=PREVIEW_TOP_FRAME seq=")
        elif state == "confirmed":
            wait(start, r"message=NOTE_PICK_APPLIED texts=2 images=1 draft=")
            time.sleep(0.7)
        else:
            wait(start, rf"message=PREVIEW_PICKER_FRAME state={state} seq=")
        if i in (0, 2, 8, 9):
            grab({0: "picker", 2: "cancelled", 8: "chosen", 9: "imported"}[i])


def proof(text, pid, closed):
    try:
        steps = positions(text)
    except ValueError:
        return False
    taps = [f"APK_POINTER action={i} x={x} y={y}" for (x, y), _ in steps for i in (0, 1)]
    if (closed.get("touches") != str(len(steps)) or "NOTE_PICK_FAILED" in text
            or [s for s in text.splitlines() if s.startswith("APK_POINTER ")] != taps
            or re.findall(r"^APK_KEY_FRAME seq=\d+ events=(\d+)$", text, re.M) != ["1", "2", "3"]):
        return False
    prefix = f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag="
    preview = prefix + "bndroid-preview message=PREVIEW_PICKER_"
    note = prefix + "bndroid-notes message=NOTE_PICK_"
    request = preview + "REQUEST kind=open matches=3 limit=8"
    delivered = note + "APPLIED texts=2 images=1 draft=" + DEMO_RESULT
    if (text.count(request + "\n") != 2 or text.count(note + "CANCELLED\n") != 1
            or text.count(delivered + "\n") != 1 or text.count(preview + "RESULT count=") != 2
            or re.findall(r"^APK_PICKER_FD slot=(\d+) mode=r$", text, re.M) != ["2", "1", "0"]):
        return False
    segments = text.split("\nAPK_POINTER action=1 ")[1:]
    previous = 0
    for i, ((_, state), part) in enumerate(zip(steps, segments), 1):
        if i < len(steps) and "APK_PICKER_FD " in part:
            return False
        if state == "cancelled":
            if not (0 <= part.find(preview + "RESULT count=0\n") < part.find(note + "CANCELLED\n")):
                return False
        elif state == "confirmed":
            if not (0 <= part.find(preview + "RESULT count=3\n") < part.find("APK_PICKER_FD ")
                    < part.find(delivered)):
                return False
        else:
            frame = re.search("^" + re.escape(preview + "FRAME state=" + state) + r" seq=(\d+)$", part, re.M)
            if (not frame or not previous < int(frame[1]) <= int(closed["frames"])
                    or f"APK_FRAME seq={frame[1]} touches={i}\n" not in part[:frame.start()]):
                return False
            previous = int(frame[1])
    return True


def review(folder, text):
    from android_preview import capture_pixels
    from linux_runtime_evidence import parse_marker
    end, closed = parse_marker(text, "APK_PROCESS_END"), parse_marker(text, "APK_SCREEN_CLOSED")
    if not end or not closed or not proof(text, end["pid"], closed):
        raise ValueError("File selection did not reach the requesting Activity")
    names = ("activity", "draft", "picker", "chosen", "cancelled", "imported")
    images = {k: capture_pixels(folder / (k + ".png")) for k in names}

    def area(name, l, t, r, b):
        return b"".join(images[name][y*2160+3*l:y*2160+3*r] for y in range(t, b))

    def first(name):
        return area(name, 84, 330, 130, 376)
    if not (first("activity") != first("draft") == first("cancelled")
            and all(area("picker", 590, y-28, 650, y+28) != area("chosen", 590, y-28, 650, y+28)
                    for y in (1006, 1130, 1254))
            and area("cancelled", 82, 425, 620, 847) != area("imported", 82, 425, 620, 847)
            and len(set(area("imported", 315, 955, 405, 1190))) > 60):
        raise ValueError("Draft preservation, file selection or image rendering failed")
    return {k + ".png" for k in names}
