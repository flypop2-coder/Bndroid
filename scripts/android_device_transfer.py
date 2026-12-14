"""Targeted Android intents and a single user-confirmed local export.

The device receives input through a private shell pipe. No raw payload
is stored in the APK, shared device paths or the JSON receipt. The
temporary provider exposes a distinct, grantable read-only URI per file.
"""
from contextlib import contextmanager
from dataclasses import dataclass, field
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import time

from android_device_apps import NOTES, TRANSFER, copy_snapshot
from android_device_ui import screen, tree, wait_focus
from android_document import identify, load, note_text
from android_entry import decode, encode, receipt
from android_share import directory, MAX_BYTES, publish

MAX_INPUT = 1024**3
MAX_REQUESTS = 64
MAX_SESSION_INPUT = 2*MAX_INPUT
MEDIA_TYPES = {"mkv": "video/x-matroska", "mov": "video/quicktime", "m4v": "video/mp4",
               "mpeg": "video/mpeg", "mpg": "video/mpeg", "ts": "video/mp2t", "avi": "video/x-msvideo",
               "m4a": "audio/mp4", "opus": "audio/ogg", "flac": "audio/flac", "aac": "audio/aac",
               "3gp": "video/3gpp", "srt": "application/x-subrip", "vtt": "text/vtt"}
PROVIDER = "content://" + TRANSFER + ".outbox"
RECEIPT = re.compile(r"(text|stream)-([1-9]\d{0,6})-([0-9a-f]{64})")


@dataclass(frozen=True)
class Request:
    config: bytes = field(repr=False)
    facts: dict
    data: bytes = field(default=b"", repr=False)
    expected: str = field(default="", repr=False)
    staged: Path | None = field(default=None, repr=False)


def prepare_request(package, *, activity=None, open_file=None, view=None, share_text=None, search=None, mime=None,
                    work=None, remaining=MAX_SESSION_INPUT):
    count = sum(x is not None for x in (open_file, view, share_text, search))
    if count > 1:
        raise ValueError("单次启动只能选择一种内容。")
    if mime is not None and open_file is None and view is None:
        raise ValueError("--mime-type 需要 --open-file 或 --view。")
    if not count:
        return None
    config = dict(package=package)
    if activity:
        config["activity"] = activity
    expected = ""
    data = b""
    staged = None
    if open_file is not None:
        path = Path(open_file).expanduser()
        if mime is None:
            mime = MEDIA_TYPES.get(path.suffix.lower().lstrip("."))
        if package != NOTES and work is not None:
            staged = work / "selected-content.bin"
            facts = identify(path, mime)
            facts["sha256"] = copy_snapshot(path, staged, min(MAX_INPUT, remaining),
                                             "文件须非空，单个最多 1 GiB，本次传入文件合计最多 2 GiB。")
            facts["size"] = staged.stat().st_size
        else:
            data, facts = load(path, mime)
        if facts["size"] > remaining:
            raise ValueError("本次传入文件合计最多 2 GiB。")
        if package == NOTES:
            expected = note_text(data, facts)
        facts = dict(kind="file", **facts)
        config.update(kind="file", name=path.name, mime=facts["mime"], size=facts["size"])
    else:
        kind, value = next((k, v) for k, v in (("view", view), ("send", share_text),
                                                ("search", search)) if v is not None)
        request = encode(kind, value, mime)
        kind, mime, value = decode(request)
        if kind == "view" and value.startswith("content:"):
            raise ValueError("请用 --open-file 创建一次性文档授权。")
        facts = receipt(request)
        config.update(kind=kind, value=value)
        if mime:
            config["mime"] = mime
        if package == NOTES:
            if kind != "send" or len(value.encode("utf-16-le")) > 4000:
                raise ValueError("随手记可接收至多 2000 个 UTF-16 单元的 --share-text 或纯文本文件。")
            expected = value
    return Request(json.dumps(config, ensure_ascii=False, separators=(",", ":")).encode("utf-8"),
                   facts, data, expected, staged)


def receipt_from(device, method, value=None):
    args = ["content", "call", "--user", "0", "--uri", PROVIDER, "--method", method]
    if value is not None:
        args += ["--arg", value]
    output = device.shell(*args, timeout=120 if method == "input" else 15)
    result = re.fullmatch(r"Result: Bundle\[\{receipt=([a-z0-9-]{1,90})\}\]", output)
    if not result:
        raise ValueError("未取得本次设备的文件传递回执。")
    return result[1]


def install_request(device, request):
    # All requests, including text, are write-once. Distinct private paths
    # prevent a still-open grant from seeing a later file of the same name.
    slot = secrets.token_hex(16)
    for name, content in (("input", request.data), ("config", request.config)):
        command = ("shell", "-T", "content", "write", "--user", "0", "--uri", PROVIDER + "/" + name + "/" + slot)
        # Always use a non-PTY channel, including when the launcher itself is
        # in Terminal. The provider independently hashes the complete input.
        if name == "input" and request.staged is not None:
            with request.staged.open("rb") as stream:
                reply = device.call(*command, source=stream, binary=True, timeout=360)
            expected = request.facts["sha256"]
        elif content:
            reply = device.call(*command, data=content, binary=True, timeout=40)
            expected = sha256(content).hexdigest()
        else:
            continue
        if reply.strip():
            raise ValueError("临时设备无法接收文件。")
        # Read back the private file before dispatch. A provider process may
        # restart between a configuration change and the first receipt.
        for attempt in range(3):
            try:
                actual = receipt_from(device, name, slot)
            except (ValueError, subprocess.CalledProcessError):
                if attempt == 2:
                    raise
                time.sleep(.3)
                continue
            if actual != expected:
                raise ValueError("临时设备输入完整性检查失败。")
            break
    return slot


def dispatch(device, request, target, capture, settle, folder, report):
    slot = install_request(device, request)
    reply = device.shell("am", "start", "-W", "--user", "0", "-n", TRANSFER + "/.Incoming",
                         "--es", "slot", slot, timeout=45)
    if re.search(r"^Error", reply, re.M) or "Status: ok" not in reply:
        raise ValueError("Android 无法打开指定内容。")
    for _ in range(10):
        outcome = receipt_from(device, "status", slot)
        if outcome != "pending":
            break
        time.sleep(.18)
    if outcome != "opened":
        raise ValueError("目标应用没有接受这类内容，请检查文件格式或应用入口。")
    report.update(target=target, entry=request.facts)
    report["checks"].append("delivered-request")
    if not capture:
        return
    wait_focus(device, target)
    time.sleep(2 if settle is None else settle)
    front = wait_focus(device, target)
    report["component"] = front[1]
    if request.expected:
        nodes = tree(device)
        matching = [n for n in nodes if n.get("package") == NOTES and
                    n.get("resource-id") == NOTES + ":id/body" and n.get("text") == request.expected]
        if len(matching) != 1:
            raise ValueError("无法从随手记读回指定文字。")
        report["checks"].append("note-text-readback")
    screen(device, folder, report, "opened", target)
    report["checks"].append("app-foreground")


@contextmanager
def destination(folder):
    if folder is None:
        yield None
        return
    path = directory(folder)
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        yield fd, path
    finally:
        os.close(fd)


def enable_export(device):
    if receipt_from(device, "enable") != "enabled" or receipt_from(device, "poll") != "empty":
        raise ValueError("Android 导出目标没有正确初始化。")
    print("在 Android 内点分享，选择「存到 Mac」并确认。请等到显示保存成功再关闭模拟器。", flush=True)


def receive(device, target, status):
    item = RECEIPT.fullmatch(status)
    if item is None or int(item[2]) > MAX_BYTES:
        raise ValueError("无效的设备导出请求。")
    offer = dict(kind=item[1], bytes=int(item[2]), sha256=item[3])
    # Only the private provider's fixed, host-chosen endpoint is read.
    data = device.call("shell", "-T", "content", "read", "--user", "0", "--uri", PROVIDER + "/copy",
                       binary=True, timeout=40)
    path = publish(target, data, offer)
    print(f"已保存 {len(data)} 字节  {path}", flush=True)
    # A lost acknowledgement must never cause a duplicate host export.
    try:
        if receipt_from(device, "saved", status) != "saved":
            raise ValueError("Missing acknowledgement")
    except (OSError, ValueError, subprocess.SubprocessError):
        print("文件已保存在 Mac，临时设备未能显示确认。请以终端中的路径为准。", flush=True)
    return path
