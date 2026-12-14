"""Compatibility adapter for the local Rust AVD supervisor.

The host owns the temporary disk, emulator, port, boot settings and every
adb process. The launcher holds one private request pipe for the session.
"""
from contextlib import contextmanager, suppress
from dataclasses import dataclass
import json
import os
from pathlib import Path
import shlex
import subprocess

from android_rust import tool


def clean_environment():
    # These vars also affect the APK builder and the local video generator.
    return {k: v for k, v in os.environ.items() if not k.startswith(("BNDROID_APK", "ADB_"))
            and k not in ("ANDROID_SERIAL", "ANDROID_ADB_SERVER_PORT", "ANDROID_AVD_HOME",
                          "ANDROID_LOG_TAGS", "ANDROID_EMULATOR_LAUNCHER_DIR", "BNDROID_INBOX_CHECK")}


@dataclass(frozen=True)
class SDK:
    root: Path
    image: Path

    @property
    def tools(self):
        return self.root / "build-tools/36.1.0"

    @classmethod
    def discover(cls, env):
        found = subprocess.run([tool("device-host"), "discover"], env=env, stdin=subprocess.DEVNULL,
                               capture_output=True, text=True, timeout=30)
        if found.returncode:
            raise ValueError(found.stderr.strip())
        details = json.loads(found.stdout)
        return cls(Path(details["root"]), Path(details["image"]))


class Device:
    def __init__(self, process):
        self.process = process

    def exchange(self, request, data=b""):
        if self.process.poll() is not None:
            raise ValueError("本次临时设备已退出。")
        try:
            self.process.stdin.write(json.dumps(request, ensure_ascii=False).encode() + b"\n")
            if data:
                self.process.stdin.write(data)
            self.process.stdin.flush()
        except BrokenPipeError as error:
            raise ValueError("临时设备连接已关闭。") from error
        line = self.process.stdout.readline(4096)
        if not line.endswith(b"\n"):
            raise ValueError("临时设备没有完成请求，请查看上方设备日志。")
        return json.loads(line)

    def read(self, size, limit):
        if type(size) is not int or not 0 <= size <= limit:
            raise ValueError("设备回执大小无效。")
        data = self.process.stdout.read(size)
        if len(data) != size:
            raise ValueError("未收到完整的设备回执。")
        return data

    def call(self, *args, timeout=12, binary=False, data=None, source=None):
        if source is not None and data is not None:
            raise ValueError("Only one private device input is allowed")
        payload = data or b""
        if len(payload) > 8*1024*1024:
            raise ValueError("请使用暂存文件传递大文件。")
        header = dict(args=[str(a) for a in args], timeout=timeout, bytes=len(payload))
        if source is not None:
            header["source"] = str(Path(source.name).absolute())
        reply = self.exchange(header, payload)
        if reply.get("timeout"):
            raise subprocess.TimeoutExpired("device-host", timeout)
        stdout = self.read(reply["out"], 32*1024*1024)
        stderr = self.read(reply["err"], 1024*1024)
        if reply["code"]:
            raise subprocess.CalledProcessError(reply["code"], "device-host", stdout, stderr)
        return stdout if binary else stdout.decode("utf-8", "replace").strip()

    def shell(self, *args, timeout=12):
        return self.call("shell", shlex.join([str(a) for a in args]), timeout=timeout)


@contextmanager
def temporary_device(sdk, locale, headless, online=False, *, camera=False, poster=None):
    env = dict(clean_environment(), ANDROID_SDK_ROOT=str(sdk.root), BNDROID_ANDROID_IMAGE=str(sdk.image))
    options = dict(locale=locale, headless=headless, online=online, camera=camera,
                   poster=str(poster) if poster is not None else None)
    # The supervisor must get a chance to reap its own child on Ctrl+C or
    # terminal closure. Pipe EOF also covers an abruptly terminated parent.
    with subprocess.Popen([tool("device-host"), "serve"], env=env, start_new_session=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        device = Device(proc)
        try:
            if device.exchange(options) != {"ready": True}:
                raise ValueError("临时设备未就绪。")
            yield device
        finally:
            with suppress(BrokenPipeError):
                proc.stdin.close()
            proc.stdout.close()
            proc.wait()
