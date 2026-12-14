"""Interactive controls for a single launcher-owned, temporary Android device.

Only read a foreground terminal. APKs are copied into private staging and
verified with the same limits as startup. No input line is a shell command.
"""
from contextlib import suppress
from pathlib import Path
import os
import re
import select
import subprocess
import sys
import tempfile
import time

from android_device_apps import NOTES, SESSION_BYTES, install, prepare, resolve
from android_device_transfer import (MAX_REQUESTS, MAX_SESSION_INPUT, dispatch, prepare_request,
                                     receipt_from, receive)
from android_device_ui import landscape, start
from android_paths import apk_selection, dropped_path

HELP = {
    "zh-CN": "拖入可信的 APK 或分包并按回车，安装后打开第一个。输 apps 查看列表，open 1 打开，home 回桌面，wide 横屏，tall 竖屏。file 1 路径 打开只读文件，send 0 文字 发到随手记。关模拟器窗口即可退出。",
    "en-US": "Drop trusted APKs here and press Enter to install and open the first. Use apps, open 1, home, wide or tall. Use file 1 PATH or send 0 TEXT for a read-only file or text. Close the emulator to finish.",
    "ja-JP": "信頼する APK をここにドロップし、Enter でインストールして先頭を開きます。apps 一覧、open 1 起動、home ホーム、wide 横、tall 縦。file 1 パス でファイルを開き、send 0 文字列 でメモに送信。終了は画面を閉じてください。",
    "ko-KR": "신뢰하는 APK를 여기에 놓고 Enter를 누르면 설치 후 첫 앱이 열립니다. apps 목록, open 1 실행, home 홈, wide 가로, tall 세로. file 1 경로 파일 열기, send 0 텍스트 메모에 보내기. 창을 닫으면 종료됩니다.",
}


class Console:
    def __init__(self, device, sdk, locale, apps, initial=None):
        self.device = device
        self.sdk = sdk
        self.locale = locale
        self.apps = []
        self.remaining = SESSION_BYTES
        self.inputs = int(initial is not None)
        self.free_bytes = MAX_SESSION_INPUT - (initial.facts.get("size", 0) if initial else 0)
        for app in apps:
            self.record(app)

    def record(self, app):
        self.remaining -= app.byte_size()
        self.apps.append(app)

    def launch(self, app):
        activity = resolve(self.device, app)
        start(self.device, app.name, activity, verify=False)
        print("✓  " + app.name, flush=True)

    def deliver(self, action, number, value):
        if not 0 <= number <= len(self.apps):
            raise ValueError("请用 apps 查看已安装的应用编号。")
        if self.inputs >= MAX_REQUESTS:
            raise ValueError(f"本次会话最多可传入 {MAX_REQUESTS} 个文件或请求。")
        target = self.apps[number-1].name if number else NOTES
        if action == "file":
            params = dict(open_file=dropped_path(value))
        elif action == "send":
            params = dict(share_text=value)
        elif action == "search":
            params = dict(search=value)
        elif action == "view":
            params = dict(view=value)
        else:
            raise ValueError("未知的输入方式。")
        with tempfile.TemporaryDirectory(prefix="bndroid-incoming-") as work:
            request = prepare_request(target, work=Path(work), remaining=self.free_bytes, **params)
            # Once a transfer starts it may occupy space even on failure.
            self.inputs += 1
            self.free_bytes -= request.facts.get("size", 0)
            dispatch(self.device, request, target, False, None, None, {"checks": []})
            print(f"✓  {target}  ·  {request.facts['kind']}", flush=True)

    def handle(self, line):
        line = line.strip()
        if not line or line in ("?", "help"):
            print(HELP[self.locale], flush=True)
        elif line == "apps":
            print(" 0  " + NOTES)
            for n, app in enumerate(self.apps, 1):
                print(f"{n:2}  {app.name}  ·  {app.version}")
            print(HELP[self.locale], flush=True)
        elif line == "home":
            self.device.shell("input", "keyevent", "KEYCODE_HOME")
        elif line in ("wide", "tall"):
            landscape(self.device, line == "wide")
        elif match := re.fullmatch(r"(file|send|view|search) +([0-9]{1,2}) +(.+)", line):
            self.deliver(match[1], int(match[2]), match[3])
        elif line.startswith("open ") and line[5:].isdecimal():
            number = int(line[5:])
            if number == 0:
                from android_device_apps import NOTES_ACTIVITY
                start(self.device, NOTES, NOTES_ACTIVITY, verify=False)
            elif 1 <= number <= len(self.apps):
                self.launch(self.apps[number-1])
            else:
                raise ValueError("请用 apps 查看已安装的应用编号。")
        else:
            paths = apk_selection(line)
            with tempfile.TemporaryDirectory(prefix="bndroid-extra-") as work:
                names = [app.name for app in self.apps]
                batch = prepare(paths, Path(work), self.sdk.tools, self.locale,
                                existing=names, remaining=self.remaining)
                # Successful earlier packages still count if Android declines
                # a later companion. Never remove apps or reset user data.
                install(self.device, batch, installed=self.record)
                self.launch(batch[0])


def interactive(stream):
    try:
        return stream.isatty() and os.tcgetpgrp(stream.fileno()) == os.getpgrp()
    except (OSError, AttributeError, ValueError):
        return False


def wait_for_close(device, sdk, locale, apps, target=None, *, initial=None):
    """Run optional terminal commands alongside the existing export monitor."""
    stream = sys.stdin if interactive(sys.stdin) else None
    console = Console(device, sdk, locale, apps, initial) if stream else None
    if console:
        print(HELP[locale], flush=True)
    failures = 0
    poll_at = time.monotonic()
    while device.process.poll() is None and (stream or target is not None):
        if stream:
            try:
                ready = select.select([stream], [], [], .4)[0]
                # Read one canonical tty record, without buffering a second
                # pasted line in TextIOWrapper while select waits on the fd.
                line = os.fsdecode(os.read(stream.fileno(), 16384)) if ready else None
            except (OSError, UnicodeError, ValueError):
                line = ""
            if line == "":
                stream = None
            elif line is not None:
                try:
                    console.handle(line)
                except (OSError, ValueError, subprocess.SubprocessError, RuntimeError) as exc:
                    if device.process.poll() is None:
                        print(exc if isinstance(exc, ValueError) else "操作未完成，临时设备仍可使用。",
                              file=sys.stderr, flush=True)
        else:
            with suppress(subprocess.TimeoutExpired):
                device.process.wait(timeout=1.0)
        if target is not None and time.monotonic() >= poll_at and device.process.poll() is None:
            try:
                status = receipt_from(device, "poll")
                if status != "empty":
                    receive(device, target, status)
                    target = None
                failures = 0
            except (OSError, ValueError, subprocess.SubprocessError):
                failures += 1
                if failures == 3 and device.process.poll() is None:
                    print("导出暂时不可用。请检查可用空间和目录权限，本次临时设备将继续运行。", flush=True)
            poll_at = time.monotonic() + (5 if failures >= 3 else 1)
    if device.process.wait():
        raise ValueError("Android 模拟器异常退出。")
