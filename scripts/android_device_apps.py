"""Prepare signed input snapshots, the Home APK and Notes for the disposable SDK device."""
from dataclasses import dataclass
from pathlib import Path
import re
import subprocess

import android_package_set as packager
from android_expansion import Expansion
from android_avd import clean_environment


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


def copy_snapshot(path, dest, limit, error):
    try:
        return packager.invoke("copy", source=str(path), target=str(dest), limit=limit)["sha256"]
    except ValueError as exc:
        raise ValueError(error) from exc


def package(source, folder, tools, locale, remaining):
    folder.mkdir(mode=0o700)
    result = packager.stage(source, folder, tools, locale, "sdk", remaining, True)
    name = result["identity"]["package"]
    entry = result["identity"]["launch"]
    parts = [Path(result["base"]["path"])] + [Path(s["path"]) for s in result["parts"]]
    obbs = tuple(Expansion(**{**item, "path": Path(item["path"])}) for item in result["expansions"])
    return Application(name, str(result["identity"]["version"]), result["install_sha256"],
                       result["signers"], tuple(parts), component(entry, name) if entry else "", obbs)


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
        if not path.is_dir() and path.suffix.lower() not in (".apk", *packager.EXTENSIONS):
            raise ValueError("请选择已签名 APK、分包目录、APKS、XAPK 或 APKM。")
        app = package(path, root / f"package-{i:02}", tools, locale, remaining)
        remaining -= app.byte_size()
        if remaining < 0:
            raise ValueError("APK 和扩展包合计最多 2 GiB。")
        if app.name in used:
            raise ValueError(f"本次会话已经包含 {app.name}，请勿重复安装。")
        used.add(app.name)
        apps.append(app)
        if app.expansions:
            print(f"另有 {len(app.expansions)} 个 OBB 文件。APK 签名不覆盖扩展数据，请仅使用可信来源。", flush=True)
        print(f"已校验  {app.name}  ·  {len(app.paths)} 个安装文件  ·  SHA-256 {app.install_sha256}", flush=True)
    return apps


def build_builtin(root, sdk, apps, *, transfer=False):
    env = dict(clean_environment(), BNDROID_ART_PROBE_DIR=str(root),
               ANDROID_HOME=str(sdk.root), ANDROID_SDK_ROOT=str(sdk.root))
    # Only verified, canonical package names may appear in the launcher APK.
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
        app = package(path, root / ("verified-" + stem), sdk.tools, "en-US", ONE_APK)
        if app.name != name:
            raise ValueError("内置应用身份不符。")
        packages.append(app)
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
