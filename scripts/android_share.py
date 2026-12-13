"""Export a single confirmed share from a fresh, validated temporary app volume."""
from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import re
import secrets
import time

from android_checkpoint import identity, require
from linux_runtime_evidence import parse_marker

MAX_BYTES = 6 * 1024 * 1024
COPY = (348, 1222)
SAVE = {"text": (348, 1326), "stream": (348, 1274)}
CLOSE = (360, 1485)


def directory(value):
    require(value, "请指定已有的导出目录。")
    path = Path(value).expanduser().absolute()
    require(path.is_dir() and not path.is_symlink() and os.access(path, os.W_OK | os.X_OK),
            "导出目录必须是可写的已有目录，不能是符号链接。")
    return path


@contextmanager
def destination(package):
    if not package or not (package.get("share_out") or package.get("save_to")):
        yield None
        return
    path = directory(os.environ.get("BNDROID_APK_SHARE_OUT"))
    fd = os.open(path, os.O_DIRECTORY | os.O_RDONLY | os.O_NOFOLLOW)
    try:
        yield fd, path
    finally:
        os.close(fd)


def publish(target, data, share):
    fd, path = target
    require(0 < len(data) <= MAX_BYTES and share["bytes"] == len(data)
            and hashlib.sha256(data).hexdigest() == share["sha256"], "导出内容与确认时不同。")
    # The guest never controls a path or supplies an extension. Unknown formats
    # stay opaque. Do not open, render or execute exported files on the host.
    suffix = ".bin"
    if share["kind"] == "text":
        require("\0" not in data.decode("utf-8"), "分享的文本包含无效字符。")
        suffix = ".txt"
    elif data.startswith(b"\x89PNG\r\n\x1a\n"):
        suffix = ".png"
    elif data.startswith(b"\xff\xd8\xff"):
        suffix = ".jpg"
    elif (len(data) >= 20 and data.startswith(b"RIFF") and data[8:12] == b"WEBP"
          and data[12:16] in (b"VP8 ", b"VP8L", b"VP8X") and int.from_bytes(data[4:8], "little") == len(data) - 8):
        suffix = ".webp"
    elif data.startswith((b"GIF87a", b"GIF89a")):
        suffix = ".gif"
    name = "Bndroid-" + secrets.token_hex(10) + suffix
    output = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=fd)
    try:
        with os.fdopen(output, "wb") as stream:
            if stream.write(data) != len(data):
                raise OSError("无法写完整文件。")
            stream.flush()
            os.fsync(stream.fileno())
    except BaseException:
        os.unlink(name, dir_fd=fd)
        raise
    return path / name


def validate_action(value):
    require(isinstance(value, str) and re.fullmatch(r"[a-zA-Z][a-zA-Z_0-9]{0,79}", value),
            "请指定分享按钮的 Android 控件名。")
    return value


def control(log, name):
    matches = re.findall(r"^ANDROID_LOG pid=(\d+) buffer=0 priority=4 tag=bndroid-preview "
                         r"message=PREVIEW_CONTROL id=" + re.escape(validate_action(name))
                         + r" x=(\d+) y=(\d+)$", log, re.M)
    require(len(matches) == 1, "首屏没有唯一的指定分享按钮。")
    pid, x, y = matches[0]
    require(0 < int(x) < 720 and 0 < int(y) < 1600, "分享按钮在可视区域外。")
    return pid, (int(x), int(y))


def prefix(pid):
    return f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_SHARE_"


def play(qmp, read, grab, package, deadline):
    from mobile_ui_qmp import tap
    pid, location = control(read(), package["share_action"])

    def click(point, state):
        offset = len(read())
        tap(qmp, *point)
        until = min(deadline, time.monotonic() + 30)
        while time.monotonic() < until:
            log = read()[offset:]
            if re.search("^" + prefix(pid) + "FRAME state=" + state + r" seq=\d+$", log, re.M):
                return log
            if re.search(r"PREVIEW_SHARE_FRAME state=(?:failed|unavailable)|PREVIEW_EXCEPTION|"
                         r"FATAL EXCEPTION|APK_SESSION_FAILED|APK_SCREEN_CLOSED|kernel panic:", log):
                break
            time.sleep(0.15)
        raise RuntimeError("未收到分享面板响应 " + state)

    opened = click(location, "ready")
    kinds = re.findall("^" + prefix(pid) + r"OPEN chooser=[01] kind=(text|stream)$", opened, re.M)
    require(len(kinds) == 1, "无法确认分享内容类型。")
    kind = kinds[0]
    grab("share")
    if kind == "text":
        click(COPY, "copied")
    click(SAVE[kind], "queued")
    grab("queued")
    click(CLOSE, "closed")


def screens(folder):
    from android_preview import capture_pixels
    first, ready, queued = (capture_pixels(folder / name) for name in ("activity.png", "share.png", "queued.png"))
    header = slice(955 * 2160, 1140 * 2160)
    # Keep the same preview. The save row must visibly change on confirmation.
    require(first[header] != ready[header] == queued[header]
            and ready[1244*2160:1374*2160] != queued[1244*2160:1374*2160],
            "分享面板画面没有确认待保存的内容。")
    return {"share.png", "queued.png"}


def proof(log, package, state):
    require(package.get("share_out") is True and not package.get("tcp") and not package.get("flow")
            and not package.get("gestures") and not package.get("notes_demo")
            and state and state["slot"] == identity(package, "share-out").hex()
            and state["input"]["generation"] == 0 and state["output"]["generation"] == 1)
    capture = package["screen"] == "capture"
    require(capture == ("share_action" in package))
    end = parse_marker(log, "APK_PROCESS_END")
    closed = parse_marker(log, "APK_SCREEN_CLOSED")
    require(end and closed)
    header = prefix(end["pid"])
    events = [line[len(header):] for line in log.splitlines() if line.startswith(header)]
    queues = [line for line in events if line.startswith("QUEUE ")]
    if not queues and not capture:
        return None
    require(len(queues) == 1)
    match = re.fullmatch(r"QUEUE kind=(text|stream) bytes=([1-9]\d{0,6}) sha256=([a-f0-9]{64})", queues[0])
    require(match and int(match[2]) <= MAX_BYTES)
    kind = match[1]
    at = events.index(queues[0])
    opened = max((i for i, item in enumerate(events[:at]) if item.startswith("OPEN ")), default=-1)
    require(opened >= 0 and events[opened] in (f"OPEN chooser=0 kind={kind}", f"OPEN chooser=1 kind={kind}"))
    sequence = events[opened+1:at]
    if sequence and re.fullmatch(r"FRAME state=loading seq=\d+", sequence[0]):
        require(kind == "stream")
        sequence = sequence[1:]
    require(sequence and re.fullmatch(r"FRAME state=ready seq=\d+", sequence[0])
            and all(re.fullmatch(r"FRAME state=(copied|failed) seq=\d+", item) for item in sequence[1:])
            and at + 1 < len(events) and re.fullmatch(r"FRAME state=queued seq=\d+", events[at+1]))
    queued = int(events[at+1].split("seq=")[1])
    require(int(sequence[0].split("seq=")[1]) < queued <= int(closed["frames"])
            and 0 <= log.find(header + queues[0] + "\n") < log.find(header + events[at+1] + "\n")
            < log.find("APK_SCREEN_CLOSED "))
    if capture:
        pid, position = control(log, package["share_action"])
        require(pid == end["pid"])
        actions = [(position, "ready")]
        if kind == "text":
            actions.append((COPY, "copied"))
        actions.extend([(SAVE[kind], "queued"), (CLOSE, "closed")])
        require(closed["touches"] == str(len(actions)))
        expected = [f"APK_POINTER action={event} x={x} y={y}" for (x, y), _ in actions for event in (0, 1)]
        require(expected == [line for line in log.splitlines() if line.startswith("APK_POINTER ")])
        states = []
        previous = position_in_log = 0
        for event in events:
            frame = re.fullmatch(r"FRAME state=(\w+) seq=(\d+)", event)
            if frame and frame[1] != "loading":
                states.append(frame[1])
                seq = int(frame[2])
                require(previous < seq <= int(closed["frames"]) and len(states) <= len(actions))
                down, up = expected[2*len(states)-2:2*len(states)]
                for marker in (down, up, f"APK_FRAME seq={seq} touches={len(states)}", header + event):
                    found = log.find(marker + "\n", position_in_log)
                    require(found >= 0)
                    position_in_log = found + len(marker) + 1
                previous = seq
        require(states == [value for _, value in actions] and position_in_log <= log.find("APK_SCREEN_CLOSED "))
    return dict(kind=kind, bytes=int(match[2]), sha256=match[3])
