"""Prepare signed input snapshots, the Home APK and Notes for the disposable SDK device."""
from dataclasses import dataclass
import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess

from android_apk_input import current_signers
from android_avd import clean_environment
from android_package_set import EXTENSIONS


ROOT = Path(__file__).resolve().parents[1]
HOME = "org.bndroid.home"
HOME_ACTIVITY = "org.bndroid.preview.HomeActivity"
TRANSFER = "org.bndroid.transfer"
NOTES = "org.bndroid.notes"
NOTES_ACTIVITY = NOTES + ".NoteActivity"
ONE_APK = 1024**3
SESSION_BYTES = ONE_APK * 2
MAX_PACKAGES = 16
PACKAGE = r"[a-zA-Z][a-zA-Z0-9_]*(?:\.[a-zA-Z][a-zA-Z0-9_]*)+"
COMPONENT = r"[a-zA-Z_$][a-zA-Z0-9_$]*(?:\.[a-zA-Z_$][a-zA-Z0-9_$]*)+"


@dataclass(frozen=True)
class Application:
    name: str
    version: str
    install_sha256: str
    signers: list
    paths: tuple
    launch: str = ""
    expansions: tuple = ()

    def byte_size(self):
        return sum(p.stat().st_size for p in self.paths) + sum(item.size for item in self.expansions)

    def receipt(self):
        result = dict(package=self.name, version=self.version, install_sha256=self.install_sha256,
                      signers=self.signers, parts=len(self.paths))
        if self.expansions:
            result["expansions"] = [item.receipt() for item in self.expansions]
        return result


def component(value, name):
    if value.startswith("."):
        value = name + value
    if len(value) > 255 or not re.fullmatch(COMPONENT, value):
        raise ValueError("无效的 Android Activity 名称。")
    return value


def metadata(badging):
    matches = re.findall(r"^package: name='([^']+)' versionCode='([0-9]{1,20})'.*$", badging, re.M)
    if len(matches) != 1 or re.search(r"^package: .* split='", badging, re.M):
        raise ValueError("请选择一个完整的应用包，分包需要连同 base.apk 一起提供。")
    name, version = matches[0]
    if not re.fullmatch(PACKAGE, name) or len(name) > 223:
        raise ValueError("无效的 Android 应用包名。")
    launch = re.findall(r"^launchable-activity: name='([^']+)'", badging, re.M)
    return name, version, component(launch[0], name) if len(launch) == 1 else ""


def copy_single(path, dest, limit):
    return copy_snapshot(path, dest, min(limit, ONE_APK), "需要普通 APK 文件，单包最多 1 GiB，合计最多 2 GiB。")


def copy_snapshot(path, dest, limit, error):
    """Copy one private, size-bounded snapshot without buffering the entire input."""
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as source:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= limit:
            raise ValueError(error)
        digest = hashlib.sha256()
        total = 0
        with dest.open("xb") as out:
            while chunk := source.read(1024**2):
                total += len(chunk)
                if total > info.st_size:
                    raise ValueError("读取时文件已变化。")
                out.write(chunk)
                digest.update(chunk)
        if total != info.st_size or os.fstat(fd).st_mtime_ns != info.st_mtime_ns:
            raise ValueError("读取时文件已变化。")
        return digest.hexdigest()


def signed(path, tools, *, minimum=None):
    sdk = ["--min-sdk-version", str(minimum)] if minimum is not None else []
    result = subprocess.run([tools / "apksigner", "verify", "--verbose", "--print-certs", *sdk, path],
                            capture_output=True, text=True, timeout=180)
    if result.returncode:
        raise ValueError("APK 签名校验失败。")
    certificates = current_signers(result.stdout)
    if minimum is not None:
        return certificates, None
    listing = subprocess.run([tools / "aapt2", "dump", "badging", path], capture_output=True,
                             text=True, errors="replace", timeout=60, check=True).stdout
    return certificates, listing


def prepare(paths, root, tools, locale, *, existing=(), remaining=SESSION_BYTES):
    if len(existing) + len(paths) > MAX_PACKAGES:
        raise ValueError(f"本次最多可安装 {MAX_PACKAGES} 个外部应用。")
    apps = []
    used = {HOME, NOTES, TRANSFER, *existing}
    if not 0 <= remaining <= SESSION_BYTES:
        raise ValueError("本次安装已超出设备容量限制。")
    for i, source in enumerate(paths):
        path = Path(source).expanduser().absolute()
        if path.is_symlink():
            raise ValueError("不能使用指向 APK 或目录的符号链接。")
        folder = root / f"package-{i:02}"
        folder.mkdir(mode=0o700)
        base = folder / "base.apk"
        parts = [base]
        expansions = []
        if path.is_dir() or path.suffix.lower() in EXTENSIONS:
            from android_sdk_set import stage_set
            digest, signers, badging, parts = stage_set(
                path, folder, tools, locale, remaining, expansions=expansions)
        elif path.suffix.lower() == ".apk":
            digest = copy_single(path, base, remaining)
            signers, badging = signed(base, tools)
        else:
            raise ValueError("请选择已签名 APK、分包目录、APKS、XAPK 或 APKM。")
        name, version, launch = metadata(badging)
        app = Application(name, version, digest, signers, tuple(parts), launch, tuple(expansions))
        remaining -= app.byte_size()
        if remaining < 0:
            raise ValueError("APK 和扩展包合计最多 2 GiB。")
        if name in used:
            raise ValueError(f"本次会话已经包含 {name}，请勿重复安装。")
        used.add(name)
        apps.append(app)
        if expansions:
            print(f"另有 {len(expansions)} 个 OBB 文件。APK 签名不覆盖扩展数据，请仅使用可信来源。", flush=True)
        print(f"已校验  {name}  ·  {len(parts)} 个安装文件  ·  SHA-256 {digest}", flush=True)
    return apps


def build_builtin(root, sdk, apps, *, transfer=False):
    env = dict(clean_environment(), BNDROID_ART_PROBE_DIR=str(root),
               ANDROID_HOME=str(sdk.root), ANDROID_SDK_ROOT=str(sdk.root))
    # Only identifiers validated by metadata() can appear in this Java source.
    if any(not re.fullmatch(PACKAGE, app.name) for app in apps):
        raise ValueError("Invalid launcher package")
    (root / "Installed.java").write_text(
        "package org.bndroid.preview;\nfinal class Installed {\n"
        "    static final String[] PINNED = {" + ", ".join('"' + a.name + '"' for a in apps) + "};\n}\n")
    packages = []
    targets = [("--android-home", "home", HOME), ("--android-notes", "notes", NOTES)]
    if transfer:
        targets.append(("--android-transfer", "transfer", TRANSFER))
    for flag, stem, name in targets:
        result = subprocess.run(["bash", ROOT / "fixtures/art-runtime/build-app.sh", flag], env=env,
                                capture_output=True, text=True, timeout=165)
        if result.returncode:
            raise ValueError("构建临时应用失败\n" + result.stderr[-1800:])
        path = root / (stem + ".apk")
        signers, badging = signed(path, sdk.tools)
        actual, version, launch = metadata(badging)
        if actual != name:
            raise ValueError("内置应用身份不符。")
        packages.append(Application(name, version, hashlib.sha256(path.read_bytes()).hexdigest(),
                                    signers, (path,), launch))
    return packages


def install(device, apps, *, installed=None):
    packages = set(re.findall(r"^package:(\S+)$", device.shell("pm", "list", "packages", "--user", "0"), re.M))
    if not packages:
        raise ValueError("临时设备未列出任何系统包。")
    for app in apps:
        if app.name in packages:
            raise ValueError(f"设备已有 {app.name}，请从应用库打开，不能覆盖现有应用。")
        packages.add(app.name)
    for app in apps:
        action = "install-multiple" if len(app.paths) > 1 else "install"
        try:
            reply = device.call(action, "--no-incremental", "--user", "0", *app.paths, timeout=300)
        except subprocess.CalledProcessError as exc:
            diagnostic = (exc.stderr + exc.stdout).decode("utf-8", "replace")
            reason = re.search(r"\bINSTALL_[A-Z_]+", diagnostic)
            raise ValueError(f"Android 拒绝安装 {app.name}  " + (reason[0] if reason else "安装服务错误")) from exc
        if not re.search(r"^Success\s*$", reply, re.M):
            raise ValueError(f"未能安装 {app.name}。")
        actual = device.shell("pm", "path", "--user", "0", app.name).splitlines()
        if len(actual) != len(app.paths) or not all(p.startswith("package:/data/app/") for p in actual):
            raise ValueError(f"Android 未能核对 {app.name} 的安装文件。")
        if installed:
            # The package and its budget are committed even if adb later rejects an OBB.
            installed(app)
        if app.expansions:
            from android_expansion import deliver
            deliver(device, app)
        print(f"已安装  {app.name}", flush=True)


def resolve(device, app, override=None):
    args = ["cmd", "package", "resolve-activity", "--brief", "--user", "0",
            "-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER"]
    if override or app.launch:
        selected = component(override or app.launch, app.name)
        args += ["-n", app.name + "/" + selected]
    else:
        args.append(app.name)
    rows = device.shell(*args).splitlines()
    if not rows or not rows[-1].startswith(app.name + "/"):
        raise ValueError(f"{app.name} 没有可用的启动入口，可以用 --install 安装为辅助应用。")
    found = component(rows[-1].split("/", 1)[1], app.name)
    if (override or app.launch) and selected != found:
        raise ValueError("Android 解析的入口与指定组件不符。")
    return found
