"""An explicitly selected, disposable Android SDK device for the Bndroid launcher.

No command targets a default device. The name of the AVD we created must
match the emulator console at our port before a shell or install can run.
"""
from contextlib import contextmanager
from dataclasses import dataclass
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import tempfile
import time
import uuid

from android_properties import SUPPORTED_LOCALES


@dataclass(frozen=True)
class SDK:
    root: Path
    image: Path

    @property
    def tools(self):
        return self.root / "build-tools/36.1.0"

    @property
    def emulator(self):
        return self.root / "emulator/emulator"

    @property
    def adb(self):
        return self.root / "platform-tools/adb"

    @classmethod
    def discover(cls, env):
        root = Path(env.get("ANDROID_SDK_ROOT") or env.get("ANDROID_HOME")
                    or Path.home() / "Library/Android/sdk").expanduser().resolve()
        image = Path(env.get("BNDROID_ANDROID_IMAGE") or
                     root / "system-images/android-36.1/google_apis_playstore/arm64-v8a").expanduser().resolve()
        sdk = cls(root, image)
        required = [root / "platforms/android-36/android.jar", image / "source.properties",
                    image / "system.img", image / "ramdisk.img"]
        binaries = [sdk.emulator, sdk.adb] + [sdk.tools / t for t in ("aapt2", "apksigner", "zipalign", "d8")]
        missing = [str(p) for p in required if not p.is_file()]
        missing += [str(p) for p in binaries if not p.is_file() or not os.access(p, os.X_OK)]
        missing += [name for name in ("java", "javac", "bash") if not shutil.which(name, path=env.get("PATH"))]
        if missing:
            raise ValueError("Android SDK 兼容模式缺少以下文件或工具\n" + "\n".join(missing))
        props = dict(line.split("=", 1) for line in (image / "source.properties").read_text().splitlines()
                     if "=" in line and not line.startswith("#"))
        if props.get("SystemImage.Abi") != "arm64-v8a" or props.get("AndroidVersion.ApiLevel") not in ("36", "36.1"):
            raise ValueError("请选择 Android 16 / API 36 的 arm64-v8a 系统映像。")
        return sdk


def free_port():
    for port in range(5584, 5553, -2):
        try:
            with socket.socket() as console, socket.socket() as adb:
                console.bind(("127.0.0.1", port))
                adb.bind(("127.0.0.1", port + 1))
                return port
        except OSError:
            continue
    raise ValueError("找不到可用的模拟器端口。")


def lenses(camera):
    # CLI input cannot select a host camera. The front end takes only a
    # boolean and assigns both synthetic sources here.
    if type(camera) is not bool:
        raise ValueError("Invalid virtual camera option")
    return ("virtualscene", "emulated") if camera else ("none", "none")


def avd_config(root, name, image, *, camera=False):
    if not re.fullmatch("Bndroid[0-9a-f]{16}", name) or any(c in str(root) + str(image) for c in "\r\n"):
        raise ValueError("Invalid temporary device configuration")
    rear, front = lenses(camera)
    avd = root / (name + ".avd")
    avd.mkdir(mode=0o700)
    (root / (name + ".ini")).write_text(f"avd.ini.encoding=UTF-8\npath={avd}\n")
    (avd / "config.ini").write_text("\n".join([
        f"AvdId={name}", f"avd.ini.displayname={name}", "avd.ini.encoding=UTF-8",
        "abi.type=arm64-v8a", "hw.cpu.arch=arm64", "hw.cpu.ncore=4", "hw.ramSize=3072",
        "hw.gpu.enabled=yes", "hw.gpu.mode=swiftshader", "hw.lcd.width=720", "hw.lcd.height=1600",
        "hw.lcd.density=320", "hw.keyboard=yes", "hw.mainKeys=no", "hw.sdCard=no",
        f"hw.camera.back={rear}", f"hw.camera.front={front}", "hw.audioInput=no", "hw.battery=yes",
        "PlayStore.enabled=false", "disk.dataPartition.size=6G", "fastboot.forceColdBoot=yes",
        f"image.sysdir.1={image}/", "showDeviceFrame=no", "",
    ]))


def emulator_command(sdk, name, port, locale, headless, online, *, camera=False, poster=None):
    rear, front = lenses(camera)
    if locale not in SUPPORTED_LOCALES:
        raise ValueError("Invalid Android locale")
    args = [sdk.emulator, "-avd", name, "-port", str(port), "-no-snapshot", "-no-cache",
            "-no-boot-anim", "-gpu", "swiftshader", "-camera-back", rear, "-camera-front", front,
            "-read-only", "-no-metrics"]
    if poster is not None:
        if not camera or not poster.is_absolute() or poster.name not in ("poster.png", "poster.jpg"):
            raise ValueError("Invalid staged camera poster")
        args += ["-virtualscene-poster", "wall=" + str(poster)]
    if headless:
        args += ["-no-window", "-no-audio"]
    # Avoid the SDK's shared Wi-Fi packet stream during offline runs.
    # Retain Bluetooth emulation because the stock system service uses it.
    args += ["-feature", "-Uwb"]
    if not online:
        args += ["-feature", "-WiFiPacketStream", "-netsim-args", "--debug-no-network --debug-no-wmedium",
                 "-qemu", "-net", "none"]
    return args


def clean_environment():
    # Ignore shell overrides that can redirect adb to a remote host or a
    # physical device. Keep the local SDK installation and Java settings.
    return {k: v for k, v in os.environ.items() if not k.startswith(("BNDROID_APK", "ADB_"))
            and k not in ("ANDROID_SERIAL", "ANDROID_ADB_SERVER_PORT", "ANDROID_AVD_HOME",
                          "ANDROID_LOG_TAGS", "ANDROID_EMULATOR_LAUNCHER_DIR", "BNDROID_INBOX_CHECK")}


def stop_owned(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=18)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=12)


class Device:
    def __init__(self, process, sdk, env, name, port):
        self.process = process
        self.env = env
        self.name = name
        self.serial = f"emulator-{port}"
        self.adb = [sdk.adb, "-s", self.serial]

    def _command(self, *args, timeout=12, binary=False, data=None, source=None):
        if self.process.poll() is not None:
            raise ValueError("本次临时模拟器已退出。")
        # adb can forward a terminal line to a polling shell even with
        # stdout captured. Only explicit provider writes have an input pipe.
        if source is not None and data is not None:
            raise ValueError("Only one private device input is allowed")
        stdin = source if source is not None else (subprocess.DEVNULL if data is None else None)
        out = subprocess.run([*self.adb, *args], env=self.env, capture_output=True, timeout=timeout, check=True,
                             stdin=stdin, input=data)
        if binary:
            return out.stdout
        return out.stdout.decode("utf-8", "replace").strip()

    def call(self, *args, timeout=12, binary=False, data=None, source=None):
        identities = self._command("emu", "avd", "name", timeout=5).splitlines()
        if not identities or identities[0] != self.name:
            raise ValueError("模拟器端口不属于本次临时设备，已停止操作。")
        return self._command(*args, timeout=timeout, binary=binary, data=data, source=source)

    def shell(self, *args, timeout=12):
        # adb shell joins its arguments before passing them to the device's
        # shell. Use a single explicit quoting pass for every argument.
        import shlex
        return self.call("shell", shlex.join([str(a) for a in args]), timeout=timeout)

    def boot(self, locale):
        deadline = time.monotonic() + 240
        while time.monotonic() < deadline:
            try:
                if self.shell("getprop", "sys.boot_completed", timeout=6) == "1":
                    if "package:" in self.shell("pm", "path", "android"):
                        if self.shell("getprop", "ro.build.version.sdk") != "36":
                            raise ValueError("临时设备系统版本不符。")
                        self.language(locale)
                        return
            except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
                pass  # adb becomes available before the package service.
            time.sleep(1)
        raise ValueError(f"临时设备未能在四分钟内完成 Android 16 和 {locale} 的启动。")

    def language(self, locale):
        # A stock API 36 image accepts its canonical tags. -change-locale
        # would instead attempt a privileged restart on an unscoped device.
        tag = {"zh-CN": "zh-Hans-CN"}.get(locale, locale)
        if self.shell("cmd", "locale", "get-device-locale") == tag:
            return
        available = self.shell("cmd", "locale", "list-device-locales").splitlines()
        if tag not in available and locale in available:
            tag = locale
        if tag not in available:
            raise ValueError(f"本机 Android 映像缺少 {locale}。")
        self.shell("cmd", "locale", "set-device-locale", tag)
        for _ in range(30):
            if self.shell("cmd", "locale", "get-device-locale") == tag:
                return
            time.sleep(.2)
        raise ValueError(f"未能确认 Android 语言 {locale}。")

    def prepare(self, online):
        if not online:
            self.shell("cmd", "connectivity", "airplane-mode", "enable")
            self.shell("svc", "wifi", "disable")
            self.shell("svc", "data", "disable")
            for _ in range(24):
                if (self.shell("settings", "get", "global", "airplane_mode_on") == "1"
                        and self.shell("settings", "get", "global", "wifi_on") in ("0", "3")):
                    break
                time.sleep(.25)
            else:
                raise ValueError("未能确认本次临时设备已关闭无线连接，未安装应用。")
        self.shell("input", "keyevent", "KEYCODE_WAKEUP")
        self.shell("wm", "dismiss-keyguard")
        self.shell("settings", "put", "system", "screen_off_timeout", "1800000")
        self.shell("settings", "put", "system", "accelerometer_rotation", "0")
        self.shell("settings", "put", "system", "user_rotation", "0")
        self.shell("cmd", "overlay", "enable-exclusive", "--category",
                   "com.android.internal.systemui.navbar.gestural")
        # The SystemUI observer of the overlay change can run asynchronously.
        for _ in range(24):
            if self.shell("settings", "get", "secure", "navigation_mode") == "2":
                break
            time.sleep(.25)
        else:
            raise ValueError("系统映像不支持手势导航。")


@contextmanager
def temporary_device(sdk, locale, headless, online=False, *, camera=False, poster=None):
    name = "Bndroid" + uuid.uuid4().hex[:16]
    port = free_port()
    with tempfile.TemporaryDirectory(prefix="bndroid-android-") as temp:
        root = Path(temp)
        avd_config(root, name, sdk.image, camera=camera)
        env = dict(clean_environment(), ANDROID_SDK_ROOT=str(sdk.root),
                   ANDROID_HOME=str(sdk.root), ANDROID_AVD_HOME=str(root))
        command = emulator_command(sdk, name, port, locale, headless, online, camera=camera, poster=poster)
        with (root / "emulator.log").open("wb") as log:
            proc = subprocess.Popen(command, env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
            try:
                device = Device(proc, sdk, env, name, port)
                device.boot(locale)
                device.prepare(online)
                yield device
            except ValueError:
                if proc.poll() not in (None, 0):
                    rows = (root / "emulator.log").read_text(errors="replace").splitlines()
                    print("\n".join(line[:200] for line in rows[-8:]))
                raise
            finally:
                stop_owned(proc)
