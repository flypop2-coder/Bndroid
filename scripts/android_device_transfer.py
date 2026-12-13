"""Targeted Android intents and a single user-confirmed local export.

The device receives input through a private shell pipe. No raw payload
is stored in the APK, shared device paths or the JSON receipt. The
temporary provider exposes one grantable, read-only URI.
"""
from contextlib import contextmanager
from dataclasses import dataclass, field
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import subprocess
import time

from android_device_apps import NOTES, TRANSFER
from android_device_ui import screen, tree, wait_focus
from android_document import load, note_text
from android_entry import decode, encode, receipt
from android_share import directory, MAX_BYTES, publish

PROVIDER = "content://" + TRANSFER + ".outbox"
RECEIPT = re.compile(r"(text|stream)-([1-9]\d{0,6})-([0-9a-f]{64})")


@dataclass(frozen=True)
class Request:
    config: bytes = field(repr=False)
    facts: dict
    data: bytes = field(default=b"", repr=False)
    expected: str = field(default="", repr=False)


def prepare_request(package, *, activity=None, open_file=None, view=None, share_text=None, search=None, mime=None):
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
    if open_file is not None:
        path = Path(open_file).expanduser()
        data, facts = load(path, mime)
        if package == NOTES:
            expected = note_text(data, facts)
        facts = dict(kind="file", **facts)
        config.update(kind="file", name=path.name, mime=facts["mime"], size=len(data))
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
                   facts, data, expected)


def receipt_from(device, method, value=None):
    args = ["content", "call", "--user", "0", "--uri", PROVIDER, "--method", method]
    if value is not None:
        args += ["--arg", value]
    output = device.shell(*args, timeout=15)
    result = re.fullmatch(r"Result: Bundle\[\{receipt=([a-z0-9-]{1,90})\}\]", output)
    if not result:
        raise ValueError("未取得本次设备的文件传递回执。")
    return result[1]


def install_request(device, request):
    for name, content in (("input", request.data), ("config", request.config)):
        if not content:
            continue
        # A raw shell pipe preserves binary data and awaits the remote
        # process's exit before the independent readback of the private file.
        reply = device.call("shell", "-T", "content", "write", "--user", "0", "--uri",
                            PROVIDER + "/" + name, data=content, binary=True, timeout=40)
        if reply.strip():
            raise ValueError("临时设备无法接收文件。")
        if receipt_from(device, name) != sha256(content).hexdigest():
            raise ValueError("临时设备输入完整性检查失败。")


def dispatch(device, request, target, capture, settle, folder, report):
    install_request(device, request)
    reply = device.shell("am", "start", "-W", "--user", "0", "-n", TRANSFER + "/.Incoming", timeout=45)
    if re.search(r"^Error", reply, re.M) or "Status: ok" not in reply:
        raise ValueError("Android 无法打开指定内容。")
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


def wait_for_close(device, target=None):
    """Keep an interactive device alive even after the one permitted export."""
    if target is not None:
        failures = 0
        while device.process.poll() is None:
            try:
                device.process.wait(timeout=1.0)
                break
            except subprocess.TimeoutExpired:
                pass
            try:
                status = receipt_from(device, "poll")
                if status != "empty":
                    receive(device, target, status)
                    break
                failures = 0
            except (OSError, ValueError, subprocess.SubprocessError):
                # A failed transfer must not close the user's entire session.
                # The same private, digest-checked offer can be read again.
                if device.process.poll() is not None:
                    break
                failures += 1
                if failures == 3:
                    print("导出暂时不可用。请检查可用空间和目录权限，本次临时设备将继续运行。", flush=True)
                if failures >= 3:
                    try:
                        device.process.wait(timeout=4.0)
                    except subprocess.TimeoutExpired:
                        pass
    if device.process.wait():
        raise ValueError("Android 模拟器异常退出。")
